# CLI commands and environment variables

Reference for every `slabs` CLI subcommand, flag, and `SLABS_*` environment variable in Slabs `v0.21.2`.

Pass `--app-dir <PATH>` before any subcommand to target another directory (defaults to `.`), or run directly from the workspace with `mise exec -- cargo run -p slabs-cli -- <subcommand>`.

## CLI subcommands

| Command | Flags | Action |
| --- | --- | --- |
| `slabs new app <name>` | `--dir <path>`, `--css <tailwind\|plain>` (default `tailwind`) | Generate a standalone Slabs app (`src/`, `slabs/`, `migrations/`, `schema.sql`, `seeds.sql`, `public/`, `assets/`, `tests/bombadil/`, `.agents/skills/`, `Dockerfile`, `litestream.yml`, CI workflow). `--css plain` skips Tailwind CSS and uses `html::Page::bare`. |
| `slabs new slab <feature> <name>` | `--method <verb>` (default `post`), `--path <route>`, `--html` | Create `slabs/<feature>/<name>.rs` with a starter guard and co-located test without editing existing files. `--html` generates a Maud + HTMX slab. |
| `slabs new bug-report` | `--feature <name>` (default `support`), `--name <stem>` (default `report_bug`) | Create an editable HTML/HTMX bug-report slab with up to 3 magic-byte-verified attachments, rate limits, scoped storage, `ctx.incidents` recording, and tests. |
| `slabs new job <name>` | None | Create `jobs/<name>.rs` (export optional `pub fn schedule() -> ScheduleDef` for recurring runs). |
| `slabs new migration <name>` | None | Create a UTC-timestamped SQL migration `migrations/<YYYYMMDDHHMMSS>_<slug>.sql` (+1s on collision). |
| `slabs fmt` | `--check` | Run `cargo fmt` plus `rustfmt --edition 2021` on all `.rs` files in `slabs/` and `jobs/`. |
| `slabs check` | `--workspace`, `--no-docs`, `--changed`, `--base <ref>`, `--slab <feature>/<action>`, `--explain`, `--strict-explain`, `--verbose` / `-v` | Run formatting, `[security]` scanner, offline `[sql]` schema and bind validation, optional `EXPLAIN QUERY PLAN` check, Clippy `-D warnings`, Rustdoc, doctests, and `cargo nextest` (or `cargo test`). Targeted `--changed` and `--slab` runs fail if a selected slab lacks tests (`--no-tests=fail`). |
| `slabs manifest` | `--json`, `--write <path>`, `--diff <snapshot_or_git_ref>`, `--fail-on-auth-downgrade` | Emit or diff the app's route, auth guard (`(csrf_token)` when action tokens are verified), SQL table, job, and test manifest. `--fail-on-auth-downgrade` exits non-zero on `[SECURITY]` downgrades. |
| `slabs doctor` | None | Verify Rust toolchain, `unsafe_code = "forbid"`, `schema.sql`, `.dockerignore`, Dockerfile hardening, `SLABS_ENV`, secret keys, `SLABS_PUBLIC_URL`, unknown `SLABS_*` env vars, `AGENTS.md`, `clippy.toml`, bundled skills, Bombadil, and `[security]` summary. |
| `slabs deploy init` | `--target <kamal\|fly\|vps>`, `--app <name>`, `--force` | Generate single-writer SQLite and Litestream deploy configs (`config/deploy.yml`, `fly.toml` + `.github/workflows/deploy.yml`, or `deploy/Caddyfile` + `systemd` unit). |
| `slabs docs path` | None | Print the path to offline Markdown docs bundled in `slabs-framework` for your `Cargo.lock`. |
| `slabs docs list` | None | List all bundled offline documentation topics. |
| `slabs docs read [topic]` | None | Print `INDEX.md` (when omitted) or the matching bundled Markdown guide to stdout. |
| `slabs list` | None | Print all compile-time discovered slabs and jobs. |
| `slabs job list` | None | Print discovered `jobs/*.rs` job names and schedules. |
| `slabs job run <name>` | `--payload <json>`, `--package <pkg>` | Run one background job once with full `AppCtx`, checkpoint SQLite, and exit. |
| `slabs css` | `--watch` | Compile `assets/input.css` to `assets/styles/app.css` with standalone `tailwindcss` v4. |
| `slabs dev` | `--package <name>` / `-p`, `--bind <addr>`, `--ephemeral`, `--no-seed` | Watch Tailwind CSS and run `cargo watch` (or `cargo run`). `--ephemeral` boots a throwaway seeded DB on `127.0.0.1:0`, prints `SLABS_EPHEMERAL_URL`, and cleans up on exit. |
| `slabs db migrate` | `--database-url <url>`, `--no-dump` | Create the 12 system tables, run `migrations/`, and refresh `schema.sql` locally. |
| `slabs db seed` | `--database-url <url>`, `--file <path>` | Run `seeds.sql` (or `--file`) against SQLite. |
| `slabs db dump-schema` | `--database-url <url>` | Write domain-only `schema.sql` via `Db::dump_schema_sql()` (uses ephemeral in-memory DB when `--database-url` is omitted). |
| `slabs db prepare` | `--database-url <url>`, `--package <name>` / `-p` | Generate offline `.sqlx/` metadata for `sqlx::query!` macros. |
| `slabs incidents list` | `--url`, `--token`, `--status <active\|open\|reopened\|resolved\|all>`, `--limit <n>`, `--json` | List incidents from `GET /_slabs/incidents` (reads `SLABS_URL` and `SLABS_METRICS_TOKEN`). |
| `slabs incidents show <id>` | `--url`, `--token`, `--json` | Fetch one incident, `recent_occurrences_json`, attachment IDs, and `repro_test`. |
| `slabs incidents resolve <id>` | `--sha <git_sha>`, `--url`, `--token` | Mark an incident resolved via `POST /_slabs/incidents/{id}/resolve`. |
| `slabs incidents perf` | `--url`, `--token`, `--json` | Print per-route `p50`/`p95`/`p99` latency, job stats, and active incident count from `/_slabs/metrics`. |
| `slabs verify init` | `--force` | Write `tests/bombadil/app.ts`, `tests/bombadil/ui-checks.js`, and `.agents/skills/verify-ui/SKILL.md`. |
| `slabs verify ui` | `--spec`, `--time-limit` (default `25s`), `--url`, `--trace`, `--package`/`-p`, `--env KEY=VALUE`, `--no-seed`, `--headed` | Run Bombadil browser property checks against an ephemeral sandbox (or `--url`). Driver timeouts or missing/empty traces fail as `INCOMPLETE` and keep traces. |
| `slabs skills sync` | `--check` | Refresh all 8 framework-owned skills and `build-ui` recipes in `.agents/skills/` and `.claude/skills` without touching app-owned specs or custom skills. |

## Runtime environment variables

Unknown `SLABS_*` variables trigger a warning in `development`/`test` and fail boot in `staging`/`production`. For typed Rust builders (`AppConfig::with_*`), see [Configuration](../getting-started/configuration.md).

### Core (`AppConfig::from_env` and `init_tracing`)

| Variable | Default | Description |
| --- | --- | --- |
| `SLABS_ENV` | `development` | `development`/`dev`, `test`, `staging`/`review`, or `production`/`prod`. Unrecognized values fail closed as `production`. |
| `SLABS_THEME` | `system` | Default theme (`system`, `light`, `dark`) stored in `ctx.config.default_theme`. |
| `SLABS_BIND` | `127.0.0.1:3000` | Socket bind address. When unset and `PORT` is set, binds `0.0.0.0:$PORT` in staging/prod and `127.0.0.1:$PORT` in dev/test. |
| `PORT` | Unset | Fallback port when `SLABS_BIND` is unset. |
| `SLABS_PUBLIC_URL` | Unset | Public origin (such as `https://status.example.com`) for emails, sitemaps, and canonical tags. Set in staging and production. |
| `SLABS_EPHEMERAL_URL` | Printed by `slabs dev --ephemeral` | Output URL (`http://127.0.0.1:<port>`) for ephemeral sandboxes. |
| `DATABASE_URL` | `sqlite://{app_name}.db?mode=rwc` | SQLite URL (`sqlite::memory:` for tests; `postgres://` fails closed with `400`). |
| `SLABS_SECRET_KEY` | Ephemeral in dev/test; required in staging/prod | Signing key (>= 32 bytes in staging/prod, cannot match dev sentinel). |
| `SLABS_PREVIOUS_SECRET_KEYS` | Unset | Comma-separated retiring keys accepted during signature verification (>= 32 bytes each in staging/prod). |
| `SLABS_STORAGE_DIR` | `./storage/{app_name}` | Local disk root for `StorageBackend::Local`. |
| `SLABS_ASSETS_DIR` | `./assets` | Static assets directory hashed at boot. |
| `SLABS_PUBLIC_DIR` | `./public` | Directory for replacement `{status}.html` error pages. |
| `SLABS_JOB_POLL_MS` | `500` | Job worker poll interval in ms (minimum `50`). |
| `SLABS_JOB_CONCURRENCY` | `4` | Total concurrent job worker tasks (minimum `1`). |
| `SLABS_JOB_QUEUE_WORKERS` | Unset | Comma-separated `queue=count` dedicated worker allocations (shared pool keeps at least `1`). |
| `SLABS_JOB_RETENTION_DAYS` | `7` | Days completed `slabs_jobs` rows stay before housekeeping purges them (`0` disables). |
| `SLABS_AUDIT_RETENTION_DAYS` | `90` | Days `slabs_audit_log` rows stay (`0` disables). |
| `SLABS_MAIL_OUTBOX_RETENTION_DAYS` | `30` | Days `slabs_mail_outbox` rows stay (`0` disables). |
| `SLABS_WEBHOOK_DELIVERY_RETENTION_DAYS` | `14` | Days `slabs_webhook_deliveries` rows stay (`0` disables). |
| `SLABS_WEBHOOK_DISABLE_AFTER_FAILURES` | `50` | Consecutive failed attempts before disabling an outbound webhook (`0` disables). |
| `SLABS_COOKIE_SECURE` | `true` (staging/prod), `false` (dev/test) | Sets `Secure`, uses `__Host-slabs_session`, and enables HSTS. |
| `SLABS_CSRF_ENFORCE` | `true` | Enforces Fetch Metadata and `Origin` CSRF checks on cookie mutations. |
| `SLABS_CORS_ORIGINS` | Unset | Comma-separated browser origins allowed for CORS and WebSockets. |
| `SLABS_TRUST_PROXY` | `false` | Allows `ClientIp` to read reverse-proxy headers. |
| `SLABS_TRUSTED_PROXY_HEADER` | Unset | Pins one edge IP header (`fly-client-ip`, `cf-connecting-ip`); auto-pins `fly-client-ip` when `FLY_APP_NAME` is set. |
| `SLABS_METRICS_TOKEN` | Unset | Bearer token protecting `/_slabs/metrics` and `/_slabs/incidents*` (404 when unset in staging/prod). |
| `SLABS_MAX_BODY_BYTES` | `4194304` (4 MiB) | Default request body cap (override per slab via `SlabDef::max_body_bytes`). |
| `SLABS_MAX_BLOB_BYTES` | `10485760` (10 MiB) | Maximum blob upload size in `slabs-storage`. |
| `SLABS_WEBHOOKS_LIVE` | `false` | Sends live HTTP outbound webhooks when `1` or `true`. |
| `SLABS_WEBHOOKS_ALLOW_LOCAL` | `false` | Allows outbound webhooks to private/loopback IPs (keep `false` in production). |
| `RUST_LOG` | `info,tower_http=info,sqlx=warn` | Tracing filter read by `init_tracing()`. |
| `SLABS_LOG_FORMAT` | Plain text | Set `json` for newline-delimited JSON logs. |

### Incidents, jobs, and shutdown

| Variable | Default | Description |
| --- | --- | --- |
| `SLABS_URL` | `http://127.0.0.1:3000` | Base URL for `slabs incidents`. |
| `SLABS_GIT_SHA` | Unset (falls back to Render/Railway/Fly env vars) | Commit SHA attached to incidents and occurrence history. |
| `SLABS_SLOW_REQUEST_MS` | `500` | Threshold in ms for `slow_request` incidents. |
| `SLABS_SLOW_JOB_MS` | `5000` | Threshold in ms for `slow_job` incidents. |
| `SLABS_INCIDENT_STALE_DAYS` | `30` | Days before inactive incidents auto-resolve and resolved `bug_report` blobs purge (`0` disables). |
| `SLABS_INCIDENT_WEBHOOK_URL` | Unset | Outbound webhook URL for `slabs.incident.v1` events. |
| `SLABS_INCIDENT_WEBHOOK_SECRET` | Unset | HMAC-SHA256 signing secret for `X-Slabs-Signature`. |
| `SLABS_RUN_JOB` | Unset | Execute one registered job once and exit without binding HTTP. |
| `SLABS_RUN_JOB_PAYLOAD` | `{}` | JSON payload for `SLABS_RUN_JOB`. |
| `SLABS_SHUTDOWN_TIMEOUT_SECS` | `15` | Bounded drain timeout on `SIGINT`/`SIGTERM` before WAL checkpoint and exit. |

### Mail transport (`MailTransport::from_env`)

Priority order: `SLABS_RESEND_API_KEY`, then `SLABS_SMTP_URL`, then `OutboxOnly`.

| Variable | Default | Description |
| --- | --- | --- |
| `SLABS_MAIL_FROM` | `noreply@{app_name}.local` | Default sender when `Email::from` is empty. |
| `SLABS_MAIL_MAX_PER_HOUR` | Unset | Optional rolling 1-hour global outbound email cap. |
| `SLABS_MAIL_MAX_PER_DAY` | Unset | Optional rolling 24-hour global outbound email cap. |
| `SLABS_MAIL_MAX_PER_SCOPE_DAY` | Unset | Optional per-scope 24-hour cap for non-auth emails (`send_with_quota`). |
| `SLABS_RESEND_API_KEY` | Unset | Enables Resend HTTP delivery. |
| `SLABS_RESEND_URL` | `https://api.resend.com/emails` | Overrides Resend API endpoint. |
| `SLABS_SMTP_URL` | Unset | Enables SMTP delivery via `lettre` (`smtps://user:pass@host`). |

### S3 object storage (`S3Config::from_env`)

Setting all three required variables selects `StorageBackend::S3`; otherwise `StorageBackend::Local` is used.

| Variable | Default | Description |
| --- | --- | --- |
| `SLABS_S3_BUCKET` | Required for S3 | Target S3 bucket name. |
| `SLABS_S3_ACCESS_KEY_ID` | Required for S3 | AWS SigV4 access key ID. |
| `SLABS_S3_SECRET_ACCESS_KEY` | Required for S3 | AWS SigV4 secret access key. |
| `SLABS_S3_REGION` | `us-east-1` | SigV4 signing region (`auto` for Cloudflare R2). |
| `SLABS_S3_ENDPOINT` | `https://s3.<region>.amazonaws.com` | Base endpoint URL without trailing slash (S3, R2, MinIO, Tigris, Garage). |
