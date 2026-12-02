# System SQLite tables, built-in routes, middleware, and error codes

This reference documents the eleven framework-owned database tables, the routes mounted automatically by `build_router`, the Tower middleware stack order, and the HTTP responses produced by `SlabError`.

## System database tables

`Db::init_system_tables()`, `Db::migrate()`, and `Db::migrate_dir()` create these eleven tables idempotently (and `PgDb` creates PostgreSQL equivalents using `TIMESTAMPTZ`, `JSONB`, `BIGINT`, and `BOOLEAN`). Applications define their own `users` table in `migrations/`.

| Table | Primary key and key columns | Indexes | Owned by |
| --- | --- | --- | --- |
| `slabs_sessions` | `id` (`ses_...`), `user_id`, `role`, `token_hash` (UNIQUE), `expires_at`, `created_at` | `(user_id)`, `(expires_at)` | `slabs-auth` |
| `slabs_magic_links` | `id` (`mlk_...`), `email`, `purpose`, `code_hash` (UNIQUE), `expires_at`, `created_at` | `(expires_at)` | `slabs-auth` |
| `slabs_access_tokens` | `id` (`pat_...`), `user_id`, `role`, `description`, `permission`, `token_hash` (UNIQUE), `last_used_at`, `expires_at`, `created_at` | `(user_id)` | `slabs-auth` |
| `slabs_jobs` | `id` (`job_...`), `job_name`, `queue`, `payload_json`, `status`, `attempts`, `max_attempts`, `run_at`, `last_error`, `created_at`, `updated_at` | `(status, run_at, created_at)` | `slabs-jobs` |
| `slabs_cache` | `cache_key` (PRIMARY KEY), `value_text`, `expires_at`, `updated_at` | `(expires_at)` | `slabs-cache` |
| `slabs_mail_outbox` | `id` (`eml_...`), `from_addr`, `to_addr`, `subject`, `text_body`, `html_body`, `sent_at` | Primary key | `slabs-mail` |
| `slabs_blobs` | `id` (`blb_...`), `filename`, `content_type`, `byte_size`, `checksum_sha256`, `storage_key` (UNIQUE), `created_at` | Primary key, unique `storage_key` | `slabs-storage` |
| `slabs_webhooks` | `id` (`whk_...`), `scope_id`, `name`, `url`, `signing_secret`, `subscribed_actions_json`, `active`, `created_at` | `(scope_id, active)` | `slabs-webhooks` |
| `slabs_webhook_deliveries` | `id`, `webhook_id` (FK `ON DELETE CASCADE`), `action`, `payload_json`, `signature`, `status`, `response_status`, `last_error`, `created_at`, `delivered_at` | `(webhook_id, created_at DESC)` | `slabs-webhooks` |
| `slabs_idempotency_keys` | `(scope, key)` (composite PRIMARY KEY), `response_json`, `created_at` | Primary key | `slabs-db` / `slabs-webhooks` |
| `slabs_audit_log` | `id` (`aud_...`), `actor_id`, `action`, `target_type`, `target_id`, `metadata_json`, `created_at` | `(target_type, target_id, created_at DESC)` | `slabs-db` |

## Built-in routes

`slabs_http::build_router` mounts these endpoints on every Slabs application alongside your discovered slabs:

| Method | Path | Behavior |
| --- | --- | --- |
| `GET` | `/_slabs/health` | Runs `SELECT 1` via `ctx.db.ping()` and returns `{"status": "ok", "app": "<app_name>"}`. |
| `GET` | `/_slabs/manifest` | Returns the JSON `AppManifest` containing `app_name`, all registered `routes` (`RouteMeta`), and all registered `jobs` (`JobMeta`). |
| `GET` | `/_slabs/openapi.json` | Returns the OpenAPI 3.1.0 JSON document produced by `AppManifest::to_openapi_3_1()`, including path parameters and any `input_schema` / `output_schema` attached to slabs. |
| `GET` | `/_slabs/mail` | Returns up to 50 recent messages from `slabs_mail_outbox` as `{"emails": [...]}`. |
| `GET` | `/_slabs/vendor/{*path}` | Serves embedded MIT assets (`basecoat.min.css`, `basecoat.min.js`, `htmx.min.js`, `htmx-ext-sse.js`, `idiomorph-ext.min.js`, `alpine.min.js`) with `Cache-Control: public, max-age=86400`. |
| `GET` | `/assets/{hash}/{*path}` | Serves content-hashed static files from `ctx.assets` with `Cache-Control: public, max-age=31536000, immutable`. Returns HTTP 404 if the path or 12-character SHA-256 hash does not match. |

## Middleware stack order

`build_router` wraps every route in the following Tower layers, ordered from outermost (first to run on incoming requests) to innermost:

1. `SetRequestIdLayer`: generates a time-sortable ULID `X-Request-Id` (`req_<ulid>`) when absent.
2. `TraceLayer::new_for_http()`: emits HTTP request and response tracing spans.
3. `PropagateRequestIdLayer`: copies `X-Request-Id` onto the HTTP response.
4. `CorsLayer::permissive()`: sets permissive CORS headers.
5. `SetResponseHeaderLayer`: sets `X-Frame-Options: SAMEORIGIN` if not already present.
6. `SetResponseHeaderLayer`: sets `X-Content-Type-Options: nosniff` if not already present.
7. `RequestBodyLimitLayer`: enforces a 25 MiB request body cap (`25 * 1024 * 1024` bytes).
8. `CompressionLayer`: compresses responses with gzip and brotli (`br`).

## `SlabError` HTTP mapping

Every slab returns `SlabResult<T>` (`Result<T, SlabError>`). `SlabError::into_response` serializes a JSON object with `error` and `message` fields:

| Variant | HTTP status | JSON `error` field | Extra headers or fields |
| --- | --- | --- | --- |
| `SlabError::BadRequest(msg)` | `400` | `"bad_request"` | Includes `msg`. |
| `SlabError::Unauthorized(msg)` | `401` | `"unauthorized"` | Includes `msg`. |
| `SlabError::Forbidden(msg)` | `403` | `"forbidden"` | Includes `msg`. |
| `SlabError::NotFound(msg)` | `404` | `"not_found"` | Includes `msg`. |
| `SlabError::Database(sqlx::Error::RowNotFound)` | `404` | `"not_found"` | Fixed message `"record not found"`. |
| `SlabError::Conflict(msg)` | `409` | `"conflict"` | Includes `msg`. |
| `SlabError::Validation { field, message }` | `422` | `"validation_error"` | Includes `"field": field` and `"message": message`. |
| `SlabError::ValidationErrors(fields)` | `422` | `"validation_error"` | Includes `"fields": { "<field>": ["<message>", ...] }` produced by `Validate::finish`. |
| `SlabError::TooManyRequests { retry_after_secs, message }` | `429` | `"too_many_requests"` | Sets `Retry-After: <secs>` header and `"retry_after_secs"` JSON field. |
| `SlabError::Database(other)` | `500` | `"database_error"` | Logs raw error via `tracing::error!`; returns `"internal database error"` without leaking SQL. |
| `SlabError::Internal(msg)` | `500` | `"internal_error"` | Logs `msg` via `tracing::error!`; returns `"internal server error"`. |

## Built-in background job

`JobRegistry::new` registers `"slabs.deliver_webhook"` on the `"webhooks"` queue automatically unless your app defines a job with the same name. When `SLABS_WEBHOOKS_LIVE` is true, it calls `ctx.webhooks.deliver_http(delivery_id, ctx.config.webhooks_allow_local)`. Otherwise it records HTTP 200 in `slabs_webhook_deliveries` without outbound network I/O.
