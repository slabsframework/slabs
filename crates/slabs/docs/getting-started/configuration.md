# Configuration

Slabs uses no YAML, TOML, or JSON config files. Configuration lives in two places:

1. **Secrets and deployment topology stay in environment variables.** Use env vars for `SLABS_ENV`, `DATABASE_URL`, `SLABS_BIND`, `PORT`, `SLABS_PUBLIC_URL`, `SLABS_SECRET_KEY`, `SLABS_PREVIOUS_SECRET_KEYS`, `SLABS_METRICS_TOKEN`, storage paths, S3, mail, and incident webhooks.
2. **Application policy lives in typed Rust in `src/main.rs`.** Chain `AppConfig::with_*` builders so `rustc` and code review catch bad settings.

## Application policy in `src/main.rs`

Start from `AppConfig::from_env("<app_name>")` and override defaults in code:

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

| Builder method | Field | Default |
| --- | --- | --- |
| `with_bind_addr(addr)` | `bind_addr` | `127.0.0.1:3000` (or `0.0.0.0:$PORT` in staging/production) |
| `with_public_url(url)` | `public_url` | `None` (resolved from `SLABS_PUBLIC_URL`, request `Host`, or `bind_addr`) |
| `with_theme(Theme)` | `default_theme` | `Theme::System` (`Theme::Light` or `Theme::Dark` locks a single theme) |
| `with_cookie_secure(bool)` | `cookie_secure` | `true` in staging/production, `false` in dev/test |
| `with_csrf_enforce(bool)` | `csrf_enforce` | `true` |
| `with_trust_proxy(bool)` | `trust_proxy` | `false` |
| `with_cors_origins(Vec<String>)` | `cors_origins` | Empty (CORS disabled) |
| `with_max_body_bytes(usize)` | `max_body_bytes` | `4_194_304` (4 MiB) |
| `with_max_blob_bytes(usize)` | `max_blob_bytes` | `10_485_760` (10 MiB) |
| `with_job_concurrency(usize)` | `job_concurrency` | `4` (minimum `1`) |
| `with_job_poll_interval_ms(u64)` | `job_poll_interval_ms` | `500` (minimum `50`) |
| `with_job_retention_days(u64)` | `job_retention_days` | `7` (`0` disables pruning) |
| `with_slow_request_ms(u64)` | `slow_request_ms` | `500` |
| `with_slow_job_ms(u64)` | `slow_job_ms` | `5000` |
| `with_incident_notify_email(raw)` | `incident_notify_emails` | Empty (parses comma- or semicolon-separated addresses) |
| `with_incident_notify_emails(iter)` | `incident_notify_emails` | Empty (validates, lowercases, and deduplicates) |
| `with_incident_stale_days(u64)` | `incident_stale_days` | `30` (`0` disables stale auto-close and `bug_report` blob cleanup) |
| `with_webhooks_live(bool)` | `webhooks_live` | `false` |
| `with_webhooks_allow_local(bool)` | `webhooks_allow_local` | `false` |
| `with_shutdown_timeout_secs(u64)` | `shutdown_timeout_secs` | `15` |
| `with_public_dir(path)` | `public_dir` | `./public` |

Override a single endpoint's payload limit with `SlabDef::max_body_bytes(limit)` inside that slab.

## Environments and fail-closed boot checks

`SLABS_ENV` accepts `development` (default, alias `dev`), `test`, `staging` (alias `review`), and `production` (alias `prod`). Any unrecognized value fails closed as `Production` and blocks startup.

At boot, `SlabsApp::boot` runs `config.validate()`. In `staging` and `production`, startup fails if:

- `SLABS_SECRET_KEY` is missing, shorter than 32 bytes, or matches the dev placeholder.
- Any key in `SLABS_PREVIOUS_SECRET_KEYS` is shorter than 32 bytes or matches the dev placeholder.
- Any unknown `SLABS_*` environment variable is set (catches typos such as `SLABS_TRUST_PROXIES`). In `development` and `test`, unknown `SLABS_*` variables log a warning and show `[WARN]` in `slabs doctor`.

In `development` and `test`, Slabs generates an ephemeral 32-byte `SLABS_SECRET_KEY` automatically when unset. `Db::connect` rejects unsupported `DATABASE_URL` engines (such as `postgres://`) in every environment.

## Rotate signing keys without downtime

Generate a new 32-byte key (`openssl rand -hex 32`), put it in `SLABS_SECRET_KEY`, and place the retiring key in `SLABS_PREVIOUS_SECRET_KEYS` (comma-separated if keeping more than one). Slabs signs new tokens, CSRF tokens, and flash cookies with `SLABS_SECRET_KEY` and verifies incoming signatures against `SLABS_SECRET_KEY` first, then each previous key.

See [CLI commands and environment](../reference/cli-and-env.md) for every `SLABS_*` variable, including mail and S3 settings.
