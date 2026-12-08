# Request lifecycle

Understanding how an HTTP request moves through a Slabs binary explains why endpoints stay isolated and where framework protections run.

## 1. Compile-time discovery in `build.rs`

Before your application compiles, `build.rs` invokes `slabs_build::discover()`. It scans `slabs/<feature>/<action>.rs` and `jobs/<name>.rs`, skips any file whose stem starts with `_` or equals `mod`, and generates `$OUT_DIR/discovered_slabs.rs`.

Inside `src/lib.rs`, `slabs::discover_slabs!();` expands that generated file into three functions:

- `collect_slabs() -> Vec<SlabDef>`
- `collect_jobs() -> Vec<JobDef>`
- `collect_schedules() -> Vec<ScheduleDef>`

Adding a new endpoint or background job never modifies `src/lib.rs` or a central router file.

## 2. Boot sequence and `AppCtx`

When `src/main.rs` calls `your_app::boot(config).await?`, Slabs executes these steps in order:

1. Calls `config.validate()` to enforce `SLABS_ENV`, `SLABS_SECRET_KEY`, `SLABS_PREVIOUS_SECRET_KEYS`, and unknown `SLABS_*` checks.
2. Connects the split SQLite WAL pools (`Db::connect`): one serialized writer pool (`max_connections = 1`) and a concurrent 16-connection read-only pool (`reader()`).
3. Runs framework system table migrations (the 12 `slabs_*` tables) followed by your application SQL migrations from `migrations/`.
4. Scans `SLABS_ASSETS_DIR` with `Assets::from_dir` and computes SHA-256 content hashes for every static file. Reads `SLABS_PUBLIC_DIR` (default `./public`) for replacement static error pages.
5. Builds the shared, cheaply cloneable `AppCtx` holding `db`, `auth`, `jobs`, `mail`, `storage`, `cache`, `realtime`, `webhooks`, `rate_limit`, `assets`, `audit`, `incidents`, and `config`.
6. Registers all discovered `SlabDef` routes and mounts built-in endpoints (`/health`, `/health/live`, `/health/ready`, `/_slabs/health`, `/_slabs/vendor/*`, `/assets/*`, `/_slabs/metrics`, `/_slabs/incidents*`, and `/_slabs/manifest`, `/_slabs/openapi.json`, and `/_slabs/mail` in dev and test).

When `src/main.rs` calls `app.serve().await?`, `SlabsApp::serve()` binds the TCP listener and spawns the background job workers, recurring schedules, and hourly housekeeping loop.

## 3. Middleware order on every HTTP request

Every incoming HTTP request passes through a fixed middleware stack in `slabs-http`, from outermost to innermost:

1. **Request ID and tracing.** Sanitizes incoming `X-Request-Id` headers, generates a ULID request ID when absent, attaches it to the structured `tracing` span, and propagates `X-Request-Id` onto the response.
2. **CORS (opt-in).** Applies cross-origin headers only when `SLABS_CORS_ORIGINS` (or `with_cors_origins`) is configured.
3. **Security headers.** Sets `Strict-Transport-Security` when `cookie_secure` is `true`, plus `Permissions-Policy: camera=(), microphone=(), geolocation=()`, `Referrer-Policy: strict-origin-when-cross-origin`, `X-Frame-Options: SAMEORIGIN`, and `X-Content-Type-Options: nosniff`.
4. **Compression.** Runs `CompressionLayer` for gzip and brotli response compression.
5. **Static error pages.** When the request `Accept` header prefers `text/html` over JSON (excluding non-boosted HTMX fragment requests), replaces an empty, plain-text, or JSON 4xx/5xx body with a self-contained HTML page (`HEAD` returns headers with an empty body). Built-in pages are embedded in the binary. A file at `public/{status}.html` (or `SLABS_PUBLIC_DIR`) replaces that status, and `public/500.html` also covers other 5xx codes that have no file of their own; in `development`, overrides are read from disk on error so edits show up without restarting. Responses that are already `text/html` — including `form_error_response` — stay as the slab rendered them. Clients that send `Accept: application/json`, or no `Accept` header, keep the JSON `SlabError` body.
6. **Read-only mode (opt-in).** When enabled via `SlabsApp::with_read_only_mode` or `ctx.set_read_only_mode(...)`, blocks non-allowlisted mutation requests with `403 Forbidden` inside the static error-page, security-header, and tracing stack.
7. **Fetch Metadata and Origin CSRF protection.** Runs `csrf_middleware` on cookie-authenticated `POST`, `PUT`, `PATCH`, and `DELETE` requests when `csrf_enforce` is `true`, unless the slab called `.skip_csrf()` or the request carries `Authorization: Bearer`. It rejects `Sec-Fetch-Site: cross-site`, an `Origin` that does not match `Host` or `SLABS_CORS_ORIGINS`, and requests that send neither `Sec-Fetch-Site` nor `Origin`.
8. **Telemetry and panic recovery.** Runs `metrics_middleware` to measure request latency, record per-route `p50`/`p95`/`p99` histograms, catch handler panics, and record `http_5xx`, `panic`, or `slow_request` entries into `slabs_incidents` with the owning `source_file`.
9. **Per-slab body limit.** Enforces `SlabDef::max_body_bytes` if set on the slab, or falls back to `AppConfig::max_body_bytes` (default 4 MiB).

## 4. Slab handler execution

Inside your slab's `handle` function, every concern is explicit and visible in one file:

1. **Line-1 guard:** Call `ctx.auth.require_session(&jar).await?`, `require_admin`, `require_auth`, or `require_write_auth` (unless `slab()` declared `.public()`), plus `ctx.rate_limit.check(...)` on sensitive routes.
2. **Input validation:** Extract `Path`, `Query`, `Form`, `Json`, or `Multipart` and validate fields before touching SQLite.
3. **Database work:** Run read-only queries against `ctx.db.reader()`. For writes or side effects, open `let mut tx = ctx.db.begin().await?;`, run parameterized `sqlx::query*` statements, enqueue jobs with `ctx.jobs.enqueue_in_tx(&mut tx, ...)` or webhooks with `ctx.webhooks.dispatch_in_tx(&mut tx, ...)`, and call `tx.commit().await?;`.
4. **Response conversion:** Return a `Markup` page, an HTMX HTML fragment, `Json<Output>`, a redirect (`htmx::redirect` or `htmx::flash_redirect`), or a `SlabError`. `SlabError` implements `IntoResponse` and maps validation errors (`422`), unauthorized (`401`), forbidden (`403`), not found (`404`), conflict (`409`), rate limit (`429`), and internal errors (`500`) automatically. A browser that asks for HTML receives the static error page (with `X-Robots-Tag: noindex, nofollow`) instead of that JSON, unless the slab already returned `text/html`. Render form errors with `form_error_response` or `form_error_retarget` so the field messages stay on the page.

## 5. Graceful shutdown

On `SIGTERM` or `SIGINT`, Slabs stops accepting new connections, drains active HTTP requests and background job workers, runs `PRAGMA wal_checkpoint(TRUNCATE)` on SQLite so the WAL file flushes cleanly, and exits with status `0`.
