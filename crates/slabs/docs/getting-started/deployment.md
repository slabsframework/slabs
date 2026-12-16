# Deployment and PWA

Every app created with `slabs new app` ships as one native binary in a `cargo-chef` and Litestream container, with PWA endpoints ready to install.

## Pre-flight checks and `SLABS_ENV=production`

Run local checks before building a release image:

```bash
slabs doctor
slabs check --no-docs
```

Set `SLABS_ENV=production` (or `staging`) in your secret store. `AppConfig::validate()` refuses to bind a socket if required security checks fail:

- `SLABS_SECRET_KEY` must be at least 32 random bytes (`openssl rand -hex 32`) and cannot match the dev placeholder.
- Set `SLABS_PUBLIC_URL` (such as `https://status.example.com`). Without it, absolute links in emails, sitemaps, and canonical tags fall back to the request `Host` header, `slabs doctor` warns, and boot logs a warning.
- `SLABS_COOKIE_SECURE` defaults to `true`, naming the session cookie `__Host-slabs_session` and enabling `Strict-Transport-Security`.
- Dev routes (`/_slabs/manifest`, `/_slabs/openapi.json`, `/_slabs/mail`) stay unmounted outside `development` and `test`.
- Set `SLABS_TRUST_PROXY=true` only behind a trusted proxy (`kamal-proxy`, Fly Proxy, or Caddy). Keep `SLABS_CORS_ORIGINS` unset unless another browser origin needs API access.
- Set `SLABS_METRICS_TOKEN` to expose `GET /_slabs/metrics` and `/_slabs/incidents*` behind constant-time Bearer auth. Without it, those routes return `404`.

## Health probes, graceful drain, and housekeeping

| Route | Behavior |
| --- | --- |
| `GET /health/live` | Returns `200 OK` JSON `{"status": "ok"}`. |
| `GET /health/ready` | Runs `SELECT 1` on `ctx.db.reader()`. Returns `503` while draining on `SIGTERM` or if SQLite fails. |
| `GET /_slabs/metrics` | Returns Prometheus text (or JSON with `Accept: application/json`), gated by `SLABS_METRICS_TOKEN`. |

On `SIGINT` or `SIGTERM`, `SlabsApp::serve` flips `/health/ready` to `503`, drains active HTTP requests, stops job workers, schedules, and housekeeping, and runs `PRAGMA wal_checkpoint(TRUNCATE)` so every committed frame flushes into the `.db` file before the next container mounts the volume.

`SlabsApp::serve` also runs automatic hourly housekeeping (`AppCtx::run_housekeeping_once`) to sweep expired sessions, magic links, cache rows, idempotency keys, old completed jobs, and stale incidents. See [System tables, built-in routes, middleware, and error codes](../reference/system-tables-and-routes.md#automatic-hourly-housekeeping).

## Generate deploy configs (`slabs deploy init`)

```bash
slabs deploy init --target kamal   # writes config/deploy.yml
slabs deploy init --target fly     # writes fly.toml and .github/workflows/deploy.yml
slabs deploy init --target vps     # writes deploy/Caddyfile and systemd unit
```

Pass `--force` to overwrite existing files, or `--app <name>` to override the `Cargo.toml` package name. For `--target fly`, underscores convert to dashes, so `demo_app` becomes `demo-app`, and `--app` values containing underscores are rejected.

Each template sets `SLABS_ENV=production`, `SLABS_TRUST_PROXY=true`, `/health/ready` checks, a 20-second `SIGTERM` drain, and single-writer SQLite rollout rules:

- **Kamal 2 (`config/deploy.yml`).** Sets `boot.limit: 1` and `drain_timeout: 20`. `kamal-proxy` buffers incoming requests while the old container drains and checkpoints SQLite, then hands traffic to the new container with zero dropped requests. Uses Kamal 2.8's on-server registry and passes the commit as `SLABS_GIT_SHA`.
- **Fly.io (`fly.toml` + `.github/workflows/deploy.yml`).** Mounts a persistent volume at `/data`, sizes the VM to `shared-cpu-1x` with `512mb` RAM (preventing Argon2id OOMs on 256 MB instances), uses `strategy = "immediate"` with `kill_timeout = "20s"`, and pins `SLABS_TRUSTED_PROXY_HEADER = "fly-client-ip"`.
- **Bare Linux VPS (`deploy/Caddyfile` + `systemd`).** Runs one hardened binary with `TimeoutStopSec=20s`, `health_uri /health/ready`, and `SLABS_GIT_SHA` loaded from `release.env` in each release directory.

## Build Fly.io images in GitHub Actions

Build on GitHub Actions and let Fly.io only release the finished image. Every `Cargo.lock` change invalidates `cargo chef cook`, and Fly.io's remote builders are too slow for Rust dependency compiles.

Measured on 2026-12-07 building Beacon Probes after a `Cargo.lock` change:

| Builder | Build time |
| --- | --- |
| Fly.io shared remote builder | 42 minutes (7.35 of 8 CPUs throttled by steal). |
| Fly.io Depot builder | Cancelled while still compiling dependencies at 28 minutes. |
| GitHub runner + Buildx + GHA cache | About 4 minutes cold, 2 to 7 seconds warm, about 5 minutes end to end. |

`.github/workflows/deploy.yml` runs after `CI` succeeds on `main` (or via manual dispatch), refuses to roll production back to an older commit by checking both `main` HEAD and `flyctl image show` (`git merge-base --is-ancestor`), pulls BuildKit and Docker Hub base images through `mirror.gcr.io` to avoid anonymous Docker Hub rate limits on shared GitHub runners, caches Buildx layers in GHA (~490 MB), tags `registry.fly.io/<app>:<sha>`, passes `SLABS_GIT_SHA`, releases with `--strategy immediate`, and verifies `/health/ready`.

Set up the Fly.io app once and save the token as the `FLY_API_TOKEN` repository secret:

```bash
fly apps create <app>
fly secrets set --app <app> SLABS_SECRET_KEY="$(openssl rand -hex 32)"
fly tokens create deploy --app <app>
```

If you rename `name: CI` in `.github/workflows/ci.yml`, update `workflows: [CI]` in `deploy.yml` to match. Delete any older workflow that also runs `flyctl deploy` on push.

## The `cargo-chef` and Litestream `Dockerfile`

`slabs new app` writes `Dockerfile`, `.dockerignore`, `docker-entrypoint.sh`, and `litestream.yml`:

- **Build stages.** Uses pinned `lukemathwalker/cargo-chef:0.1.78-rust-1.100.1-slim-bookworm` so floating tags never invalidate cached dependency layers. Downloads standalone Tailwind CSS `v4.1.4` (verified by SHA-256) to compile minified `assets/styles/app.css`, runs `cargo build --release --locked`, and strips the binary.
- **Runtime stage.** Runs on `debian:bookworm-slim` with read-only `/app/assets` and `/app/public`, SHA-256-verified Litestream `v0.3.13`, `HEALTHCHECK` against `/health/ready`, and glibc arena tuning (`MALLOC_ARENA_MAX=2`, `MALLOC_MMAP_THRESHOLD_=1048576`) so Argon2id 19 MiB scratch buffers return to the OS immediately.
- **Privilege drop.** `docker-entrypoint.sh` fixes ownership on fresh root-owned persistent volumes once at boot, drops to UID `10001` (`slabs`) via `setpriv`, and starts your binary under Litestream whenever `LITESTREAM_BUCKET` is set.

Upgrade the `FROM ... AS chef` line in the same commit as a Slabs upgrade (since `Cargo.lock` already triggers a rebuild). Keep `bookworm` so builder glibc matches `debian:bookworm-slim`, and keep Rust at or above `slabs-framework`'s MSRV (`1.94`).

Always tag images with an immutable git SHA and pass `SLABS_GIT_SHA`:

```bash
SHA=$(git rev-parse --short HEAD)
docker build --build-arg SLABS_GIT_SHA="${SHA}" -t "registry.example.com/myapp:${SHA}" .
docker push "registry.example.com/myapp:${SHA}"
```

## Continuous SQLite backups with Litestream

Set these variables to stream SQLite WAL frames continuously to S3, Cloudflare R2, Tigris, or MinIO using the generated `litestream.yml`:

| Variable | Example |
| --- | --- |
| `LITESTREAM_BUCKET` | `myapp-backups` |
| `LITESTREAM_ENDPOINT` | `https://<account>.r2.cloudflarestorage.com` |
| `LITESTREAM_REGION` | `auto` |
| `LITESTREAM_ACCESS_KEY_ID` | Bucket access key ID |
| `LITESTREAM_SECRET_ACCESS_KEY` | Bucket secret key |

When `LITESTREAM_BUCKET` is set, `docker-entrypoint.sh` restores the latest replica on an empty volume (`litestream restore -if-db-not-exists -if-replica-exists`) and launches the app under `litestream replicate`.

## Single-writer rollouts, migrations, and rollbacks

Single-volume SQLite allows one writer process at a time. Never run two active containers against the same `/data/<app>.db` volume.

Keep migrations backward-compatible with the previous binary using expand-and-contract:

1. **Expand.** Add new tables, nullable columns, or columns with defaults in release N. Never combine `REFERENCES` with a non-NULL `DEFAULT` on `ALTER TABLE ... ADD COLUMN` (SQLite 3.46 rejects it on non-empty tables; `slabs check` catches it as `sqlite-add-column-fk`).
2. **Switch.** Move reads and writes to the new schema in release N or N+1.
3. **Contract.** Drop unused columns or tables only after the old image is no longer a rollback target.

Take a pre-deploy backup (`sqlite3 /data/<app>.db "VACUUM INTO '/data/backup-pre-deploy.db'"` or verify `litestream snapshots`). If `/health/ready` fails or errors spike, roll back immediately:

```bash
# Kamal 2
kamal rollback <previous-sha>

# Fly.io
fly releases list
fly releases rollback <version>

# Bare VPS (systemd)
ln -sfn /opt/<app>/releases/<previous-sha> /opt/<app>/current
systemctl restart <app>
```

To restore corrupted data, stop the service first, run `litestream restore -timestamp <RFC3339> -o /data/<app>.db /data/<app>.db` (or copy the pre-deploy backup back), and restart.

## PWA slabs and seed data

Every generated app ships two discovered PWA slabs and two icons:

- `slabs/pwa/manifest.rs` (`GET /manifest.webmanifest`) serves the Web App Manifest using content-hashed `assets/icon.svg` and `assets/icon-512.png`.
- `slabs/pwa/service_worker.rs` (`GET /sw.js`) enforces same-origin checks, uses stale-while-revalidate for `/_slabs/vendor/`, cache-first for `/assets/`, and network-first with a `503` offline page for navigations.

Seed idempotent SQL (`INSERT OR IGNORE`) from `seeds.sql` (or `--file <path>`) after migrating:

```bash
slabs db migrate --database-url sqlite://myapp.db?mode=rwc
slabs db seed --database-url sqlite://myapp.db?mode=rwc
```
