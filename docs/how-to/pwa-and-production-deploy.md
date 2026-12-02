# Ship a Progressive Web App and deploy to production

Running `slabs new app <name>` creates an installable Progressive Web App (PWA) along with a multi-stage `Dockerfile`, a `litestream.yml` SQLite replication config, and an idempotent `seeds.sql` file. You can install the app on desktop or mobile browsers and deploy a single container with continuous WAL backups to S3-compatible object storage.

## Progressive Web App slabs and metadata

Every new Slabs app includes two discovered slabs under `slabs/pwa/` and a vector icon at `assets/icon.svg`:

| File | Route | Purpose |
| --- | --- | --- |
| `slabs/pwa/manifest.rs` | `GET /manifest.webmanifest` | Serves the Web App Manifest (`application/manifest+json; charset=utf-8`) with `display: "standalone"`, theme colors, and the content-hashed `icon.svg` URL from `ctx.assets.url("icon.svg")`. |
| `slabs/pwa/service_worker.rs` | `GET /service-worker.js` | Serves the service worker (`application/javascript; charset=utf-8`) with `Cache-Control: no-cache` and `Service-Worker-Allowed: /`. |
| `assets/icon.svg` | `/assets/<hash>/icon.svg` | App icon referenced by the manifest. Replacing this file automatically busts caches through its content hash. |

`html::document` wires every rendered page to those endpoints automatically:

- Inside `<head>`, it renders `<link rel="manifest" href="/manifest.webmanifest">`, `<meta name="theme-color" content="#1a1b26">`, and `<meta name="apple-mobile-web-app-capable" content="yes">`.
- At the end of `<body>`, it registers `/service-worker.js` inside a `window` `load` listener so registration never blocks initial page rendering.

### How the generated service worker caches assets

The starter service worker uses two strategies based on request path and mode:

1. **Immutable assets (cache-first):** `GET` requests under `/assets/` or `/_slabs/vendor/` check Cache Storage (`CACHE_NAME`) first and populate the cache on a miss. Because Slabs fingerprints `/assets/{hash}/{*path}`, cached files stay valid across deploys.
2. **Page navigations (network-first with offline fallback):** Requests with `req.mode === "navigate"` fetch from the server and return a `503` HTML offline notice if the network is unreachable.
3. **Web Push listeners:** Includes `push` and `notificationclick` event handlers that show a browser notification and open `data.url` when clicked.

To customize the app title, colors, or icon sizes, edit `slabs/pwa/manifest.rs` directly. If you change caching behavior in `slabs/pwa/service_worker.rs`, bump `CACHE_NAME` (for example from `"<name>-v1"` to `"<name>-v2"`) so the `activate` handler deletes older caches.

## Seed databases idempotently with `slabs db seed`

`slabs new app` creates a starter `seeds.sql` file in the project root. Add idempotent SQL inserts so running the seed script repeatedly produces the same state:

```sql
-- seeds.sql
INSERT OR IGNORE INTO users (id, email, password_hash, role, created_at)
VALUES ('usr_01SEEDADMIN00000000000000', 'admin@example.com', '$argon2id$...', 'admin', '2026-01-01T00:00:00Z');
```

On PostgreSQL, use `INSERT INTO ... ON CONFLICT DO NOTHING`. Apply migrations first, then run `slabs db seed`:

```bash
slabs db migrate --database-url sqlite://myapp.db?mode=rwc
slabs db seed --database-url sqlite://myapp.db?mode=rwc
```

Pass `--file <path>` to execute a different SQL file instead of `<app_dir>/seeds.sql`:

```bash
slabs db seed --database-url sqlite://myapp.db?mode=rwc --file fixtures/demo.sql
```

`slabs db seed` auto-detects SQLite or PostgreSQL from `--database-url` (or `DATABASE_URL`) and runs the file through `Db::execute_sql_file` or `PgDb::execute_sql_file`.

## Build and run the multi-stage `Dockerfile`

The generated `Dockerfile` compiles a release binary in `rust:1.88-slim` and copies only the binary and `assets/` into a minimal `debian:bookworm-slim` runtime image:

- **Non-root user:** Creates a system user named `slabs` (UID `10001`), owns `/app` and `/data`, and runs the server as `USER slabs`.
- **Container defaults:** Sets `SLABS_BIND=0.0.0.0:3000`, `DATABASE_URL=sqlite:///data/<name>.db?mode=rwc`, `SLABS_STORAGE_DIR=/data/storage`, `SLABS_ASSETS_DIR=/app/assets`, and `SLABS_LOG_FORMAT=json`.
- **Health check:** Probes `GET http://127.0.0.1:3000/_slabs/health` every 15 seconds (3-second timeout, 5-second start period, 3 retries), which executes `SELECT 1` on SQLite via `ctx.db.ping()`.

Build your Tailwind stylesheet before building the image, then run the container with a persistent volume mounted at `/data`:

```bash
slabs css
docker build -t myapp:latest .

docker run --rm -p 3000:3000 \
  -v myapp-data:/data \
  -e SLABS_SECRET_KEY="$(openssl rand -hex 32)" \
  -e SLABS_COOKIE_SECURE=true \
  myapp:latest
```

Always set `SLABS_SECRET_KEY` to a random 32+ byte secret and `SLABS_COOKIE_SECURE=true` behind TLS termination.

## Replicate SQLite WAL continuously with Litestream

Because Slabs runs file-backed SQLite in WAL mode, [Litestream](https://litestream.io/) can stream WAL frames continuously to S3, Cloudflare R2, Tigris, or MinIO with zero application code changes. `slabs new app` creates `litestream.yml`:

```yaml
dbs:
  - path: /data/myapp.db
    replicas:
      - type: s3
        bucket: ${LITESTREAM_BUCKET}
        path: myapp/db
        endpoint: ${LITESTREAM_ENDPOINT}
        region: ${LITESTREAM_REGION:-auto}
```

Set the bucket and credentials in your deployment environment:

| Variable | Example | Purpose |
| --- | --- | --- |
| `LITESTREAM_BUCKET` | `myapp-backups` | Target S3 or R2 bucket name. |
| `LITESTREAM_ENDPOINT` | `https://<account>.r2.cloudflarestorage.com` | S3-compatible endpoint URL. |
| `LITESTREAM_REGION` | `auto` | Region name (defaults to `auto` for Cloudflare R2). |
| `LITESTREAM_ACCESS_KEY_ID` | `...` | Bucket write access key ID. |
| `LITESTREAM_SECRET_ACCESS_KEY` | `...` | Bucket write secret key. |

To restore on an empty volume and run your Slabs server as a child process managed by Litestream, use a small container entrypoint script:

```sh
#!/usr/bin/env sh
set -eu

litestream restore -if-db-not-exists -if-replica-exists -config /app/litestream.yml /data/myapp.db
exec litestream replicate -config /app/litestream.yml -exec "/usr/local/bin/myapp"
```

When the container starts on a fresh disk, Litestream pulls the latest snapshot and WAL frames from object storage before launching your Slabs binary, then streams new writes continuously until shutdown.
