# System tables, built-in routes, middleware, and error codes

This reference lists the twelve framework-owned database tables, the built-in routes mounted by `build_router`, the Tower middleware stack order, and the HTTP responses produced by `SlabError`.

## System database tables

`Db::init_system_tables()`, `Db::migrate()`, and `Db::migrate_dir()` create these twelve SQLite tables idempotently via `SYSTEM_SCHEMA_SQL`. Applications define their own `users` table in `migrations/`. `Db::dump_schema_sql()` (called by `slabs db dump-schema`) omits these `slabs_*` system tables, `idx_slabs_*` indexes, and SQLite FTS5 shadow tables (`*_config`, `*_content`, `*_data`, `*_docsize`, `*_idx`), appending a 2-line footer listing the managed system tables so `schema.sql` stays concise for agents. Call `Db::dump_full_schema_sql()` when you need the full DDL including `slabs_*` tables.

| Table | Primary key and key columns | Indexes | Owned by |
| --- | --- | --- | --- |
| `slabs_sessions` | `id` (`ses_...`), `user_id`, `role`, `token_hash` (UNIQUE), `expires_at`, `created_at` | `(user_id)`, `(expires_at)` | `slabs-auth` |
| `slabs_magic_links` | `id` (`mlk_...`), `email`, `purpose`, `code_hash` (UNIQUE), `expires_at`, `created_at` | `(expires_at)`, `(email, purpose)` | `slabs-auth` |
| `slabs_access_tokens` | `id` (`pat_...`), `user_id`, `role`, `description`, `permission`, `scope`, `token_hash` (UNIQUE), `last_used_at`, `expires_at`, `created_at` | `(user_id)`, `(scope, user_id)` | `slabs-auth` |
| `slabs_jobs` | `id` (`job_...`), `job_name`, `queue`, `payload_json`, `status`, `attempts`, `max_attempts`, `run_at`, `locked_until`, `last_error`, `created_at`, `updated_at` | `(status, run_at, created_at)`, `(status, locked_until)`, `(status, updated_at)`, `(created_at DESC)` | `slabs-jobs` |
| `slabs_cache` | `cache_key` (PRIMARY KEY), `value_text`, `expires_at`, `updated_at` | `(expires_at)` | `slabs-cache` |
| `slabs_mail_outbox` | `id` (`eml_...`), `from_addr`, `to_addr`, `subject`, `text_body`, `html_body`, `sent_at` | `(sent_at DESC)` | `slabs-mail` |
| `slabs_blobs` | `id` (`blb_...`), `filename`, `content_type`, `byte_size`, `checksum_sha256`, `storage_key` (UNIQUE), `scope`, `created_at` | Primary key, unique `storage_key`, `(scope, created_at)` | `slabs-storage` |
| `slabs_webhooks` | `id` (`whk_...`), `scope_id`, `name`, `url`, `signing_secret`, `subscribed_actions_json`, `active`, `created_at`, `consecutive_failures`, `disabled_at` | `(scope_id, active)` | `slabs-webhooks` |
| `slabs_webhook_deliveries` | `id`, `webhook_id` (FK `ON DELETE CASCADE`), `action`, `payload_json`, `signature`, `status`, `response_status`, `last_error`, `created_at`, `delivered_at` | `(webhook_id, created_at DESC)` | `slabs-webhooks` |
| `slabs_idempotency_keys` | `(scope, key)` (composite PRIMARY KEY), `response_json`, `expires_at`, `created_at` | Primary key, `(expires_at)` | `slabs-db` / `slabs-webhooks` |
| `slabs_audit_log` | `id` (`aud_...`), `actor_id`, `action`, `target_type`, `target_id`, `metadata_json`, `created_at` | `(target_type, target_id, created_at DESC)`, `(created_at DESC)` | `slabs-db` |
| `slabs_incidents` | `id` (`inc_...`), `fingerprint` (UNIQUE), `kind`, `source_file`, `route_pattern`, `status_code`, `error_message`, `detail`, `context_json`, `git_sha`, `occurrences`, `status` (`open`, `reopened`, `resolved`), `resolved_in_sha`, `recent_occurrences_json`, `first_seen_at`, `last_seen_at` | `(status, last_seen_at DESC)`, `(last_seen_at DESC)` | `slabs-db` / `slabs-http` |

## Automatic hourly housekeeping

`SlabsApp::serve` spawns `AppCtx::spawn_housekeeping_with_shutdown(&shutdown_rx)` automatically alongside job workers and recurring schedules. Five seconds after startup and every hour (`3600s`) thereafter, it executes `AppCtx::run_housekeeping_once()`, returning a `HousekeepingReport` covering seven sweeps:

| Table | Sweep action | Configuration |
| --- | --- | --- |
| `slabs_sessions` | Deletes expired session rows (`auth.cleanup_expired_sessions`). | Always active. |
| `slabs_magic_links` | Deletes expired magic link rows (`auth.cleanup_expired_magic_links`). | Always active. |
| `slabs_cache` | Purges expired cache entries (`cache.purge_expired`). | Always active. |
| `slabs_idempotency_keys` | Purges expired idempotency keys (`webhooks.purge_expired_idempotency_keys`). | Always active. |
| `slabs_jobs` | Purges completed (`status = 'done'`) jobs older than retention window (`jobs.purge_completed`). Pending, running, and dead-letter rows are kept. | `SLABS_JOB_RETENTION_DAYS` (default `7`; `0` disables). |
| `slabs_incidents` | Auto-resolves `open` and `reopened` incidents with no new occurrences in the stale window (`incidents.close_stale`). | `SLABS_INCIDENT_STALE_DAYS` (default `30`; `0` disables). |
| `slabs_blobs` (`scope = 'bug_report'`) | Deletes stored objects and metadata rows for `bug_report` blobs belonging to `resolved` incidents older than the retention window, plus unreferenced `bug_report` blobs older than a 1-hour grace window (`storage.delete`). Active and recently resolved incident blobs are never deleted. | `SLABS_INCIDENT_STALE_DAYS` (default `30`; `0` disables). |

Individual sweep failures are logged via `tracing::error!` without aborting the remaining sweeps. On `SIGINT` or `SIGTERM`, the housekeeping loop exits cleanly before `Db::checkpoint_and_close()` runs.

## Built-in routes

`slabs_http::build_router` mounts these endpoints alongside your discovered slabs:

| Method | Path | Availability | Behavior |
| --- | --- | --- | --- |
| `GET` | `/health` and `/_slabs/health` | Always (`/health` skipped if overridden by a slab) | Runs `SELECT 1` via `ctx.db.ping()` and returns `{"status": "ok", "app": "<app_name>"}`. `/_slabs/health` is always mounted even if an app defines its own `/health` slab. |
| `GET` | `/health/live` | Always (skipped if overridden by a slab) | Liveness probe returning `200 OK` JSON `{"status": "ok"}`. |
| `GET` | `/health/ready` | Always (skipped if overridden by a slab) | Readiness probe returning `503 Service Unavailable` when draining after `SIGTERM` or when `SELECT 1` fails, otherwise `200 OK`. |
| `GET` | `/_slabs/metrics` | Always (token-gated in staging/prod) | Returns Prometheus text (or JSON when `Accept: application/json`) covering per-route `p50`/`p95`/`p99` latency histograms mapped to `source_file`, HTTP counts, job queue stats, active incident count, and active realtime topics. In `staging` and `production`, returns `404` unless `SLABS_METRICS_TOKEN` is set, and requires `Authorization: Bearer <token>` verified in constant time. |
| `GET` | `/_slabs/incidents` | Always (token-gated in staging/prod) | Lists incidents filtered by `status=active\|open\|reopened\|resolved\|all` (default `active`) and `limit`, ordered by `last_seen_at DESC`. Protected by `SLABS_METRICS_TOKEN`. |
| `GET` | `/_slabs/incidents/{id}` | Always (token-gated in staging/prod) | Returns one incident record with `source_file`, `context_json`, `recent_occurrences_json`, attachment blob IDs, and dynamically computed `repro_hint` and `repro_test` fields. Protected by `SLABS_METRICS_TOKEN`. |
| `GET` | `/_slabs/incidents/{id}/attachments/{blob_id}` | Always (token-gated in staging/prod) | Reads a scoped attachment blob belonging to the incident via `ctx.storage.get_scoped` and returns the buffered bytes using `BlobMeta::into_safe_response`. Protected by `SLABS_METRICS_TOKEN`. |
| `POST` | `/_slabs/incidents/{id}/resolve` | Always (token-gated in staging/prod) | Transitions an incident to `resolved` with an optional `{"resolved_in_sha": "<sha>"}` body and dispatches an `incident.resolved` webhook when configured. Protected by `SLABS_METRICS_TOKEN`. |
| `GET` | `/_slabs/manifest` | `development` and `test` only | Returns the JSON `AppManifest` containing `app_name`, registered `routes` (`RouteMeta`), and registered `jobs` (`JobMeta`). |
| `GET` | `/_slabs/openapi.json` | `development` and `test` only | Returns the OpenAPI 3.1.0 JSON document produced by `AppManifest::to_openapi_3_1()`. |
| `GET` | `/_slabs/mail` | `development` and `test` only | Returns up to 50 recent messages from `slabs_mail_outbox` as `{"emails": [...]}`. |
| `GET` | `/_slabs/vendor/{*path}` | Always | Serves embedded MIT assets (`basecoat.min.css`, `basecoat.min.js`, `htmx.min.js`, `htmx-ext-sse.js`, `idiomorph-ext.min.js`, `alpine.min.js`, `sw-register.js`) with `ETag` and `Cache-Control: public, max-age=86400`. |
| `GET` | `/assets/{hash}/{*path}` | Always | Serves content-hashed static files from `ctx.assets` with `Cache-Control: public, max-age=31536000, immutable` and a sandbox CSP on SVG, HTML, and XHTML assets. Returns HTTP 404 when the path or 12-character SHA-256 hash does not match. |

## Middleware stack order

`build_router` wraps every route in these Tower layers from outermost (first to run on incoming requests) to innermost:

1. `sanitize_request_id_middleware` strips malformed incoming `X-Request-Id` headers longer than 64 bytes or containing characters outside `[A-Za-z0-9_-]`.
2. `SetRequestIdLayer` generates a time-sortable ULID `X-Request-Id` (`req_<ulid>`) when absent.
3. `TraceLayer::new_for_http()` emits HTTP request and response tracing spans.
4. `PropagateRequestIdLayer` copies `X-Request-Id` onto the HTTP response.
5. Optional `CorsLayer` mounts only when `SLABS_CORS_ORIGINS` is non-empty. It restricts cross-origin access to that allowlist with `allow_credentials(true)`.
6. Optional `Strict-Transport-Security: max-age=31536000; includeSubDomains` mounts when `cookie_secure` is `true`.
7. `Permissions-Policy: camera=(), microphone=(), geolocation=()` is set if absent.
8. `Referrer-Policy: strict-origin-when-cross-origin` is set if absent.
9. `X-Frame-Options: SAMEORIGIN` is set if absent.
10. `X-Content-Type-Options: nosniff` is set if absent.
11. `CompressionLayer` compresses responses with gzip and brotli (`br`).
12. Static error pages replace an empty, `text/plain`, or JSON 4xx/5xx body with self-contained HTML when `Accept` prefers `text/html` (excluding non-boosted HTMX fragment requests; `HEAD` keeps an empty body). Built-in pages are embedded in the binary. `public/{status}.html` (directory `SLABS_PUBLIC_DIR`, default `./public`) replaces that status, and `public/500.html` also covers other 5xx codes without their own file; in `development`, files are read on error without restarting. Responses that are already `text/html` are left alone. Requests with `Accept: application/json` or no `Accept` header keep the JSON body. Replaced pages set `Content-Type: text/html; charset=utf-8`, `Cache-Control: no-store`, `X-Robots-Tag: noindex, nofollow`, and `Vary: Accept`.
13. Opt-in `ReadOnlyMode` (via `SlabsApp::with_read_only_mode` or `ctx.set_read_only_mode`) rejects non-allowlisted mutations with `403 Forbidden` inside the error-page and security-header layers.
14. `csrf_middleware` (`route_layer`) enforces Fetch Metadata (`Sec-Fetch-Site: cross-site`) and `Origin` checks on cookie-authenticated `POST`, `PUT`, `PATCH`, and `DELETE` requests when `SLABS_CSRF_ENFORCE=true`, and rejects those requests when they carry neither header. Requests without a `Cookie` header, requests with `Authorization: Bearer`, and routes explicitly marked with `SlabDef::skip_csrf()` bypass this check.
15. `metrics_middleware` (`route_layer`) records per-route request counts, 5xx counts, latency histograms, `slab_file`-tagged `tracing` logs, and `http_5xx`, `panic`, and `slow_request` incidents in `slabs_incidents`.
16. Per-slab `RequestBodyLimitLayer` and `DefaultBodyLimit` enforce each slab's `SlabDef::max_body_bytes(limit)` override when set, falling back to `SLABS_MAX_BODY_BYTES` (default 4 MiB) on slabs without an override and on built-in routes.

## `SlabError` HTTP mapping

Every slab returns `SlabResult<T>` (`Result<T, SlabError>`). `SlabError::into_response` serializes a JSON object with `error` and `message` fields. When the request `Accept` header prefers `text/html`, the static error page middleware replaces that JSON with HTML. Render field errors yourself with `form_error_response` or `form_error_retarget` so they stay `text/html` and are not replaced.

| Variant | HTTP status | JSON `error` field | Extra headers or fields |
| --- | --- | --- | --- |
| `SlabError::BadRequest(msg)` | `400` | `"bad_request"` | Includes `msg`. |
| `SlabError::Unauthorized(msg)` | `401` | `"unauthorized"` | Includes `msg`. |
| `SlabError::Forbidden(msg)` | `403` | `"forbidden"` | Includes `msg`. |
| `SlabError::NotFound(msg)` | `404` | `"not_found"` | Includes `msg`. |
| `SlabError::Database(sqlx::Error::RowNotFound)` | `404` | `"not_found"` | Fixed message `"record not found"`. |
| `SlabError::Conflict(msg)` | `409` | `"conflict"` | Includes `msg`. |
| `SlabError::PayloadTooLarge(msg)` | `413` | `"payload_too_large"` | Includes `msg`. |
| `SlabError::UnsupportedMediaType(msg)` | `415` | `"unsupported_media_type"` | Includes `msg`. |
| `SlabError::Validation { field, message }` | `422` | `"validation_error"` | Includes `"field": field` and `"message": message`. |
| `SlabError::ValidationErrors(fields)` | `422` | `"validation_error"` | Includes `"message": "validation failed"` and `"fields": { "<field>": ["<message>", ...] }` produced by `Validate::finish`. |
| `SlabError::TooManyRequests { retry_after_secs, message }` | `429` | `"too_many_requests"` | Sets `Retry-After: <secs>` header and `"retry_after_secs"` JSON field. |
| `SlabError::Database(other)` | `500` | `"database_error"` | Logs raw error via `tracing::error!`; returns `"internal database error"` without leaking SQL. |
| `SlabError::Internal(msg)` | `500` | `"internal_error"` | Logs `msg` via `tracing::error!`; returns `"internal server error"`. |

## Built-in background job

`JobRegistry::new` registers `"slabs.deliver_webhook"` on the `"webhooks"` queue automatically unless your app defines a job with the same name. When `SLABS_WEBHOOKS_LIVE` is `true`, it calls `ctx.webhooks.deliver_http(delivery_id, ctx.config.webhooks_allow_local)`. A delivery to an inactive webhook, or to a URL the SSRF policy refuses, finishes the job without a retry, and the delivery row keeps the error. Otherwise the job records HTTP 200 in `slabs_webhook_deliveries` without outbound network I/O.
