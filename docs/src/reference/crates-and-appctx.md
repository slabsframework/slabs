# Workspace crates and `AppCtx` fields

This reference lists all 16 crates in the Slabs `v0.21.1` workspace, every field on `AppCtx`, and every symbol exported by `slabs::prelude::*`.

## Rustdoc API reference

Browse the full type signatures, traits, modules, and compiled doctests on [docs.rs/slabs-framework](https://docs.rs/slabs-framework/latest/slabs/). To open API documentation locally matching your exact `Cargo.lock`, run:

```bash
cargo doc --open
```

## Workspace crates

| Crate | API docs | Responsibility |
| --- | --- | --- |
| `slabs-framework` (imported as `slabs`) | [docs.rs](https://docs.rs/slabs-framework/latest/slabs/) | Top-level facade re-exporting all sub-crates, `prelude::*`, `discover_slabs!()`, `SlabsApp::boot`, `SlabsApp::with_schedules`, `SlabsApp::with_read_only_mode`, `SlabsApp::serve`, and `init_tracing()`. |
| `slabs-build` | [docs.rs](https://docs.rs/slabs-build/latest/slabs_build/) | Build-script scanner (`slabs_build::discover()`) that scans `slabs/<feature>/*.rs`, `_`-prefixed helper modules (`slabs/_layout.rs`, `slabs/<feature>/_helpers.rs`), and `jobs/*.rs`, writing `$OUT_DIR/discovered_slabs.rs` (`collect_slabs()`, `collect_jobs()`, `collect_schedules()`, and compile-time typed `routes::<feature>::<action>(...)` reverse URL builders). |
| `slabs-core` | [docs.rs](https://docs.rs/slabs-core/latest/slabs_core/) | Prefixed ULIDs (`id::new`), URL slugs (`slug::slugify`), fractional list positions (`position::between`), SHA-256 digests (`fingerprint`), segment-aware secret redaction (`redact::{is_sensitive_key, redact_uri_str, redact_json, redact_text}`), injectable UTC `Clock` returning `time::OffsetDateTime` (`system`, `fixed`, `now`, `now_rfc3339`, `advance`, `set`, `reset`), the stored timestamp format (`format_rfc3339`), a `time` crate re-export, multi-field validator (`Validate`, with `password_len` for untrimmed password lengths), `MAX_PASSWORD_BYTES`, `#[non_exhaustive]` `SlabError` and `SlabResult`, `AppEnv`, typed `AppConfig::with_*` builders, fail-closed `AppConfig::validate()`, unknown `SLABS_*` detection, and OpenAPI types (`AppManifest`, `AppManifest::to_openapi_3_1`, `RouteMeta`, `JobMeta`). |
| `slabs-db` | [docs.rs](https://docs.rs/slabs-db/latest/slabs_db/) | Database facade (`Db`), SQLite WAL adapter (`SqliteAdapter`) with dedicated background WAL checkpointer (`WalCheckpointStats`, `spawn_wal_checkpointer_with_shutdown`), `#[non_exhaustive]` `DbAdapter` seam (`Db::adapter`, `Db::engine`) designed for future PostgreSQL, MySQL, and other SQL adapters, `DbEngine`, 12-table SQLite system schema (`SYSTEM_SCHEMA_SQL`, including `slabs_incidents` and `slabs_access_tokens.scope`), `Incidents` store (with single-line error message sanitization), `Db::validate_sql`, `Db::explain_query_plan`, `QueryBuilder`, `fts5_query`, cursor pagination (`Pagination`, `CursorPage`), transactional audit logging (`AuditLog`, `AuditEntry`), `execute_sql_file`, `dump_schema_sql` (domain-only DDL), and `dump_full_schema_sql` (full DDL including `slabs_*` system tables). |
| `slabs-auth` | [docs.rs](https://docs.rs/slabs-auth/latest/slabs_auth/) | Async Argon2id password hashing (`hash_password`, `verify_password`, `verify_password_constant_time`), `__Host-slabs_session` and `slabs_session` cookies, email/purpose-bound 6-character magic links that always contain a digit, with lockout and key rotation, scoped & transactional SHA-256 `slb_` Bearer access tokens (`issue_access_token`, `issue_access_token_in_tx`, `IssueAccessTokenOptions`, `AccessTokenRecord`, `list_access_tokens`, `get_access_token`, `rename_access_token_in_tx`, `revoke_access_token_in_tx`, `revoke_access_tokens_for_scope_in_tx`, `revoke_user_access_tokens_for_scope_in_tx`, `count_active_access_tokens`, `Auth::scoped` / `ScopedAuth`), credential revocation inside a transaction (`revoke_sessions_for_user_in_tx`, `revoke_access_tokens_for_user_in_tx`, `revoke_all_for_user_in_tx`, `revoke_magic_links_in_tx`), expiring signed tokens (`sign_token`, `verify_token`), signed URLs (`sign_url`, `sign_absolute_url`, `verify_signed_url`, `verify_signed_uri`), signed cookies (`sign_cookie`, `verify_cookie`, `clear_cookie`), purpose-bound AES-256-GCM encryption (`encrypt_str`, `decrypt_str`), key rotation (`SLABS_PREVIOUS_SECRET_KEYS`), `Auth::for_signing`, and secret-redacting `Debug`. |
| `slabs-http` | [docs.rs](https://docs.rs/slabs-http/latest/slabs_http/) | Axum 0.8 router builder (`build_router`), `AppCtx` (including `scoped()`, `ScopedCtx`, `http_client()`, `public_base_url()`, `public_url()`, `has_pinned_public_url()`, `cache_control_for_public_urls()`, `run_housekeeping_once`, `spawn_housekeeping_with_shutdown`, and `HousekeepingReport`), `SlabDef` (with `public`, `input_schema`, `output_schema`, `skip_csrf`, and per-route `max_body_bytes`), `SlabJson`, `SlabForm`, `SlabQuery`, `HtmlOrJson`, `wants_json`, `ReadOnlyMode`, `read_only_middleware`, `Sitemap`, `SitemapUrl`, `JobDef`, `ScheduleDef`, `JobRegistry`, `RateLimiter`, `client_ip`, Fetch Metadata and Origin CSRF middleware, `/health/live`, `/health/ready`, `/_slabs/metrics`, the four Bearer-protected `/_slabs/incidents*` endpoints, dev-only `/_slabs/manifest`, `/_slabs/openapi.json`, and `/_slabs/mail`, vendored UI assets (with automatic system light/dark Basecoat CSS), static HTML error pages (`X-Robots-Tag: noindex, nofollow`), and Tower middleware stack. |
| `slabs-html` | [docs.rs](https://docs.rs/slabs-html/latest/slabs_html/) | Maud `html!` macro re-export, typed `Page` builder (`Page::new` and zero-vendor `Page::bare` with granular `.with_basecoat`/`.with_htmx`/`.with_sse`/`.with_idiomorph`/`.with_alpine`/`.with_service_worker`/`.with_manifest` toggles, `.canonical(url)` automatically suppressed on `NoIndex`/`NoIndexNoFollow`, `.robots(Robots::Index)`, `.icon(url)` and `.apple_touch_icon(url)` for app icons, and `.head(markup)` for Open Graph and other `<head>` tags), `Robots` (`Index`, `NoIndex`, `NoIndexNoFollow`), `Theme` (`System` default, `Light`, `Dark`), `document(...)` HTML5 shell with PWA metadata, `htmx-config` 422 swap handling, and service-worker registration, responsive `email_layout(title, body)`, `field_error`, `error_summary`, safe `render_markdown`, safe `json_script` and `json_ld`, `htmx` helpers (with relative-path guard on `htmx::redirect` and header-aware `htmx::flash_redirect`, plus `htmx::action_token_headers`), `safe_return_path`, `redirect_external` (with `X-Robots-Tag: noindex, nofollow`), signed flash cookies (`Flash`, `FlashKind`, `flash_banner`), `escape`, and HMAC action-token helpers (`ACTION_TOKEN_HEADER`, `action_token`, `verify_action_token`, `verify_action_token_header`). |
| `slabs-assets` | [docs.rs](https://docs.rs/slabs-assets/latest/slabs_assets/) | Content-hashed in-memory static asset store (`/assets/{hash}/{*path}`) with `stylesheet_urls()` and `behavior_urls()`. |
| `slabs-jobs` | [docs.rs](https://docs.rs/slabs-jobs/latest/slabs_jobs/) | SQLite-backed durable job queue (`Jobs`) with `enqueue_in_tx`, `enqueue_with_options_in_tx`, atomic `claim_next`, Stateright-verified attempt-fenced lease transitions (`mark_done_attempt`, `mark_dead_attempt`, `mark_failed`), stale lease reclamation, exponential backoff, dead-lettering, and `purge_completed`. |
| `slabs-mail` | [docs.rs](https://docs.rs/slabs-mail/latest/slabs_mail/) | Transactional mailer (`Mailer`, `Email`, `SentEmail`) with Resend HTTP API, SMTP (`lettre` 0.11.26 or later), SQLite `OutboxOnly` transports, optional hourly/daily/per-scope spend quotas (`with_quotas`, `check_quota`, `send_with_quota`), and outbox retention (`purge_older_than`). |
| `slabs-storage` | [docs.rs](https://docs.rs/slabs-storage/latest/slabs_storage/) | Local disk storage (`StorageBackend::Local`), path-style AWS SigV4 S3 backend (`StorageBackend::S3`) backed by `slabs_blobs`, streaming blob I/O (`put_stream`, `put_scoped_stream`, `get_stream`, `get_scoped_stream`, `delete_scoped`), per-scope usage and retention (`scope_usage_bytes`, `purge_scoped_older_than`), scope-bound `Storage::scoped` (`ScopedStorage`), hardened `BlobMeta::into_safe_response` and `BlobMeta::into_safe_stream_response`, and optional image resizing (`features = ["images"]`, `Storage::put_resized_image`, `Storage::put_resized_image_scoped`). |
| `slabs-cache` | [docs.rs](https://docs.rs/slabs-cache/latest/slabs_cache/) | SQLite TTL key-value cache (`Cache`) supporting string and JSON entries (`set`, `get`, `set_json`, `get_json`, `delete`, `purge_expired`) and collision-free scope views (`Cache::scoped`, `ScopedCache::clear_scope`). |
| `slabs-realtime` | [docs.rs](https://docs.rs/slabs-realtime/latest/slabs_realtime/) | In-process `tokio::sync::broadcast` topic hub (`Realtime`) with bounded SSE/WebSocket connection slots (`ConnectionGuard`, `acquire_sse_slot`, `acquire_ws_slot`, `sse_stream_guarded`), managed zero-spawn WebSocket streams (`ws_stream`, `WsStream::with_guard`, `WsStream::max_messages_per_window`, `WsPeer`, `format_ws_envelope`), `subscribe`, `publish_html`, `publish_json`, `publish_text`, online presence (`track_presence`, `list_presence`, `PresenceGuard`, `PresenceEntry`), scope-bound `Realtime::scoped` (`ScopedRealtime`), and `validate_ws_origin`. |
| `slabs-webhooks` | [docs.rs](https://docs.rs/slabs-webhooks/latest/slabs_webhooks/) | Outbound HMAC-SHA256 signed webhooks (`Webhooks`) with `register`, `register_with_options` (`RegisterWebhookOptions` with atomic per-scope caps and action allowlists), `list_for_scope`, `dispatch_in_tx`, `delete`, `delete_in_tx`, `delete_for_scope_in_tx`, `purge_deliveries_older_than`, `deliver_http` (with SSRF-safe DNS resolver blocking non-global IPv4/IPv6 addresses at connect time, and automatic disabling after `SLABS_WEBHOOK_DISABLE_AFTER_FAILURES` consecutive failed attempts), `reactivate`, scope-bound `Webhooks::scoped` (`ScopedWebhooks`), and inbound verification (`verify_incoming_hmac_sha256`, `verify_timestamp_window`, `claim_idempotency_in_tx`, `purge_expired_idempotency_keys`). |
| `slabs-test` | [docs.rs](https://docs.rs/slabs-test/latest/slabs_test/) | Isolated parallel test runner (`TestApp::boot` and `TestApp::boot_with_config`) with in-memory SQLite, temporary storage directory, same-origin `Sec-Fetch-Site` on every request unless the test sets `Sec-Fetch-Site` or `Origin` (`TestApp::request_raw` sends neither), stateful cookie/header `TestApp::client()` (`TestClient`), `post_form` / `post_form_with_cookie` / `post_plain_form` / `post_plain_form_with_cookie`, `acting_as` / `acting_as_bearer`, `TestResponse::cookie` / `cookie_value` / `cookies`, chainable `TestResponse::assert_*` helpers, `advance_time`, `eventually`, `redact_dynamic`, `drain_jobs`, `run_job_now`, `enqueued_jobs`, `audit_entries`, `sent_emails` (newest-first), and `last_sent_email`. |
| `slabs-cli` | [crates.io](https://crates.io/crates/slabs-cli) | Command-line tool (`slabs`) for app/slab/bug-report/job/timestamped-migration creation (including `--css plain`, strict `[lints.clippy]`, and `clippy.toml` guardrails), `slabs verify init` / `slabs verify ui` (Bombadil UI property testing), `slabs skills sync`, `slabs docs`, `slabs doctor`, `slabs deploy init --target <kamal\|fly\|vps>`, `slabs incidents`, `slabs check` (with architectural isolation checks, SQLite pool/transaction checks, `missing-auth-guard`, `possible-idor`, opt-in `[package.metadata.slabs.tenancy]` `unscoped-tenant-query` checks, automatic offline `[sql]` schema and `?`/`.bind(...)` count checks, `--explain`, `--strict-explain`, and prescriptive `Run: slabs docs read <topic>` diagnostics), `slabs manifest --diff --fail-on-auth-downgrade`, `slabs dev --ephemeral`, `slabs fmt`, Tailwind builds, SQLite database tasks, and route listing. |

## `AppCtx` fields

Every HTTP slab handler receives `State(ctx): State<AppCtx>`, and every background job receives `ctx: AppCtx`. `AppCtx` is cheap to clone because every field wraps an `Arc`.

| Field | Type | Purpose |
| --- | --- | --- |
| `ctx.config` | `slabs_core::AppConfig` | Runtime configuration loaded from `SLABS_*` and `DATABASE_URL` or `AppConfig::for_test`. |
| `ctx.clock` | `slabs_core::Clock` | Injectable UTC clock shared across `Auth`, `Cache`, and `Jobs` (`now()`, `now_rfc3339()`, `advance()` in tests). |
| `ctx.db` | `slabs_db::Db` | SQLite WAL facade backed by `#[non_exhaustive] DbAdapter::Sqlite(SqliteAdapter)` (`adapter()`, `engine()`, `reader()` with 16 read-only connections, `writer()` with 1 writer connection, `begin()` running `BEGIN IMMEDIATE`, `spawn_wal_checkpointer_with_shutdown()`, `validate_sql()`, `explain_query_plan()`, `ping()`, `checkpoint_and_close()`), keeping a clean plug-in seam for future PostgreSQL, MySQL, and other adapters. |
| `ctx.auth` | `slabs_auth::Auth` | Async Argon2id (`hash_password`, `verify_password`, `verify_password_constant_time`), sessions (`require_session`, `require_admin`, `cleanup_expired_sessions`), magic links (`issue_magic_link`, `consume_magic_link`, `cleanup_expired_magic_links`), scoped & transactional Bearer tokens (`issue_access_token`, `issue_access_token_in_tx`, `list_access_tokens`, `get_access_token`, `rename_access_token_in_tx`, `revoke_access_token_in_tx`, `scoped`, `require_auth`, `require_write_auth`), expiring tokens (`sign_token`, `verify_token`), signed URLs (`sign_url`, `sign_absolute_url`, `verify_signed_url`, `verify_signed_uri`), signed cookies (`sign_cookie`, `verify_cookie`), AES-256-GCM encryption (`encrypt_str`, `decrypt_str`), and HMAC signing. |
| `ctx.jobs` | `slabs_jobs::Jobs` | Durable SQLite job queue (`enqueue_in_tx`, `enqueue_with_options_in_tx`, `enqueue`, `enqueue_unless_active`, `claim_next`, `claim_next_matching`, `mark_done_attempt`, `mark_dead_attempt`, `mark_failed`, `reclaim_stale_jobs`, `purge_completed`). |
| `ctx.mail` | `slabs_mail::Mailer` | Email delivery via Resend, SMTP, or SQLite outbox (`send`, `send_with_quota`, `check_quota`, `list_sent`, `purge_older_than`). |
| `ctx.storage` | `slabs_storage::Storage` | Blob storage on local disk or S3-compatible store (`put`, `put_scoped`, `put_stream`, `put_scoped_stream`, `get`, `get_scoped`, `get_stream`, `get_scoped_stream`, `delete`, `delete_scoped`, `scope_usage_bytes`, `purge_scoped_older_than`, plus `put_resized_image` when `features = ["images"]` is enabled). |
| `ctx.cache` | `slabs_cache::Cache` | SQLite TTL cache (`set`, `get`, `set_json`, `get_json`, `delete`, `purge_expired`). |
| `ctx.realtime` | `slabs_realtime::Realtime` | In-process broadcast and presence hub (`sse_stream`, `sse_stream_guarded`, `acquire_sse_slot`, `acquire_ws_slot`, `ws_stream`, `subscribe`, `publish_html`, `publish_json`, `publish_text`, `track_presence`, `list_presence`). |
| `ctx.webhooks` | `slabs_webhooks::Webhooks` | Outbound signed webhooks with DNS-level SSRF blocking and inbound verification (`register`, `register_with_options`, `delete`, `delete_in_tx`, `dispatch_in_tx`, `deliver_http`, `reactivate`, `mark_delivered`, `purge_deliveries_older_than`, `verify_incoming_hmac_sha256`, `verify_timestamp_window`, `claim_idempotency_in_tx`). |
| `ctx.assets` | `slabs_assets::Assets` | Content-hashed static assets (`url`, `get`, `stylesheet_urls`, `behavior_urls`). |
| `ctx.rate_limit` | `slabs_http::RateLimiter` | Namespaced, clock-aware fixed-window in-memory rate limiter (`check`, `check_cost`, `check_in`, `check_cost_in`). |
| `ctx.audit` | `slabs_db::AuditLog` | Transactional audit log backed by `slabs_audit_log` (`record_in_tx`, `list_for_target`, `list_recent`, `purge_older_than`). |
| `ctx.incidents` | `slabs_db::Incidents` | Active failures inbox backed by `slabs_incidents` (`open`, `resolved`, `reopened`) with deterministic fingerprinting, single-line message sanitization, stale auto-close, and signed `slabs.incident.v1` webhooks. |

`AppCtx` also provides `scoped(&self, scope: impl Into<String>) -> ScopedCtx` (a mechanism-agnostic namespace handle for `auth`, `cache`, `realtime`, `webhooks`, and `storage`), `http_client(&self) -> &reqwest::Client` (a lazily initialized SSRF-hardened outbound HTTP client blocking non-global IPs and redirects), `public_base_url(&self, headers: Option<&HeaderMap>) -> String` and `public_url(&self, headers: Option<&HeaderMap>, path_or_url: &str) -> String` (resolving `SLABS_PUBLIC_URL`, request `Host`/`X-Forwarded-Host`, or loopback `bind_addr` fallback for clickable links), `has_pinned_public_url(&self) -> bool` (whether a valid `SLABS_PUBLIC_URL` fixes that origin), `cache_control_for_public_urls(&self, max_age: Duration) -> HeaderValue` (`public, max-age=<secs>` when the origin is pinned and `no-store` otherwise, for responses that embed absolute URLs), `run_housekeeping_once(&self) -> HousekeepingReport`, and `spawn_housekeeping_with_shutdown(&self, shutdown: &watch::Receiver<bool>) -> JoinHandle<()>`, which `SlabsApp::serve` spawns automatically to sweep expired system rows every hour.

## `slabs::prelude::*` exports

Import `use slabs::prelude::*;` at the top of slab and job files to bring these items into scope:

- Auth (`slabs_auth`): `Principal`, `Session`, `SESSION_COOKIE_NAME`
- Core (`slabs_core`): `fingerprint`, `format_rfc3339`, `id`, `position`, `redact`, `slug`, `AppConfig`, `AppEnv`, `Clock`, `SlabError`, `SlabResult`, `Validate`
- Database (`slabs_db`): `AuditEntry`, `AuditLog`, `CursorPage`, `IncidentInput`, `IncidentOutcome`, `IncidentRecord`, `Incidents`, `Pagination`, `QueryBuilder`
- HTML and HTMX (`slabs_html`): `html` (the `slabs_html` module, including `html::document`, `html::flash_banner`, and `html::render_markdown`), `email_layout`, `error_summary`, `field_error`, `maud` (the `maud::html!` macro), `htmx`, `json_script`, `redirect_external`, `safe_return_path`, `Flash`, `FlashKind`, `Markup`, `Page`, `Robots`, `Theme`
- HTTP and jobs (`slabs_http`): `client_ip`, `wants_json`, `AppCtx`, `ClientIp`, `HtmlOrJson`, `JobDef`, `ScheduleDef`, `ScopedCtx`, `SlabDef`, `SlabForm`, `SlabJson`, `SlabQuery`
- Mail, storage, and webhooks (`slabs_mail`, `slabs_storage`, `slabs_webhooks`): `Email`, `BlobMeta`, `RegisterWebhookOptions`
- Realtime (`slabs_realtime`): `format_ws_envelope`, `validate_ws_origin`, `ConnectionGuard`, `PresenceEntry`, `PresenceGuard`, `WsPeer`, `WsStream`

Niche helpers such as `ReadOnlyMode`, `Sitemap`, `SitemapUrl`, `json_ld`, and `http::client_ip_with_header` are re-exported at top-level `slabs::*` rather than in `slabs::prelude::*`. `PreEscaped` is omitted from `slabs::prelude::*` on purpose so accidental raw HTML injection is harder to write. Import `slabs::html::PreEscaped` explicitly only when inserting trusted or sanitized markup.

## Core helpers and safe rendering

| Helper | Signature | Behavior |
| --- | --- | --- |
| `slug::slugify` | `fn(&str) -> String` | Converts text into a lowercase, hyphen-separated ASCII slug. Collapses separator runs into one `-`, trims edge hyphens, and returns `"-"` if no ASCII alphanumeric characters remain. |
| `position::between` | `fn(Option<f64>, Option<f64>) -> f64` | Computes an `f64` fractional sort score for O(1) single-row list reordering. |
| `fingerprint` | `fn(&[&str]) -> String` | Computes a 64-character lowercase SHA-256 hex digest over 64-bit little-endian length-prefixed string parts for content hashes, `If-Match` concurrency checks, and cache keys. |
| `html::render_markdown` | `fn(&str) -> Markup` | Renders untrusted CommonMark and GitHub-flavored Markdown with `pulldown-cmark`. Drops raw HTML blocks and inline tags, and rewrites unsafe URL schemes (`javascript:`, `vbscript:`, `data:`) to `"#"`. |
| `json_script` | `fn<T: Serialize>(&str, &T) -> SlabResult<Markup>` | Embeds JSON inside `<script type="application/json" id="...">` with `<`, `>`, `&`, U+2028, and U+2029 escaped. |
| `json_ld` | `fn<T: Serialize>(&T) -> SlabResult<Markup>` | Embeds schema.org JSON-LD inside `<script type="application/ld+json">` with the same escaping as `json_script`. Pass the result to `Page::head`. |
| `BlobMeta::into_safe_response` | `fn(&self, impl Into<Bytes>, bool) -> Response` | Serves buffered blob bytes with `X-Content-Type-Options: nosniff`, `Content-Security-Policy: default-src 'none'; sandbox`, and safe `Content-Disposition` (`attachment` for active types like SVG or HTML). |
| `BlobMeta::into_safe_stream_response` | `fn(&self, Body, bool) -> Response` | Serves a streaming `axum::body::Body` (from `Storage::get_stream` or `get_scoped_stream`) with `Content-Type`, safe `Content-Disposition`, `X-Content-Type-Options: nosniff`, `Content-Security-Policy: default-src 'none'; sandbox`, and `Content-Length`. |
| `client_ip` / `client_ip_with_header` | `fn(&HeaderMap, Option<SocketAddr>, bool, Option<&str>) -> String` | Returns the peer IP when `trust_proxy` is `false`. When `trust_proxy` is `true`, reads only `trusted_header` if configured, or the rightmost valid IP in `X-Forwarded-For` while ignoring unpinned edge headers such as `Fly-Client-IP` and `CF-Connecting-IP`. |

## `#[non_exhaustive]` `SlabError` and secret-redacting `Debug`

`SlabError` carries `#[non_exhaustive]` so new HTTP error variants never break downstream `match` expressions. Include a wildcard arm (`_ => ...`) whenever matching on `SlabError` outside `slabs-core`.

Custom `fmt::Debug` implementations on `AppConfig`, `Auth`, `MailTransport`, `S3Config`, and `WebhookRecord` redact sensitive values (`secret_key`, `metrics_token`, database passwords, Resend `api_key`, SMTP URLs, S3 `secret_access_key`, and `signing_secret`) so tracing spans and `{:?}` logs never leak credentials.

## Optional Cargo features

Enable image decoding and thumbnail resizing by turning on the `images` feature on `slabs-framework` (forwarding to `slabs-storage/images`):

```toml
[dependencies]
slabs = { package = "slabs-framework", version = "0.14", features = ["images"] }
```

With `images` enabled, `ctx.storage.put_resized_image(filename, data, max_width, max_height)` decodes uploaded bytes on a blocking worker thread, scales the image to fit within `max_width` by `max_height` while keeping aspect ratio, re-encodes as PNG, normalizes the filename extension to `.png`, and saves it through `Storage::put`.

## `SlabDef`, `JobDef`, and OpenAPI 3.1 export

### `SlabDef`

- `SlabDef::get(path, handler)`
- `SlabDef::post(path, handler)`
- `SlabDef::put(path, handler)`
- `SlabDef::patch(path, handler)`
- `SlabDef::delete(path, handler)`
- Builder methods: `.name("feature.action")`, `.feature("feature")`, `.summary("...")`, `.public()`, `.input_schema(serde_json::Value)`, `.output_schema(serde_json::Value)`, `.skip_csrf()`, `.max_body_bytes(usize)`

`.max_body_bytes(limit)` overrides `SLABS_MAX_BODY_BYTES` for that individual slab by layering both Axum's `DefaultBodyLimit` and Tower's `RequestBodyLimitLayer` with `limit`, allowing upload slabs to accept larger payloads (or stricter JSON endpoints to enforce tighter caps) without changing the global default.

Paths use Axum 0.8 syntax (`{id}`, `{*path}`). Multiple slabs may register different HTTP verbs on the same path, and `build_router` merges them into one `MethodRouter`.

Attaching JSON Schemas with `.input_schema(...)` and `.output_schema(...)` enriches the OpenAPI 3.1.0 document returned by `AppManifest::to_openapi_3_1()` and mounted at `GET /_slabs/openapi.json` in `development` and `test`:

```rust
use serde_json::json;

pub fn slab() -> SlabDef {
    SlabDef::post("/api/orders", handle)
        .name("orders.place_order")
        .summary("Create an order")
        .input_schema(json!({
            "type": "object",
            "required": ["sku", "quantity"],
            "properties": {
                "sku": { "type": "string" },
                "quantity": { "type": "integer", "minimum": 1 }
            }
        }))
        .output_schema(json!({
            "type": "object",
            "properties": {
                "order_id": { "type": "string" }
            }
        }))
}
```

### `JobDef` and `ScheduleDef`

- `JobDef::new(name, handler)` where `handler` has signature `async fn run(ctx: AppCtx, payload: serde_json::Value) -> SlabResult<()>`
- Builder methods: `.queue("default")`, `.max_attempts(5)`, `.summary("...")`
- `ScheduleDef::every(Duration, job_name, payload)` exported directly from `jobs/<name>.rs` as `pub fn schedule() -> ScheduleDef` and auto-discovered into `collect_schedules()` by `slabs-build`, then attached once in `src/lib.rs` via `app.with_schedules(collect_schedules())`. Add `.skip_if_running()` to skip ticks while an earlier run is still pending, running, or waiting to retry
