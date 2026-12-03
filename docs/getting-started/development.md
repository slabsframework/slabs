# Development, checks, and CI

Run formatting, static security scanning, offline SQL schema validation, Clippy, Rustdoc, and parallel tests locally and in GitHub Actions without missing auto-discovered slab files.

## Run the `slabs check` gate

In `v0.9.0`, `slabs check` runs the complete verification pipeline in one command:

```bash
slabs check
# Skip Rustdoc checks in an application repo:
slabs check --no-docs
# Expand all collapsed warning findings:
slabs check --verbose
```

`slabs check` executes these stages in order:

1. Formatting check (`cargo fmt --all -- --check` plus `rustfmt --edition 2021 --check` across discovered `slabs/` and `jobs/` files).
2. Static `[security]` scanner across the workspace (auto-discovered through `cargo metadata`), including the `possible-idor` ownership heuristic.
3. Offline `[sql]` syntax, schema, and `?`/`.bind(...)` count validator (runs automatically whenever `migrations/` or `schema.sql` exists).
4. Optional SQLite `EXPLAIN QUERY PLAN` check when `--explain` or `--strict-explain` is passed.
5. `cargo clippy --all-targets -- -D warnings`.
6. `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` (unless `--no-docs` is passed).
7. `cargo test --doc` (unless `--no-docs` is passed).
8. `cargo nextest run` (falling back to `cargo test` when `cargo-nextest` is not installed).

### What the `[security]` static scanner checks

Every `slabs check` and `slabs doctor` run inspects your crate and discovered slab files for security and reliability issues:

- String interpolation or `format!(` inside `sqlx::query*` calls.
- Unannotated `PreEscaped(` HTML escapes without an explicit safety justification.
- `unsafe` blocks or missing `unsafe_code = "forbid"` in `Cargo.toml`.
- Hardcoded secrets or default keys in source files.
- `.unwrap()` or `.expect(` in production handler code under `slabs/` and `jobs/` (outside `#[cfg(test)]`).
- Slab files under `slabs/` that neither call an auth guard (`require_session`, `require_admin`, `require_auth`, `require_write_auth`) nor explicitly opt out with `.public()` (`missing-auth-guard` hard error; `// slabs:allow-public: <reason>` also opts out).
- Slab files under `slabs/` that have no co-located `#[cfg(test)]` module.
- `possible-idor` warnings on authenticated non-admin slabs (`require_session` or `require_auth`, without `require_admin`) whose route contains a `{param}` path parameter and queries a domain table without visible ownership or tenant scoping (such as `user_id`, `account_id`, `owner_id`, or `memberships`). Verify access control, or add `// slabs:allow-unscoped: <reason>` to opt out for intentionally public or workspace-wide lookups.

To keep output concise for agents and humans, `slabs check` collapses warning rules with more than 3 findings into one summary line by default while printing all errors in full. Pass `--verbose` (`-v`) to list every warning individually.

### What the `[sql]` offline schema validator checks

Whenever `migrations/` or `schema.sql` exists, `slabs check` boots an ephemeral in-memory SQLite database with the 12 system tables plus your schema, extracts every static `SELECT`, `WITH`, `INSERT`, `UPDATE`, `DELETE`, and `REPLACE` query in `slabs/` and `jobs/` (outside `#[cfg(test)]`), validates each statement with `Db::validate_sql` without executing it, and compares `?` placeholder counts against chained `.bind(...)` calls.

- Fails immediately on misspelled tables, unknown columns, invalid SQL syntax, mismatched `VALUES` counts, or definite `?` vs `.bind(...)` count mismatches.
- Runs by default in full `slabs check`, `slabs check --changed`, and `slabs check --slab <feature>/<action>`.
- Add `// slabs:allow-sql: <reason>` on the same line or the line above a query to opt out when a query targets a table created only at runtime or uses a custom bind wrapper:

```rust
// slabs:allow-sql: runtime virtual table populated during import
let _ = sqlx::query("SELECT id FROM runtime_import_stage WHERE batch_id = ?");
```

## Run targeted checks on changed or single slabs

During active development, you do not need to wait for the full workspace suite after every edit. Target only the slabs you touched with `--changed` or `--slab`:

```bash
# Check only slabs modified since HEAD (or against a specific git ref)
slabs check --changed
slabs check --changed --base origin/main

# Check a single slab by <feature>/<action>
slabs check --slab rooms/create_room
```

Targeted mode runs formatting, the `[security]` static scanner, offline `[sql]` schema and bind-count validation (when `migrations/` or `schema.sql` exists), optional `--explain` checks, and `cargo nextest run --no-tests=fail` (or `cargo test`) scoped exclusively to the selected slab(s). Targeted runs also fail immediately if any selected slab lacks a co-located `#[cfg(test)]` test (`#[test]` or `#[tokio::test]`), so a slab can never pass silently with zero tests executed. Run the full `slabs check` gate before merging.

## Catch full-table scans with `slabs check --explain`

Missing indexes hide inside passing unit tests because test tables hold only a few rows. Audit every static query plan before merge with `--explain` or `--strict-explain`:

```bash
# Warn on unintended full-table SCANs
slabs check --explain

# Fail CI if any unannotated full-table SCAN is found
slabs check --strict-explain
```

`slabs check --explain` boots an in-memory SQLite database from `migrations/` (or `schema.sql`), extracts static `SELECT` and `WITH` queries from `slabs/` and `jobs/`, runs `EXPLAIN QUERY PLAN` on each query, and reports any unintended full-table `SCAN`.

When a full-table scan is deliberate (such as reading a ten-row settings table or running a bounded admin export), document the reason directly above the query with an inline opt-out comment:

```rust
// slabs:allow-scan: lookup table holds fewer than 20 static plan tiers
let tiers: Vec<PlanRow> = sqlx::query_as("SELECT id, name FROM plan_tiers ORDER BY sort_order")
    .fetch_all(ctx.db.reader())
    .await?;
```

## Audit PR route and auth contracts with `slabs manifest`

Generate a deterministic summary of every discovered route, HTTP method, authentication guard, referenced SQL table, background job, and co-located test without compiling or booting the server:

```bash
# Print a human-readable contract summary
slabs manifest

# Emit JSON or write a checked-in snapshot
slabs manifest --json
slabs manifest --write slabs-manifest.json

# Diff the current app contract against a saved snapshot or git ref
slabs manifest --diff slabs-manifest.json
slabs manifest --diff origin/main
# Fail CI if any route weakens its auth guard or newly enables skip_csrf
slabs manifest --diff origin/main --fail-on-auth-downgrade
```

In pull requests and CI, `slabs manifest --diff <snapshot_or_git_ref>` flags removed routes and marks authentication guard downgrades (for example changing `require_admin` to `require_session`, or dropping a guard altogether) with `[SECURITY]` so reviewers catch breaking API changes and auth regressions before merge. Pass `--fail-on-auth-downgrade` to fail the command automatically whenever any `[SECURITY]` downgrade is present.

## Verify full-stack flows in parallel with `slabs dev --ephemeral`

When multiple AI agents or browser scripts test the same repo at once, sharing port `3000` and one local `.db` file causes collisions. Boot an isolated throwaway instance instead:

```bash
slabs dev --ephemeral
```

`slabs dev --ephemeral` creates a temporary SQLite database, applies migrations, seeds it from `seeds.sql`, binds an ephemeral loopback port (`127.0.0.1:0`), prints `SLABS_EPHEMERAL_URL=http://127.0.0.1:<port>` once ready, and deletes the temporary database and storage directory on exit. Agents can run parallel browser checks or `curl` smoke tests against their own `SLABS_EPHEMERAL_URL` without touching the shared development database.

## Run `slabs doctor` for environment checks

Before deploying or opening a pull request, run `slabs doctor`:

```bash
slabs doctor
```

`slabs doctor` verifies your Rust toolchain, `unsafe_code = "forbid"`, `schema.sql`, `.dockerignore`, `SLABS_ENV` and `SLABS_SECRET_KEY` rules, unknown `SLABS_*` environment variables (failing in `staging`/`production` and warning in `development`/`test`), whether `AGENTS.md` mentions `slabs docs`, and prints a summary of the `[security]` static scan.

## Format both `src/` and auto-discovered `slabs/` and `jobs/`

`slabs-build` writes `$OUT_DIR/discovered_slabs.rs` with `#[path = "..."]` attributes pointing to files under `slabs/` and `jobs/`. Because `cargo fmt` does not expand `include!` from `OUT_DIR`, running `cargo fmt` alone skips every file in `slabs/` and `jobs/`.

Use `slabs fmt`:

```bash
# Format in place
slabs fmt

# Check in CI without modifying files
slabs fmt --check
```

If you run in an environment without the `slabs` binary on `PATH`, run `cargo fmt` followed by `rustfmt`:

```bash
mise exec -- cargo fmt --all -- --check
mise exec -- rustfmt --edition 2021 --check slabs/*/*.rs jobs/*.rs
```

## Configure the two-tier Clippy policy

Slabs separates lint strictness between framework crates and application crates:

| Scope | Configured lints |
| --- | --- |
| Framework crates (`crates/*`) | `unsafe_code = "forbid"`, `missing_docs = "warn"`, `missing_debug_implementations = "warn"`, `unreachable_pub = "warn"`, `rust_2018_idioms = "warn"`, and `clippy::pedantic`. |
| Application crates (`slabs new app`) | `unsafe_code = "forbid"`, `dbg_macro = "warn"`, `todo = "warn"`, `unimplemented = "warn"`, `await_holding_lock = "deny"`, and `await_holding_refcell_ref = "deny"`. |

Generated applications put these lints directly in `Cargo.toml`:

```toml
[lints.rust]
unsafe_code = "forbid"

[lints.clippy]
dbg_macro = "warn"
todo = "warn"
unimplemented = "warn"
await_holding_lock = "deny"
await_holding_refcell_ref = "deny"
```

## Enforce permissive licenses and advisories with `deny.toml`

The Slabs workspace ships a root `deny.toml` for [`cargo-deny`](https://embarkstudios.github.io/cargo-deny/) that checks RustSec advisories, restricts crate sources to crates.io, and enforces MIT-compatible licenses:

```bash
cargo deny check
```

## Share rules with agents via `AGENTS.md` and `CLAUDE.md`

Put your formatting, security scan, Clippy, Tailwind, and `cargo nextest` commands in `AGENTS.md`, then add a one-line `CLAUDE.md` at the repo root:

```markdown
@AGENTS.md
```

See [Use Slabs agent skills in your workflow](../operations/agent-skills.md) to pair those always-on rules with the five Slabs skills.

## Run isolated tests with `cargo-nextest`

Every slab test boots an isolated in-memory SQLite database (`sqlite::memory:`) and a unique temporary storage directory through `crate::test_app().await`. Run the suite with per-test process isolation:

```bash
mise exec -- cargo nextest run
```

`slabs-test` provides session helpers and chainable response assertions so co-located tests stay concise:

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

Available response assertions include `assert_status`, `assert_ok`, `assert_created`, `assert_no_content`, `assert_unauthorized`, `assert_forbidden`, `assert_not_found`, `assert_unprocessable`, `assert_redirect`, `assert_contains`, and `assert_header`.

## Keep development builds fast and small

`slabs new app` configures `Cargo.toml` to keep full line numbers for your application code while stripping debug symbols from third-party dependencies:

```toml
[profile.dev]
debug = "line-tables-only"

[profile.dev.package."*"]
debug = false
```

This reduces linker time and disk usage when multiple agents compile in separate Git worktrees.

## Compile Tailwind CSS v4 with zero merge conflicts

Tailwind CSS v4 scans `slabs/` via `@source "../slabs";` in `assets/input.css`. Projects created with `slabs new app` add `assets/styles/app.css` to `.gitignore` so parallel UI edits never conflict on generated CSS. Compile locally with `slabs css` (or continuously via `slabs dev`):

```bash
slabs css
```

For production releases, the generated `Dockerfile` downloads the pinned standalone Tailwind CSS v4 binary (`TAILWIND_VERSION=v4.1.4`) and compiles minified `assets/styles/app.css` automatically during `docker build`.

## GitHub Actions workflow template

`slabs new app` generates a least-privilege `.github/workflows/ci.yml` with `permissions: { contents: read }`:

```yaml
name: CI

on:
  push:
    branches: [main]
  pull_request:

permissions:
  contents: read

env:
  CARGO_TERM_COLOR: always

jobs:
  check:
    name: Format, Clippy, and Tests
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4

      - uses: dtolnay/rust-toolchain@stable
        with:
          components: rustfmt, clippy

      - uses: Swatinem/rust-cache@v2

      - uses: taiki-e/install-action@nextest

      - name: Check formatting
        run: |
          cargo fmt --all -- --check
          rustfmt --edition 2021 --check slabs/*/*.rs

      - name: Clippy
        run: cargo clippy --all-targets -- -D warnings

      - name: Tests
        run: cargo nextest run
```
