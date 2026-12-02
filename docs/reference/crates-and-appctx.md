# Workspace crates and `AppCtx` fields

This reference lists every crate in the Slabs workspace, the public fields of `AppCtx`, and the symbols re-exported by `slabs::prelude::*`.

## Workspace crates

| Crate | Responsibility |
| --- | --- |
| `slabs-framework` (imported as `slabs`) | Top-level facade re-exporting all sub-crates, `prelude::*`, `discover_slabs!()`, `SlabsApp::boot`, `SlabsApp::with_schedules`, `SlabsApp::serve`, and `init_tracing()`. |
| `slabs-build` | Build-script scanner (`slabs_build::discover()`) that scans `slabs/<feature>/*.rs` and `jobs/*.rs` and writes `$OUT_DIR/discovered_slabs.rs`. |
| `slabs-core` | Prefixed ULID generator (`id::new`), URL slugs (`slug::slugify`), fractional list positions (`position::between`), SHA-256 content digests (`fingerprint`), `#[non_exhaustive]` HTTP error enum (`SlabError`, `SlabResult`), secret-redacting `AppConfig`, and manifest types (`AppManifest`, `RouteMeta`, `JobMeta`). |
| `slabs-db` | Split SQLite WAL pools (`Db`), standalone PostgreSQL pool (`PgDb`), `DbEngine`, 9-table system schemas, `QueryBuilder`, `fts5_query`, and `dump_schema_sql`. |
| `slabs-auth` | Argon2id password hashing, `slabs_session` cookies, single-use 6-character magic links, SHA-256 `slb_` Bearer access tokens, HMAC-SHA256 signing, and secret-redacting `Debug`. |
| `slabs-http` | Axum 0.8 router builder (`build_router`), `AppCtx`, `SlabDef`, `JobDef`, `ScheduleDef`, `JobRegistry`, `RateLimiter`, vendored UI assets, and middleware stack. |
| `slabs-html` | Maud `html!` macro re-export, `document(...)` HTML5 shell, safe Markdown renderer (`render_markdown`), `htmx` header and OOB swap helpers, `escape`, and HMAC CSRF helpers (`csrf_token`, `verify_csrf`). |
| `slabs-assets` | Content-hashed in-memory static asset store (`/assets/{hash}/{*path}`) with `stylesheet_urls()` and `behavior_urls()`. |
| `slabs-jobs` | SQLite-backed durable job queue (`Jobs`) with `enqueue_in_tx`, `enqueue_with_options_in_tx`, atomic `claim_next`, exponential backoff, and dead-lettering. |
| `slabs-mail` | Transactional mailer (`Mailer`, `Email`, `SentEmail`) with Resend HTTP API, SMTP (`lettre`), and SQLite `OutboxOnly` transports. |
| `slabs-storage` | Local disk storage (`StorageBackend::Local`) and path-style AWS SigV4 S3 backend (`StorageBackend::S3`) backed by `slabs_blobs`. |
| `slabs-cache` | SQLite TTL key-value cache (`Cache`) supporting string and JSON entries (`set`, `get`, `set_json`, `get_json`, `delete`, `purge_expired`). |
| `slabs-realtime` | In-process `tokio::sync::broadcast` topic hub (`Realtime`) with `sse_stream`, `subscribe`, `publish_html`, `publish_json`, and `publish_text`. |
| `slabs-webhooks` | Outbound HMAC-SHA256 signed webhooks (`Webhooks`) with `register`, `dispatch_in_tx`, `deliver_http`, and loopback SSRF blocking. |
| `slabs-test` | Isolated parallel test runner (`TestApp::boot`) with in-memory SQLite, temporary storage directory, cookie helpers, `drain_jobs`, `run_job_now`, and `sent_emails`. |
| `slabs-cli` | Command-line tool (`slabs`) for app/slab/job creation, formatting, Tailwind builds, database migrations/dumps/prepares, route listing, and live dev. |

## `AppCtx` fields

Every HTTP slab handler receives `State(ctx): State<AppCtx>`, and every background job receives `ctx: AppCtx`. `AppCtx` is cheap to clone (`Arc`-backed handles).

| Field | Type | Purpose |
| --- | --- | --- |
| `ctx.config` | `slabs_core::AppConfig` | Runtime configuration loaded from environment variables or `AppConfig::for_test`. |
| `ctx.db` | `slabs_db::Db` | Split SQLite WAL pools: `reader()` (16 read-only connections), `writer()` / `pool()` (1 writer connection), `begin()` (`BEGIN IMMEDIATE`), `ping()`. |
| `ctx.auth` | `slabs_auth::Auth` | Password hashing, sessions (`require_session`, `require_admin`), magic links (`issue_magic_link`, `consume_magic_link`), Bearer tokens (`issue_access_token`, `require_auth`, `require_write_auth`), HMAC signing. |
| `ctx.jobs` | `slabs_jobs::Jobs` | Durable SQLite job queue: `enqueue_in_tx`, `enqueue_with_options_in_tx`, `enqueue`, `claim_next`, `mark_done`, `mark_failed`. |
| `ctx.mail` | `slabs_mail::Mailer` | Email delivery via Resend, SMTP, or local SQLite outbox: `send`, `list_sent`. |
| `ctx.storage` | `slabs_storage::Storage` | Blob storage on local disk or S3-compatible store: `put`, `get`, `delete`. |
| `ctx.cache` | `slabs_cache::Cache` | SQLite TTL cache: `set`, `get`, `set_json`, `get_json`, `delete`, `purge_expired`. |
| `ctx.realtime` | `slabs_realtime::Realtime` | In-process broadcast hub: `sse_stream`, `subscribe`, `publish_html`, `publish_json`, `publish_text`. |
| `ctx.webhooks` | `slabs_webhooks::Webhooks` | Outbound signed webhooks: `register`, `dispatch_in_tx`, `deliver_http`, `mark_delivered`, `is_loopback_url`. |
| `ctx.assets` | `slabs_assets::Assets` | Content-hashed static assets: `url`, `get`, `stylesheet_urls`, `behavior_urls`. |
| `ctx.rate_limit` | `slabs_http::RateLimiter` | Fixed-window in-memory rate limiter: `check(key, max_requests, window_secs) -> SlabResult<u64>`. |

## `slabs::prelude::*` exports

Import `use slabs::prelude::*;` at the top of slab and job files to bring these items into scope:

- Auth: `Principal`, `Session`, `SESSION_COOKIE_NAME`
- Core: `fingerprint`, `id`, `position`, `slug`, `AppConfig`, `SlabError`, `SlabResult`
- Database: `QueryBuilder`
- HTML and HTMX: `html` (the `slabs_html` module, including `html::document` and `html::render_markdown`), `maud` (the `maud::html!` macro), `htmx`, `Markup`, `PreEscaped`
- HTTP and jobs: `AppCtx`, `JobDef`, `ScheduleDef`, `SlabDef`
- Mail and storage: `Email`, `BlobMeta`

## Core utility helpers and safe Markdown

| Helper | Signature | Behavior |
| --- | --- | --- |
| `slug::slugify` | `fn(&str) -> String` | Converts text into a lowercase, hyphen-separated ASCII slug. Collapses separator runs into one `-`, trims edge hyphens, and returns `"-"` if no ASCII alphanumeric characters remain. |
| `position::between` | `fn(Option<f64>, Option<f64>) -> f64` | Computes an `f64` fractional sort score for O(1) single-row list reordering: `(None, None) -> 1.0`, `(Some(p), None) -> p + 1.0`, `(None, Some(n)) -> n / 2.0` (or `n - 1.0` when `n <= 0.0`), and `(Some(p), Some(n)) -> f64::midpoint(p, n)`. |
| `fingerprint` | `fn(&[&str]) -> String` | Computes a 64-character lowercase SHA-256 hex digest over NUL-separated string parts for content hashes, `If-Match` optimistic concurrency checks, and cache keys. |
| `html::render_markdown` | `fn(&str) -> Markup` | Renders untrusted CommonMark and GitHub-flavored Markdown (tables, strikethrough, task lists) with `pulldown-cmark`. Drops raw HTML blocks and inline HTML tags so untrusted authors cannot inject `<script>`, `on*`, `hx-*`, or `x-init` attributes, and rewrites unsafe URL schemes (`javascript:`, `vbscript:`, `data:`) to `"#"`. |

## `#[non_exhaustive]` `SlabError` and secret-redacting `Debug`

- **`#[non_exhaustive]` on `SlabError`:** `SlabError` carries `#[non_exhaustive]` so adding future HTTP error variants does not break downstream `match` expressions. Include a wildcard arm (`_ => ...`) whenever matching on `SlabError` outside `slabs-core`.
- **Secret-redacting `Debug`:** Custom `fmt::Debug` implementations on `AppConfig`, `Auth`, `MailTransport`, and `S3Config` replace sensitive fields (`secret_key`, Resend `api_key`, SMTP connection URLs, and S3 `secret_access_key`) with `"<redacted>"` so tracing spans and `{:?}` logs never expose credentials.

## `SlabDef` and `JobDef` constructors

### `SlabDef`

- `SlabDef::get(path, handler)`
- `SlabDef::post(path, handler)`
- `SlabDef::put(path, handler)`
- `SlabDef::patch(path, handler)`
- `SlabDef::delete(path, handler)`
- Builder methods: `.name("feature.action")`, `.feature("feature")`, `.summary("...")`

Paths use Axum 0.8 syntax (`{id}`, `{*path}`). Multiple slabs may register different HTTP verbs on the same path; `build_router` merges them into one `MethodRouter`.

### `JobDef` and `ScheduleDef`

- `JobDef::new(name, handler)` where `handler` has signature `async fn run(ctx: AppCtx, payload: serde_json::Value) -> SlabResult<()>`
- Builder methods: `.queue("default")`, `.max_attempts(5)`, `.summary("...")`
- `ScheduleDef::every(Duration, job_name, payload)` attached via `SlabsApp::with_schedules(vec![...])`
