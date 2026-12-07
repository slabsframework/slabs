# Configuration

Slabs splits configuration into two buckets without adding YAML, TOML, or JSON config files:

1. **Secrets and deployment topology stay in environment variables.** Examples include `SLABS_ENV`, `DATABASE_URL`, `SLABS_BIND`, `PORT`, `SLABS_PUBLIC_URL`, `SLABS_SECRET_KEY`, `SLABS_PREVIOUS_SECRET_KEYS`, `SLABS_METRICS_TOKEN`, `SLABS_STORAGE_DIR`, `SLABS_ASSETS_DIR`, `SLABS_PUBLIC_DIR`, `SLABS_S3_*`, `SLABS_RESEND_*`, `SLABS_SMTP_URL`, `SLABS_INCIDENT_NOTIFY_EMAIL`, and `SLABS_INCIDENT_WEBHOOK_*`.
2. **Application policy lives in typed Rust in `src/main.rs`.** Set defaults with `AppConfig::with_*` builders so code review, autocomplete, and the Rust compiler verify your settings.

## Configure application policy in `src/main.rs`

Start from `AppConfig::from_env("<app_name>")` and chain typed builder methods for policies that belong in source control:

```rust
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    slabs::init_tracing();

    let config = slabs::AppConfig::from_env("store")
        .with_theme(slabs::Theme::System)
        .with_job_concurrency(8)
        .with_job_retention_days(14)
        .with_max_body_bytes(8 * 1024 * 1024)
        .with_slow_request_ms(300)
        .with_trust_proxy(true);

    let app = store::boot(config).await?;
    app.serve().await?;
    Ok(())
}
```

Available typed builders on `AppConfig`:

| Builder method | Field | Default |
| --- | --- | --- |
| `with_bind_addr(addr)` | `bind_addr` | `127.0.0.1:3000` (or `0.0.0.0:$PORT` in staging/production) |
| `with_public_url(url)` | `public_url` | `None` (resolved from `SLABS_PUBLIC_URL`, request `Host`, or loopback `bind_addr` via `ctx.public_url`) |
| `with_theme(Theme)` | `default_theme` | `Theme::System` (automatic OS light/dark; set `Theme::Light` or `Theme::Dark` for a single theme) |
| `with_cookie_secure(bool)` | `cookie_secure` | `true` in staging/production, `false` in dev/test |
| `with_csrf_enforce(bool)` | `csrf_enforce` | `true` |
| `with_trust_proxy(bool)` | `trust_proxy` | `false` |
| `with_cors_origins(Vec<String>)` | `cors_origins` | Empty (CORS disabled) |
| `with_max_body_bytes(usize)` | `max_body_bytes` | `4_194_304` (4 MiB) |
| `with_max_blob_bytes(usize)` | `max_blob_bytes` | `10_485_760` (10 MiB) |
| `with_job_concurrency(usize)` | `job_concurrency` | `4` (clamped to at least `1`) |
| `with_job_poll_interval_ms(u64)` | `job_poll_interval_ms` | `500` (clamped to at least `50`) |
| `with_job_retention_days(u64)` | `job_retention_days` | `7` (`0` disables pruning) |
| `with_slow_request_ms(u64)` | `slow_request_ms` | `500` |
| `with_slow_job_ms(u64)` | `slow_job_ms` | `5000` |
| `with_incident_notify_email(raw)` | `incident_notify_emails` | Empty (parses one address or comma-/semicolon-separated list; skips invalid entries) |
| `with_incident_notify_emails(iter)` | `incident_notify_emails` | Empty (validates, lowercases, and deduplicates recipient addresses) |
| `with_incident_stale_days(u64)` | `incident_stale_days` | `30` (`0` disables stale auto-close and `bug_report` blob cleanup) |
| `with_webhooks_live(bool)` | `webhooks_live` | `false` |
| `with_webhooks_allow_local(bool)` | `webhooks_allow_local` | `false` |
| `with_shutdown_timeout_secs(u64)` | `shutdown_timeout_secs` | `15` (bounded HTTP + worker drain on `SIGINT`/`SIGTERM`) |
| `with_public_dir(path)` | `public_dir` | `./public` (replacement `404.html`, `422.html`, `500.html`, and other `{status}.html` pages) |

To override a single route's payload limit without changing the app-wide cap, call `.max_body_bytes(limit)` directly on `SlabDef` in that slab file.

## Environments and fail-closed validation

`SLABS_ENV` accepts `development` (default, alias `dev`), `test`, `staging` (alias `review`), and `production` (alias `prod`). Any unrecognized value fails closed as `Production` and refuses to boot in `AppConfig::validate()`. At startup, `SlabsApp::boot` calls `config.validate()`. In `staging` and `production`, `validate()` refuses to boot if any of these checks fail:

- `SLABS_SECRET_KEY` is unset, shorter than 32 bytes, or matches the development sentinel.
- Any entry in `SLABS_PREVIOUS_SECRET_KEYS` is shorter than 32 bytes or matches the development sentinel.
- Any unknown `SLABS_*` environment variable is present in the process environment.

Separately from `AppConfig::validate()`, `Db::connect` rejects unsupported `DATABASE_URL` engines (such as `postgres://` or `postgresql://`) across all environments, including `development` and `test`.

In `development` and `test`, Slabs generates a random ephemeral 32-byte `SLABS_SECRET_KEY` when none is set so local apps boot with zero setup.

## Catch misspelled `SLABS_*` environment variables

`AppConfig::from_env` checks every `SLABS_*` variable in `std::env::vars()` against `AppConfig::KNOWN_SLABS_ENV_VARS`. A typo such as `SLABS_TRUST_PROXIES=true` or `SLABS_MAX_BODY_SIZE=8388608` never fails silently:

- In `development` and `test`, `from_env` logs a `tracing::warn!` message and `slabs doctor` reports `[WARN]`.
- In `staging` and `production`, `AppConfig::validate()` fails closed at boot and `slabs doctor` exits with `[FAIL]`.

## Rotate signing keys without downtime

Set `SLABS_SECRET_KEY` to a new random 32-byte value (`openssl rand -hex 32`) and put the retiring key in `SLABS_PREVIOUS_SECRET_KEYS` (comma-separated if rotating multiple keys). Slabs signs all new tokens, CSRF tokens, and flash cookies with `SLABS_SECRET_KEY`, and verifies incoming signatures against `SLABS_SECRET_KEY` first, then each entry in `SLABS_PREVIOUS_SECRET_KEYS`.

See [CLI commands and environment](../reference/cli-and-env.md) for the complete table of every `SLABS_*` variable, including mail transport (`SLABS_RESEND_API_KEY`, `SLABS_SMTP_URL`) and S3 object storage (`SLABS_S3_*`).
