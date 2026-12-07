# CLI commands and environment variables

This reference documents every `slabs` CLI subcommand, flag, typed `AppConfig` builder, and runtime environment variable read by Slabs `v0.18.1`.

## CLI global options

Pass `--app-dir <PATH>` before any subcommand to target an app directory outside the current working directory (defaults to `.`):

```bash
slabs --app-dir examples/campfire list
```

When running directly from the Slabs workspace without installing the binary, invoke it via Cargo:

```bash
mise exec -- cargo run -p slabs-cli -- --app-dir examples/campfire list
```

## CLI subcommands

| Command | Flags | Action |
| --- | --- | --- |
| `slabs new app <name>` | `--dir <path>`, `--css <tailwind\|plain>` (default `tailwind`) | Create a standalone PWA-ready Slabs app (`#[cfg(test)]` `test_app()`, `.with_schedules(collect_schedules())` in `src/lib.rs`, `[profile.dev.package."*"] debug = false`, starter and PWA slabs, starter `tests/bombadil/app.ts` UI property spec, `.gitignore` ignoring compiled `assets/styles/app.css`, `cargo-chef` + Tailwind CSS `v4.1.4` + Litestream `v0.3.13` `Dockerfile`, `docker-entrypoint.sh`, `.dockerignore`, `litestream.yml`, `seeds.sql`, bundled `.agents/skills/` + `.claude/skills` symlink, `CLAUDE.md`, and least-privilege CI with Tailwind + Bombadil). Pass `--css plain` to write authored CSS directly to `assets/styles/app.css` with `html::Page::bare` and a Tailwind-free `Dockerfile`. |
| `slabs new slab <feature> <name>` | `--method <verb>` (default `post`), `--path <route>` (default `/api/<feature>/<name>`, or `/<feature>/<name>` with `--html`), `--html` | Validate identifiers and route syntax, then create `slabs/<feature>/<name>.rs` with a starter guard and co-located test without editing any existing file. Pass `--html` to scaffold a Maud + HTMX server-rendered slab instead of JSON. |
| `slabs new bug-report` | `--feature <name>` (default `support`), `--name <stem>` (default `report_bug`) | Create `slabs/<feature>/<name>.rs` with a zero-JS HTML/HTMX multipart form (up to 3 attachments: PNG, JPEG, WebP, GIF, TXT, or LOG; 5 MiB per file, 10 MiB total, 11 MiB route limit, server-side magic-byte verification, 5 reports per 15 minutes rate limit per IP and user, stored via `ctx.storage.put_scoped("bug_report", ...)`), server-side `user_id`, sanitized `Referer` path, `User-Agent`, `ctx.incidents` recording, and co-located tests. |
| `slabs new job <name>` | None | Create `jobs/<name>.rs` without editing any existing file. Export optional `pub fn schedule() -> ScheduleDef` to auto-register a recurring schedule via `collect_schedules()`. |
| `slabs new migration <name>` | None | Create a UTC-timestamped SQL migration `migrations/<YYYYMMDDHHMMSS>_<slug>.sql` (bumping by +1s on collision) without editing any existing file so parallel agents never collide on sequential numbers. |
| `slabs fmt` | `--check` | Run `cargo fmt` on the crate and `rustfmt --edition 2021` on every `.rs` file in `slabs/` and `jobs/`. With `--check`, exits non-zero if any file needs formatting. |
| `slabs check` | `--workspace`, `--no-docs`, `--changed`, `--base <ref>`, `--slab <feature>/<action>`, `--explain`, `--strict-explain`, `--verbose` / `-v` | Run the full CI suite (formatting, `[security]` static analyzer including `possible-idor`, automatic offline `[sql]` syntax, schema, and `?`/`.bind(...)` count validation when `migrations/` or `schema.sql` exists, optional `--explain` / `--strict-explain`, Clippy `-D warnings`, Rustdoc `-D warnings`, doctests, and `cargo nextest` or `cargo test`). Warning rules with more than 3 findings collapse into one summary line unless `--verbose` / `-v` is passed; all errors print in full. `--changed [--base <ref>]` and `--slab <feature>/<action>` run targeted formatting, `[security]`, `[sql]`, optional `[explain]`, reject any targeted slab lacking a co-located `#[cfg(test)]` test, and invoke `cargo nextest run --no-tests=fail`. `[sql]` prepares every static `SELECT`, `WITH`, `INSERT`, `UPDATE`, `DELETE`, and `REPLACE` query via `Db::validate_sql` and checks `?` placeholder vs chained `.bind(...)` counts (`// slabs:allow-sql: <reason>` opts out). `--explain` and `--strict-explain` run SQLite `EXPLAIN QUERY PLAN` on static read queries (`// slabs:allow-scan: <reason>` opts out). |
| `slabs manifest` | `--json`, `--write <path>`, `--diff <snapshot_or_git_ref>`, `--fail-on-auth-downgrade` | Emit a deterministic route, auth guard, SQL table, job, and test contract summary for `--app-dir`. `--write <path>` saves a snapshot file. `--diff <snapshot_or_git_ref>` compares against a snapshot or git ref and flags removed routes and `[SECURITY]` auth guard downgrades. Slabs that call `html::verify_action_token` or `html::verify_csrf` show `(csrf_token)` next to their auth guard. Pass `--fail-on-auth-downgrade` with `--diff` to exit non-zero on any auth downgrade, newly enabled `skip_csrf`, or removed `csrf_token` check. |
| `slabs doctor` | None | Check the Rust toolchain, `unsafe_code = "forbid"`, `schema.sql`, `.dockerignore`, `dockerfile-hardening`, `SLABS_ENV`, `SLABS_SECRET_KEY`, `SLABS_PREVIOUS_SECRET_KEYS`, `SLABS_PUBLIC_URL` (warns when unset in staging or production), unknown `SLABS_*` env vars, `AGENTS.md` offline-docs discovery, `clippy.toml` guardrails, bundled `.agents/skills/` freshness, `tests/bombadil/*.ts` and `bombadil` availability, `tests/formal_*.rs` Stateright formal model discovery, and the `[security]` static scan summary. |
| `slabs deploy init` | `--target <kamal\|fly\|vps>`, `--app <name>`, `--force` | Generate single-writer SQLite and Litestream deployment templates (`config/deploy.yml` for Kamal 2 with `boot.limit: 1` and `kamal-proxy` buffering, `fly.toml` for Fly.io with `strategy = "immediate"` plus a `.github/workflows/deploy.yml` that builds the image in GitHub Actions after CI passes and has Fly.io release it, or `deploy/Caddyfile` plus a hardened `systemd` unit for a bare Linux VPS). |
| `slabs docs path` | None | Print the path to the offline Markdown documentation directory bundled inside the `slabs-framework` version pinned in `Cargo.lock`. |
| `slabs docs list` | None | List all bundled offline Markdown documentation topics for the installed `slabs-framework` version. |
| `slabs docs read [topic]` | None | Print `INDEX.md` (when `topic` is omitted) or the matching bundled Markdown guide (by exact path, filename stem, or unique substring) to stdout. |
| `slabs list` | None | Print all compile-time discovered slabs and background jobs in `--app-dir`. |
| `slabs job list` | None | Print discovered `jobs/*.rs` job names and schedule status. |
| `slabs job run <name>` | `--payload <json>`, `--package <pkg>` | Execute one discovered background job with full `AppCtx`, checkpoint SQLite, and exit. |
| `slabs css` | `--watch` | Compile `assets/input.css` to `assets/styles/app.css` with the standalone `tailwindcss` v4 binary (minified one-shot by default, or continuous with `--watch`). |
| `slabs dev` | `--package <name>` / `-p`, `--bind <addr>`, `--ephemeral`, `--no-seed` | Compile Tailwind CSS, run `tailwindcss --watch`, and run `cargo watch` (or `cargo run` when `cargo-watch` is absent). With `--ephemeral`, boots a throwaway SQLite database seeded from `seeds.sql` (skipped with `--no-seed`) on `127.0.0.1:0`, prints `SLABS_EPHEMERAL_URL`, and cleans up temporary files on exit. |
| `slabs db migrate` | `--database-url <url>` (env: `DATABASE_URL`), `--no-dump` | Create all 12 SQLite system tables, apply SQL migrations from `<app_dir>/migrations`, and automatically refresh `<app_dir>/schema.sql` locally (skipped with `--no-dump` or in `staging`/`production`). |
| `slabs db seed` | `--database-url <url>` (env: `DATABASE_URL`), `--file <path>` (optional) | Run an idempotent SQL seed file (defaults to `<app_dir>/seeds.sql`) against SQLite. |
| `slabs db dump-schema` | `--database-url <url>` (optional) | Write a deterministic domain-only SQLite schema snapshot to `<app_dir>/schema.sql` via `Db::dump_schema_sql()`. When `--database-url` is omitted and `migrations/` has SQL files, migrates an ephemeral `sqlite::memory:` DB so output never depends on a local `.db` file. |
| `slabs db prepare` | `--database-url <url>` (optional, env: `DATABASE_URL`), `--package <name>` / `-p` | Generate offline `.sqlx/` metadata for compile-time `sqlx::query!` checks. Defaults to a temporary SQLite database migrated from `<app_dir>/migrations`. |
| `slabs incidents list` | `--url <url>` (env: `SLABS_URL`), `--token <token>` (env: `SLABS_METRICS_TOKEN`), `--status <active\|open\|reopened\|resolved\|all>` (default `active`), `--limit <n>`, `--json` | List incidents from `GET /_slabs/incidents`, ordered by `last_seen_at DESC`. |
| `slabs incidents show <id>` | `--url <url>` (env: `SLABS_URL`), `--token <token>` (env: `SLABS_METRICS_TOKEN`), `--json` | Fetch one incident from `GET /_slabs/incidents/{id}`, including `source_file`, `repro_hint`, `recent_occurrences_json`, attachment IDs, and a ready-to-paste `repro_test` Rust skeleton. |
| `slabs incidents resolve <id>` | `--sha <git_sha>`, `--url <url>` (env: `SLABS_URL`), `--token <token>` (env: `SLABS_METRICS_TOKEN`) | Mark an incident `resolved` via `POST /_slabs/incidents/{id}/resolve` with an optional deployed commit SHA. |
| `slabs incidents perf` | `--url <url>` (env: `SLABS_URL`), `--token <token>` (env: `SLABS_METRICS_TOKEN`), `--json` | Print per-route `p50`/`p95`/`p99` latency percentiles, job queue stats, and active incident count from `GET /_slabs/metrics`. |
| `slabs verify init` | `--force` | Scaffold `tests/bombadil/app.ts` with Slabs LTL browser invariants, `tests/bombadil/ui-checks.js` with targeted browser inspection helpers and `.agents/skills/verify-ui/SKILL.md`. |
| `slabs verify ui` | `--spec <path>`, `--time-limit <dur>` (default `25s`), `--url <origin>`, `--trace <path>`, `--package <name>` / `-p`, `--env KEY=VALUE` (repeatable), `--no-seed`, `--headed`, `--skip-seo-check` | Rebuild stale Tailwind CSS if needed, boot an isolated ephemeral instance of the app (unless `--url` is passed; pass `--no-seed` to skip `seeds.sql`), wait for `GET /health/ready`, crawl up to 200 public pages and fail on conflicting canonical, noindex, robots.txt, and sitemap signals (unless `--skip-seo-check` is passed), run standalone `bombadil` (zero Node.js) against `tests/bombadil/*.ts`, print explored state count, and clean up the ephemeral sandbox on exit. |
| `slabs verify model` | `--model <name>`, `--package <name>` / `-p` | Discover and execute Stateright formal state-machine model integration tests (`tests/formal_*.rs`) via `cargo nextest run` (or `cargo test`), optionally filtered to a single model target. |
| `slabs skills sync` | `--check` | Install or refresh all eight framework-owned skills and their supporting UI recipes in `.agents/skills/` and keep `.claude/skills` synced without overwriting app-owned specs (`tests/bombadil/*.ts`, `tests/formal_*.rs`) or custom skills. Pass `--check` in CI to fail if bundled skills are missing or out of date. |

## Local verification CLI contracts

The local verification commands operate directly on the repository without external services:

- `slabs check` (including `--changed [--base <ref>]` and `--slab <feature>/<action>`) runs automatic offline `[sql]` validation whenever `migrations/` or `schema.sql` exists, preparing every static `SELECT`, `WITH`, `INSERT`, `UPDATE`, `DELETE`, and `REPLACE` query in `slabs/` and `jobs/` via `Db::validate_sql` against an ephemeral in-memory SQLite database and failing on definite `?` placeholder vs chained `.bind(...)` count mismatches. Add `// slabs:allow-sql: <reason>` on the same line or directly above a query to opt out.
- `slabs check` enforces that every slab either calls an auth guard (`require_session`, `require_admin`, `require_auth`, `require_write_auth`) or declares `.public()` on `SlabDef` (`missing-auth-guard` hard error; `// slabs:allow-public: <reason>` also opts out), and flags authenticated non-admin slabs with `{param}` paths that query domain tables without visible ownership or tenant scoping (`possible-idor` warning; add `// slabs:allow-unscoped: <reason>` to opt out). Warning rules with more than 3 findings collapse into one summary line by default; pass `--verbose` or `-v` to print every warning while errors always print in full.
- `slabs check --changed [--base <ref>]` and `slabs check --slab <feature>/<action>` limit formatting, `[security]` scanning, `[sql]` validation, optional `--explain` checks, and `cargo-nextest` execution to modified or named slab files. Targeted runs fail if any selected slab lacks a co-located `#[cfg(test)]` test and pass `--no-tests=fail` to `cargo nextest`.
- `slabs check --explain` (warning mode) and `slabs check --strict-explain` (non-zero exit on violation) boot an in-memory SQLite database from `migrations/` or `schema.sql`, run `EXPLAIN QUERY PLAN` on static `SELECT` and `WITH` queries extracted from `slabs/` and `jobs/`, and flag unintended full-table `SCAN`s. Add `// slabs:allow-scan: <reason>` immediately above an intentional scan to suppress the finding.
- `slabs manifest [--json] [--write <path>] [--diff <snapshot_or_git_ref>] [--fail-on-auth-downgrade]` extracts a deterministic route, auth guard, table, job, and test manifest. `--diff` flags removed routes and marks auth guard downgrades with `[SECURITY]`, and `--fail-on-auth-downgrade` exits non-zero when any `[SECURITY]` downgrade appears.
- `slabs dev --ephemeral` binds `127.0.0.1:0` against a throwaway SQLite database seeded from `seeds.sql`, prints `SLABS_EPHEMERAL_URL=http://127.0.0.1:<port>` to stdout, and removes temporary files on exit.

## Configure app policy in Rust vs. environment variables

Slabs splits configuration into two buckets without adding YAML or TOML config files:

1. **Secrets and deployment topology stay in environment variables**: `SLABS_ENV`, `DATABASE_URL`, `SLABS_BIND`/`PORT`, `SLABS_PUBLIC_URL`, `SLABS_SECRET_KEY`, `SLABS_PREVIOUS_SECRET_KEYS`, `SLABS_METRICS_TOKEN`, `SLABS_STORAGE_DIR`, `SLABS_ASSETS_DIR`, `SLABS_PUBLIC_DIR`, `SLABS_S3_*`, `SLABS_RESEND_*`, `SLABS_SMTP_URL`, `SLABS_INCIDENT_NOTIFY_EMAIL`, and `SLABS_INCIDENT_WEBHOOK_*`.
2. **Application policy lives in typed Rust in `src/main.rs`** using `AppConfig::with_*` builders on top of `AppConfig::from_env(...)` (while still letting operators override individual values with env vars during incidents):

```rust
let config = slabs::AppConfig::from_env("campfire")
    .with_job_concurrency(8)
    .with_job_retention_days(14)
    .with_max_body_bytes(8 * 1024 * 1024)
    .with_slow_request_ms(300)
    .with_trust_proxy(true);
```

Available typed builders on `AppConfig` include `with_bind_addr`, `with_public_url`, `with_theme`, `with_cookie_secure`, `with_csrf_enforce`, `with_trust_proxy`, `with_trusted_proxy_header`, `with_cors_origins`, `with_max_body_bytes`, `with_max_blob_bytes`, `with_max_password_chars`, `with_job_concurrency`, `with_job_poll_interval_ms`, `with_job_retention_days`, `with_audit_retention_days`, `with_mail_outbox_retention_days`, `with_webhook_delivery_retention_days`, `with_mail_max_per_hour`, `with_mail_max_per_day`, `with_mail_max_per_scope_day`, `with_slow_request_ms`, `with_slow_job_ms`, `with_incident_notify_email`, `with_incident_notify_emails`, `with_incident_stale_days`, `with_webhooks_live`, `with_webhooks_allow_local`, `with_webhook_disable_after_failures`, `with_shutdown_timeout_secs`, and `with_public_dir`.

### Unknown `SLABS_*` environment variable detection

`AppConfig::from_env` checks every `SLABS_*` variable in the process environment against `AppConfig::KNOWN_SLABS_ENV_VARS` to catch misspelled variables (such as `SLABS_TRUST_PROXIES=true` or `SLABS_MAX_BODY_SIZE`):

- In `development` and `test`, unknown `SLABS_*` variables log a warning via `tracing::warn!` and show `[WARN]` in `slabs doctor`.
- In `staging` and `production`, `AppConfig::validate()` fails closed at boot and `slabs doctor` exits with `[FAIL]`.

## Runtime environment variables

### Core (`slabs-core::AppConfig::from_env` and `slabs::init_tracing`)

| Variable | Default | Description |
| --- | --- | --- |
| `SLABS_ENV` | `development` | Deployment environment (`development` / `dev`, `test`, `staging` / `review`, `production` / `prod`). Unrecognized values fail closed as `production` and fail `AppConfig::validate()`. `staging` and `production` enforce fail-closed validation in `AppConfig::validate()`. |
| `SLABS_THEME` | `system` | Default app-level color theme (`system`, `light`, or `dark`) stored in `ctx.config.default_theme`. `system` follows OS `prefers-color-scheme` with zero JS and no UI toggle; `light` emits pure single-theme HTML with no dark classes. |
| `SLABS_BIND` | `127.0.0.1:3000` (or `0.0.0.0:$PORT` / `127.0.0.1:$PORT` when `PORT` is set) | Socket address passed to `TcpListener::bind`. When unset and `PORT` is set, binds `0.0.0.0:<PORT>` in `staging`/`production` and `127.0.0.1:<PORT>` in `development`/`test`. |
| `SLABS_PUBLIC_URL` | Unset | Public HTTP(S) origin (such as `https://status.example.com`) used by `ctx.public_base_url` and `ctx.public_url` to build full links in emails, callbacks, sitemaps, and canonical tags. Validated by `AppConfig::validate()`. Set it in staging and production: without it, links take their host from each request's `Host` header, `ctx.cache_control_for_public_urls` returns `no-store`, `slabs doctor` warns, and `SlabsApp::boot` logs a warning. |
| `PORT` | Unset | Fallback port honored when `SLABS_BIND` is unset (used by Render, Railway, and local multi-app runs). |
| `SLABS_EPHEMERAL_URL` | Printed by `slabs dev --ephemeral` | Output variable (`http://127.0.0.1:<port>`) printed to stdout once an ephemeral local dev server is listening, for use by parallel browser tests and scripts. |
| `DATABASE_URL` | `sqlite://{app_name}.db?mode=rwc` | SQLite connection URL. `sqlite::memory:` uses a shared in-memory connection. `postgres://` and `postgresql://` URLs fail closed in `Db::connect` with `400 Bad Request`. |
| `SLABS_SECRET_KEY` | Ephemeral random 32-byte key in dev/test; required in staging/prod | Signing key for cookies, magic links, tokens, and HMAC digests. In `staging` and `production`, boot fails if unset, shorter than 32 bytes, or equal to the legacy dev sentinel. |
| `SLABS_PREVIOUS_SECRET_KEYS` | Unset | Optional comma-separated previous signing keys accepted during HMAC verification (`verify_with_domain`, `verify_token`, flash cookies, and CSRF tokens) for zero-downtime key rotation. Each entry must be at least 32 bytes in `staging` and `production`. |
| `SLABS_STORAGE_DIR` | `./storage/{app_name}` | Local filesystem root for `StorageBackend::Local`. |
| `SLABS_ASSETS_DIR` | `./assets` (or `./examples/{app_name}/assets`) | Directory scanned at boot by `Assets::from_dir`. |
| `SLABS_PUBLIC_DIR` | `./public` | Directory of replacement static error pages. `404.html`, `422.html`, `500.html`, or any other `{status}.html` replaces the built-in page for that status. `500.html` also covers other 5xx responses that have no file of their own. Missing files use the built-in pages. Override in code with `AppConfig::with_public_dir`. |
| `SLABS_JOB_POLL_MS` | `500` | Background job worker poll interval in milliseconds (minimum `50`). |
| `SLABS_JOB_CONCURRENCY` | `4` | Maximum concurrent background job worker tasks (minimum `1`). |
| `SLABS_JOB_QUEUE_WORKERS` | Unset | Comma-separated `queue=count` pairs, such as `alerts=1,webhooks=1`. Each listed queue gets its own workers, which run only jobs whose `JobDef` uses that queue. The other `SLABS_JOB_CONCURRENCY` workers, at least `1`, run every other job. Unset runs every job on one shared pool. |
| `SLABS_JOB_RETENTION_DAYS` | `7` | Days completed (`status = 'done'`) rows in `slabs_jobs` are retained before automatic hourly housekeeping purges them. Set to `0` to disable pruning. Pending, running, and dead-letter jobs are never purged. |
| `SLABS_AUDIT_RETENTION_DAYS` | `90` | Days rows in `slabs_audit_log` are retained before automatic hourly housekeeping purges them. Set to `0` to disable pruning. |
| `SLABS_MAIL_OUTBOX_RETENTION_DAYS` | `30` | Days rows in `slabs_mail_outbox` are retained before automatic hourly housekeeping purges them. Set to `0` to disable pruning. |
| `SLABS_WEBHOOK_DELIVERY_RETENTION_DAYS` | `14` | Days rows in `slabs_webhook_deliveries` are retained before automatic hourly housekeeping purges them. Set to `0` to disable pruning. |
| `SLABS_WEBHOOK_DISABLE_AFTER_FAILURES` | `50` | Consecutive failed delivery attempts after which `deliver_http` sets an outbound webhook inactive and stamps `disabled_at`. A 2xx response resets the count. Set to `0` to never disable webhooks. |
| `SLABS_COOKIE_SECURE` | `true` in `staging`/`production`, `false` in `development`/`test` | Sets `Secure` on cookies, names the session cookie `__Host-slabs_session`, and enables the `Strict-Transport-Security` header. |
| `SLABS_CSRF_ENFORCE` | `true` | Enables Fetch Metadata (`Sec-Fetch-Site`) and `Origin` CSRF checks on cookie-authenticated mutations, including rejection of mutations that carry neither header. |
| `SLABS_CORS_ORIGINS` | Unset (no CORS headers) | Comma-separated allowlist of browser origins permitted for cross-origin requests and WebSockets. |
| `SLABS_TRUST_PROXY` | `false` | Allows `client_ip` and `ClientIp` to read reverse-proxy IP headers. Enable only behind a trusted reverse proxy. |
| `SLABS_TRUSTED_PROXY_HEADER` | Unset | Pins the single edge header name trusted when `SLABS_TRUST_PROXY=true` (such as `fly-client-ip` or `cf-connecting-ip`). When unset, it defaults to `fly-client-ip` if Fly.io's `FLY_APP_NAME` is set; otherwise `client_ip` uses the rightmost valid `X-Forwarded-For` entry and ignores edge headers such as `Fly-Client-IP` and `CF-Connecting-IP`. |
| `SLABS_METRICS_TOKEN` | Unset | Bearer token protecting `GET /_slabs/metrics` and the four `/_slabs/incidents*` endpoints, and read by `slabs incidents`. In `staging` and `production`, these endpoints return `404` when unset. |
| `SLABS_MAX_BODY_BYTES` | `4194304` (4 MiB) | Default maximum HTTP request body size enforced per route via `DefaultBodyLimit` and `RequestBodyLimitLayer`. Override per slab with `SlabDef::max_body_bytes(limit)`. |
| `SLABS_MAX_BLOB_BYTES` | `10485760` (10 MiB) | Maximum blob upload size enforced by `slabs-storage` (`put`, `put_scoped`, `put_stream`, and `put_scoped_stream`, aborting streams immediately on overflow). |
| `SLABS_MAX_PASSWORD_CHARS` | `128` | Maximum password length in Unicode scalar characters accepted by `Auth::hash_password` (`1..=1024`, exposed as `ctx.auth.max_password_chars()`). Verification (`verify_password` and `verify_password_constant_time`) keeps only the fixed `MAX_PASSWORD_BYTES` (1024-byte) ceiling so lowering this setting never locks out existing accounts. |
| `SLABS_WEBHOOKS_LIVE` | `false` | Sends live HTTP requests for outbound webhooks when `"1"` or `"true"`. When `false`, marks deliveries `200` in the outbox without network I/O. |
| `SLABS_WEBHOOKS_ALLOW_LOCAL` | `false` | Permits outbound webhooks to target loopback or private addresses when `"1"` or `"true"`. Leave `false` in production. |
| `RUST_LOG` | `info,tower_http=info,sqlx=warn` | Tracing filter read by `slabs::init_tracing()`. |
| `SLABS_LOG_FORMAT` | Plain text | Set to `json` (case-insensitive) to emit newline-delimited JSON logs. |

### Incidents and performance

| Variable | Default | Description |
| --- | --- | --- |
| `SLABS_URL` | `http://127.0.0.1:3000` | Base URL read by `slabs incidents` subcommands. |
| `SLABS_GIT_SHA` | Unset (falls back to `RENDER_GIT_COMMIT`, `RAILWAY_GIT_COMMIT_SHA`, `FLY_IMAGE_REF`) | Deployment commit SHA attached to recorded incidents and each `recent_occurrences_json` ring-buffer entry (`seen_at`, `git_sha`, `request_id`, `latency_ms`). |
| `SLABS_SLOW_REQUEST_MS` | `500` | HTTP latency threshold in milliseconds for recording `slow_request` incidents. |
| `SLABS_RUN_JOB` | None | When set, `SlabsApp::serve` executes that single registered job once and exits without binding HTTP. |
| `SLABS_RUN_JOB_PAYLOAD` | `{}` | JSON payload passed to `SLABS_RUN_JOB`. |
| `SLABS_SHUTDOWN_TIMEOUT_SECS` | `15` | Maximum total seconds to drain in-flight HTTP requests and background workers on `SIGINT`/`SIGTERM` (after signaling active SSE/WebSocket streams to close) before checkpointing SQLite and exiting. |
| `SLABS_SLOW_JOB_MS` | `5000` | Background job latency threshold in milliseconds for recording `slow_job` incidents. |
| `SLABS_INCIDENT_STALE_DAYS` | `30` | Auto-resolves `open` and `reopened` incidents with no new occurrences after this many days during automatic hourly housekeeping, and deletes `bug_report`-scoped blobs belonging to stale `resolved` incidents past this window (plus unreferenced `bug_report` blobs older than 1 hour). Set to `0` to disable both. |
| `SLABS_INCIDENT_NOTIFY_EMAIL` | Unset | Email address or comma-/semicolon-separated list of recipient addresses notified via `ctx.mail` on `incident.opened` and `incident.reopened` (covers runtime crashes, slow routes/jobs, and `user_bug_report` incidents). Invalid entries are logged and skipped. |
| `SLABS_INCIDENT_WEBHOOK_URL` | Unset | Outbound webhook URL notified on `incident.opened`, `incident.reopened`, and `incident.resolved` (`slabs.incident.v1`). |
| `SLABS_INCIDENT_WEBHOOK_SECRET` | Unset | HMAC-SHA256 signing secret used to emit `X-Slabs-Signature: sha256=<hex>` on incident webhooks. |

### Mail transport (`slabs-mail::MailTransport::from_env`)

Selection priority order is `SLABS_RESEND_API_KEY`, then `SLABS_SMTP_URL`, then `OutboxOnly`.

| Variable | Default | Description |
| --- | --- | --- |
| `SLABS_MAIL_FROM` | `noreply@{app_name}.local` | Default sender address used by `ctx.mail.default_from()` when `Email::from` is empty. Set to a verified domain address when using Resend or SMTP in production. |
| `SLABS_MAIL_MAX_PER_HOUR` | Unset | Optional global rolling 1-hour cap on outbound emails enforced by `Mailer::send` (returns HTTP 429) and `Mailer::send_with_quota` (returns `Ok(None)`). |
| `SLABS_MAIL_MAX_PER_DAY` | Unset | Optional global rolling 24-hour cap on outbound emails enforced by `Mailer::send` and `Mailer::send_with_quota`. |
| `SLABS_MAIL_MAX_PER_SCOPE_DAY` | Unset | Optional per-scope 24-hour cap applied to non-auth emails in `Mailer::send_with_quota` (`is_auth_email = false`). Counts come from the `scope` column of `slabs_mail_outbox`, so they survive restarts. |
| `SLABS_RESEND_API_KEY` | Unset | Enables Resend HTTP API delivery (`MailTransport::Resend`). |
| `SLABS_RESEND_URL` | `https://api.resend.com/emails` | Overrides the Resend API endpoint URL. |
| `SLABS_SMTP_URL` | Unset | Enables SMTP delivery via `lettre` (such as `smtps://user:pass@smtp.host`). |

### S3 object storage (`slabs-storage::S3Config::from_env`)

When all three required variables are set, `AppCtx::connect` selects `StorageBackend::S3`. Otherwise it uses `StorageBackend::Local`.

| Variable | Default | Description |
| --- | --- | --- |
| `SLABS_S3_BUCKET` | Required for S3 | Target S3 bucket name (must be non-empty). |
| `SLABS_S3_ACCESS_KEY_ID` | Required for S3 | AWS SigV4 access key ID. |
| `SLABS_S3_SECRET_ACCESS_KEY` | Required for S3 | AWS SigV4 secret access key. |
| `SLABS_S3_REGION` | `us-east-1` | AWS SigV4 signing region (such as `auto` for Cloudflare R2). |
| `SLABS_S3_ENDPOINT` | `https://s3.<region>.amazonaws.com` | Base endpoint URL without a trailing slash for AWS S3, R2, MinIO, Tigris, or Garage. |
