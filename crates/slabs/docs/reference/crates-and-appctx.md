# Workspace crates and `AppCtx` fields

Reference for all 16 crates in Slabs `v0.21.5`, every field on `AppCtx`, and every export in `slabs::prelude::*`.

## Rustdoc API reference

Browse full signatures and doctests on [docs.rs/slabs-framework](https://docs.rs/slabs-framework/latest/slabs/), or open local docs matching your `Cargo.lock` with `cargo doc --open`.

## Workspace crates

| Crate | API docs | Responsibility |
| --- | --- | --- |
| `slabs-framework` (`slabs`) | [docs.rs](https://docs.rs/slabs-framework/latest/slabs/) | Facade re-exporting all sub-crates, `prelude::*`, `discover_slabs!()`, `SlabsApp::{boot, with_schedules, with_read_only_mode, serve}`, and `init_tracing()`. |
| `slabs-build` | [docs.rs](https://docs.rs/slabs-build/latest/slabs_build/) | Build-script scanner (`slabs_build::discover()`) generating `$OUT_DIR/discovered_slabs.rs` (`collect_slabs()`, `collect_jobs()`, `collect_schedules()`, and typed `routes::*` URL builders). |
| `slabs-core` | [docs.rs](https://docs.rs/slabs-core/latest/slabs_core/) | Prefixed ULIDs (`id::new`), `slug::slugify`, `position::between`, `fingerprint`, `redact::*`, injectable UTC `Clock`, `format_rfc3339`, `time` re-export, `Validate`, `MAX_PASSWORD_BYTES`, `SlabError`, `SlabResult`, `AppEnv`, `AppConfig`, and OpenAPI types (`AppManifest`). |
| `slabs-db` | [docs.rs](https://docs.rs/slabs-db/latest/slabs_db/) | `Db`, `SqliteAdapter` with background WAL checkpointer, `#[non_exhaustive] DbAdapter`, `DbEngine`, 12-table `SYSTEM_SCHEMA_SQL`, `Incidents`, `Db::validate_sql`, `Db::explain_query_plan`, `QueryBuilder`, `fts5_query`, `Pagination`/`CursorPage`, `AuditLog`, `execute_sql_file`, `dump_schema_sql`, and `dump_full_schema_sql`. |
| `slabs-auth` | [docs.rs](https://docs.rs/slabs-auth/latest/slabs_auth/) | Async Argon2id (`hash_password`, `verify_password`, `verify_password_constant_time`), `__Host-slabs_session` cookies, 6-digit magic links, scoped SHA-256 `slb_` Bearer tokens, transactional revocation (`revoke_*_in_tx`), signed tokens (`sign_token`/`verify_token`), signed URLs and cookies, AES-256-GCM (`encrypt_str`/`decrypt_str`), key rotation, and `Auth::for_signing`. |
| `slabs-http` | [docs.rs](https://docs.rs/slabs-http/latest/slabs_http/) | Axum 0.8 `build_router`, `AppCtx`, `ScopedCtx`, `SlabDef`, `SlabJson`/`SlabForm`/`SlabQuery`, `HtmlOrJson`, `wants_json`, `ReadOnlyMode`, `Sitemap`/`SitemapUrl`, `JobDef`, `ScheduleDef`, `JobRegistry`, `RateLimiter`, `client_ip`, CSRF middleware, built-in health/metrics/incidents/dev/vendor/asset routes, static HTML error pages, and Tower middleware. |
| `slabs-html` | [docs.rs](https://docs.rs/slabs-html/latest/slabs_html/) | `maud!` macro, `Page::new` and `Page::bare`, `Robots`, `Theme`, `document(...)`, `email_layout`, `field_error`, `error_summary`, safe `render_markdown`, `markdown_to_plain_text`, `markdown_excerpt`, `json_script`, `json_ld`, `htmx::*` (`oob_upsert`), `safe_return_path`, `redirect_external`, `Flash`/`flash_banner`, `escape`, and HMAC action tokens (`action_token`, `verify_action_token`, `verify_action_token_header`). |
| `slabs-assets` | [docs.rs](https://docs.rs/slabs-assets/latest/slabs_assets/) | Content-hashed in-memory static asset store (`/assets/{hash}/{*path}`) with `stylesheet_urls()` and `behavior_urls()`. |
| `slabs-jobs` | [docs.rs](https://docs.rs/slabs-jobs/latest/slabs_jobs/) | Stateright-verified SQLite durable job queue (`Jobs`) with `enqueue_in_tx`, `enqueue_with_options_in_tx`, `enqueue_unless_active`, `claim_next`, `claim_next_matching`, attempt-fenced lease transitions, backoff, dead-lettering, and `purge_completed`. |
| `slabs-mail` | [docs.rs](https://docs.rs/slabs-mail/latest/slabs_mail/) | `Mailer`, `Email`, `SentEmail` with Resend, SMTP (`lettre`), and SQLite `OutboxOnly` transports, hourly/daily/per-scope quotas, and outbox pruning. |
| `slabs-storage` | [docs.rs](https://docs.rs/slabs-storage/latest/slabs_storage/) | `StorageBackend::Local` and SigV4 `StorageBackend::S3` backed by `slabs_blobs`, streaming I/O (`put_stream`, `put_scoped_stream`, `put_image_stream`, `put_scoped_image_stream`, `get_stream`, `get_scoped_stream`), `sniff_image_content_type`, `verify_image_magic_bytes`, `ScopedStorage`, `BlobMeta::into_safe_response` / `into_safe_stream_response`, and optional `images` resizing. |
| `slabs-cache` | [docs.rs](https://docs.rs/slabs-cache/latest/slabs_cache/) | SQLite TTL key-value cache (`set`, `get`, `set_json`, `get_json`, `delete`, `purge_expired`) and `ScopedCache` (`clear_scope`). |
| `slabs-realtime` | [docs.rs](https://docs.rs/slabs-realtime/latest/slabs_realtime/) | In-process `tokio::sync::broadcast` hub with SSE/WebSocket slot guards, managed `ws_stream`, `publish_html`/`publish_json`/`publish_text`, `PresenceGuard`, `ScopedRealtime`, and `validate_ws_origin`. |
| `slabs-webhooks` | [docs.rs](https://docs.rs/slabs-webhooks/latest/slabs_webhooks/) | Outbound HMAC-SHA256 webhooks with DNS-level SSRF blocking, auto-disable on repeated failures, `reactivate`, `ScopedWebhooks`, and inbound verification (`verify_incoming_hmac_sha256`, `verify_timestamp_window`, `claim_idempotency_in_tx`). |
| `slabs-test` | [docs.rs](https://docs.rs/slabs-test/latest/slabs_test/) | Isolated `TestApp` (in-memory SQLite, temp storage, automatic same-origin `Sec-Fetch-Site`), stateful `TestClient`, `acting_as`/`acting_as_bearer`, `assert_*` helpers, `advance_time`, `eventually`, `redact_dynamic`, `drain_jobs`, `run_job_now`, `enqueued_jobs`, `audit_entries`, and `sent_emails`. |
| `slabs-cli` | [crates.io](https://crates.io/crates/slabs-cli) | `slabs` CLI for code generation (`new`), `check` (`--changed`, `--slab`, `--explain`, `--strict-explain`), `manifest --diff`, `doctor`, `deploy init`, `incidents`, `verify ui`, `skills sync`, `docs`, `dev --ephemeral`, `fmt`, `css`, `job`, and `db`. |

## `AppCtx` fields

Every HTTP slab receives `State(ctx): State<AppCtx>` and every job receives `ctx: AppCtx`. All fields wrap an `Arc`, so cloning `AppCtx` is cheap.

| Field | Type | Key methods |
| --- | --- | --- |
| `ctx.config` | `slabs_core::AppConfig` | Runtime config from `SLABS_*` and `src/main.rs` builders. |
| `ctx.clock` | `slabs_core::Clock` | `now()`, `now_rfc3339()`, `advance()` in tests. |
| `ctx.db` | `slabs_db::Db` | `reader()`, `writer()`, `begin()`, `adapter()`, `engine()`, `validate_sql()`, `explain_query_plan()`, `ping()`, `checkpoint_and_close()`. |
| `ctx.auth` | `slabs_auth::Auth` | Password hashing, sessions, magic links, Bearer tokens, transactional revocation, signed tokens/URLs/cookies, AES-256-GCM encryption, `scoped()`. |
| `ctx.jobs` | `slabs_jobs::Jobs` | `enqueue_in_tx`, `enqueue_with_options_in_tx`, `enqueue`, `enqueue_unless_active`, `claim_next`, `claim_next_matching`, `purge_completed`. |
| `ctx.mail` | `slabs_mail::Mailer` | `send`, `send_with_quota`, `check_quota`, `list_sent`, `purge_older_than`. |
| `ctx.storage` | `slabs_storage::Storage` | `put`, `put_scoped`, `put_stream`, `put_scoped_stream`, `put_image_stream`, `put_scoped_image_stream`, `get`, `get_scoped`, `get_stream`, `get_scoped_stream`, `delete`, `delete_scoped`, `scope_usage_bytes`, `scoped()`. |
| `ctx.cache` | `slabs_cache::Cache` | `set`, `get`, `set_json`, `get_json`, `delete`, `purge_expired`, `scoped()`. |
| `ctx.realtime` | `slabs_realtime::Realtime` | `sse_stream`, `sse_stream_guarded`, `acquire_sse_slot`, `acquire_ws_slot`, `ws_stream`, `subscribe`, `publish_html`, `publish_json`, `publish_text`, `track_presence`, `list_presence`, `scoped()`. |
| `ctx.webhooks` | `slabs_webhooks::Webhooks` | `register`, `register_with_options`, `dispatch_in_tx`, `deliver_http`, `reactivate`, `delete_in_tx`, `scoped()`, plus inbound verification helpers. |
| `ctx.assets` | `slabs_assets::Assets` | `url`, `get`, `stylesheet_urls`, `behavior_urls`. |
| `ctx.rate_limit` | `slabs_http::RateLimiter` | `check`, `check_cost`, `check_in`, `check_cost_in`. |
| `ctx.audit` | `slabs_db::AuditLog` | `record_in_tx`, `list_for_target`, `list_recent`, `purge_older_than`. |
| `ctx.incidents` | `slabs_db::Incidents` | Active failures inbox backed by `slabs_incidents`. |

Additional methods on `AppCtx`: `scoped(scope)` (`ScopedCtx`), `http_client()` (SSRF-hardened `reqwest::Client`), `public_base_url(headers)`, `public_url(headers, path)`, `has_pinned_public_url()`, `cache_control_for_public_urls(max_age)`, `run_housekeeping_once()`, and `spawn_housekeeping_with_shutdown(&shutdown)`.

## `slabs::prelude::*` exports

- Auth: `Principal`, `Session`, `SESSION_COOKIE_NAME`
- Core: `fingerprint`, `format_rfc3339`, `id`, `position`, `redact`, `slug`, `AppConfig`, `AppEnv`, `Clock`, `SlabError`, `SlabResult`, `Validate`
- Database: `AuditEntry`, `AuditLog`, `CursorPage`, `IncidentInput`, `IncidentOutcome`, `IncidentRecord`, `Incidents`, `Pagination`, `QueryBuilder`
- HTML and HTMX: `html`, `email_layout`, `error_summary`, `field_error`, `maud`, `htmx`, `json_script`, `redirect_external`, `safe_return_path`, `Flash`, `FlashKind`, `Markup`, `Page`, `Robots`, `Theme`
- HTTP and jobs: `client_ip`, `wants_json`, `AppCtx`, `ClientIp`, `HtmlOrJson`, `JobDef`, `ScheduleDef`, `ScopedCtx`, `SlabDef`, `SlabForm`, `SlabJson`, `SlabQuery`
- Mail, storage, webhooks: `Email`, `BlobMeta`, `RegisterWebhookOptions`
- Realtime: `format_ws_envelope`, `validate_ws_origin`, `ConnectionGuard`, `PresenceEntry`, `PresenceGuard`, `WsPeer`, `WsStream`

Niche helpers (`ReadOnlyMode`, `Sitemap`, `SitemapUrl`, `json_ld`, `http::client_ip_with_header`) live at `slabs::*` rather than `slabs::prelude::*`. `PreEscaped` stays at `slabs::html::PreEscaped` on purpose so raw HTML requires an explicit import.

## Core helpers

| Helper | Signature | Behavior |
| --- | --- | --- |
| `slug::slugify` | `fn(&str) -> String` | Lowercase ASCII hyphenated slug; returns `"-"` if empty. |
| `position::between` | `fn(Option<f64>, Option<f64>) -> f64` | Fractional `f64` sort key for O(1) list reordering. |
| `fingerprint` | `fn(&[&str]) -> String` | 64-char hex SHA-256 over length-prefixed string parts. |
| `html::render_markdown` | `fn(&str) -> Markup` | Renders CommonMark/GFM via `pulldown-cmark`, stripping raw HTML and unsafe URL schemes. |
| `html::markdown_to_plain_text` / `markdown_excerpt` | `fn(&str) -> String` / `fn(&str, usize) -> String` | Strips Markdown syntax and raw HTML into collapsed plain text or a word-boundary excerpt for RSS, meta tags, and search snippets. |
| `json_script` / `json_ld` | `fn(...) -> SlabResult<Markup>` | Embeds JSON or JSON-LD in `<script>` with `<`, `>`, `&`, U+2028, and U+2029 escaped. |
| `BlobMeta::into_safe_response` / `into_safe_stream_response` | `fn(...) -> Response` | Sets `nosniff`, sandbox CSP, and forces `attachment` on active types (SVG, HTML). |
| `client_ip` / `client_ip_with_header` | `fn(...) -> String` | Uses peer IP unless `trust_proxy` is `true`; then reads pinned `trusted_header` or rightmost valid `X-Forwarded-For`. |

## `SlabError`, secret redaction, and optional `images` feature

`SlabError` is `#[non_exhaustive]`; include a wildcard arm when matching outside `slabs-core`. Custom `Debug` implementations on `AppConfig`, `Auth`, `MailTransport`, `S3Config`, and `WebhookRecord` redact secrets automatically.

Enable image resizing with the `images` feature:

```toml
[dependencies]
slabs = { package = "slabs-framework", version = "0.21", features = ["images"] }
```

This adds `ctx.storage.put_resized_image(filename, data, max_width, max_height)` and `put_resized_image_scoped`, decoding on a blocking thread and storing a PNG.

## `SlabDef`, `JobDef`, and OpenAPI 3.1

- `SlabDef::{get, post, put, patch, delete}(path, handler)` with `.name(...)`, `.feature(...)`, `.summary(...)`, `.public()`, `.input_schema(Value)`, `.output_schema(Value)`, `.skip_csrf()`, and `.max_body_bytes(usize)`.
- `input_schema` and `output_schema` enrich `AppManifest::to_openapi_3_1()` (`GET /_slabs/openapi.json` in dev and test).
- `JobDef::new(name, handler)` (`async fn run(ctx: AppCtx, payload: Value) -> SlabResult<()>`) with `.queue(...)`, `.max_attempts(5)`, and `.summary(...)`.
- `ScheduleDef::every(Duration, job_name, payload)` with optional `.skip_if_running()`, exported as `pub fn schedule() -> ScheduleDef` inside `jobs/<name>.rs`.
