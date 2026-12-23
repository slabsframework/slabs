# System tables, built-in routes, middleware, and error codes

Reference for the 12 framework-owned SQLite tables, automatic hourly housekeeping, built-in HTTP routes, middleware order, and `SlabError` status mapping.

## System database tables

`Db::init_system_tables()` and `Db::migrate()` create these 12 tables via `SYSTEM_SCHEMA_SQL`. Applications define their own `users` table in `migrations/`. `Db::dump_schema_sql()` omits `slabs_*` tables and FTS5 shadow tables, appending a two-line footer; call `Db::dump_full_schema_sql()` for the complete DDL.

| Table | Primary key and key columns | Indexes | Owned by |
| --- | --- | --- | --- |
| `slabs_sessions` | `id` (`ses_...`), `user_id`, `role`, `token_hash` (UNIQUE), `expires_at`, `created_at` | `(user_id)`, `(expires_at)` | `slabs-auth` |
| `slabs_magic_links` | `id` (`mlk_...`), `email`, `purpose`, `code_hash` (UNIQUE), `expires_at`, `created_at`, `failed_attempts`, `max_attempts`, `lockout_secs`, `failures_reset_at` | `(expires_at)`, `(email, purpose)` | `slabs-auth` |
| `slabs_access_tokens` | `id` (`pat_...`), `user_id`, `role`, `description`, `permission`, `scope`, `token_hash` (UNIQUE), `last_used_at`, `expires_at`, `created_at` | `(user_id)`, `(scope, user_id)` | `slabs-auth` |
| `slabs_jobs` | `id` (`job_...`), `job_name`, `queue`, `payload_json`, `status`, `attempts`, `max_attempts`, `run_at`, `locked_until`, `last_error`, `created_at`, `updated_at` | `(status, run_at, created_at)`, `(status, locked_until)`, `(status, updated_at)`, `(created_at DESC)` | `slabs-jobs` |
| `slabs_cache` | `cache_key` (PK), `value_text`, `expires_at`, `updated_at` | `(expires_at)` | `slabs-cache` |
| `slabs_mail_outbox` | `id` (`eml_...`), `from_addr`, `to_addr`, `subject`, `text_body`, `html_body`, `sent_at` | `(sent_at DESC)` | `slabs-mail` |
| `slabs_blobs` | `id` (`blb_...`), `filename`, `content_type`, `byte_size`, `checksum_sha256`, `storage_key` (UNIQUE), `scope`, `created_at` | PK, unique `storage_key`, `(scope, created_at)` | `slabs-storage` |
| `slabs_webhooks` | `id` (`whk_...`), `scope_id`, `name`, `url`, `signing_secret`, `subscribed_actions_json`, `active`, `created_at`, `consecutive_failures`, `disabled_at` | `(scope_id, active)` | `slabs-webhooks` |
| `slabs_webhook_deliveries` | `id`, `webhook_id` (FK `ON DELETE CASCADE`), `action`, `payload_json`, `signature`, `status`, `response_status`, `last_error`, `created_at`, `delivered_at` | `(webhook_id, created_at DESC)` | `slabs-webhooks` |
| `slabs_idempotency_keys` | `(scope, key)` (PK), `response_json`, `expires_at`, `created_at` | PK, `(expires_at)` | `slabs-db` / `slabs-webhooks` |
| `slabs_audit_log` | `id` (`aud_...`), `actor_id`, `action`, `target_type`, `target_id`, `metadata_json`, `created_at` | `(target_type, target_id, created_at DESC)`, `(created_at DESC)` | `slabs-db` |
| `slabs_incidents` | `id` (`inc_...`), `fingerprint` (UNIQUE), `kind`, `source_file`, `route_pattern`, `status_code`, `error_message`, `detail`, `context_json`, `git_sha`, `occurrences`, `status`, `resolved_in_sha`, `recent_occurrences_json`, `first_seen_at`, `last_seen_at` | `(status, last_seen_at DESC)`, `(last_seen_at DESC)` | `slabs-db` / `slabs-http` |

## Automatic hourly housekeeping

`SlabsApp::serve` spawns `AppCtx::spawn_housekeeping_with_shutdown` 5 seconds after startup and every hour (`3600s`) thereafter, calling `AppCtx::run_housekeeping_once()`:

| Table | Sweep action | Configuration |
| --- | --- | --- |
| `slabs_sessions` | Delete expired rows. | Always active. |
| `slabs_magic_links` | Delete expired rows once any lockout window (`failures_reset_at`) has also ended. | Always active. |
| `slabs_cache` | Purge expired entries. | Always active. |
| `slabs_idempotency_keys` | Purge expired keys. | Always active. |
| `slabs_jobs` | Purge `status = 'done'` rows past retention (keeps pending, running, dead). | `SLABS_JOB_RETENTION_DAYS` (default `7`; `0` disables). |
| `slabs_incidents` | Auto-resolve inactive `open`/`reopened` incidents. | `SLABS_INCIDENT_STALE_DAYS` (default `30`; `0` disables). |
| `slabs_blobs` (`scope = 'bug_report'`) | Delete blobs for stale resolved incidents plus unreferenced blobs older than 1 hour. | `SLABS_INCIDENT_STALE_DAYS` (default `30`; `0` disables). |

## Built-in routes

| Method | Path | Availability | Behavior |
| --- | --- | --- | --- |
| `GET` | `/health`, `/_slabs/health` | Always (`/health` can be overridden) | Runs `ctx.db.ping()` (`SELECT 1`), returns `{"status": "ok", "app": "..."}`. |
| `GET` | `/health/live` | Always (can be overridden) | Returns `200 OK` `{"status": "ok"}`. |
| `GET` | `/health/ready` | Always (can be overridden) | Returns `503` while draining or if DB check fails; otherwise `200 OK`. |
| `GET` | `/_slabs/metrics` | Always (token-gated in staging/prod) | Prometheus text or JSON (`Accept: application/json`) per-route histograms, job stats, and realtime topics. |
| `GET` | `/_slabs/incidents` | Always (token-gated in staging/prod) | List incidents (`status=active\|open\|reopened\|resolved\|all`, `limit`). |
| `GET` | `/_slabs/incidents/{id}` | Always (token-gated in staging/prod) | Full incident record plus `repro_hint` and `repro_test`. |
| `GET` | `/_slabs/incidents/{id}/attachments/{blob_id}` | Always (token-gated in staging/prod) | Serves scoped attachment with `BlobMeta::into_safe_response`. |
| `POST` | `/_slabs/incidents/{id}/resolve` | Always (token-gated in staging/prod) | Marks `resolved` with optional `{"resolved_in_sha": "<sha>"}`. |
| `GET` | `/_slabs/manifest` | `development` and `test` | JSON `AppManifest` (`routes` and `jobs`). |
| `GET` | `/_slabs/openapi.json` | `development` and `test` | OpenAPI 3.1.0 document from `AppManifest::to_openapi_3_1()`. |
| `GET` | `/_slabs/mail` | `development` and `test` | Last 50 messages from `slabs_mail_outbox`. |
| `GET` | `/_slabs/vendor/{*path}` | Always | Embedded MIT assets (`basecoat`, `htmx`, `htmx-ext-sse`, `idiomorph`, `alpine`, `sw-register`) with `ETag` and 1-day cache. |
| `GET` | `/assets/{hash}/{*path}` | Always | Content-hashed static assets (`max-age=31536000, immutable`), sandbox CSP on SVG/HTML. |

## Middleware stack order (outermost to innermost)

1. `sanitize_request_id_middleware` strips malformed `X-Request-Id` headers (> 64 bytes or outside `[A-Za-z0-9_-]`).
2. `SetRequestIdLayer` generates `req_<ulid>` when absent.
3. `TraceLayer::new_for_http()` records HTTP request/response spans.
4. `PropagateRequestIdLayer` copies `X-Request-Id` to the response.
5. Optional `CorsLayer` (only when `SLABS_CORS_ORIGINS` is set; `allow_credentials(true)`).
6. Optional `Strict-Transport-Security: max-age=31536000; includeSubDomains` (when `cookie_secure` is `true`).
7. `Permissions-Policy: camera=(), microphone=(), geolocation=()`.
8. `Referrer-Policy: strict-origin-when-cross-origin`.
9. `X-Frame-Options: SAMEORIGIN`.
10. `X-Content-Type-Options: nosniff`.
11. `CompressionLayer` (gzip and brotli).
12. Static error pages replace non-HTML 4xx/5xx bodies with self-contained HTML when `Accept` prefers `text/html` (excluding non-boosted HTMX requests; sets `no-store`, `X-Robots-Tag: noindex, nofollow`, `Vary: Accept`).
13. Optional `ReadOnlyMode` rejects non-allowlisted mutations with `403`.
14. `csrf_middleware` (`route_layer`) enforces Fetch Metadata and `Origin` checks on cookie mutations.
15. `metrics_middleware` (`route_layer`) tracks histograms, `slab_file`-tagged logs, panic recovery, and `slabs_incidents`.
16. Per-slab `RequestBodyLimitLayer` and `DefaultBodyLimit` (`SlabDef::max_body_bytes` or `SLABS_MAX_BODY_BYTES`).

## `SlabError` HTTP mapping

`SlabError::into_response` returns JSON with `error` and `message` (replaced with static HTML for browser `Accept: text/html` requests unless the slab returned `text/html` such as `form_error_response`):

| Variant | Status | JSON `error` | Extra behavior |
| --- | --- | --- | --- |
| `BadRequest(msg)` | `400` | `"bad_request"` | Includes `msg`. |
| `Unauthorized(msg)` | `401` | `"unauthorized"` | Includes `msg`. |
| `Forbidden(msg)` | `403` | `"forbidden"` | Includes `msg`. |
| `NotFound(msg)` | `404` | `"not_found"` | Includes `msg`. |
| `Database(RowNotFound)` | `404` | `"not_found"` | Fixed message `"record not found"`. |
| `Conflict(msg)` | `409` | `"conflict"` | Includes `msg`. |
| `PayloadTooLarge(msg)` | `413` | `"payload_too_large"` | Includes `msg`. |
| `UnsupportedMediaType(msg)` | `415` | `"unsupported_media_type"` | Includes `msg`. |
| `Validation { field, message }` | `422` | `"validation_error"` | Includes `field` and `message`. |
| `ValidationErrors(fields)` | `422` | `"validation_error"` | Includes `fields: { "<field>": ["<msg>"] }`. |
| `TooManyRequests { retry_after_secs, message }` | `429` | `"too_many_requests"` | Sets `Retry-After` header and `retry_after_secs`. |
| `Database(other)` | `500` | `"database_error"` | Logs raw error; returns `"internal database error"`. |
| `Internal(msg)` | `500` | `"internal_error"` | Logs `msg`; returns `"internal server error"`. |

## Built-in background job

`JobRegistry::new` registers `"slabs.deliver_webhook"` on the `"webhooks"` queue automatically unless your app defines that job name. When `SLABS_WEBHOOKS_LIVE=true`, it calls `ctx.webhooks.deliver_http`; deliveries to inactive webhooks or SSRF-blocked URLs finish without retrying. When `false`, it marks deliveries `200` without network I/O.
