# Architectural principles

These are the core engineering choices behind Slabs: why we made them, what you get out of them, and the conventions to follow when building web applications with the framework.

Conventional MVC codebases optimize for one developer browsing a tree in an IDE, but those same abstractions stall parallel teams and AI coding agents. When ten contributors add ten endpoints to a typical web app, every one of them edits `routes.rs`, `models/mod.rs`, `services/mod.rs`, and shared DTO files. Each contributor guesses which callbacks fire on `save()`, hunts across six directories to trace one HTTP request, and spends time untangling merge conflicts instead of shipping code.

Slabs makes a deliberate set of trade-offs in the other direction. Eight engineering principles govern the framework so every endpoint stays local, every write stays explicit, and as many parallel contributors or agents as you want can ship without touching each other's files. Slabs works best when you commit to these principles end to end rather than layering MVC abstractions back on top.

## 1. One use case is one self-contained slab

Every HTTP endpoint lives in its own file at `slabs/<feature>/<action>.rs`, such as `slabs/cards/create_card.rs`. Every background job lives in its own file at `jobs/<name>.rs`.

One file holds the entire vertical slice of a single Transaction Script:

- Route declaration (`pub fn slab() -> SlabDef`)
- Request `Input` and response `Output` structs
- Line-1 authentication, authorization, and rate-limit guards
- Input validation
- Raw SQL queries and explicit transaction boundary
- Transactional side effects (`enqueue_in_tx`, `dispatch_in_tx`, `audit.record_in_tx`)
- Co-located `#[cfg(test)] mod tests`

Slabs forbids `models/`, `controllers/`, `repositories/`, and `services/` directories. Duplicate small read queries and DTOs freely so unrelated features stay decoupled and merge without conflicts. Never duplicate security invariants, rate limits, or multi-step write state machines across sibling API and HTML slabs: handle content negotiation in one slab or extract feature-local helpers in `slabs/<feature>/_helpers.rs`.

When an agent opens `slabs/cards/create_card.rs`, it reads 100% of the code that runs when `POST /api/boards/{board_id}/cards` arrives.

## 2. Compile-time discovery replaces central registries

Slabs has no `routes.rs` and no manual job registry.

A three-line `build.rs` calls `slabs_build::discover()`. At build time, `slabs-build` walks `slabs/<feature>/*.rs` and `jobs/*.rs` and writes `$OUT_DIR/discovered_slabs.rs`. `src/lib.rs` includes that generated file once with `slabs::discover_slabs!()` and passes `collect_slabs()`, `collect_jobs()`, and `.with_schedules(collect_schedules())` to `SlabsApp::boot(...)`.

- Creating a new endpoint, background job, recurring schedule, or migration touches zero existing files. Export `pub fn schedule() -> ScheduleDef` directly inside `jobs/<name>.rs` for automatic discovery via `collect_schedules()`, and create migrations with `slabs new migration <name>` (`migrations/<YYYYMMDDHHMMSS>_<slug>.sql` with UTC timestamps and +1s collision bumping) so parallel agents never collide on sequential numbers.
- Deleting an endpoint removes one file cleanly, with no dead route entries or orphaned helpers left behind.
- Helper modules starting with `_` (such as `slabs/_layout.rs` or `slabs/<feature>/_helpers.rs`) are declared as modules inside `discovered_slabs` without registering any route in `collect_slabs()`.
- Multiple slabs can register different HTTP verbs on the same path, and `slabs-http` merges them into one Axum 0.8 `MethodRouter`.
- Compiled `assets/styles/app.css` is gitignored by default so parallel UI edits never conflict on generated CSS.

Dozens of parallel agents can open separate pull requests adding new slabs at the same time and merge them all with zero conflicts.

## 3. Raw SQL is the clearest query language for agents

ORMs invent a second query language with lazy-loading traps, N+1 queries, hidden `JOIN` rewrites, and version-specific macro quirks. SQL has been stable for forty years and every model knows it fluently.

Slabs keeps database access direct:

- `schema.sql` is the single-file domain ground truth for every application table, column, constraint, index, and trigger. `Db::dump_schema_sql()` strips SQLite FTS5 internal shadow tables (`*_config`, `*_content`, `*_data`, `*_docsize`, `*_idx`) and omits `slabs_*` system tables (appending a 2-line footer listing them) so `schema.sql` stays concise for agents; `Db::dump_full_schema_sql()` returns the full DDL including `slabs_*` tables when needed.
- Every query uses parameterized SQL through `sqlx::query` or `sqlx::query_as`. `slabs check` validates every static query and its `?` placeholder vs chained `.bind(...)` count offline against your schema automatically via `Db::validate_sql`, and `slabs db prepare` adds compile-time `sqlx::query!` checking when you opt in.
- File-backed SQLite opens two pools in WAL mode behind `SqliteAdapter` (`DbAdapter::Sqlite`), plus a dedicated background WAL checkpointer connection (`PASSIVE` at 4 MiB, `RESTART` at 40 MiB) so HTTP writers never stall on inline checkpoints. `ctx.db.reader()` holds 16 read-only connections for concurrent `SELECT` traffic, and `ctx.db.writer()` holds 1 writer connection.
- Multi-step writes open `let mut tx = ctx.db.begin().await?;`, which executes `BEGIN IMMEDIATE` on the writer pool so concurrent transactions never hit a `SQLITE_BUSY_SNAPSHOT` write-upgrade deadlock.
- Full-text search uses SQLite FTS5 sanitized through `slabs::db::fts5_query`.
- **SQLite-first with a clean multi-database adapter seam:** `slabs-db` isolates all SQLite pool management, WAL tuning, migrations, and query validation behind `SqliteAdapter` inside a `#[non_exhaustive]` `DbAdapter` enum (`Db::adapter()`, `Db::engine()`). Keeping SQLx behind `DbAdapter` lets future PostgreSQL, MySQL, and other SQL adapters plug into `Db` without changing application slab signatures. `Db::connect` fails closed with `400 Bad Request` when given a `postgres://` URL until the PostgreSQL adapter ships.

### Opt-in Optimistic Offline Lock for shared records

When multiple users edit the same record concurrently across separate HTTP requests, Slabs uses an explicit, opt-in SQL Optimistic Offline Lock rather than ORM magic or hidden row-version hooks:

- Add `version INTEGER NOT NULL DEFAULT 1` to shared editable tables in your migration.
- Update with `UPDATE ... SET ..., version = version + 1 WHERE id = ? AND version = ?`.
- Check `rows_affected() == 0` and return `Err(SlabError::conflict("..."))` (`409 Conflict`) so the caller reloads the latest version instead of silently overwriting another user's edit.

Keep this convention opt-in. Do not put version locks on append-only rows (messages, events, audit logs), hot counters (use atomic `SET count = count + 1`), or CRDT real-time collaborative documents where concurrent edits merge at the operation level.

## 4. Explicit code beats hidden callbacks and replay magic

Hidden model callbacks (`before_save`, `after_commit`) trigger side effects far from the code that ran the write. Implicit durable-workflow replay engines go further. They demand deterministic replay across code versions, break in-flight executions when someone reorders a branch or updates a crate, trap ordinary clock or HTTP calls inside wrapper APIs, and bury live business state inside opaque event logs.

Slabs rejects both hidden model callbacks and implicit workflow replay engines.

- Every protected handler calls `ctx.auth.require_session(&jar).await?` (or `require_admin`, `require_auth`, `require_write_auth`), checks resource ownership against `session.user_id`, and calls `ctx.rate_limit.check(...)` directly on line 1.
- Multi-step workflows store their current state in a normal SQL column (`status = 'pending' | 'charged' | 'shipped' | 'failed'`) updated inside `BEGIN IMMEDIATE` transactions.
- When step 1 finishes, it updates the row state and calls `ctx.jobs.enqueue_in_tx(&mut tx, "step_2", payload).await?` inside the same SQL transaction. If the transaction rolls back, the job never enters `slabs_jobs`. If a worker crashes, `slabs_jobs` retries with exponential backoff and moves exhausted jobs to `"dead"`.
- Any operator or agent can inspect every in-flight workflow with one `SELECT` against application tables and `slabs_jobs`. Deploying new code never corrupts an opaque replay log.

## 5. Make invalid states fail at compile time or boot time

Security and correctness belong in automated checks, not in tribal memory.

- Every crate and generated app sets `unsafe_code = "forbid"`. Core crates enforce `missing_docs`, `missing_debug_implementations`, `unreachable_pub`, `rust_2018_idioms`, `allow_attributes_without_reason`, and `clippy::pedantic`. Generated applications ship strict `[lints.clippy]` rules (`unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `print_stdout`, `allow_attributes_without_reason`, `let_underscore_must_use`, `unused_result_ok`, `disallowed_methods`, `disallowed_types`) plus a root `clippy.toml` that exempts `#[cfg(test)]` modules while blocking blocking I/O, detached `tokio::spawn`, silent `Result::unwrap_or_default`, and raw SQLx pool bypasses with prescriptive `Run: slabs docs read <topic>` hints. Maud compiles HTML templates at build time and escapes interpolated strings automatically.
- `AppEnv` (`Development`, `Test`, `Staging`, `Production`, set via `SLABS_ENV`) blocks unsafe settings before the server binds a socket. In `staging` and `production`, `SLABS_SECRET_KEY` must be at least 32 random bytes and cannot match the development placeholder. Cross-origin CORS (`SLABS_CORS_ORIGINS`) and proxy header trust (`SLABS_TRUST_PROXY`) stay off unless explicitly configured.
- `slabs check` runs the full verification pipeline in one command. It checks formatting across `src/`, `slabs/`, and `jobs/`, runs the `[security]` static scanner (flagging interpolated SQL in `sqlx::query*`, unannotated `PreEscaped(`, `unsafe` blocks or missing `unsafe_code = "forbid"`, hardcoded secrets, `.unwrap()` or `.expect(` in `slabs/` and `jobs/`, bare `#[allow(...)]` in `slabs/` and `jobs/`, forbidden MVC directories or `src/routes.rs`, junk-drawer `utils`/`common`/`shared`/`misc` modules, cross-slab imports outside `_`-prefixed helpers, multi-route slabs, oversized slabs over 600 non-test lines, fixed sleeps in `#[cfg(test)]`, SQL writes on `ctx.db.reader()`, untransacted multi-write or write-plus-side-effect handlers, slabs without co-located tests, and `possible-idor` warnings, each paired with a concrete `fix:` and `Run: slabs docs read <topic>` pointer), runs offline `[sql]` syntax, schema, and `?` vs chained `.bind(...)` count validation for every static `SELECT`, `WITH`, `INSERT`, `UPDATE`, `DELETE`, and `REPLACE` query against an ephemeral SQLite schema (`// slabs:allow-sql: <reason>` opts out), runs Clippy with `-D warnings`, builds Rustdoc with `-D warnings`, runs doctests, and runs parallel tests. Warning rules with more than 3 findings collapse into one summary line unless `--verbose` (`-v`) is passed while errors always print in full. Use `--changed` or `--slab <feature>/<action>` for targeted sub-second loops that reject untested targeted slabs and pass `--no-tests=fail` to `cargo nextest`, `--explain` or `--strict-explain` to catch unintended SQLite full-table `SCAN`s, `slabs manifest --diff` to flag removed routes and `[SECURITY]` auth guard downgrades in PRs, and `slabs dev --ephemeral` for collision-free parallel verification.
- `slabs doctor` checks the Rust toolchain, `unsafe_code = "forbid"`, `clippy.toml` and strict `[lints.clippy]` guardrails, `schema.sql`, `.dockerignore`, `SLABS_ENV` and `SLABS_SECRET_KEY` rules, and the security scan summary before you deploy.

## 6. Every slab tests itself in isolation

Tests live in `#[cfg(test)] mod tests` at the bottom of the slab file they verify.

Calling `crate::test_app().await` (gated behind `#[cfg(test)]` in `src/lib.rs`) boots a complete application backed by an isolated in-memory SQLite database (`sqlite::memory:`) with all system and application migrations applied and a fresh temporary storage directory.

- Tests share zero mutable database state.
- `cargo nextest run` executes hundreds of slab tests in parallel across every CPU core in a few seconds.
- When an agent edits `slabs/cards/create_card.rs`, the test suite for that endpoint is already open in the same file.

## 7. Standard web platform over JavaScript build chains

Most web applications do not need a 500-megabyte `node_modules` tree, a bundler, a client-side router, and a JSON serialization layer duplicating server state.

Slabs renders HTML on the server and ships zero Node.js or npm tooling:

- `maud!` templates and `html::document(...)` render typed HTML5 in Rust. Untrusted Markdown passes through `html::render_markdown(&text)`, which strips raw HTML tags and unsafe URL schemes so user input cannot inject scripts or HTMX attributes.
- `/_slabs/vendor/` embeds MIT-licensed browser libraries directly in the binary, including Basecoat UI, HTMX 2, HTMX SSE, Idiomorph (`hx-ext="morph"`), and Alpine.js 3.
- Modals use native `<dialog>`, menus use `popover`, page transitions use `@view-transition { navigation: auto; }`, and live updates stream over Server-Sent Events and WebSockets (`slabs-realtime` with `Presence` tracking).
- `slabs css` and `slabs dev` run the standalone `tailwindcss` v4 binary against `@source "../slabs"` with zero npm packages. Compiled `assets/styles/app.css` is gitignored so parallel UI edits never conflict, and the generated `Dockerfile` compiles minified CSS during the container build using pinned standalone Tailwind CSS v4 (`TAILWIND_VERSION=v4.1.4`).

Browser support is explicit: essential interactions use Baseline Widely Available features unless the application documents another target. Newer capabilities enhance a working baseline with feature detection and a usable fallback. UI recipes in `build-ui` pair Maud examples with keyboard, focus, validation, reduced-motion, and HTMX lifecycle checks. Browser support data is dated and reviewed when recipes change; it is not inferred from an API being available in the development browser.

## 8. Single binary, boring infrastructure, zero-downtime deploys, and fast rollbacks

A Slabs application compiles to one native binary. Static assets are content-hashed under `/assets/{hash}/{*path}`, and SQL migrations compile into the binary through `sqlx::migrate!("./migrations")`.

- `slabs new app` generates a multi-stage `cargo-chef` `Dockerfile` (`cargo build --release --locked`, pinned standalone Tailwind CSS `v4.1.4` build, stripped release binary), a `.gitignore` ignoring compiled `assets/styles/app.css`, a `.dockerignore`, a non-root `slabs` user (UID `10001`), read-only `/app/assets`, `docker-entrypoint.sh`, and pinned Litestream `v0.3.13` continuous SQLite WAL replication to S3-compatible storage.
- `GET /health/live` confirms the process is alive, `GET /health/ready` verifies database connectivity and returns `503` while draining, `GET /_slabs/metrics` exposes operational counters behind `SLABS_METRICS_TOKEN`, `SLABS_LOG_FORMAT=json` emits structured logs, automatic hourly housekeeping (`AppCtx::run_housekeeping_once`) sweeps expired system rows, and `SIGINT` and `SIGTERM` drain active HTTP requests, stop background workers and housekeeping, and run `PRAGMA wal_checkpoint(TRUNCATE)` on SQLite cleanly.
- `slabs deploy init --target kamal|fly|vps` writes ready-to-edit single-writer SQLite and Litestream configs for Kamal 2, Fly.io, and bare Linux VPS hosts running Caddy and hardened `systemd` units. The Fly.io target adds a GitHub Actions workflow that builds the image on the runner, so Fly.io only releases it.
- Single-volume SQLite runs one writer at a time (`boot.limit = 1` with `kamal-proxy` buffering on Kamal 2, or `strategy = "immediate"` on Fly.io) with a 20-second `SIGTERM` drain.
- Pair expand-and-contract migrations with immutable git-SHA image tags so rolling back takes one command (`kamal rollback <sha>`, `fly releases rollback`, or flipping a `systemd` symlink) and finishes in seconds.
