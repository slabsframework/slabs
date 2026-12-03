# Security policy

## Supported versions

Slabs is in `0.4.x` development. Security fixes apply to the `main` branch and ship in the next release.

## Default security controls (v0.4.0)

Slabs enforces fail-closed security defaults across its core crates and CLI:

- **Fail-closed `AppEnv` boot validation (`slabs-core`):** Setting `SLABS_ENV=staging` or `SLABS_ENV=production` requires `SLABS_SECRET_KEY` to be at least 32 random bytes and rejects default development placeholders before the server binds a port.
- **DNS-resolving SSRF protection and timestamp-bound inbound webhooks (`slabs-webhooks`):** Outbound webhook delivery resolves target hostnames at connect time and blocks loopback, private RFC 1918, link-local, and cloud metadata IP ranges unless `SLABS_WEBHOOKS_ALLOW_LOCAL=true` is explicitly set for local tests. Use `Webhooks::verify_signed_timestamped_webhook` to bind inbound HMAC signatures to a bounded Unix timestamp window and `Webhooks::list_deliveries_for_scope` to enforce tenant ownership when listing deliveries.
- **Fetch Metadata CSRF protection with explicit route opt-out (`slabs-http`):** State-changing cookie-authenticated browser requests are checked against `Sec-Fetch-Site` and `Origin` headers. Only routes that explicitly call `SlabDef::skip_csrf()` (such as HMAC-verified inbound webhook receivers) bypass CSRF checks, keeping cookie-authenticated management endpoints protected.
- **Async Argon2id hashing and transactional credential revocation (`slabs-auth`):** Password hashing and verification run on `tokio::task::spawn_blocking` so slow credential checks cannot starve the async HTTP runtime. Use `Auth::verify_password_constant_time` to prevent login timing enumeration, `Auth::rotate_session_in_tx` to prevent session fixation inside domain transactions, and `Auth::revoke_all_for_user_in_tx` to revoke all browser sessions and personal access tokens atomically.
- **Scoped blob isolation and safe blob serving (`slabs-db`, `slabs-storage`, `slabs-http`):** `slabs_blobs` tracks an optional `scope` column (`Storage::put_scoped` / `Storage::get_scoped`). Bug-report attachments stored by slabs generated with `slabs new bug-report` use the `"bug_report"` scope and are served only via `get_scoped(id, Some("bug_report"))`, so application upload handlers calling `get_scoped(id, None)` cannot leak them. `BlobMeta::into_safe_response` sets `X-Content-Type-Options: nosniff`, sandbox CSP, and safe `Content-Disposition` headers.
- **Opt-in CORS, proxy trust, and dual rate limiting (`slabs-http`):** Cross-origin CORS stays disabled unless `SLABS_CORS_ORIGINS` lists explicit origins. Forwarded client IP headers are ignored by `ClientIp` and `client_ip` unless `SLABS_TRUST_PROXY=true`. Use `RateLimiter::check_pair` on authentication endpoints to enforce both per-IP and per-account limits in one call.
- **Static security scanner and pre-deploy doctor (`slabs-cli`):** `slabs check` runs a `[security]` scan across `slabs/**/*.rs`, `jobs/**/*.rs`, `src/**/*.rs`, and `Cargo.toml` covering SQL interpolation, unannotated `PreEscaped(`, `unsafe` code or missing `unsafe_code = "forbid"`, hardcoded secrets, `.unwrap()`/`.expect(` in `slabs/` and `jobs/`, `config.secret_key` reuse in webhook HMAC verification, WebSocket upgrades missing `validate_ws_origin`, manual `CONTENT_DISPOSITION` on blob downloads, `style=(format!` / `hx-vals=(format!` template injection, service-worker `fetch` listeners missing `self.location.origin`, and auth timing/session-fixation warnings. `slabs doctor` also audits `Dockerfile` hardening (`SLABS_ENV=production`, `SLABS_COOKIE_SECURE=true`, `--locked`, non-root `USER`, and `/health/ready`).

## Reporting a vulnerability

Do not open a public GitHub issue for security vulnerabilities.

Instead, use GitHub's private vulnerability reporting on the `sogamoso/slabs` repository (Security tab, then "Report a vulnerability") or email `sebastian@sogamo.so` with:

- A clear description of the vulnerability and affected crate or file.
- Minimal reproduction steps or a failing test case.
- Any suggested mitigation.

You will receive an acknowledgment within 72 hours.
