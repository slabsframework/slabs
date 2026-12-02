# CLI commands and environment variables

This reference documents every `slabs` CLI subcommand, flag, and runtime environment variable read by Slabs crates.

## CLI global options

Pass `--app-dir <PATH>` before any subcommand to target an app directory outside the current working directory (defaults to `.`).

```bash
slabs --app-dir examples/campfire list
```

When running from the Slabs workspace without installing the binary, invoke it via Cargo:

```bash
mise exec -- cargo run -p slabs-cli -- --app-dir examples/campfire list
```

## CLI subcommands

| Command | Flags | Action |
| --- | --- | --- |
| `slabs new app <name>` | `--dir <path>` | Create a standalone Slabs app with `Cargo.toml`, Clippy defaults, `build.rs`, `src/lib.rs`, `src/main.rs`, starter page and PWA slabs (`slabs/pwa/manifest.rs`, `slabs/pwa/service_worker.rs`), `assets/input.css`, `assets/icon.svg`, `Dockerfile`, `litestream.yml`, `seeds.sql`, and CI workflow. |
| `slabs new slab <feature> <name>` | `--method <verb>` (default `post`), `--path <route>` (default `/api/<feature>/<name>`) | Create `slabs/<feature>/<name>.rs` without modifying any existing file. |
| `slabs new job <name>` | None | Create `jobs/<name>.rs` without modifying any existing file. |
| `slabs fmt` | `--check` | Run `cargo fmt` on the crate and `rustfmt --edition 2021` on every `.rs` file in `slabs/` and `jobs/`. With `--check`, exits non-zero if any file needs formatting. |
| `slabs check` | `--workspace`, `--no-docs` | Run the full 5-step CI check suite: formatting (`cargo fmt --check` + discovered `slabs/`/`jobs/`), `cargo clippy --all-targets -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps`, `cargo test --doc`, and `cargo nextest run` (or `cargo test`). Auto-detects Cargo workspaces. |
| `slabs list` | None | Print all compile-time discovered slabs and background jobs in `--app-dir`. |
| `slabs css` | `--watch` | Compile `assets/input.css` to `assets/styles/app.css` using the standalone `tailwindcss` binary (minified one-shot by default, or continuous with `--watch`). |
| `slabs dev` | `--package <name>` / `-p`, `--bind <addr>` | Compile Tailwind CSS, run `tailwindcss --watch`, and run `cargo watch` (or `cargo run` when `cargo-watch` is not installed). |
| `slabs db migrate` | `--database-url <url>` (env: `DATABASE_URL`) | Create all 11 system tables and apply SQL migrations from `<app_dir>/migrations` to SQLite or PostgreSQL. |
| `slabs db seed` | `--database-url <url>` (env: `DATABASE_URL`), `--file <path>` (optional) | Run an idempotent SQL seed file (defaults to `<app_dir>/seeds.sql`) against SQLite or PostgreSQL. |
| `slabs db dump-schema` | `--database-url <url>` (env: `DATABASE_URL`) | Write the live database schema snapshot to `<app_dir>/schema.sql` for SQLite or PostgreSQL. |
| `slabs db prepare` | `--database-url <url>` (optional, env: `DATABASE_URL`), `--package <name>` / `-p` | Generate offline `.sqlx/` metadata for compile-time `sqlx::query!` checks. Defaults to a temporary SQLite database migrated from `<app_dir>/migrations`. |

## Runtime environment variables

### Core (`slabs-core::AppConfig::from_env` and `slabs::init_tracing`)

| Variable | Default | Description |
| --- | --- | --- |
| `SLABS_BIND` | `127.0.0.1:3000` | Socket address passed to `TcpListener::bind`. |
| `DATABASE_URL` | `sqlite://{app_name}.db?mode=rwc` | Database connection URL. `sqlite::memory:` uses a shared in-memory connection. |
| `SLABS_SECRET_KEY` | Development-only fallback string | Signing key for HMAC digests, CSRF tokens, and secrets. Set a random 32+ byte secret in production. |
| `SLABS_STORAGE_DIR` | `./storage/{app_name}` | Local filesystem root for `StorageBackend::Local`. |
| `SLABS_ASSETS_DIR` | `./assets` (or `./examples/{app_name}/assets`) | Directory scanned at boot by `Assets::from_dir`. |
| `SLABS_JOB_POLL_MS` | `500` | Background job worker poll interval in milliseconds (clamped to minimum `50`). |
| `SLABS_JOB_CONCURRENCY` | `4` | Maximum concurrent background job worker tasks (minimum `1`). |
| `SLABS_COOKIE_SECURE` | `false` | Sets the `Secure` cookie attribute when `"1"` or `"true"` (case-insensitive). |
| `SLABS_WEBHOOKS_LIVE` | `false` | Sends live HTTP requests for outbound webhooks when `"1"` or `"true"`. When `false`, marks deliveries `200` in the outbox without network I/O. |
| `SLABS_WEBHOOKS_ALLOW_LOCAL` | `false` | Permits outbound webhooks to target loopback addresses (`localhost`, `127.0.0.1`, `::1`, `*.local`) when `"1"` or `"true"`. |
| `RUST_LOG` | `info,tower_http=info,sqlx=warn` | Tracing filter read by `slabs::init_tracing()`. |
| `SLABS_LOG_FORMAT` | Plain text | Set to `json` (case-insensitive) to emit newline-delimited JSON logs. |

### Mail transport (`slabs-mail::MailTransport::from_env`)

Selection priority order: `SLABS_RESEND_API_KEY`, then `SLABS_SMTP_URL`, then `OutboxOnly`.

| Variable | Default | Description |
| --- | --- | --- |
| `SLABS_RESEND_API_KEY` | Unset | Enables Resend HTTP API delivery (`MailTransport::Resend`). |
| `SLABS_RESEND_URL` | `https://api.resend.com/emails` | Overrides the Resend API endpoint URL. |
| `SLABS_SMTP_URL` | Unset | Enables SMTP delivery via `lettre` (for example `smtps://user:pass@smtp.host`). |

### S3 object storage (`slabs-storage::S3Config::from_env`)

When all three required variables are set, `AppCtx::connect` selects `StorageBackend::S3`. Otherwise it uses `StorageBackend::Local`.

| Variable | Default | Description |
| --- | --- | --- |
| `SLABS_S3_BUCKET` | Required for S3 | Target S3 bucket name (must be non-empty). |
| `SLABS_S3_ACCESS_KEY_ID` | Required for S3 | AWS SigV4 access key ID. |
| `SLABS_S3_SECRET_ACCESS_KEY` | Required for S3 | AWS SigV4 secret access key. |
| `SLABS_S3_REGION` | `us-east-1` | AWS SigV4 signing region (for example `auto` for Cloudflare R2). |
| `SLABS_S3_ENDPOINT` | `https://s3.<region>.amazonaws.com` | Base endpoint URL without a trailing slash for AWS S3, R2, MinIO, Tigris, or Garage. |
