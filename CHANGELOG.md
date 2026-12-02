# Changelog

All notable changes to Slabs are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
