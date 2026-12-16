# Authenticate with sessions, magic links, and Bearer tokens

Authentication never hides in route-group middleware. Call the exact guard you need on line 1 of every protected slab handler.

## Authentication guards

| Guard | Accepts | On failure |
| --- | --- | --- |
| `ctx.auth.optional_session(&jar).await?` | Active session cookie | `Ok(None)` |
| `ctx.auth.require_session(&jar).await?` | Valid session cookie | HTTP `401` |
| `ctx.auth.require_admin(&jar).await?` | Valid session with `role == "admin"` | HTTP `401` or `403` |
| `ctx.auth.optional_auth(&jar, &headers).await?` | Bearer token or session cookie | `Ok(None)` when anonymous; `401` on invalid Bearer token |
| `ctx.auth.require_auth(&jar, &headers).await?` | Valid Bearer token or session cookie | HTTP `401` |
| `ctx.auth.require_write_auth(&jar, &headers).await?` | Bearer token (`permission == "write"`) or session | HTTP `401` or `403` |

When `Authorization: Bearer ...` is present, `optional_auth`, `require_auth`, and `require_write_auth` validate only the Bearer token and never fall back to cookies.

When `cookie_secure` is `true` (default in `staging` and `production`), the session cookie is `__Host-slabs_session` (`Path=/`, `Secure`, `HttpOnly`, `SameSite=Lax`, no `Domain`). In local HTTP dev, it is `slabs_session`.

Every slab in `slabs/` must call an auth guard or declare `.public()` on `SlabDef` (including routes using `optional_session` or `optional_auth`). Omitting both fails `slabs check` with `missing-auth-guard`. Guard pull requests against accidental regressions with `slabs manifest --diff origin/main --fail-on-auth-downgrade`.

## Passwords with async Argon2id

Your application owns its `users` table. `hash_password`, `verify_password`, and `verify_password_constant_time` offload Argon2id onto `tokio::task::spawn_blocking` with a concurrency semaphore and a 1024-byte cap (`MAX_PASSWORD_BYTES`). Validate length with `Validate::password_len` (keeps spaces intact and enforces `MAX_PASSWORD_BYTES`), not `min_len`/`max_len`.

Create the user and session atomically inside one transaction:

```rust
use axum::{extract::State, http::StatusCode};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use slabs::prelude::*;

#[derive(Debug, Deserialize)]
pub struct SignUpInput {
    pub email: String,
    pub password: String,
}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    SlabJson(input): SlabJson<SignUpInput>,
) -> SlabResult<(StatusCode, CookieJar)> {
    let email = input.email.trim().to_lowercase();
    ctx.rate_limit.check(&format!("auth:signup:{email}"), 5, 300)?;

    let mut v = Validate::new();
    v.email("email", &email)
        .password_len("password", &input.password, 8, 128);
    v.finish()?;

    let user_id = id::new("usr");
    let password_hash = ctx.auth.hash_password(&input.password).await?;
    let now = ctx.clock.now_rfc3339();

    let mut tx = ctx.db.begin().await?;
    sqlx::query(
        "INSERT INTO users (id, email, password_hash, role, created_at)
         VALUES (?, ?, ?, 'member', ?)",
    )
    .bind(&user_id)
    .bind(&email)
    .bind(&password_hash)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    let (_session, cookie) = ctx
        .auth
        .create_session_in_tx(&mut tx, &user_id, "member", 30)
        .await?;
    tx.commit().await?;

    Ok((StatusCode::CREATED, jar.add(cookie)))
}
```

During sign-in, use `ctx.auth.verify_password_constant_time(&input.password, stored_hash.as_deref()).await?` so unknown emails still hash against a dummy digest and prevent account enumeration. To sign out, return `jar.add(ctx.auth.destroy_session(&jar).await?)`.

## Single-use 6-digit magic links

`issue_magic_link(email, purpose, ttl_minutes)` creates a cryptographically uniform 6-digit numeric code from `000000` to `999999` for Gmail's copy-code summary card and mobile OTP autofill, and stores only a domain-separated HMAC bound to `(email, purpose)` in `slabs_magic_links`:

```rust
// Issue
ctx.rate_limit.check(&format!("magic:req:{email}"), 5, 300)?;
let issued = ctx.auth.issue_magic_link(&email, "sign_in", 15).await?;

// Consume atomically via DELETE ... RETURNING (locks out after 5 failures in 15 min)
ctx.rate_limit.check(&format!("magic:consume:{email}"), 20, 60)?;
let consumed = ctx
    .auth
    .consume_magic_link(&email, "sign_in", &input.code)
    .await?
    .ok_or_else(|| SlabError::unauthorized("invalid or expired code"))?;
```

## Personal Bearer access tokens

Personal tokens start with `slb_` and store only SHA-256 digests in `slabs_access_tokens` (with an optional `scope` for tenant isolation). Mint them from a browser session with `issue_access_token` or transactionally via `issue_access_token_in_tx` / `ctx.scoped(...).auth`:

```rust
let scoped = ctx.scoped(format!("org:{org_id}"));
let mut tx = ctx.db.begin().await?;
let issued = scoped
    .auth
    .issue_access_token_in_tx(
        &mut tx,
        &session.user_id,
        &session.role,
        "CI deploy script",
        "write",
        Some(90),  // ttl_days
        Some(20),  // max_active_for_user -> 409 Conflict if exceeded
    )
    .await?;
tx.commit().await?;
// Return `issued.token` once; plaintext cannot be recovered later.
```

Manage tokens via `list_access_tokens`, `get_access_token`, `rename_access_token_in_tx`, `revoke_access_token_in_tx`, `revoke_access_tokens_for_scope_in_tx`, `revoke_user_access_tokens_for_scope_in_tx`, and `count_active_access_tokens` (and their `ScopedAuth` counterparts). Protected handlers check `principal.scope` when accepting scoped Bearer tokens.

## Revoke credentials inside a transaction

Revoke sessions, tokens, and magic links atomically when a user changes their password or deletes their account:

- `ctx.auth.revoke_sessions_for_user_in_tx(&mut tx, &user_id).await?`
- `ctx.auth.revoke_access_tokens_for_user_in_tx(&mut tx, &user_id).await?`
- `ctx.auth.revoke_all_for_user_in_tx(&mut tx, &user_id).await?`
- `ctx.auth.revoke_magic_links_in_tx(&mut tx, &email).await?`

Slabs reads credentials from SQLite on every request with no in-memory session cache, so revocation takes effect the moment `tx.commit()` finishes. On a password change, mint a fresh session inside the same transaction so the current browser stays signed in, and ask before revoking personal access tokens. On account deletion, call `revoke_all_for_user_in_tx`, `revoke_magic_links_in_tx`, delete the user row, commit, and add `ctx.auth.clear_session_cookie()`.

## CSRF, action tokens, and built-in defenses

- **Fetch Metadata and Origin CSRF.** Enabled by default (`SLABS_CSRF_ENFORCE=true`) on cookie-authenticated `POST`, `PUT`, `PATCH`, and `DELETE` requests. Rejects `Sec-Fetch-Site: cross-site`, mismatched `Origin`, and requests carrying neither header. Bypassed only when no `Cookie` header is sent, `Authorization: Bearer` is used, or `SlabDef::skip_csrf()` is declared.
- **CORS.** Off by default unless `SLABS_CORS_ORIGINS` is set.
- **Safe redirects, JSON, and blobs.** Use `htmx::redirect`, `htmx::flash_redirect`, `safe_return_path`, `redirect_external`, `json_script`, `slabs::json_ld`, and `BlobMeta::into_safe_response` / `into_safe_stream_response`.

### Action tokens for destructive actions

Fetch Metadata stops cross-site posts. Add an action token as a second check on high-impact actions (account deletion, member removal, role changes, ownership transfer). `html::action_token` binds the session ID, HTTP method, and path for 4 hours:

```rust
// Form button:
let action = "/settings/account/delete";
let token = html::action_token(&ctx.auth, &session.id, &Method::POST, action);
let form = maud! {
    form method="post" action=(action) {
        input type="hidden" name="csrf_token" value=(token);
        button type="submit" class="btn-destructive" { "Delete account" }
    }
};
// Verify in handler right after require_session:
html::verify_action_token(&ctx.auth, &session.id, &Method::POST, uri.path(), &input.csrf_token)?;

// HTMX button without a form body:
let headers_json = htmx::action_token_headers(&ctx.auth, &session.id, &Method::DELETE, &action);
let button = maud! {
    button type="button" hx-delete=(action) hx-headers=(headers_json) { "Remove member" }
};
// Verify in handler:
html::verify_action_token_header(&ctx.auth, &session.id, &Method::DELETE, uri.path(), &headers)?;
```

`slabs manifest` marks both with `(csrf_token)` and `--fail-on-auth-downgrade` fails CI if a slab drops its token check.

## Signed tokens, URLs, cookies, encryption, and key rotation

All signing helpers rotate cleanly across `SLABS_PREVIOUS_SECRET_KEYS`:

- **Expiring purpose-bound tokens.** Call `ctx.auth.sign_token("password_reset", &claims, Duration::from_secs(900))?` and `ctx.auth.verify_token::<ResetClaims>("password_reset", &token)?`. Tokens minted for one purpose fail verification on any other purpose. Use `Auth::for_signing(secret_key, cookie_secure)` when signing without a database.
- **Signed URLs.** Call `ctx.auth.sign_url("/downloads/blb_123", ttl)?` or `sign_absolute_url(&ctx.public_base_url(Some(&headers)), path, ttl)?`, verified with `verify_signed_uri(&uri)` or `verify_signed_url(&url)`.
- **Signed cookies.** Call `ctx.auth.sign_cookie("prefs", "compact", ttl)?`, read with `verify_cookie(&jar, "prefs")`, and clear with `clear_cookie("prefs")`.
- **AES-256-GCM column encryption.** Call `ctx.auth.encrypt_str("github_oauth", &plaintext)?` and `decrypt_str("github_oauth", &ciphertext)?`.

To rotate `SLABS_SECRET_KEY` without logging users out, put the new 32-byte key in `SLABS_SECRET_KEY`, move the old key to `SLABS_PREVIOUS_SECRET_KEYS`, deploy, and remove the old key after token lifetimes expire.

## One-shot flash banners

Carry messages across POST-redirect-GET with signed `slabs_flash` cookies (`Flash::success`, `info`, `warning`, `error`):

```rust
// In mutation slab:
Ok(htmx::flash_redirect(&ctx.auth, &headers, jar, "/settings", &Flash::success("Profile updated.")))

// In destination GET slab:
let (jar, flash) = htmx::take_flash(&ctx.auth, jar);
// Render (html::flash_banner(flash.as_ref())) inside your page, then return Ok((jar, page))
```

`htmx::flash_redirect` returns `200 OK` with `HX-Redirect` for HTMX requests and `303 See Other` with `Location` for plain form posts.

## Rate limits and proxy-aware client IPs

Call `ctx.rate_limit.check(key, max_requests, window_secs)?`, `check_in(namespace, key, max, window)?`, or `check_cost_in(namespace, key, cost, max, window)?` on line 1. Exceeding the limit returns HTTP `429` with `Retry-After`.

Extract caller IPs with `ClientIp(ip)` on unauthenticated routes:

```rust
async fn handle(
    State(ctx): State<AppCtx>,
    ClientIp(ip): ClientIp,
    SlabJson(input): SlabJson<SignInInput>,
) -> SlabResult<StatusCode> {
    let email = input.email.trim().to_lowercase();
    ctx.rate_limit.check_in("auth_signin_ip", &ip, 20, 300)?;
    ctx.rate_limit.check_in("auth_signin_email", &email, 5, 300)?;
    Ok(StatusCode::OK)
}
```

When `SLABS_TRUST_PROXY=false` (default), `ClientIp` uses the socket peer address. When `SLABS_TRUST_PROXY=true`, pin your proxy header via `SLABS_TRUSTED_PROXY_HEADER` (auto-pinned to `fly-client-ip` on Fly.io when `FLY_APP_NAME` is set; otherwise uses the rightmost valid `X-Forwarded-For` IP and ignores unpinned edge headers).

`RateLimiter` isolates up to 64 namespaces (16,384 keys each), shares `ctx.clock`, clamps windows to 31 days, and never evicts throttled keys when a namespace fills so floods cannot reset active lockouts.
