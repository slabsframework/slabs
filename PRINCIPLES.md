# Slabs Architectural Principles

These are the core engineering choices behind Slabs: why we made them, what you get out of them, and the conventions you follow when building web applications with the framework.

Conventional MVC codebases are organized around abstractions that help a single developer browse a tree in an IDE, but those same abstractions slow down parallel teams and AI coding agents. When ten contributors add ten endpoints to a typical app, they all edit `routes.rs`, `models/mod.rs`, `services/mod.rs`, and shared DTO files. They guess which callbacks fire on `save()`, jump across six directories to trace one HTTP request, and spend time resolving merge conflicts instead of shipping features.

Slabs makes a deliberate set of trade-offs in the other direction. Every choice below optimizes for local reasoning, compile-time verification, raw SQL clarity, and zero-conflict parallel authoring. Slabs works best when you commit to these principles end to end rather than fighting them with extra layers.

## 1. One use case is one self-contained slab

Every HTTP endpoint lives in its own file at `slabs/<feature>/<action>.rs` (for example `slabs/cards/create_card.rs`). Every background job lives in its own file at `jobs/<name>.rs`.

One file holds the complete vertical slice of a single Transaction Script:

- Route declaration (`pub fn slab() -> SlabDef`)
- Request `Input` and response `Output` structs
- Line-1 authentication, authorization, and rate-limit guards
- Input validation
- Raw SQL queries and explicit transaction boundary
- Outbox side effects (`enqueue_in_tx`, `dispatch_in_tx`, `audit.record_in_tx`)
- Co-located `#[cfg(test)] mod tests`

Slabs forbids `models/`, `controllers/`, `repositories/`, and `services/` layers. Duplicating a five-line DTO or a three-line `SELECT` across two slabs costs almost nothing and keeps every file independent. Coupling dozens of endpoints through a shared helper trait saves ten lines once and causes merge conflicts forever.

Draw one sharp line on duplication: **duplicate small read queries and DTOs freely, but never duplicate security invariants, rate limits, or multi-step write state machines across sibling API and HTML form slabs.** Either handle both JSON and HTML in one slab or place shared feature-local logic in `slabs/<feature>/_helpers.rs` (which `slabs-build` skips automatically) so a security fix never drifts between twins.

An agent reading `slabs/cards/create_card.rs` sees 100% of the code that runs when `POST /api/boards/{board_id}/cards` arrives.

## 2. Compile-time discovery replaces central registries

Slabs has no `routes.rs` and no manual job registry.

A three-line `build.rs` calls `slabs_build::discover()`, which walks `slabs/<feature>/*.rs` and `jobs/*.rs` at build time and writes `$OUT_DIR/discovered_slabs.rs`. `src/lib.rs` includes that file once with `slabs::discover_slabs!()` and passes `collect_slabs()`, `collect_jobs()`, and `collect_schedules()` to `SlabsApp::boot(...)`.

- Creating a new endpoint or recurring scheduled job (`pub fn schedule() -> ScheduleDef` inside `jobs/<name>.rs`) touches zero existing files.
- Deleting an endpoint removes one file cleanly, with no dead route entries or orphaned helpers left behind.
- Helper files inside `slabs/` or `jobs/` start with `_` (such as `_layout.rs` or `_helpers.rs`), which `slabs-build` skips automatically.
- `slabs new migration <name>` prefixes migrations with UTC timestamps (`YYYYMMDDHHMMSS_<name>.sql`) so parallel agents never collide on sequential migration numbers.
- Compiled Tailwind CSS (`assets/styles/app.css`) is gitignored and built by `slabs dev` and `Dockerfile`, eliminating CSS merge conflicts across parallel UI branches.
- Multiple slabs may register different HTTP verbs on the same path; `slabs-http` merges them into one Axum 0.8 `MethodRouter`, honoring per-slab `.max_body_bytes(...)` overrides independently.

Dozens of parallel agents can open separate pull requests adding new slabs at the same time and merge them all without a single line of conflict.

## 3. Raw SQL is the clearest query language for agents

ORMs invent a second query language with lazy-loading traps, N+1 queries, hidden `JOIN` rewrites, and version-specific macro quirks. SQL has been stable for forty years and every model knows it fluently.

In Slabs:

- `schema.sql` is the single-file domain ground truth for every application table, column, constraint, index, and trigger — automatically stripping SQLite FTS5 internal shadow tables and framework `slabs_*` system tables (summarized in a footer comment) so agents read pure domain DDL.
- Every query uses parameterized SQL via `sqlx::query` or `sqlx::query_as`, validated offline by `slabs check` (which prepares every static `SELECT`, `WITH`, `INSERT`, `UPDATE`, `DELETE`, and `REPLACE` statement against `migrations/` or `schema.sql` and verifies chained `?` vs `.bind(...)` counts with zero `DATABASE_URL` required).
- File-backed SQLite opens split pools in WAL mode behind an explicit `#[non_exhaustive]` `DbAdapter` boundary (`SqliteAdapter`): a 16-connection read-only pool (`ctx.db.reader()`) for concurrent `SELECT` traffic, a 1-connection writer pool (`ctx.db.writer()`), and an off-path background WAL checkpointer (`PASSIVE` at 4 MiB, `RESTART` at 40 MiB). Keeping SQLx behind `DbAdapter` lets Slabs stay SQLite-first today while preserving a clean plug-in seam for future PostgreSQL, MySQL, and other SQL adapters.
- Multi-step writes open `let mut tx = ctx.db.begin().await?;`, which executes `BEGIN IMMEDIATE` on the writer pool so concurrent transactions never deadlock on a deferred write upgrade (`SQLITE_BUSY_SNAPSHOT`).
- Full-text search uses SQLite FTS5 sanitized through `slabs::db::fts5_query`.
- Co-located tests can run `Db::explain_query_plan` to assert indexed lookups (`USING INDEX`) and catch accidental full table scans (`SCAN`) before deploy, and `slabs check --explain` (or `--strict-explain`) verifies every static read query across `slabs/` and `jobs/` against an ephemeral migrated SQLite schema at CI time.
- For shared form edits where stale saves could overwrite concurrent changes, use the opt-in **Optimistic Offline Lock** pattern: add `version INTEGER NOT NULL DEFAULT 1` to the table, update with `UPDATE ... SET ..., version = version + 1 WHERE id = ? AND version = ?`, and return `SlabError::conflict(...)` (`409 Conflict`) when `rows_affected() == 0`. Reserve this pattern for shared form edits; skip it for append-only rows, hot counters, or CRDT collaborative documents.

## 4. Explicit code beats hidden callbacks and replay magic

Hidden lifecycle hooks (`before_save`, `after_commit`) hide side effects far from the code that triggers them. Implicit durable-workflow replay engines go even further: they require deterministic replay across code versions, break in-flight executions when a developer reorders a branch or updates a dependency, trap ordinary clock or HTTP calls inside special wrapper APIs, and bury live business state inside opaque event logs.

Slabs rejects both hidden model callbacks and implicit workflow replay DSLs.

- **Explicit guards on line 1:** Every protected handler starts with `ctx.auth.require_session(&jar).await?` (or `require_admin`, `require_auth`, `require_write_auth`), an ownership check against `session.user_id`, and `ctx.rate_limit.check(...)` where needed.
- **Explicit state machines in SQL:** Multi-step processes store their current state in a normal database column (`status = 'pending' | 'charged' | 'shipped' | 'failed'`) updated inside `BEGIN IMMEDIATE` transactions.
- **Transactional job chaining:** When step 1 finishes, it updates the row state and calls `ctx.jobs.enqueue_in_tx(&mut tx, "step_2", payload).await?` inside the same SQL transaction. If the transaction rolls back, the job is never queued. If the worker crashes, the durable `slabs_jobs` table retries with exponential backoff and moves exhausted jobs to a dead-letter state.
- **Inspectable with one `SELECT`:** Any operator or agent can inspect the state of every in-flight workflow by querying normal tables and `slabs_jobs`, and deploying new code never breaks an opaque replay history.

## 5. Make invalid states fail at compile time or boot time

Security and correctness belong in automated gates, not in tribal memory.

- **Compile-time safety:** Every crate and generated app sets `unsafe_code = "forbid"`. Core crates enforce `missing_docs`, `missing_debug_implementations`, `unreachable_pub`, `rust_2018_idioms`, and `clippy::pedantic`. Maud compiles HTML templates at build time and escapes interpolated strings automatically.
- **Fail-closed boot validation:** `AppEnv` (`Development`, `Staging`, `Production`, configured via `SLABS_ENV`) rejects unsafe production settings before binding a socket. In `staging` and `production`, `SLABS_SECRET_KEY` must be at least 32 random bytes and cannot use a development placeholder. Cross-origin CORS (`SLABS_CORS_ORIGINS`) and proxy header trust (`SLABS_TRUST_PROXY`) stay disabled unless explicitly configured.
- **Static security, SQL schema, bind-count, and query-plan gating in `slabs check`:** Every `slabs check` run formats the crate plus discovered `slabs/` and `jobs/` files, runs a `[security]` static analyzer (flagging interpolated SQL in `sqlx::query*`, unannotated `PreEscaped(`, `unsafe` blocks or missing `unsafe_code = "forbid"`, hardcoded secrets, `.unwrap()`/`.expect(` in `slabs/` and `jobs/`, `possible-idor` unscoped `{id}` queries, and slabs missing co-located tests, with repetitive warnings grouped cleanly unless `--verbose` is passed), validates every static `SELECT`/`WITH`/`INSERT`/`UPDATE`/`DELETE`/`REPLACE` statement and chained `?`/`.bind(...)` count against an ephemeral SQLite schema (`[sql]`), runs Clippy with `-D warnings`, builds Rustdoc with `-D warnings`, and executes doctests and parallel tests. Pass `--explain` or `--strict-explain` to gate static read queries against `EXPLAIN QUERY PLAN`, and pass `--slab <feature>/<action>` or `--changed [--base <ref>]` for sub-second selective verification that fails hard if any touched slab has zero co-located tests.
- **Deterministic route and contract diffs in `slabs manifest`:** Parse every discovered slab and job without compiling to inspect routes, auth guards, tables read and written, enqueued jobs, and test presence, or run `slabs manifest --diff <snapshot_or_git_ref>` to flag `[SECURITY]` auth guard downgrades in code review.
- **Environment diagnostics and ephemeral sandboxes:** `slabs doctor` checks the Rust toolchain, `unsafe_code = "forbid"`, `schema.sql`, `.dockerignore`, `SLABS_ENV`/`SLABS_SECRET_KEY` rules, and the security scan summary before you deploy. `slabs dev --ephemeral` boots an isolated, migrated, seeded preview instance on a free localhost port and cleans up its temporary directory on exit.

## 6. Every slab tests itself in isolation

Tests live in `#[cfg(test)] mod tests` at the bottom of the same file as the slab they verify.

Calling `crate::test_app().await` (gated behind `#[cfg(test)]` in `src/lib.rs`) boots a complete application instance backed by an isolated in-memory SQLite database (`sqlite::memory:`) with all system and application migrations applied and an ephemeral temp storage directory.

- Tests share zero mutable database state.
- `cargo nextest run` runs hundreds of slab tests in parallel across all CPU cores in a few seconds.
- When an agent edits `slabs/cards/create_card.rs`, the test suite for that behavior is already open in the same file, so there is no excuse to skip writing or updating assertions.

## 7. Standard web platform over JavaScript build chains

Most web applications do not need a 500-megabyte `node_modules` tree, a bundler, a client-side router, and a JSON serialization layer duplicating server state.

Slabs renders HTML on the server and ships zero Node.js or npm tooling:

- **Typed server HTML:** `maud!` templates and `html::document(...)` render valid HTML5 in Rust. Untrusted Markdown passes through `html::render_markdown(&text)`, which strips raw HTML tags and unsafe URL schemes so user input cannot inject scripts or HTMX/Alpine attributes.
- **Vendored MIT frontend primitives:** `/_slabs/vendor/` bundles Basecoat UI (shadcn design tokens and component classes for plain HTML), HTMX 2, HTMX SSE, Idiomorph (`hx-ext="morph"`), and Alpine.js 3 directly in the binary.
- **Native browser capabilities:** Modals use `<dialog>`, menus use `popover`, page transitions use `@view-transition { navigation: auto; }`, and real-time updates stream over Server-Sent Events and WebSockets (`slabs-realtime` with `Presence` tracking).
- **Standalone CSS compilation:** `slabs css` and `slabs dev` invoke the single standalone `tailwindcss` v4 binary against `@source "../slabs"`, with zero npm packages.

Browser support is explicit: essential interactions use Baseline Widely Available features unless the application documents another target. Newer capabilities enhance a working baseline with feature detection and a usable fallback. UI recipes in `build-ui` pair Maud examples with keyboard, focus, validation, reduced-motion, and HTMX lifecycle checks. Browser support data is dated and reviewed when recipes change; it is not inferred from an API being available in the development browser.

## 8. Single binary, boring infrastructure, zero-downtime deploys, and fast rollbacks

A Slabs application compiles to one native binary with static assets content-hashed under `/assets/{hash}/{*path}` and SQL migrations embedded via `sqlx::migrate!("./migrations")`.

- **Reproducible container builds & streaming uploads:** `slabs new app` generates a multi-stage `cargo-chef` `Dockerfile` (builder pinned to exact cargo-chef and Rust versions, `cargo build --release --locked`, standalone Tailwind v4 CSS build, stripped release binary), a `.dockerignore`, a volume-safe `docker-entrypoint.sh` that fixes `/data` ownership and drops privileges to `slabs` (`uid 10001`) via `setpriv`, read-only `/app/assets`, and pinned Litestream (`v0.3.13`) continuous SQLite WAL replication. Large file routes override `SlabDef::max_body_bytes(...)` and stream blobs through `Storage::put_stream` / `Storage::get_stream` with incremental SHA-256 and early overflow aborts.
- **Automatic housekeeping, readiness, incident tracking, and per-route performance built in:** `SlabsApp::serve` automatically sweeps expired sessions, magic links, cache entries, webhook idempotency keys, old completed jobs (`SLABS_JOB_RETENTION_DAYS`, default 7), and stale active incidents (`SLABS_INCIDENT_STALE_DAYS`, default 30) every hour. `GET /health/ready` verifies database connectivity for load balancers and container orchestrators. `slabs_incidents` operates as a 3-state (`open`, `resolved`, `reopened`) Active Failures Inbox, capturing deduplicated runtime errors (`http_5xx`, `panic`, `job_dead`, `user_bug_report`) and slow operations (`slow_request`, `slow_job`) keyed directly to the owning `source_file`. Incidents are exposed via `GET /_slabs/incidents`, `GET /_slabs/incidents/{id}` (with ready-to-paste `repro_test` skeletons), and `POST /_slabs/incidents/{id}/resolve`, and apps can scaffold an editable, zero-JS multipart bug-report slab via `slabs new bug-report`. `GET /_slabs/metrics` reports per-route latency histograms (`p50`/`p95`/`p99`/`max`, slow counts, 5xx counts), job queues, and active incidents, while `slabs incidents` (`list`, `show`, `resolve`, `perf`) and `skills/fix-incident/SKILL.md` give AI agents a closed loop from live production telemetry to a tested fix. `SLABS_LOG_FORMAT=json` emits structured `slab_file`-tagged logs, and `SIGINT` and `SIGTERM` drain active HTTP requests, stop background workers, and run `PRAGMA wal_checkpoint(TRUNCATE)` on SQLite before exit.
- **Boring single-writer SQLite deployment targets:** `slabs deploy init --target kamal|fly|vps` generates templates for Kamal 2 (`boot.limit: 1` with `kamal-proxy` request buffering), Fly.io (`strategy = "immediate"`), and bare Linux VPS hosts running Caddy and hardened `systemd` units — each tuned with a 20-second `SIGTERM` drain and clean WAL checkpoint.
- **Fast rollbacks by design:** Pair expand-and-contract migrations with immutable git-SHA image tags so rolling back takes one command (`kamal rollback <sha>`, `fly releases rollback`, or flipping a `systemd` symlink) and seconds of recovery time.
