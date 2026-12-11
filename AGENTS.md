# AGENTS.md

Slabs is an MIT-licensed Rust web framework built around self-contained Transaction Scripts, raw SQL, and compile-time file discovery. Read [`PRINCIPLES.md`](PRINCIPLES.md) for our engineering choices and rules, and follow these conventions when modifying core crates in `crates/` or building applications on Slabs.

## Core architecture rules

1. **One use case per file.** Put every HTTP endpoint in `slabs/<feature>/<action>.rs` (exporting `pub fn slab() -> SlabDef` with `SlabDef::{get, post, put, patch, delete}`) and every background job in `jobs/<name>.rs` (exporting `pub fn job() -> JobDef` whose handler has signature `async fn run(ctx: AppCtx, payload: serde_json::Value) -> SlabResult<()>`). Each slab owns its request and response structs, validation, raw SQL, transaction boundary, side effects, and co-located `#[cfg(test)] mod tests`.
2. **No shared MVC layers.** Never create `models/`, `controllers/`, `repositories/`, `services/`, or a central `routes.rs`. Never edit `src/lib.rs` to wire up a new endpoint or job. `slabs_build::discover()` in `build.rs` scans `slabs/` and `jobs/` at compile time and generates `$OUT_DIR/discovered_slabs.rs`, included via `slabs::discover_slabs!()`.
3. **Duplicate small code, not security invariants.** Repeat small read queries or DTOs across slabs instead of introducing shared helper traits or DTO modules that couple unrelated features. Never duplicate security invariants, rate limits, or multi-step write state machines across sibling API and HTML form slabs: either handle content negotiation in one slab or extract feature-local helpers in `slabs/<feature>/_helpers.rs`.
4. **Ignore helper files with a leading `_`.** `slabs-build` skips `mod.rs`, any file starting with `_`, and any directory starting with `.` or `_`.
5. **Auto-discovered schedules & timestamped migrations.** Export optional `pub fn schedule() -> ScheduleDef` directly inside `jobs/<name>.rs` (`collect_schedules()`) rather than editing `src/lib.rs`. Create migrations with `slabs new migration <name>` (UTC `YYYYMMDDHHMMSS_<name>.sql` prefixes) so parallel agents never collide. Keep compiled `assets/styles/app.css` gitignored.

## Agent skills in this repository

Eight procedural skills live in `skills/` for multi-step Slabs workflows (`slabs new app` writes canonical copies to `.agents/skills/` and symlinks `.claude/skills -> ../.agents/skills` for cross-harness discovery; `slabs skills sync` refreshes them after upgrades without touching app-owned specs or custom skills):

- [`skills/add-slab/SKILL.md`](skills/add-slab/SKILL.md): end-to-end procedure for authoring and testing a new slab.
- [`skills/add-migration/SKILL.md`](skills/add-migration/SKILL.md): expand-and-contract schema migration, `schema.sql` dump, and `.sqlx/` preparation workflow.
- [`skills/review-slab/SKILL.md`](skills/review-slab/SKILL.md): audit checklist for Slabs-specific database, security, and formatting pitfalls.
- [`skills/deploy-app/SKILL.md`](skills/deploy-app/SKILL.md): production pre-flight checks, zero-downtime deployment, and rollback checklist for Kamal 2, Fly.io, and VPS hosts.
- [`skills/fix-incident/SKILL.md`](skills/fix-incident/SKILL.md): closed-loop triage, reproduction, query-plan inspection, and fix workflow for runtime errors and slow routes.
- [`skills/build-ui/SKILL.md`](skills/build-ui/SKILL.md): task-specific Maud, native CSS, HTMX, accessibility, and browser-support recipes.
- [`skills/verify-ui/SKILL.md`](skills/verify-ui/SKILL.md): autonomous browser UI property-based testing workflow with Bombadil (`slabs verify ui`).
- [`skills/verify-workflow/SKILL.md`](skills/verify-workflow/SKILL.md): formal Stateright model checking and real-SQLite conformance testing for stateful app workflows.

## Upstreaming & framework scope gate

Before upstreaming any helper, configuration knob, guardrail, or CLI subcommand from an application into `crates/` or `skills/`, check all three criteria:

1. **Invariant vs. convenience:** Upstream security invariants, concurrency/transaction boundaries, and real operational failure modes (for example, CSRF/action-token verification, `BEGIN IMMEDIATE` transactional APIs, glibc memory-arena tuning, anti-rollback deploy guards, or cross-app guardrails). Keep ~10-line styling, markup, cookie, or copy helpers inside each app—an app-owned helper is easier for agents to read and customize than a framework abstraction that leaks inline styles or brand copy.
2. **One canonical API, not footgun twins:** When introducing a safer or more general primitive (such as `action_token`, header-aware `htmx::flash_redirect`, or `RateLimiter::check_in`), replace or consolidate the older narrower twin instead of keeping both side by side. Never ship a hidden callback or duplicate config path where an explicit call or existing primitive already works.
3. **Budget `AppConfig`, `slabs::prelude::*`, and `slabs-cli`:** Keep environment variables, prelude exports, and CLI subcommands lean and broadly needed across most apps. Niche capabilities (such as sitemaps, JSON-LD, or read-only mode) belong at `slabs::*` or their sub-crate module rather than in `slabs::prelude::*`. Avoid adding new `SLABS_*` env vars, CLI crawlers, or single-app wrappers unless the invariant genuinely spans the ecosystem.

## Database and transaction rules

1. **Read `schema.sql` first.** `schema.sql` is the single-file domain ground truth for every application table, column, index, and trigger (FTS5 shadow tables and `slabs_*` system tables are stripped automatically). `slabs db migrate` updates `schema.sql` automatically in dev, `slabs db dump-schema` regenerates it deterministically in memory, and `slabs check` fails on `[SCHEMA]` drift.
2. **Use parameterized SQL only.** Use `sqlx::query` / `sqlx::query_as`. `slabs check` validates every static `SELECT`, `WITH`, `INSERT`, `UPDATE`, `DELETE`, and `REPLACE` statement and chained `?`/`.bind(...)` count offline against `migrations/` or `schema.sql` (opt out only when strictly needed with `// slabs:allow-sql: <reason>`). Never interpolate untrusted input into SQL strings with `format!(` or `+`. Build optional filters and sorts with `QueryBuilder` (`push` for fixed fragments, `push_bind` for values). Wrap SQL in `sqlx::AssertSqlSafe` only when your code assembles it from fixed fragments, with `// slabs:allow-dynamic-sql: <reason>` on the same or preceding line. Escape FTS5 search input with `slabs::db::fts5_query`.
3. **Use the right SQLite WAL pool.** `AppCtx.db` is SQLite (`slabs_db::Db`) behind an explicit `DbAdapter` boundary (`SqliteAdapter`). File-backed SQLite databases open two pools:
   - `ctx.db.reader()` is a 16-connection `read_only(true)` pool for concurrent `SELECT` queries.
   - `ctx.db.writer()` (alias `ctx.db.pool()`) is the 1-connection writer pool for single-statement writes.
   - `ctx.db.begin().await?` opens a `BEGIN IMMEDIATE` transaction on the writer pool to prevent `SQLITE_BUSY_SNAPSHOT` write-upgrade deadlocks.
   - In-memory test databases (`sqlite::memory:`) share one connection across both pools automatically.
4. **Commit side effects atomically.** Enqueue background jobs inside the domain transaction with `ctx.jobs.enqueue_in_tx(&mut tx, ...)`, queue webhooks with `ctx.webhooks.dispatch_in_tx(&mut tx, ...)`, and write audit entries with `ctx.audit.record_in_tx(&mut tx, ...)`. `ctx.mail.send(...)` writes outside your transaction, so enqueue a job inside `tx` when email delivery must be atomic with a database write.
5. **System tables & automatic housekeeping.** Slabs creates and migrates 12 tables on boot (`slabs_sessions`, `slabs_magic_links`, `slabs_access_tokens`, `slabs_jobs`, `slabs_mail_outbox`, `slabs_blobs`, `slabs_cache`, `slabs_webhooks`, `slabs_webhook_deliveries`, `slabs_idempotency_keys`, `slabs_audit_log`, `slabs_incidents`) and automatically sweeps expired sessions, magic links, cache entries, idempotency keys, old completed jobs (`SLABS_JOB_RETENTION_DAYS`, default `7`), and stale incidents (`SLABS_INCIDENT_STALE_DAYS`, default `30`) hourly in `SlabsApp::serve`. User accounts live in the application's own `users` table.
6. **Verify query plans and guard concurrent form edits.** Use `Db::explain_query_plan` inside co-located tests or run `slabs check --explain` (and `--strict-explain` in CI) to catch accidental SQLite `SCAN` full table scans (annotate intentional scans with `// slabs:allow-scan: <reason>`). For shared form edits where stale writes could clobber concurrent changes, use the opt-in **Optimistic Offline Lock** pattern (`version INTEGER NOT NULL DEFAULT 1`, `WHERE id = ? AND version = ?`, returning `SlabError::conflict(...)` `409 Conflict` when `rows_affected() == 0`); skip it for append-only rows, hot counters, or CRDT collaborative documents.

## HTTP, auth, and security rules

1. **Use Axum 0.8 route syntax.** Write path parameters as `{id}` and wildcards as `{*path}`, never `:id` or `*path`. Multiple slab files may declare different HTTP methods on the same path; `slabs-http` merges them into one `MethodRouter`.
2. **Put guards on line 1 of `handle`.** Call authentication, ownership, and rate-limit checks explicitly at the top of the handler (extract `jar: CookieJar` and `headers: axum::http::HeaderMap` as needed):
   - Cookie session: `let session = ctx.auth.require_session(&jar).await?;`
   - Admin session: `let session = ctx.auth.require_admin(&jar).await?;`
   - Cookie or Bearer token: `let principal = ctx.auth.require_auth(&jar, &headers).await?;`
   - Write-scoped Bearer or cookie: `let principal = ctx.auth.require_write_auth(&jar, &headers).await?;`
   - Fixed-window in-memory rate limit (single-process, returns HTTP 429 with `Retry-After`): `ctx.rate_limit.check(&key, max_requests, window_secs)?;`
3. **Built-in framework routes.** Every Slabs router mounts `GET /_slabs/health`, `GET /health/ready`, `GET /_slabs/metrics` (with per-route latency histograms), `GET /_slabs/incidents`, `GET /_slabs/incidents/{id}`, `POST /_slabs/incidents/{id}/resolve`, `GET /_slabs/incidents/{id}/attachments/{blob_id}`, `GET /_slabs/manifest`, `GET /_slabs/openapi.json`, `GET /_slabs/mail`, `GET /_slabs/vendor/{*path}`, and `GET /assets/{hash}/{*path}`. Browser requests that prefer `text/html` receive a built-in static error page; replace one by adding `public/{status}.html` (`404.html`, `422.html`, `500.html`, or any other status). `500.html` also covers other 5xx responses. Leave a slab's own `text/html` error body alone, including `form_error_response`.
4. **Fail-closed production defaults.** `AppEnv` (`SLABS_ENV=development|staging|production`) refuses to boot in `staging` or `production` without a random `SLABS_SECRET_KEY` of at least 32 bytes. Middleware applies gzip and brotli compression, ULID `X-Request-Id` (`req_...`), `slab_file`-tagged structured tracing spans, Fetch Metadata and `Origin` CSRF checks on state-changing cookie requests, which reject requests that send neither header, opt-in CORS via `SLABS_CORS_ORIGINS`, gated proxy header trust via `SLABS_TRUST_PROXY`, `X-Frame-Options: SAMEORIGIN`, `X-Content-Type-Options: nosniff`, configurable body limits (`SLABS_MAX_BODY_BYTES`, default 4 MiB), and graceful shutdown on `SIGINT` and `SIGTERM` with SQLite `PRAGMA wal_checkpoint(TRUNCATE)`. Set `SLABS_LOG_FORMAT=json` for JSON logs and `SLABS_INCIDENT_STALE_DAYS` (default 30) to tune automatic stale incident closing.
5. **No panics or raw HTML escapes without justification.** Never call `.unwrap()` or `.expect()` outside `#[cfg(test)]` in `slabs/` or `jobs/`. Never call `PreEscaped(` outside `#[cfg(test)]` without a justifying `// slabs:allow-raw-html: <reason>` comment on the same or preceding line.

## Frontend rules

1. **Zero Node or npm.** In `slabs::prelude::*`, `html` is the `slabs_html` module and `maud!` is the `maud::html!` macro. Render pages with `html::document(title: &str, stylesheets: &[String], scripts: &[String], body: Markup) -> Markup`, passing `&ctx.assets.stylesheet_urls()` and `&ctx.assets.behavior_urls()`.
2. **Safe Markdown rendering.** Render user-authored Markdown with `html::render_markdown(&text)` (`pulldown-cmark` with raw HTML and unsafe URL schemes stripped so neither XSS nor `hx-*`/`x-init` attributes can be injected).
3. **Standard vendored libraries.** `html::document` loads vendored MIT assets from `/_slabs/vendor/`: Basecoat UI (shadcn tokens and component classes for HTML), HTMX 2, HTMX SSE, Idiomorph (`hx-ext="morph"`), and Alpine.js 3, plus `@view-transition { navigation: auto; }`. Use native `<dialog>` and `popover` for modals and popovers.
4. **Tailwind CSS v4.** Compile utility CSS with the standalone `tailwindcss` binary via `slabs css` (or `slabs dev` for live watch). Keep Tailwind utility classes inside `slabs/` so `@source "../slabs"` in `assets/input.css` scans them.

5. **Browser support and progressive enhancement.** Essential interactions use Baseline Widely Available features unless the app declares a different support policy. Newer capabilities require feature detection and a usable fallback. Read `skills/build-ui/SKILL.md` and only the recipes needed for UI work; preserve keyboard access, focus restoration, associated form errors, and reduced motion. Load only the vendor assets each page needs with `html::Page::bare` or the individual `with_*` switches.

## Testing, formatting, and lint policy

1. **Test every slab in isolation.** Add a co-located `#[cfg(test)] mod tests` at the bottom of each slab using `crate::test_app().await` (gated with `#[cfg(test)]` in `src/lib.rs`). Each test boots an isolated in-memory SQLite database and temp blob directory and runs in parallel via `cargo nextest run`.
2. **Always run `slabs fmt` instead of `cargo fmt` alone.** Because `slabs/` and `jobs/` are loaded via `include!(concat!(env!("OUT_DIR"), "/discovered_slabs.rs"))`, `cargo fmt` does not traverse them. Run `slabs fmt` (or `slabs fmt --check`) in Slabs applications to format both the crate and every discovered slab and job file.
3. **Two-tier Clippy and idiomatic Rust policy:**
   - **Core crates (`crates/*`):** Inherit `[workspace.lints]` with `unsafe_code = "forbid"`, `missing_docs = "warn"`, `missing_debug_implementations = "warn"`, `unreachable_pub = "warn"`, `rust_2018_idioms = "warn"`, `allow_attributes_without_reason = "warn"`, `dbg_macro = "warn"`, `todo = "warn"`, `unimplemented = "warn"`, `await_holding_lock = "deny"`, `await_holding_refcell_ref = "deny"`, and `clippy::pedantic`. Every public item must have concise Rustdocs, every public type must implement `Debug`, and `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` must pass.
   - **Apps (`slabs new app` and `slabsframework/reference-apps`):** Enforce `unsafe_code = "forbid"`, `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `todo = "deny"`, `unimplemented = "deny"`, `indexing_slicing = "deny"`, `dbg_macro = "deny"`, `print_stdout = "deny"`, `print_stderr = "deny"`, `allow_attributes_without_reason = "deny"`, `await_holding_lock = "deny"`, `await_holding_refcell_ref = "deny"`, `disallowed_methods = "deny"`, and `disallowed_types = "deny"` paired with `clippy.toml` (exempting `#[cfg(test)]` modules while blocking blocking I/O, detached `tokio::spawn`, and raw SQLx pool bypasses).

## Commands

```bash
# Run the full 6-step CI suite (fmt, [security] scan, clippy, rustdoc, doctests, nextest)
mise exec -- cargo run -q -p slabs-cli -- check

# Run fast selective verification on a single slab or git-modified slabs, with optional query-plan gate
mise exec -- cargo run -q -p slabs-cli -- check --slab rooms/send_message --explain
mise exec -- cargo run -q -p slabs-cli -- check --changed --base origin/main --strict-explain

# Inspect or diff route, auth, table, and job contracts without compiling
mise exec -- cargo run -q -p slabs-cli -- manifest
mise exec -- cargo run -q -p slabs-cli -- manifest --diff origin/main

# Boot an isolated, migrated, seeded ephemeral preview sandbox on a free localhost port
mise exec -- cargo run -q -p slabs-cli -- dev --ephemeral

# Run local environment, skills freshness, Bombadil spec, and security diagnostics
mise exec -- cargo run -q -p slabs-cli -- doctor

# Refresh framework-owned .agents/skills/ without touching app-owned specs or custom skills
mise exec -- cargo run -q -p slabs-cli -- skills sync --check

# Run autonomous headless browser UI verification with Bombadil
mise exec -- cargo run -q -p slabs-cli -- verify ui --time-limit 25s

# Run individual checks
mise exec -- cargo test --doc --workspace
mise exec -- cargo nextest run --workspace
mise exec -- cargo fmt --all
mise exec -- cargo clippy --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" mise exec -- cargo doc --workspace --no-deps

# Create a new starter app, slab, bug-report slab, background job, migration, or deployment template
mise exec -- cargo run -p slabs-cli -- new app my_app
mise exec -- cargo run -p slabs-cli -- --app-dir my_app new slab rooms rename_room --method patch --path /api/rooms/{room_id}
mise exec -- cargo run -p slabs-cli -- --app-dir my_app new bug-report
mise exec -- cargo run -p slabs-cli -- --app-dir my_app new job cleanup_sessions
mise exec -- cargo run -p slabs-cli -- --app-dir my_app new migration add_tags
mise exec -- cargo run -p slabs-cli -- --app-dir my_app deploy init --target kamal

# Inspect active production incidents (`open` and `reopened`) and per-route latency percentiles
mise exec -- cargo run -p slabs-cli -- incidents list --url http://127.0.0.1:3000
mise exec -- cargo run -p slabs-cli -- incidents perf --url http://127.0.0.1:3000
# Sync docs/src/ into bundled crates/slabs/docs/ (or verify with --check)
sh docs/scripts/sync-crate-docs.sh
sh docs/scripts/sync-crate-docs.sh --check

# Preview homepage (`site/`) locally at http://127.0.0.1:8080
mise exec -- miniserve --index index.html -p 8080 site

# Preview documentation (`docs/`) locally with live reload at http://localhost:3000
mise exec -- mdbook serve docs --open

# Build full static documentation, llms.txt, PDF, and versioned snapshots
mise exec -- mdbook build docs
sh docs/scripts/build-llms.sh docs/book
```

## Documentation, homepage, and reference-app parity (mandatory)

- `site/` holds the static zero-Node homepage deployed to `https://slabsframework.github.io/slabs/`.
- `docs/` holds the mdBook documentation source (`docs/src/`), `docs/book.toml`, `docs/versions.json`, `docs/theme/`, and `docs/scripts/`, deployed to `https://slabsframework.github.io/slabs/docs/`.
- Both `docs/` and `site/` live outside `crates/` and are never packaged into crates.io releases.
- **Keep docs and homepage in sync on every framework change:** Any change to public APIs, CLI flags/subcommands, environment variables, system tables, built-in routes, guardrails, skills, or runtime/frontend behavior must update `docs/src/`, sync `crates/slabs/docs/` (`sh docs/scripts/sync-crate-docs.sh`, plus `crates/slabs/docs/INDEX.md` if pages change), and update `site/index.html` (code tabs, capability cards, quickstart commands) in the **same PR/commit**.
- **Keep version numbers off the social card:** `site/assets/og-card.svg` names Slabs and its libraries without versions ("Axum", not "Axum 0.8"; "Tailwind CSS", not "Tailwind v4"), so a release or dependency upgrade never makes it stale. Keep its `og:image:alt` text in `site/index.html` matching, and re-export `site/assets/og-card.png` at 1200×630 whenever the SVG changes.
- Register every new or reordered page in both `docs/src/SUMMARY.md` and `docs/scripts/build-llms.sh`, and add a redirect under `[output.html.redirect]` in `docs/book.toml` when moving or renaming pages.
- **Keep `slabsframework/reference-apps` current on every release:** Every release must upgrade all apps in `slabsframework/reference-apps` (`beacon/`, `campfire/`, `fizzy/`, `writebook/`) to the latest published `slabs-framework` and `slabs-build` release and update their code to adopt applicable new framework features and guardrails.

## Release protocol (every release)

Every framework release must be verified and dogfooded before calling it done:

1. **`slabsframework/slabs` (framework, docs, homepage, and crates.io):**
   - Bump `[workspace.package].version` and internal `slabs-*` versions in `Cargo.toml`.
   - Update affected pages in `docs/src/`, `docs/versions.json`, `docs/scripts/build-llms.sh`, `docs/theme/theme-switcher.js`, and `site/index.html` (code tabs, capability cards, and quickstart commands), then run `sh docs/scripts/sync-crate-docs.sh` and update `crates/slabs/docs/INDEX.md`.
   - Bump the release version in the SEO and agent discovery metadata: the JSON-LD `softwareVersion` and `version` fields and the footer in `site/index.html`, "Current release" in `site/llms.txt`, `version` in `site/.well-known/ai-catalog.json`, and the opening paragraph and "Slabs at a glance" table in `docs/src/introduction.md`. Confirm nothing stale remains with `git grep -n 'OLD_VERSION' -- site docs/src docs/scripts` (the only expected hit is the archived-release list in `docs/src/introduction.md`).
   - Refresh the action hashes in the `CI_USES_*` consts in `crates/slabs-cli/src/main.rs` (newest tag, including a new major after reading its release notes, except that an action `.github/workflows/` also uses stays on the major there, and the head of `stable` for `dtolnay/rust-toolchain` in the const and in every workflow under `.github/workflows/`) and in the workflow example in `docs/src/getting-started/development.md`, and the `CARGO_CHEF_IMAGE` tag there and in `docs/src/getting-started/deployment.md`, as described in `RELEASING.md`. When a `TAILWIND_*`, `LITESTREAM_*`, or `BOMBADIL_*` version moves, change its SHA-256 consts with it.
   - Verify the docs build (`mise exec -- mdbook build docs && sh docs/scripts/build-llms.sh docs/book`) and `sh docs/scripts/sync-crate-docs.sh --check` pass with 0 errors.
   - Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, `cargo nextest run --workspace`, `cargo test --workspace --doc`, and `cargo publish --workspace --dry-run`.
   - Commit, tag `vX.Y.Z`, push the tag before `main` (`git push origin vX.Y.Z && git push origin main`), and confirm CI, crates.io publishing, and GitHub Pages deployment succeed. The release workflow's `publish` job waits for a maintainer to approve the `release` environment; agents cannot approve it, so ask the maintainer to approve the run and wait.
2. **`slabsframework/reference-apps` (mandatory on every release):**
   - Always upgrade `beacon/`, `campfire/`, `fizzy/`, and `writebook/` to the newly published `slabs-framework` and `slabs-build` version on crates.io and sync `.agents/skills/`. Set each app's `Dockerfile` builder image to the release's `CARGO_CHEF_IMAGE` tag.
   - Audit each app against the new release's features, idioms, and guardrails (for example, new helpers, extractors, `html::Page` options, `clippy.toml` rules, or `slabs verify` checks) and refactor the app code to adopt them wherever applicable.
   - Run `slabs doctor`, `slabs fmt --check`, and `slabs check --no-docs --strict-explain` inside each standalone app directory (`beacon`, `campfire`, `fizzy`, `writebook`), verify all tests and Clippy pass, commit, push, and confirm CI is green.
   - If slab or job counts changed in the reference apps, refresh `#examples` in `site/index.html` and push.
