# Changelog

All notable changes to Slabs are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0] - 2026-12-02

### Added

- Multi-field procedural validation (`Validate` and `SlabError::ValidationErrors`) in `slabs-core`.
- Purpose-bound signed expiring tokens (`Auth::sign_token` and `Auth::verify_token`) in `slabs-auth`.
- Cursor/keyset pagination (`Pagination`, `CursorPage`), transactional audit log (`AuditLog`, `AuditEntry`, `ctx.audit`), `slabs_idempotency_keys` and `slabs_audit_log` system tables, and `execute_sql_file` in `slabs-db`.
- Signed one-shot flash cookies (`Flash`, `FlashKind`, `htmx::set_flash`, `htmx::take_flash`, `htmx::flash_redirect`, `html::flash_banner`) and PWA `<head>` tags + service-worker registration in `slabs-html`.
- Inbound HMAC-SHA256 webhook verification (`verify_incoming_hmac_sha256`), replay timestamp checks (`verify_timestamp_window`), and transactional idempotency claims (`claim_idempotency_in_tx`) in `slabs-webhooks`.
- Opt-in image resizing (`features = ["images"]`, `Storage::put_resized_image`) in `slabs-storage` and `slabs-framework`.
- Automatic OpenAPI 3.1 export at `GET /_slabs/openapi.json` with optional `SlabDef::input_schema` and `SlabDef::output_schema` in `slabs-core` and `slabs-http`.
- `slabs check` full 5-step CI command, `slabs db seed`, and Progressive Web App (`slabs/pwa/manifest.rs`, `slabs/pwa/service_worker.rs`, `assets/icon.svg`), `Dockerfile`, `litestream.yml`, and `seeds.sql` generation in `slabs new app`.

## [0.1.0] - 2026-12-02

### Added

- Compile-time file discovery (`slabs-build`) for `slabs/<feature>/*.rs` and `jobs/*.rs`.
- Core utilities (`slabs-core`): prefixed ULIDs (`id::new`), URL slugs (`slug::slugify`), fractional list positioning (`position::between`), SHA-256 content fingerprints (`fingerprint`), `SlabError` HTTP mapping, `AppConfig`, and `AppManifest`.
- Split SQLite WAL read/write pools with `BEGIN IMMEDIATE` transactions and `PgDb` PostgreSQL support (`slabs-db`), plus `QueryBuilder`, `fts5_query`, and `dump_schema_sql`.
- Authentication (`slabs-auth`): Argon2id password hashing, cookie sessions, single-use 6-character magic links, and SHA-256 hashed Bearer tokens.
- HTTP router and runtime (`slabs-http`, `slabs`): Axum 0.8 `MethodRouter` merging, gzip and brotli compression, ULID `X-Request-Id`, explicit fixed-window `RateLimiter`, `SLABS_LOG_FORMAT=json`, and graceful `SIGINT`/`SIGTERM` shutdown.
- Hypermedia HTML UI (`slabs-html`, `slabs-assets`): Maud markup, safe `render_markdown` (`pulldown-cmark` with raw HTML and unsafe URL schemes stripped), vendored MIT Basecoat UI, HTMX 2, SSE, Idiomorph, Alpine.js 3, and content-hashed static assets.
- Durable SQLite job queue (`slabs-jobs`), Resend and SMTP outbox mailer (`slabs-mail`), local and S3 SigV4 blob storage (`slabs-storage`), SQLite TTL cache (`slabs-cache`), in-process SSE/WebSocket pub-sub (`slabs-realtime`), HMAC-SHA256 webhooks with loopback SSRF guard (`slabs-webhooks`), isolated parallel test helper (`slabs-test`), and CLI (`slabs-cli`).
- Three focused agent skills under `skills/`: `add-slab`, `add-migration`, and `review-slab`.
