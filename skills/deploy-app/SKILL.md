---
name: deploy-app
description: Production deployment, zero-downtime rollout, and fast rollback procedure for a Slabs application on Kamal 2, Fly.io, or a bare Linux VPS with Caddy and systemd.
---

# Deploy a Slabs application

Follow this checklist before every production release and keep the rollback steps ready before running the deploy command. See `DOCTRINE.md` for why Slabs ships as a single static binary with boring infrastructure.

## 1. Pre-flight verification

Run every local gate before building an image:

```bash
slabs doctor
slabs check --no-docs
slabs css
```

Confirm all required production environment variables are set in your target secret store:

- `SLABS_ENV=production` (enables fail-closed boot checks)
- `SLABS_SECRET_KEY` (at least 32 random bytes, for example `openssl rand -hex 32`; Slabs refuses to boot in `staging` or `production` with a short or default key)
- `SLABS_COOKIE_SECURE=true` (requires HTTPS for session and flash cookies)
- `SLABS_TRUST_PROXY=true` (only when running behind a trusted reverse proxy such as `kamal-proxy`, Fly Proxy, or Caddy)
- `SLABS_CORS_ORIGINS` (comma-separated allowlist only if cross-origin browser requests are required; leave unset to disallow cross-origin CORS)

## 2. Check migrations for expand-and-contract safety

Verify that any new SQL file in `migrations/` keeps the previous container image functional if you need to roll back immediately:

- Add nullable columns, defaults, or new tables first.
- Never drop or rename an actively read column in the same deploy that stops reading it; remove old schema elements in a later deploy.

## 3. Back up the database before migrating

Take an explicit pre-deploy backup so point-in-time recovery does not depend on luck:

- **SQLite on volume:**
  ```bash
  sqlite3 /data/<app>.db "VACUUM INTO '/data/backup-pre-deploy.db'"
  ```
- **SQLite with Litestream:** confirm the replica is current before deploying:
  ```bash
  litestream snapshots /data/<app>.db
  ```
- **PostgreSQL:** trigger a managed snapshot or `pg_dump --format=custom`.

## 4. Generate target config and tag images with a git SHA

If you have not generated deployment config yet, run one of (pass `--db postgres` for PostgreSQL; `--db sqlite` is the default):

```bash
slabs deploy init --target kamal --db sqlite
slabs deploy init --target fly --db sqlite
slabs deploy init --target vps --db sqlite
```

Always tag Docker images with the immutable git commit SHA, never `:latest`:

```bash
SHA=$(git rev-parse --short HEAD)
docker build -t registry.example.com/<app>:${SHA} .
docker push registry.example.com/<app>:${SHA}
```

## 5. Understand SQLite vs PostgreSQL zero-downtime constraints

Choose the rollout strategy that matches your database engine:

- **PostgreSQL (`--db postgres`):** supports multi-replica rolling or blue-green deploys with no local `/data` volume (`boot.limit: 50%` on Kamal 2, `strategy = "rolling"` with `min_machines_running = 2` on Fly.io). New replicas boot, pass `GET /health/ready`, receive traffic, and old replicas drain for 20 seconds on `SIGTERM`.
- **Single-volume SQLite with Litestream (`--db sqlite`):** only one writer process may mount `/data/<app>.db` at a time. Never run two active containers against the same SQLite volume. On `SIGTERM`, Slabs drains active requests and runs `PRAGMA wal_checkpoint(TRUNCATE)` before exiting so the replacement container opens a clean WAL:
  - **Kamal 2:** keep `boot.limit: 1`, `proxy.buffering` enabled, and `drain_timeout: 20`. `kamal-proxy` holds incoming HTTP requests with zero dropped connections while the old container drains on `SIGTERM` and the replacement container passes `GET /health/ready`.
  - **Fly.io:** keep `[deploy] strategy = "immediate"` with `kill_signal = "SIGTERM"`, `kill_timeout = "20s"`, `/data` mount, and the `/health/ready` HTTP check.
  - **Bare VPS (Caddy + systemd):** place the new binary at `/opt/<app>/releases/<sha>/<app>`, flip `/opt/<app>/current` atomically with `ln -sfn`, and run `systemctl restart <app>`. `systemd` sends `SIGTERM` with `TimeoutStopSec=20s` and `ReadWritePaths=/data`, and Caddy checks `health_uri /health/ready`.

## 6. Verify health and metrics after deploy

Confirm the live instance passes readiness and reports normal metrics:

```bash
curl -fsS https://<domain>/health/ready
curl -fsS https://<domain>/_slabs/metrics
```

Verify recent logs show clean boot with `SLABS_ENV=production` and zero migration or job errors.

## 7. Fast rollback procedure

If `/health/ready` fails, error rates spike, or a regression ships, roll back immediately to the previous SHA:

- **Kamal 2:**
  ```bash
  kamal rollback <previous-sha>
  ```
- **Fly.io:**
  ```bash
  fly releases list
  fly releases rollback <version>
  ```
- **Bare VPS (systemd):**
  ```bash
  ln -sfn /opt/<app>/releases/<previous-sha> /opt/<app>/current
  systemctl restart <app>
  ```

If a bad write corrupted SQLite data, stop the service first, then restore from Litestream or the pre-deploy backup:

```bash
litestream restore -timestamp <RFC3339-before-deploy> -o /data/<app>.db /data/<app>.db
# Or copy /data/backup-pre-deploy.db back into place before restarting.
```
