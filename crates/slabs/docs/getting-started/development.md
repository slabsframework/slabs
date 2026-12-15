# Development, checks, and CI

Run formatting, static security scanning, offline SQL schema validation, Clippy, Rustdoc, and parallel tests locally and in GitHub Actions without missing auto-discovered slab files.

## Run the `slabs check` gate

`slabs check` runs the complete verification pipeline in one command:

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

Every `slabs check` and `slabs doctor` run inspects your crate and discovered slab files for security, architectural, and reliability issues, printing an exact `file:line`, a concrete `fix:`, and a `Run: slabs docs read <topic>` pointer for every finding:

- String interpolation or `format!(` inside `sqlx::query*` calls (`sql-injection`).
- Unannotated `PreEscaped(` HTML escapes without `// slabs:allow-raw-html: <reason>` (`raw-html`).
- Unannotated `sqlx::AssertSqlSafe(` wrappers outside `#[cfg(test)]` without `// slabs:allow-dynamic-sql: <reason>` (`assert-sql-safe`; prefer `.bind(...)` or `QueryBuilder`).
- `unsafe` blocks or missing `unsafe_code = "forbid"` in `Cargo.toml` (`unsafe-code`).
- Hardcoded secrets or default keys in source files (`hardcoded-secret`).
- `.unwrap()` or `.expect(` in production handler code under `slabs/` and `jobs/` outside `#[cfg(test)]` (`panic-hazard`).
- Bare `#[allow(...)]` attributes outside `#[cfg(test)]` in `slabs/` and `jobs/` (`bare-allow-in-slab`; fix the warning or use `#[expect(..., reason = "...")]`).
- Forbidden MVC directories (`models/`, `controllers/`, `repositories/`, `services/`) or central `src/routes.rs` files (`forbidden-mvc-layout`).
- Junk-drawer module names (`utils`, `util`, `common`, `shared`, `misc` files or directories under `src/` or `slabs/`, while `_helpers.rs` and `_layout.rs` stay allowed) (`junk-drawer-module`).
- Cross-feature or sibling-action imports inside discovered slabs (`cross-slab-import`; `_`-prefixed helpers such as `discovered_slabs::_layout` and `super::_helpers` remain allowed).
- Multiple `SlabDef` routes registered inside one slab file (`multi-route-slab`).
- Duplicate `(HTTP method, path)` registrations across slabs that would panic at router startup (`duplicate-route` hard error).
- Static `hx-get`/`hx-post`/`hx-put`/`hx-patch`/`hx-delete` attributes pointing at paths with no matching discovered slab route (`broken-htmx-target` warning; prefer typed `crate::routes::<feature>::<action>(...)` or add `// slabs:allow-htmx-target: <reason>`).
- Oversized slab files exceeding 600 non-test lines (`oversized-slab` warning; co-located `#[cfg(test)]` blocks do not count, and `// slabs:allow-oversized: <reason>` opts out).
- Fixed `tokio::time::sleep(` or `std::thread::sleep(` calls inside `#[cfg(test)]` blocks in `slabs/` and `jobs/` (`test-sleep` warning; prefer `app.advance_time(...)` or `slabs::test::eventually(...)`, or add `// slabs:allow-test-sleep: <reason>`).
- SQL writes executed on `ctx.db.reader()` (`write-on-reader-pool`), pure reads executed on `ctx.db.writer()` / `ctx.db.pool()` (`select-on-writer-pool` warning), and multi-write handlers or SQL writes paired with non-transactional `ctx.jobs.enqueue` / `ctx.webhooks.dispatch` / `ctx.audit.record` outside `ctx.db.begin()` (`untransacted-multi-write`).
- Slab files under `slabs/` that neither call an auth guard (`require_session`, `require_admin`, `require_auth`, `require_write_auth`) nor explicitly opt out with `.public()` (`missing-auth-guard` hard error; `// slabs:allow-public: <reason>` also opts out).
- Slab files under `slabs/` that have no co-located `#[cfg(test)]` module (`missing-test` warning in full `slabs check`, hard error in `--slab` / `--changed`).
- `possible-idor` warnings on authenticated non-admin slabs (`require_session` or `require_auth`, without `require_admin`) whose route contains a `{param}` path parameter and queries a domain table without visible ownership or tenant scoping (such as `user_id`, `account_id`, `owner_id`, or `memberships`). Verify access control, or add `// slabs:allow-unscoped: <reason>` to opt out for intentionally public or workspace-wide lookups.

To keep output concise for agents and humans, `slabs check` collapses warning rules with more than 3 findings into one summary line (with its `fix:` and `doc:` hint) by default while printing all errors in full. Pass `--verbose` (`-v`) to list every warning individually.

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
# Fail CI if any route weakens its auth guard, newly enables skip_csrf, or drops a CSRF token check
slabs manifest --diff origin/main --fail-on-auth-downgrade
```

In pull requests and CI, `slabs manifest --diff <snapshot_or_git_ref>` flags removed routes and marks authentication guard downgrades (for example changing `require_admin` to `require_session`, or dropping a guard altogether) with `[SECURITY]` so reviewers catch breaking API changes and auth regressions before merge. Pass `--fail-on-auth-downgrade` to fail the command automatically whenever any `[SECURITY]` downgrade is present.

## Verify full-stack flows in parallel with `slabs dev --ephemeral`

When multiple AI agents or browser scripts test the same repo at once, sharing port `3000` and one local `.db` file causes collisions. Boot an isolated throwaway instance instead:

```bash
slabs dev --ephemeral
```

`slabs dev --ephemeral` creates a temporary SQLite database, applies migrations, seeds it from `seeds.sql`, binds an ephemeral loopback port (`127.0.0.1:0`), prints `SLABS_EPHEMERAL_URL=http://127.0.0.1:<port>` once ready, and deletes the temporary database and storage directory on exit. Agents can run parallel browser checks or `curl` smoke tests against their own `SLABS_EPHEMERAL_URL` without touching the shared development database.

## Autonomous browser UI verification with `slabs verify ui`

Complement Rust HTTP tests with autonomous browser property-based testing using [Bombadil](https://github.com/antithesishq/bombadil) (a standalone Rust binary requiring zero Node.js). `slabs new app` scaffolds `tests/bombadil/app.ts` automatically; for existing apps, scaffold it with `slabs verify init`:

```bash
# Scaffold tests/bombadil/app.ts and .agents/skills/verify-ui/SKILL.md in an existing app
slabs verify init

# Boot an isolated ephemeral instance, wait for /health/ready, and explore with Bombadil
slabs verify ui --time-limit 25s

# Pass extra environment variables (for example read-only demo fixtures)
slabs verify ui --env DEMO_MODE=true
```

`slabs verify ui` automatically rebuilds Tailwind CSS if `assets/input.css` is newer than `assets/styles/app.css`, discovers `tests/bombadil/app.ts` (or the first `*.ts` spec under `tests/bombadil/`), checks universal LTL invariants (zero uncaught browser errors, zero HTTP 4xx/5xx asset failures, zero server error pages, visible `<main>` content, zero horizontal overflow, consistent `data-theme`/`html.dark` state, and zero raw JSON leaks), cleans up the ephemeral sandbox on exit, and preserves the `.trace` file on violation for `bombadil browser inspect <trace>`. Pass `--url http://127.0.0.1:3000` to verify an already-running dev server.

A normal time limit ends exploration successfully. Slabs reads `bombadil trace --json` to check that the browser returned at least one state and finished without a pending step. If the deadline expires while Bombadil is waiting for the driver, Slabs reports `INCOMPLETE`, exits nonzero, and keeps the trace even when Bombadil exits zero. A missing, unreadable, or empty trace also fails verification. Warnings that the browser recovers from do not fail a completed run.

For an incomplete run, inspect the last action with `bombadil trace <trace_path>` or `bombadil browser inspect <trace_path>`. A slow final navigation can exceed the remaining budget. If repeated runs stop making progress well before the deadline, investigate that action. For example, check whether visiting multiple pages leaves old event streams open.

New specifications also check that visible dialogs have names and that explicitly declared `aria-errormessage` references resolve while their fields are marked invalid. These are deliberately narrow checks: native validation and `aria-describedby` remain valid alternatives, and passing does not certify accessibility.

`slabs new app` and `slabs verify init` create `tests/bombadil/ui-checks.js`, an app-owned browser module exposing `auditDocument`, `dialogState`, `associatedErrorState`, `layoutState`, and `motionState`. Use these in targeted browser tests after real keyboard input, HTMX replacements, viewport/text-size changes, and reduced-motion emulation. A synthetic `KeyboardEvent` does not exercise browser default keyboard behavior. The `verify-ui` skill specifies the scenarios and expected observations.

Existing apps keep their custom specifications and helpers during `slabs skills sync`. Review and merge the new checks into those specs; `slabs verify init --force` replaces `app.ts` but preserves an existing `ui-checks.js`.

## Formal workflow verification with Stateright

For multi-step stateful workflows with concurrent writers, optimistic locks, retries, or idempotent webhooks (orders, bookings, approvals, onboarding), extract a pure Rust transition core (`apply(state, cmd) -> Result<Transition, TransitionError>`) called by both your SQLite transaction shell and a bounded [Stateright](https://docs.rs/stateright) model (`[dev-dependencies]`), paired with a live SQLite conformance test.

These models run as ordinary `#[test]` / `#[tokio::test]` functions inside `cargo nextest run` and `slabs check` with zero extra runtime dependencies or separate specification languages. Read [Verify stateful workflows with Stateright](../digging-deeper/workflow-verification.md) or invoke the bundled `verify-workflow` skill (`.agents/skills/verify-workflow/SKILL.md`).

## Run one-off jobs from the CLI (`slabs job run`)

Run any discovered `jobs/*.rs` handler once with full `AppCtx` (database, storage, mail, config) without booting an HTTP server:

```bash
slabs job list
slabs job run cleanup_sessions --payload '{"dry_run":true}'
```

In production containers, invoke the compiled app binary directly with `SLABS_RUN_JOB=<name>` and optional `SLABS_RUN_JOB_PAYLOAD='<json>'`. `SlabsApp::serve` executes that job once, checkpoints SQLite cleanly, and exits.

## Run `slabs doctor` for environment checks

Before deploying or opening a pull request, run `slabs doctor`:

```bash
slabs doctor
```

`slabs doctor` verifies your Rust toolchain, `unsafe_code = "forbid"`, `schema.sql`, `.dockerignore`, `dockerfile-hardening`, `SLABS_ENV`, `SLABS_SECRET_KEY`, `SLABS_PREVIOUS_SECRET_KEYS`, unknown `SLABS_*` environment variables (failing in `staging`/`production` and warning in `development`/`test`), whether `AGENTS.md` mentions `slabs docs`, whether `clippy.toml` and strict `[lints.clippy]` guardrails are configured, whether bundled `.agents/skills/` files are up to date (`slabs skills sync`), whether `tests/bombadil/*.ts` and the `bombadil` binary are present, and prints a summary of the `[security]` static scan.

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

## Configure the two-tier Clippy policy and `clippy.toml`

Slabs separates lint strictness between framework crates and application crates while enforcing crash-free, non-blocking runtime defaults mechanically in both:

| Scope | Configured lints |
| --- | --- |
| Framework crates (`crates/*`) | `unsafe_code = "forbid"`, `missing_docs = "warn"`, `missing_debug_implementations = "warn"`, `unreachable_pub = "warn"`, `rust_2018_idioms = "warn"`, `clippy::pedantic`, `allow_attributes_without_reason = "warn"`, `dbg_macro = "warn"`, `todo = "warn"`, `unimplemented = "warn"`, `await_holding_lock = "deny"`, and `await_holding_refcell_ref = "deny"`. |
| Application crates (`slabs new app`) | `unsafe_code = "forbid"`, `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `todo = "deny"`, `unimplemented = "deny"`, `indexing_slicing = "deny"`, `dbg_macro = "deny"`, `print_stdout = "deny"`, `print_stderr = "deny"`, `allow_attributes_without_reason = "deny"`, `let_underscore_must_use = "deny"`, `unused_result_ok = "deny"`, `await_holding_lock = "deny"`, `await_holding_refcell_ref = "deny"`, `disallowed_methods = "deny"`, and `disallowed_types = "deny"`, paired with `clippy.toml`. |

Generated applications put these lints directly in `Cargo.toml`:

```toml
[lints.rust]
unsafe_code = "forbid"

[lints.clippy]
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
unimplemented = "deny"
indexing_slicing = "deny"
dbg_macro = "deny"
print_stdout = "deny"
print_stderr = "deny"
allow_attributes_without_reason = "deny"
let_underscore_must_use = "deny"
unused_result_ok = "deny"
await_holding_lock = "deny"
await_holding_refcell_ref = "deny"
disallowed_methods = "deny"
disallowed_types = "deny"
```

`slabs new app` also writes a root `clippy.toml` that exempts co-located `#[cfg(test)]` modules (`allow-unwrap-in-tests`, `allow-expect-in-tests`, `allow-panic-in-tests`, `allow-indexing-slicing-in-tests`, `allow-dbg-in-tests`, `allow-print-in-tests`) and blocks `std::thread::sleep`, blocking `std::fs::*` calls, detached `tokio::task::spawn`, silent `core::result::Result::unwrap_or_default`, raw `sqlx::Pool::{connect, connect_with, begin}`, `sqlx::sqlite::SqlitePoolOptions`, and legacy `slabs_db::Db::pool` in production handler code. Each `disallowed-methods` / `disallowed-types` entry prints a prescriptive `reason` naming the right `AppCtx` API and `Run: slabs docs read <topic>` guide.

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

See [Use Slabs agent skills in your workflow](agent-skills.md) to pair those always-on rules with the eight Slabs skills and keep them refreshed with `slabs skills sync`.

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

For deterministic time and side-effect testing without fixed sleeps:

- `app.advance_time(Duration::from_secs(...))` advances the injectable `ctx.clock` shared by `Auth`, `Cache`, and `Jobs` (expiring sessions/cache keys and unlocking delayed jobs immediately).
- `slabs::test::eventually(timeout, || async { ... })` polls an asynchronous condition every 10ms until it becomes true or times out.
- `app.enqueued_jobs().await`, `app.audit_entries(limit).await`, and `app.sent_emails().await` inspect transactional side effects directly.
- `slabs::test::redact_dynamic(&body)` scrubs prefixed ULIDs (`usr_<ULID>`), RFC 3339 timestamps (`<TIMESTAMP>`), and `/assets/<HASH>/` prefixes for deterministic snapshot assertions (test-only; runtime logs and incidents keep real IDs/timestamps and use `slabs::redact` to scrub credentials automatically across all environments).

## Keep development builds fast and release binaries lean

`slabs new app` configures `Cargo.toml` to keep full line numbers for your application code while stripping debug symbols from third-party dependencies in dev builds, and enables thin LTO + symbol stripping in release builds:

```toml
[profile.dev]
debug = "line-tables-only"

[profile.dev.package."*"]
debug = false

[profile.release]
lto = "thin"
codegen-units = 1
strip = "symbols"
```

This reduces linker time and disk usage when multiple agents compile in separate Git worktrees.

## Compile Tailwind CSS v4 with zero merge conflicts

Tailwind CSS v4 scans `slabs/` via `@source "../slabs";` in `assets/input.css`. Projects created with `slabs new app` add `assets/styles/app.css` to `.gitignore` so parallel UI edits never conflict on generated CSS. Compile locally with `slabs css` (or continuously via `slabs dev`):

```bash
slabs css
```

For production releases, the generated `Dockerfile` downloads the pinned standalone Tailwind CSS v4 binary (`TAILWIND_VERSION=v4.1.4`) and compiles minified `assets/styles/app.css` automatically during `docker build`.

## GitHub Actions workflow template

`slabs new app` generates a least-privilege `.github/workflows/ci.yml` with `permissions: { contents: read }`. Each action in it runs from a full commit hash, with its version in a trailing comment, so whoever controls an action's repository cannot change what runs in your CI by moving a tag. The Tailwind CSS and Bombadil binaries it downloads are checked against their SHA-256 before they run, and it installs the `slabs` CLI release that matches `slabs-framework` in your `Cargo.lock`:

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
      - uses: taiki-e/install-action@796b71f44efba433c90f3fb578eeb2fc2e0c364c # v2.91.2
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

It also writes `.github/dependabot.yml`, which checks the pinned actions weekly and opens a pull request with the new hash and changelog when one of them releases. Dependabot waits seven days after each release before proposing it, so a compromised release has time to be noticed and pulled, and it groups minor and patch updates into one pull request. It cannot bump `dtolnay/rust-toolchain`, which publishes no release tags. To update that pin by hand, replace the hash with the head of its `stable` branch:

```bash
gh api repos/dtolnay/rust-toolchain/commits/stable --jq .sha
```

Dependabot does not track the downloaded binaries. To move one to a new version, change the version in its URL and replace the hash with the SHA-256 of the new file, from the release's checksum file when it publishes one or from `sha256sum` on a copy you downloaded.
