# Changelog

All notable changes to Slabs are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.5.0] - 2026-12-03

### Added

- **Sub-second selective verification (`slabs check --slab <feature>/<action>` and `slabs check --changed [--base <ref>]`):** Runs `rustfmt --edition 2021 --check`, `[security]` static analysis, optional query-plan checks, and targeted `cargo nextest run -E 'test(discovered_slabs::<feature>::<action>)'` (with automatic `cargo test` fallback) when only slab files change, and falls back cleanly to the full verification suite whenever shared files (`src/`, `migrations/`, `Cargo.toml`, `crates/`) change.
- **CI-time SQL query-plan gate (`slabs check --explain` and `--strict-explain`):** Boots an ephemeral in-memory SQLite database migrated from `migrations/` (or `schema.sql`), extracts static `SELECT`/`WITH` literals from `sqlx::query*` calls in non-test `slabs/` and `jobs/` code, runs `Db::explain_query_plan`, reports unindexed full-table `SCAN`s with suggested `CREATE INDEX` hints (honoring `// slabs:allow-scan: <reason>`), and fails CI when `--strict-explain` is set.
- **Comprehension-first route and contract diff (`slabs manifest [--json] [--write <path>] [--diff <snapshot_or_git_ref>]`):** Deterministically parses discovered slabs and jobs without compiling to print or snapshot routes, auth guards, `skip_csrf`, tables read and written, enqueued jobs, and test coverage, and diffs against a JSON snapshot or git ref with `[SECURITY]` alerts on auth guard weakening or newly enabled `skip_csrf`.
- **Ephemeral seeded preview sandbox (`slabs dev --ephemeral`):** Creates an isolated `0700` temp directory (`/tmp/slabs-ephemeral-<ulid>`), migrates and seeds an ephemeral SQLite database (`seeds.sql`), checkpoints WAL cleanly, binds an available localhost port with a fresh random 32-byte hex `SLABS_SECRET_KEY`, emits machine-readable `SLABS_EPHEMERAL_URL`, `SLABS_EPHEMERAL_DB`, and `SLABS_EPHEMERAL_SEEDED` lines, and cleans up the sandbox on exit.
- **Optimistic Offline Lock documentation:** Documented the opt-in `version INTEGER NOT NULL DEFAULT 1` + `WHERE id = ? AND version = ?` + `rows_affected() == 0` -> `SlabError::conflict(...)` (`409 Conflict`) pattern for shared form edits (and when to skip it) across `DOCTRINE.md`, `AGENTS.md`, `skills/add-slab/SKILL.md`, `skills/review-slab/SKILL.md`, and bundled starter skills.
- Updated `slabs new app` starter dependency versions to `slabs-framework = "0.5"` and `slabs-build = "0.5"`.

## [0.4.0] - 2026-12-03

### Added

- Slimmed 3-state (`open`, `resolved`, `reopened`) Active Failures Inbox in `slabs_incidents` and `slabs incidents list` (defaulting to `--status active`, with `--status open|reopened|resolved|all`), configurable automatic stale-incident closing via `SLABS_INCIDENT_STALE_DAYS` (default `30`, `0` disables), and ready-to-paste `repro_test` skeletons returned by `GET /_slabs/incidents/{id}` and displayed by `slabs incidents show <id>`.
- Guaranteed `job_dead` incident capture when background job workers encounter invalid JSON payloads, paired with `slab_file`-tagged structured `tracing` logs on HTTP requests for fast log correlation.
- `slabs new bug-report [--feature support] [--name report_bug]` generator scaffolding a zero-JS, user-owned multipart bug-report slab with Basecoat form helper (`bug_report_form`), session guard, dual IP + user rate limiting, up to 3 image/video/text attachments stored under the `"bug_report"` blob scope, server-side metadata capture (`referer_path` with query string stripped, `user_agent`, `git_sha`, `app_env`), and co-located tests.
- Clean SQLite `PRAGMA wal_checkpoint(TRUNCATE)` execution during `SIGTERM` / `SIGINT` graceful drain in `SlabsApp::serve`, plus database-aware `slabs deploy init --target <kamal|fly|vps> --db <sqlite|postgres>` templates (single-writer `boot.limit: 1` + `proxy.buffering` / `strategy = "immediate"` for SQLite vs multi-host rolling deploys with `boot.limit: 50%` / `strategy = "rolling"` and no `/data` volume for PostgreSQL).
- Updated `slabs new app` starter dependency versions to `slabs-framework = "0.4"` and `slabs-build = "0.4"`.

### Removed

- Built-in HTML incidents dashboard, ticket-tracker workflow states, stdio MCP subcommand, browser error beacon, and framework-managed bug-report JavaScript widget in favor of the lean 3-state JSON/CLI Active Failures Inbox and editable user-owned `slabs new bug-report` slabs.

## [0.3.0] - 2026-12-02

### Added

- `DOCTRINE.md` defining the eight architectural pillars of Slabs, `skills/deploy-app/SKILL.md` for production deployment and fast rollback workflows, and `skills/fix-incident/SKILL.md` for closed-loop incident and performance triage.
- Built-in incident tracking via the `slabs_incidents` system table, `GET /_slabs/incidents`, `GET /_slabs/incidents/{id}`, and `POST /_slabs/incidents/{id}/resolve` for runtime errors (`http_5xx`, `panic`, `job_dead`) and slow operations (`slow_request`, `slow_job`).
- Per-route latency histograms (`p50`/`p95`/`p99`/`max`, slow request counts, and 5xx counts) in `GET /_slabs/metrics` and `Db::explain_query_plan` in `slabs-db` for asserting indexed SQLite query plans in co-located tests.
- `slabs incidents` CLI subcommand (`list`, `show`, `resolve`, `perf`) with `--json` output and `SLABS_URL`/`SLABS_METRICS_TOKEN` support in `slabs-cli`.
- Fail-closed `AppEnv` (`Development`, `Staging`, `Production`) configuration validation in `slabs-core` (`SLABS_ENV`, mandatory 32-byte random `SLABS_SECRET_KEY` in staging and production, opt-in `SLABS_CORS_ORIGINS`, and gated `SLABS_TRUST_PROXY`).
- Realtime `Presence` tracking in `slabs-realtime` for online room and document participants.
- Readiness and observability endpoints `GET /health/ready` and `GET /_slabs/metrics` in `slabs-http`.
- Static `[security]` analyzer inside `slabs check` with `cargo metadata` multi-level workspace discovery, checking SQL interpolation, unannotated `PreEscaped(`, `unsafe` code and `unsafe_code = "forbid"`, hardcoded secrets, `.unwrap()`/`.expect(` in `slabs/` and `jobs/`, missing co-located tests, `config.secret_key` reuse in webhook HMAC checks, WebSocket upgrades missing `validate_ws_origin`, manual `CONTENT_DISPOSITION` on blob downloads, `style=(format!` / `hx-vals=(format!` attribute injection, service-worker `fetch` listeners missing `self.location.origin`, and auth timing/session-fixation warnings.
- `slabs doctor` subcommand checking the Rust toolchain, `unsafe_code = "forbid"`, `schema.sql`, `.dockerignore`, `Dockerfile` hardening (`SLABS_ENV=production`, `SLABS_COOKIE_SECURE=true`, `--locked`, non-root `USER`, `/health/ready`), `SLABS_ENV`/`SLABS_SECRET_KEY`, and security scan status.
- `ClientIp` request-parts extractor and `RateLimiter::check_pair` dual IP + account rate limiter in `slabs-http` (re-exported in `slabs::http` and `slabs::prelude`).
- `Auth::rotate_session_in_tx` and `Auth::revoke_all_for_user_in_tx` in `slabs-auth` for transactional session rotation and full session + access-token revocation.
- `Webhooks::list_deliveries_for_scope` and `Webhooks::verify_signed_timestamped_webhook` in `slabs-webhooks` for tenant-scoped delivery listing and timestamp-bound inbound HMAC verification.
- `slabs deploy init --target <kamal|fly|vps>` generating production deployment templates for Kamal 2 (`config/deploy.yml`), Fly.io (`fly.toml`), and bare VPS hosts (`deploy/Caddyfile` and hardened `systemd` unit).
- Upgraded `slabs new app` output with versioned `slabs-framework = "0.3"` and `slabs-build = "0.3"` dependencies, `#[cfg(test)]` gating on `test_app()`, multi-stage `cargo-chef` `Dockerfile` with pinned Litestream `v0.3.13`, `docker-entrypoint.sh`, `.dockerignore`, finalized monochrome Rust Orange carved `S` monolith `assets/icon.svg`, and all five bundled `.claude/skills/` playbooks (including `fix-incident`).

### Security

- DNS-resolving SSRF guard on outbound webhooks in `slabs-webhooks` blocking private, loopback, link-local, and metadata IP addresses at connect time.
- Fetch Metadata CSRF protection (`Sec-Fetch-Site`) on state-changing browser requests in `slabs-http`, with explicit per-route `.skip_csrf()` opt-out on `SlabDef` instead of blanket `/webhooks/*` path exemptions so cookie-authenticated webhook management routes stay protected.
- Blob scope isolation via nullable `slabs_blobs.scope` (`Storage::put_scoped` and `Storage::get_scoped`) in `slabs-db`, `slabs-storage`, and `slabs-http`, tagging bug-report attachments with `"bug_report"` so general `/uploads/{blob_id}` handlers calling `get_scoped(id, None)` cannot leak incident screenshots.
- Offloaded Argon2id password hashing and verification onto `tokio::task::spawn_blocking` in `slabs-auth`.
- Safe blob serving defaults (`X-Content-Type-Options: nosniff` and safe `Content-Disposition` handling) in `slabs-storage` and `slabs-http`.
- Strict identifier, app name, route path, `HttpMethod` enum, and `[package]` TOML validation in `slabs-cli`.
- Hardened generated PWA service worker (`slabs/pwa/service_worker.rs`) with same-origin checks before caching or `clients.openWindow`, stale-while-revalidate for `/_slabs/vendor/`, and `try/catch` around `event.data.json()`.
- Least-privilege `permissions: { contents: read }` in generated `.github/workflows/ci.yml`.

## [0.2.0] - 2026-12-02

### Added

- Multi-field procedural validation (`Validate` and `SlabError::ValidationErrors`) in `slabs-core`.
- Purpose-bound signed expiring tokens (`Auth::sign_token` and `Auth::verify_token`) in `slabs-auth`.
- Cursor/keyset pagination (`Pagination`, `CursorPage`), transactional audit log (`AuditLog`, `AuditEntry`, `ctx.audit`), `slabs_idempotency_keys` and `slabs_audit_log` system tables, and `execute_sql_file` in `slabs-db`.
- Signed one-shot flash cookies (`Flash`, `FlashKind`, `htmx::set_flash`, `htmx::take_flash`, `htmx::flash_redirect`, `html::flash_banner`) and PWA `<head>` tags plus service-worker registration in `slabs-html`.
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
