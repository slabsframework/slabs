# Request lifecycle

Every HTTP request follows one fixed path through a Slabs binary, from compile-time route discovery to graceful shutdown.

## 1. Compile-time discovery in `build.rs`

Before compilation, `build.rs` calls `slabs_build::discover()`. It scans `slabs/<feature>/<action>.rs` and `jobs/<name>.rs`, skips `mod.rs` and any file starting with `_`, and generates `$OUT_DIR/discovered_slabs.rs`.

Inside `src/lib.rs`, `slabs::discover_slabs!();` expands that file into three functions:

- `collect_slabs() -> Vec<SlabDef>`
- `collect_jobs() -> Vec<JobDef>`
- `collect_schedules() -> Vec<ScheduleDef>`

## 2. Boot sequence and `AppCtx`

When `src/main.rs` calls `your_app::boot(config).await?`, Slabs runs six steps in order:

1. Validates `AppConfig` (`SLABS_ENV`, `SLABS_SECRET_KEY`, `SLABS_PREVIOUS_SECRET_KEYS`, and unknown `SLABS_*` env vars).
2. Connects split SQLite WAL pools (`Db::connect`): 1 writer connection and 16 read-only connections on `reader()`.
3. Runs the 12 framework system table migrations followed by your SQL migrations from `migrations/`.
4. Scans `SLABS_ASSETS_DIR` to compute SHA-256 content hashes and reads `SLABS_PUBLIC_DIR` (default `./public`) for replacement static error pages.
5. Builds the shared, `Arc`-backed `AppCtx` holding `db`, `auth`, `jobs`, `mail`, `storage`, `cache`, `realtime`, `webhooks`, `rate_limit`, `assets`, `audit`, `incidents`, and `config`.
6. Registers all discovered `SlabDef` routes alongside built-in operational, vendor, and asset routes.

Calling `app.serve().await?` binds the TCP listener and spawns background job workers, recurring schedules, the off-path WAL checkpointer, and hourly housekeeping.

## 3. Middleware order

Incoming HTTP requests pass through these `slabs-http` layers from outermost to innermost:

1. **Request ID and tracing.** Sanitizes incoming `X-Request-Id`, generates a ULID (`req_...`) when absent, attaches it to the `tracing` span, and copies it onto the response.
2. **CORS (opt-in).** Mounts only when `SLABS_CORS_ORIGINS` is configured.
3. **Security headers.** Adds `Strict-Transport-Security` when `cookie_secure` is `true`, plus `Permissions-Policy`, `Referrer-Policy`, `X-Frame-Options: SAMEORIGIN`, and `X-Content-Type-Options: nosniff`.
4. **Compression.** Applies gzip and brotli compression.
5. **Static error pages.** When `Accept` prefers `text/html` over JSON (excluding non-boosted HTMX fragment requests), replaces empty, plain-text, or JSON 4xx/5xx bodies with self-contained HTML (`public/{status}.html`, falling back to `public/500.html` for other 5xx codes, or embedded defaults). Responses already returning `text/html`, including `form_error_response`, stay untouched. API callers keep the JSON `SlabError` body.
6. **Read-only mode (opt-in).** Blocks non-allowlisted mutations with `403 Forbidden` when enabled via `SlabsApp::with_read_only_mode` or `ctx.set_read_only_mode(...)`.
7. **CSRF protection.** Runs `csrf_middleware` on cookie-authenticated `POST`, `PUT`, `PATCH`, and `DELETE` requests unless `.skip_csrf()` is set or `Authorization: Bearer` is present. Rejects `Sec-Fetch-Site: cross-site`, mismatched `Origin`, and requests carrying neither header.
8. **Telemetry and panic recovery.** Records per-route `p50`/`p95`/`p99` latency histograms, catches handler panics, and records `http_5xx`, `panic`, and `slow_request` incidents in `slabs_incidents` tagged with `source_file`.
9. **Per-slab body limit.** Enforces `SlabDef::max_body_bytes` if set, otherwise `AppConfig::max_body_bytes` (default 4 MiB).

## 4. Slab handler execution

Inside `handle`, every step stays explicit in one file:

1. **Guards on line 1.** Call `require_session`, `require_admin`, `require_auth`, or `require_write_auth` (unless `.public()` is declared), plus `ctx.rate_limit.check(...)` where needed.
2. **Input validation.** Extract `Path`, `SlabQuery`, `SlabForm`, `SlabJson`, or `Multipart` and validate before opening a transaction.
3. **Database work.** Read from `ctx.db.reader()`. For writes or side effects, open `let mut tx = ctx.db.begin().await?;`, run parameterized SQL, enqueue jobs or webhooks inside `tx`, and call `tx.commit().await?;`.
4. **Response.** Return Maud `Markup`, `Json<Output>`, a redirect (`htmx::redirect` or `htmx::flash_redirect`), or a `SlabError`. Render HTML form errors with `form_error_response` or `form_error_retarget` so field messages stay on the page.

## 5. Graceful shutdown

On `SIGTERM` or `SIGINT`, Slabs marks `/health/ready` as `503`, stops accepting new connections, drains active HTTP requests and job workers, runs `PRAGMA wal_checkpoint(TRUNCATE)` on SQLite, and exits with status `0`.
