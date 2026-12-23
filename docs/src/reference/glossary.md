# Glossary

Core Slabs terms.

| Term | Definition |
| --- | --- |
| `AppCtx` | Cheap-to-clone runtime state passed to every HTTP slab (`State<AppCtx>`) and background job (`AppCtx`). Holds `config`, `clock`, `db`, `auth`, `jobs`, `mail`, `storage`, `cache`, `realtime`, `webhooks`, `assets`, `rate_limit`, `audit`, and `incidents`. |
| `AppEnv` | Deployment environment enum (`Development`, `Test`, `Staging`, `Production`) parsed from `SLABS_ENV`. Controls boot validation, `cookie_secure`, and dev-only routes. |
| Basecoat UI | MIT-licensed CSS and minimal JS library providing shadcn visual tokens and component classes for server-rendered HTML. |
| `DbAdapter` | `#[non_exhaustive]` engine enum backing `slabs_db::Db` (`DbAdapter::Sqlite(SqliteAdapter)`), isolating SQLite internals so PostgreSQL and MySQL adapters can plug in later. |
| Discovery (`slabs-build`) | Compile-time scan of `slabs/<feature>/*.rs` and `jobs/*.rs` in `build.rs` generating `$OUT_DIR/discovered_slabs.rs` (`collect_slabs()`, `collect_jobs()`, `collect_schedules()`, and `routes::*`). |
| `__Host-slabs_session` | Session cookie name when `cookie_secure` is `true` (`Path=/`, `Secure`, `HttpOnly`, `SameSite=Lax`, no `Domain`). |
| Housekeeping | Automatic hourly background loop spawned by `SlabsApp::serve` sweeping expired sessions, magic links, cache rows, idempotency keys, old completed jobs, stale incidents, and stale `bug_report` blobs. |
| Idiomorph | HTMX DOM-morphing extension (`hx-swap="morph:innerHTML"`) that patches changed nodes without losing focus or scroll position. |
| Job | Background file at `jobs/<name>.rs` exporting `pub fn job() -> JobDef` (and optional `pub fn schedule() -> ScheduleDef`), stored in `slabs_jobs`. |
| Magic link | Single-use 6-digit numeric sign-in code from `000000` to `999999`, stored as a keyed HMAC bound to `(email, purpose)` in `slabs_magic_links` and consumed via `DELETE ... RETURNING`. Wrong codes are counted on the row, so the lockout (5 per 15 minutes by default, tunable with `MagicLinkOptions`) survives restarts. |
| Manifest | Deterministic JSON summary of registered routes and jobs (`GET /_slabs/manifest` in dev/test, `slabs manifest` on CLI). |
| Outbox | `slabs_mail_outbox` and `slabs_webhook_deliveries` SQLite tables storing emails and signed webhooks for inspection in dev (`GET /_slabs/mail`) and tests. |
| Prefixed ULID | Lowercase 26-character Crockford Base32 ULID prefixed with a short entity tag (such as `usr_01j...`, `job_01j...`, `req_01j...`) from `slabs::id::new(prefix)`. |
| Presence | In-memory online participant tracking per realtime topic via `ctx.realtime.track_presence` and `PresenceGuard`. |
| `Slab` | Self-contained HTTP Transaction Script at `slabs/<feature>/<action>.rs` exporting `pub fn slab() -> SlabDef` with its own types, guards, SQL, response, and co-located tests. |
| `Slabs` (`slabs-framework`) | MIT-licensed full-stack Rust web framework on Axum 0.8, SQLx, SQLite WAL, Maud, HTMX 2, and standalone Tailwind CSS v4 with compile-time discovery and zero Node.js. Separate from Tokio's `slab` crate. |
