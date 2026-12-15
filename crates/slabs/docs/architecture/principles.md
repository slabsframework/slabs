# Architectural principles

Conventional MVC codebases assume one developer browsing a file tree in an IDE. When ten engineers or coding agents add ten endpoints to an MVC app at once, every pull request edits `routes.rs`, `models/mod.rs`, `services/mod.rs`, and shared DTOs. Everyone spends half their time chasing hidden `save()` callbacks and resolving merge conflicts.

Slabs makes eight deliberate trade-offs in the opposite direction. Every endpoint stays in one file, every write stays explicit, and parallel contributors ship without stepping on each other. Commit to these eight rules end to end instead of layering MVC back on top.

## 1. One use case is one self-contained slab

Every HTTP endpoint lives in `slabs/<feature>/<action>.rs`, such as `slabs/cards/create_card.rs`. Every background job lives in `jobs/<name>.rs`.

One slab file holds the entire vertical slice of a Transaction Script:

- Route declaration (`pub fn slab() -> SlabDef`)
- Request `Input` and response `Output` structs
- Line-1 auth, ownership, and rate-limit guards
- Input validation
- Raw SQL queries and explicit transaction boundary
- Transactional side effects (`enqueue_in_tx`, `dispatch_in_tx`, `audit.record_in_tx`)
- Co-located `#[cfg(test)] mod tests`

Slabs forbids `models/`, `controllers/`, `repositories/`, and `services/`. Duplicate small read queries and DTOs so unrelated features stay decoupled. Do not duplicate security invariants, rate limits, or multi-step write state machines across sibling API and HTML slabs. Handle content negotiation in one slab or extract a feature-local helper in `slabs/<feature>/_helpers.rs`.

When a human or agent opens `slabs/cards/create_card.rs`, 100% of the code for `POST /api/boards/{board_id}/cards` is right there.

## 2. Compile-time discovery replaces central registries

Slabs has no `routes.rs` and no central job registry.

A three-line `build.rs` calls `slabs_build::discover()`. At compile time, `slabs-build` scans `slabs/<feature>/*.rs` and `jobs/*.rs` and generates `$OUT_DIR/discovered_slabs.rs`. `src/lib.rs` includes it once via `slabs::discover_slabs!()` and passes `collect_slabs()`, `collect_jobs()`, and `collect_schedules()` into `SlabsApp::boot(...)`.

- Adding an endpoint, job, recurring schedule (`pub fn schedule() -> ScheduleDef`), or UTC-timestamped migration (`slabs new migration <name>`) touches zero existing files.
- Deleting an endpoint removes one file cleanly. No dead routes remain.
- Files starting with `_` (such as `slabs/_layout.rs` or `slabs/<feature>/_helpers.rs`) compile as helper modules without registering routes.
- Multiple slabs may register different HTTP methods on the same path; `slabs-http` merges them into one Axum 0.8 `MethodRouter`.
- Compiled `assets/styles/app.css` stays gitignored so parallel UI branches never collide on generated CSS.

## 3. Raw SQL over ORMs

ORMs invent a second query language with lazy-loading traps, N+1 queries, and hidden `JOIN` rewrites. SQL has been stable for forty years and every engineer and LLM reads it directly.

- `schema.sql` is the single-file domain ground truth for every application table, column, index, and trigger. `Db::dump_schema_sql()` strips FTS5 shadow tables and summarizes `slabs_*` system tables in a two-line footer.
- Every query uses parameterized SQL via `sqlx::query` or `sqlx::query_as`. `slabs check` validates static queries and their `?` vs `.bind(...)` counts offline against your schema. Opt into compile-time column checking with `slabs db prepare` when needed.
- File-backed SQLite opens split WAL pools behind `SqliteAdapter` (`DbAdapter::Sqlite`): 16 read-only connections on `ctx.db.reader()`, 1 serialized writer on `ctx.db.writer()`, and an off-path background WAL checkpointer.
- Multi-step writes call `let mut tx = ctx.db.begin().await?;`, which opens `BEGIN IMMEDIATE` so concurrent writers never hit `SQLITE_BUSY_SNAPSHOT`.
- Full-text search uses SQLite FTS5 escaped with `slabs::db::fts5_query`.
- All SQLite internals sit behind `#[non_exhaustive] DbAdapter` on top of SQLx so future PostgreSQL and MySQL adapters can plug in without changing slab handlers. `Db::connect` fails closed with `400 Bad Request` on `postgres://` URLs until that adapter ships.

For shared editable records where concurrent saves could clobber each other, add an opt-in `version INTEGER NOT NULL DEFAULT 1` column, update with `WHERE id = ? AND version = ?`, and return `SlabError::conflict(...)` (`409 Conflict`) when `rows_affected() == 0`. Skip version locks on append-only rows, atomic counters, and CRDT documents.

## 4. Explicit code beats hidden callbacks and replay engines

Hidden model callbacks (`before_save`, `after_commit`) fire side effects far from the handler. Durable-workflow replay engines go further. They break in-flight runs when you reorder branches or upgrade crates, wrap ordinary clock and HTTP calls, and bury business state in opaque event logs.

Slabs keeps control flow plain:

- Protected handlers call `ctx.auth.require_session(&jar).await?` (or `require_admin`, `require_auth`, `require_write_auth`), verify ownership, and check rate limits on line 1.
- Multi-step workflows store state in a normal SQL column (`status = 'pending' | 'charged' | 'shipped' | 'failed'`) updated inside `BEGIN IMMEDIATE` transactions.
- A step updates the row and calls `ctx.jobs.enqueue_in_tx(&mut tx, "step_2", payload).await?` in the same transaction. Rollbacks leave zero phantom jobs; crashed workers retry with exponential backoff and move exhausted jobs to `"dead"`.
- You can inspect any in-flight workflow with one `SELECT` against your tables and `slabs_jobs`.

## 5. Fail at compile time or boot time

Security and correctness belong in automated gates, not tribal memory.

- Every crate and generated app sets `unsafe_code = "forbid"`. Generated apps also deny `.unwrap()`, `.expect()`, `panic!`, indexing slices, blocking `std::fs`, detached `tokio::spawn`, and raw SQLx pool bypasses outside `#[cfg(test)]` via `Cargo.toml` and `clippy.toml`.
- `AppEnv` (`SLABS_ENV=development|test|staging|production`) refuses to boot in `staging` or `production` if `SLABS_SECRET_KEY` is shorter than 32 bytes, matches the dev placeholder, or if any unknown `SLABS_*` env var is present. CORS and proxy-header trust stay off unless explicitly configured.
- `slabs check` runs formatting, the `[security]` static scanner (SQL injection, unannotated `PreEscaped`, missing auth guards, `possible-idor`, forbidden MVC folders, cross-slab imports, reader/writer pool misuse, untransacted multi-writes, and missing tests), offline `[sql]` schema and bind checks, optional `--explain` query-plan checks, Clippy, Rustdoc, and parallel tests in one command. See [Development, checks, and CI](../getting-started/development.md) for the full rule list.
- `slabs doctor` checks toolchain setup, security lints, `schema.sql`, secrets, and bundled skills before you deploy.

## 6. Every slab tests itself in isolation

Tests live in `#[cfg(test)] mod tests` at the bottom of the slab file they verify.

`crate::test_app().await` boots a complete application backed by an isolated in-memory SQLite database (`sqlite::memory:`) with all migrations applied and a fresh temporary storage directory. Tests share zero mutable state, so `cargo nextest run` runs hundreds of them in parallel in a few seconds. When you open a slab to change it, its tests are right below the handler.

## 7. Standard web platform over JavaScript build chains

Most web apps do not need a 500 MB `node_modules` folder, a bundler, a client router, and a JSON layer duplicating server state.

Slabs renders HTML on the server with zero Node.js:

- `maud!` templates compile into Rust code and escape interpolated values automatically. Untrusted Markdown passes through `html::render_markdown(&text)`, which strips raw HTML and unsafe URL schemes.
- `/_slabs/vendor/` serves embedded MIT copies of Basecoat UI, HTMX 2, HTMX SSE, Idiomorph, and Alpine.js 3 directly from the binary.
- Modals use `<dialog>`, menus use `popover`, page transitions use `@view-transition { navigation: auto; }`, and live updates run over SSE and WebSockets.
- `slabs css` and `slabs dev` run the standalone Tailwind CSS v4 binary against `@source "../slabs"`. Start with `slabs new app --css plain` or `html::Page::bare` to write plain CSS and load only the vendor scripts a page needs.

Essential interactions target Baseline Widely Available browser features unless an app documents another target. Newer capabilities require feature detection and a working fallback.

## 8. Single binary, boring infrastructure, fast rollbacks

A Slabs app compiles to one native binary with content-hashed assets under `/assets/{hash}/{*path}` and SQL migrations embedded via `sqlx::migrate!("./migrations")`.

- `slabs new app` writes a multi-stage `cargo-chef` `Dockerfile` (with pinned Tailwind CSS `v4.1.4` and Litestream `v0.3.13`), non-root privilege drop, and continuous SQLite WAL replication to S3-compatible storage.
- `GET /health/live`, `GET /health/ready`, `GET /_slabs/metrics`, JSON logging, and automatic hourly housekeeping ship out of the box. On `SIGINT` or `SIGTERM`, Slabs stops accepting requests, drains active traffic and workers, and runs `PRAGMA wal_checkpoint(TRUNCATE)`.
- `slabs deploy init --target kamal|fly|vps` generates single-writer SQLite configs with 20-second drain windows. Pair expand-and-contract migrations with immutable git-SHA image tags so rolling back takes one command and finishes in seconds. See [Deployment and PWA](../getting-started/deployment.md).
