# Development, checks, and CI

`slabs check` runs formatting, static security scanning, offline SQL validation, Clippy, Rustdoc, and parallel tests in one command, including auto-discovered files in `slabs/` and `jobs/`.

## Run the `slabs check` gate

```bash
slabs check
# Skip Rustdoc checks in an application repo:
slabs check --no-docs
# Expand all collapsed warning findings:
slabs check --verbose
```

Stages run in order:

1. Formatting (`cargo fmt --all -- --check` plus `rustfmt --edition 2021 --check` on `slabs/` and `jobs/`).
2. Static `[security]` scanner across the workspace (auto-discovered via `cargo metadata`).
3. Offline `[sql]` syntax, schema, and `?`/`.bind(...)` count validator when `migrations/` or `schema.sql` exists.
4. Optional SQLite `EXPLAIN QUERY PLAN` check (`--explain` or `--strict-explain`).
5. `cargo clippy --all-targets -- -D warnings`.
6. `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` and `cargo test --doc` (skipped with `--no-docs`).
7. `cargo nextest run` (falls back to `cargo test` when `cargo-nextest` is not installed).

### What the `[security]` static scanner checks

Every finding prints `file:line`, a concrete `fix:`, and a `Run: slabs docs read <topic>` hint. Warning rules with more than 3 findings collapse into one summary line unless you pass `--verbose` (`-v`). Errors always print in full.

| Rule | What it catches | Opt-out / fix |
| --- | --- | --- |
| `sql-injection` | String interpolation or `format!(` inside `sqlx::query*`. | Use `.bind(...)` or `QueryBuilder`. |
| `raw-html` | Unannotated `PreEscaped(` outside tests. | `// slabs:allow-raw-html: <reason>` |
| `assert-sql-safe` | Unannotated `sqlx::AssertSqlSafe(` outside tests. | `// slabs:allow-dynamic-sql: <reason>` |
| `unsafe-code` | `unsafe` blocks or missing `unsafe_code = "forbid"`. | Remove `unsafe` and forbid it in `Cargo.toml`. |
| `hardcoded-secret` | Hardcoded keys or default secrets in source files. | Load from environment variables. |
| `panic-hazard` | `.unwrap()` or `.expect(` outside tests in `slabs/` and `jobs/`. | Propagate with `?` and `SlabError`. |
| `bare-allow-in-slab` | Bare `#[allow(...)]` outside tests in `slabs/` and `jobs/`. | Fix the warning or use `#[expect(..., reason = "...")]`. |
| `forbidden-mvc-layout` | `models/`, `controllers/`, `repositories/`, `services/`, or `src/routes.rs`. | Keep endpoints in `slabs/<feature>/<action>.rs`. |
| `junk-drawer-module` | `utils`, `util`, `common`, `shared`, or `misc` under `src/` or `slabs/`. | Use `_helpers.rs` or `_layout.rs`. |
| `cross-slab-import` | Importing another slab outside `_`-prefixed helpers. | Extract shared logic to `_helpers.rs`. |
| `multi-route-slab` | Multiple `SlabDef` routes in one slab file. | Put one route per file. |
| `duplicate-route` | Duplicate `(HTTP method, path)` across slabs. | Give each slab a distinct route or method. |
| `broken-htmx-target` | Static `hx-get`/`hx-post`/etc. path with no matching slab (warning). | Use `crate::routes::*` or `// slabs:allow-htmx-target: <reason>`. |
| `oversized-slab` | Slab exceeding 600 non-test lines (warning). | Split or `// slabs:allow-oversized: <reason>`. |
| `test-sleep` | Fixed `sleep(` inside `#[cfg(test)]` (warning). | Use `app.advance_time` or `eventually`, or `// slabs:allow-test-sleep: <reason>`. |
| `write-on-reader-pool` / `select-on-writer-pool` | Writes on `reader()`, or pure reads on `writer()`/`pool()` (warning). | Match pool to query type. |
| `untransacted-multi-write` | Multi-write or write + side effect outside `ctx.db.begin()`. | Wrap writes and `*_in_tx` calls in one transaction. |
| `missing-auth-guard` | Slab with neither an auth guard nor `.public()`. | Add a guard, `.public()`, or `// slabs:allow-public: <reason>`. |
| `missing-test` | Slab without `#[cfg(test)]` (warning in full run, error in targeted mode). | Add co-located tests. |
| `possible-idor` | Non-admin `{param}` slab querying domain tables without visible ownership filter (warning). | Scope by `user_id`/`account_id` or `// slabs:allow-unscoped: <reason>`. |
| `sqlite-add-column-fk` | `ALTER TABLE ... ADD COLUMN` combining `REFERENCES` with a non-NULL `DEFAULT`. | Drop `REFERENCES` or make the column nullable. |
| `unknown-slabs-env` | `env::var("SLABS_...")`, `env::var_os("SLABS_...")`, or `option_env!("SLABS_...")` referencing a variable outside `AppConfig::KNOWN_SLABS_ENV_VARS`. | Rename app-specific variables with your app prefix. |

### Offline `[sql]` schema and bind validation

When `migrations/` or `schema.sql` exists, `slabs check` boots an in-memory SQLite database with the 12 system tables plus your schema, validates every static `SELECT`, `WITH`, `INSERT`, `UPDATE`, `DELETE`, and `REPLACE` query in `slabs/` and `jobs/` via `Db::validate_sql`, and checks `?` placeholder counts against chained `.bind(...)` calls.

Opt out for runtime-created tables or custom bind wrappers with a comment on the same or preceding line:

```rust
// slabs:allow-sql: runtime virtual table populated during import
let _ = sqlx::query("SELECT id FROM runtime_import_stage WHERE batch_id = ?");
```

## Run fast targeted checks

During editing, run checks only on changed slabs or one named slab:

```bash
slabs check --changed
slabs check --changed --base origin/main
slabs check --slab rooms/create_room
```

Targeted mode runs formatting, `[security]`, `[sql]`, optional `--explain`, fails if a selected slab lacks `#[cfg(test)]`, and runs `cargo nextest run --no-tests=fail` scoped to those slabs. Run full `slabs check` before merging.

## Catch full-table scans with `--explain`

Missing indexes hide in unit tests that have five rows. Audit static `SELECT` and `WITH` query plans before merging:

```bash
slabs check --explain          # warn on unintended SCANs
slabs check --strict-explain   # fail CI on unannotated SCANs
```

Mark deliberate full-table scans (such as tiny lookup tables) directly above the query:

```rust
// slabs:allow-scan: lookup table holds fewer than 20 static plan tiers
let tiers: Vec<PlanRow> = sqlx::query_as("SELECT id, name FROM plan_tiers ORDER BY sort_order")
    .fetch_all(ctx.db.reader())
    .await?;
```

## Audit PR route and auth contracts with `slabs manifest`

Generate a route, auth guard, SQL table, job, and test summary without compiling:

```bash
slabs manifest
slabs manifest --json
slabs manifest --write slabs-manifest.json
slabs manifest --diff origin/main
slabs manifest --diff origin/main --fail-on-auth-downgrade
```

`--diff` flags removed routes and marks auth downgrades (such as `require_admin` to `require_session`, newly enabled `skip_csrf`, or dropped action-token checks) with `[SECURITY]`. `--fail-on-auth-downgrade` exits non-zero on any downgrade.

## Run parallel sandboxes with `slabs dev --ephemeral`

When multiple agents or browser scripts test the same repo at once, sharing port `3000` and one `.db` file causes collisions:

```bash
slabs dev --ephemeral
```

Slabs creates a temporary SQLite database, migrates and seeds it from `seeds.sql`, binds `127.0.0.1:0`, prints `SLABS_EPHEMERAL_URL=http://127.0.0.1:<port>`, and deletes the temporary files on exit.

## Browser UI property tests with `slabs verify ui`

Complement HTTP tests with [Bombadil](https://github.com/antithesishq/bombadil) (a standalone Rust binary, zero Node.js). `slabs new app` creates `tests/bombadil/app.ts` and `tests/bombadil/ui-checks.js`. In existing apps, run `slabs verify init`.

```bash
slabs verify init
slabs verify ui --time-limit 25s
slabs verify ui --env DEMO_MODE=true
```

`slabs verify ui` rebuilds stale Tailwind CSS, boots an ephemeral sandbox (or targets `--url`), checks LTL invariants (no uncaught errors, no 4xx/5xx assets, visible `<main>`, no horizontal overflow, consistent theme state, no raw JSON leaks, named visible dialogs, and valid `aria-errormessage` links), cleans up on exit, and preserves the `.trace` file on failure.

If the deadline expires while Bombadil is waiting on the browser driver, or if the trace is empty or unreadable, Slabs reports `INCOMPLETE`, exits non-zero, and keeps the trace for `bombadil trace <path>` or `bombadil browser inspect <path>`.

`tests/bombadil/ui-checks.js` exposes `auditDocument`, `dialogState`, `associatedErrorState`, `layoutState`, and `motionState` for targeted checks after real keyboard input, HTMX swaps, text resize, and reduced-motion emulation. `slabs skills sync` leaves your custom specs untouched; `slabs verify init --force` refreshes `app.ts` while preserving `ui-checks.js`.

## Formal workflow verification with Stateright

For multi-step workflows with concurrent writers, optimistic locks, retries, or idempotent webhooks, extract a pure `apply(state, cmd)` function and test it with a bounded [Stateright](https://docs.rs/stateright) model (`[dev-dependencies]`) paired with a live SQLite conformance test. Models run inside normal `cargo nextest run`. See [Verify stateful workflows with Stateright](../digging-deeper/workflow-verification.md).

## Run one-off jobs (`slabs job run`)

Run any discovered `jobs/*.rs` handler once with full `AppCtx` without binding HTTP:

```bash
slabs job list
slabs job run cleanup_sessions --payload '{"dry_run":true}'
```

In production containers, run the compiled binary with `SLABS_RUN_JOB=<name>` and optional `SLABS_RUN_JOB_PAYLOAD='<json>'`.

## Environment checks (`slabs doctor`) and formatting (`slabs fmt`)

Run `slabs doctor` before opening a PR or deploying. It checks the Rust toolchain, `unsafe_code = "forbid"`, `schema.sql`, `.dockerignore`, Dockerfile hardening, `SLABS_ENV`, secret keys, unknown `SLABS_*` env vars, `AGENTS.md`, `clippy.toml`, bundled skills, Bombadil availability, Tailwind v4 `@layer` hygiene in `assets/input.css`, and the `[security]` scan summary.

Because `cargo fmt` skips files included from `OUT_DIR`, always format with `slabs fmt` (or `slabs fmt --check` in CI):

```bash
slabs fmt
slabs fmt --check
```

Without the `slabs` binary on `PATH`, run `cargo fmt --all -- --check` followed by `rustfmt --edition 2021 --check slabs/*/*.rs jobs/*.rs`.

## Two-tier Clippy policy and `deny.toml`

- **Framework crates (`crates/*`).** Enforce `unsafe_code = "forbid"`, `missing_docs`, `missing_debug_implementations`, `unreachable_pub`, `rust_2018_idioms`, `allow_attributes_without_reason`, `await_holding_lock`, `await_holding_refcell_ref`, and `clippy::pedantic`.
- **Application crates (`slabs new app`).** Deny `unsafe_code`, `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `indexing_slicing`, `dbg_macro`, `print_stdout`, `print_stderr`, `allow_attributes_without_reason`, `let_underscore_must_use`, `unused_result_ok`, `await_holding_lock`, `await_holding_refcell_ref`, `disallowed_methods`, and `disallowed_types` in `Cargo.toml`.

A root `clippy.toml` exempts `#[cfg(test)]` modules while blocking `std::thread::sleep`, blocking `std::fs::*`, detached `tokio::task::spawn`, `Result::unwrap_or_default`, raw `sqlx::Pool::{connect, connect_with, begin}`, `SqlitePoolOptions`, and `Db::pool` in production handlers. Run `cargo deny check` against `deny.toml` to audit RustSec advisories and licenses.

## Isolated tests with `cargo-nextest`

Every slab test boots an isolated in-memory SQLite database and temp storage dir via `crate::test_app().await`:

```rust
let cookie = app.acting_as("usr_alice", "admin").await;
app.get_with_cookie("/dashboard", &cookie)
    .await
    .assert_ok()
    .assert_contains("Dashboard");

let token = app.acting_as_bearer("usr_bob", "member", "read").await;
app.get_with_bearer("/api/cards", &token)
    .await
    .assert_ok();
```

Use `app.advance_time(Duration)` for deterministic expiration tests, `slabs::test::eventually(timeout, || async { ... })` instead of sleeps, `app.enqueued_jobs().await`, `app.audit_entries(limit).await`, `app.sent_emails().await` to inspect side effects, and `slabs::test::redact_dynamic(&body)` for snapshot tests.

## Fast dev builds and Tailwind CSS v4

`slabs new app` sets `debug = "line-tables-only"` for your crate, `debug = false` for dependencies in `[profile.dev.package."*"]`, and thin LTO with stripped symbols in `[profile.release]`.

Run `slabs css` (or `slabs dev`) to compile `assets/input.css` with standalone Tailwind CSS v4. Keep `assets/styles/app.css` gitignored; the generated `Dockerfile` compiles minified CSS during `docker build`.

## GitHub Actions workflow template

`slabs new app` writes a least-privilege `.github/workflows/ci.yml` (`permissions: { contents: read }`). Actions pin to full commit hashes with version comments, downloaded Tailwind and Bombadil binaries verify SHA-256 checksums, and `slabs-cli` installs the version matching `Cargo.lock`:

```yaml
name: CI

permissions:
  contents: read

on:
  push:
    branches: [main]
  pull_request:

jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
      # This action has no release tags. The pin is the head of its stable
      # branch, so Dependabot cannot bump it; update it by hand.
      - uses: dtolnay/rust-toolchain@e3de266d830a87de7ef0d2a8fd0427848d6e58f1 # stable
        with:
          components: rustfmt, clippy
      - uses: taiki-e/install-action@4fead11d320dd82fe0017341561c0da863a5896b # v2.91.7
        with:
          tool: nextest
      - name: Check formatting (crate + slabs/ + jobs/)
        run: |
          cargo fmt --all -- --check
          find slabs jobs -name '*.rs' -print0 2>/dev/null | xargs -0 -r rustfmt --edition 2021 --check
      - name: Clippy
        run: cargo clippy --all-targets -- -D warnings
      - name: Tests
        run: cargo nextest run
      - name: Build Tailwind CSS v4
        run: |
          mkdir -p "$HOME/.local/bin"
          curl -fsSL -o "$HOME/.local/bin/tailwindcss" \
            https://github.com/tailwindlabs/tailwindcss/releases/download/v4.1.4/tailwindcss-linux-x64
          echo "0fa8bbb8beca7242f6455bf01bbe35d3083878f6308ec4a4cec30aed16bca46d  $HOME/.local/bin/tailwindcss" | sha256sum -c -
          chmod +x "$HOME/.local/bin/tailwindcss"
          mkdir -p assets/styles
          "$HOME/.local/bin/tailwindcss" -i assets/input.css -o assets/styles/app.css --minify
      - name: UI property-based tests (Bombadil)
        env:
          BOMBADIL_TRACE: ${{ runner.temp }}/bombadil.trace
        run: |
          mkdir -p "$HOME/.local/bin"
          curl -fsSL -o "$HOME/.local/bin/bombadil" \
            https://github.com/antithesishq/bombadil/releases/download/v0.8.1/bombadil-x86_64-linux
          echo "5a776ff47bf7408dda3878abd13b8e7757bdf05ec3a7249fcb95b9764181023f  $HOME/.local/bin/bombadil" | sha256sum -c -
          chmod +x "$HOME/.local/bin/bombadil"
          export PATH="$HOME/.local/bin:$PATH"
          # Install the slabs CLI release that matches slabs-framework in Cargo.lock.
          slabs_version="$(cargo metadata --locked --format-version 1 | jq -r '.packages[] | select(.name == "slabs-framework") | .version')"
          cargo install --locked slabs-cli --version "$slabs_version"
          slabs verify ui --time-limit 20s --trace "$BOMBADIL_TRACE"
      - name: Upload Bombadil failure trace
        if: failure()
        uses: actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2
        with:
          name: bombadil-trace
          path: ${{ runner.temp }}/bombadil.trace
          if-no-files-found: ignore
```

`.github/dependabot.yml` checks pinned actions weekly with a seven-day cooldown and groups minor and patch updates. Update `dtolnay/rust-toolchain` by hand because it has no release tags:

```bash
gh api repos/dtolnay/rust-toolchain/commits/stable --jq .sha
```

When upgrading downloaded Tailwind or Bombadil binaries, update both the release URL and the matching SHA-256 checksum.
