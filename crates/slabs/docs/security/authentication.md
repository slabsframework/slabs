# Authenticate with sessions, magic links, and Bearer tokens

Slabs puts explicit authentication helpers on `ctx.auth` and fixed-window rate limiting on `ctx.rate_limit`. Authentication never hides in route-group middleware. You call the exact guard you need on line 1 of each slab handler.

## Choose an authentication guard

| Guard | Accepts | On failure |
| --- | --- | --- |
| `ctx.auth.optional_session(&jar).await?` | Active session cookie | Returns `Ok(None)` |
| `ctx.auth.require_session(&jar).await?` | Valid session cookie | HTTP 401 `Unauthorized` |
| `ctx.auth.require_admin(&jar).await?` | Valid session with `role == "admin"` | HTTP 401 or HTTP 403 `Forbidden` |
| `ctx.auth.optional_auth(&jar, &headers).await?` | `Authorization: Bearer` token or session cookie | Returns `Ok(None)` when anonymous; HTTP 401 on invalid Bearer token |
| `ctx.auth.require_auth(&jar, &headers).await?` | Valid Bearer token or session cookie | HTTP 401 `Unauthorized` |
| `ctx.auth.require_write_auth(&jar, &headers).await?` | Valid Bearer token (`permission == "write"`) or session | HTTP 401 or HTTP 403 `Forbidden` |

When a request includes an `Authorization: Bearer ...` header, `optional_auth`, `require_auth`, and `require_write_auth` validate only that Bearer token. They never fall back to the session cookie and always return HTTP 401 (`Unauthorized`) if the Bearer token is empty, invalid, expired, or revoked.

When `cookie_secure` is `true` (the default in `staging` and `production`), Slabs names the session cookie `__Host-slabs_session` (`Path=/`, `Secure`, `HttpOnly`, `SameSite=Lax`, no `Domain` attribute). In local development over HTTP (`cookie_secure == false`), the cookie name is `slabs_session`.

## Declare public routes explicitly with `.public()`

Every slab in `slabs/<feature>/<action>.rs` must either call an authentication guard (`require_session`, `require_admin`, `require_auth`, or `require_write_auth`) or explicitly opt out on `SlabDef` with `.public()` (or a `// slabs:allow-public: <reason>` comment):

```rust
pub fn slab() -> SlabDef {
    SlabDef::get("/login", handle)
        .name("auth.show_login")
        .summary("Render the sign-in form")
        .public()
}
```

If a slab omits both an auth guard and `.public()`, `slabs check` fails with a hard `[security]` error (`missing-auth-guard`). Routes that accept anonymous traffic alongside optional cookies (`optional_session` or `optional_auth`) are still reachable without credentials and must call `.public()`.

To prevent pull requests from weakening existing route protection, add a manifest diff check in CI:

```bash
slabs manifest --diff origin/main --fail-on-auth-downgrade
```

This command exits non-zero whenever a changed slab weakens its auth guard (for example `require_admin -> require_session` or `require_session -> public`), newly enables `.skip_csrf()`, or stops calling `html::verify_action_token` or `html::verify_action_token_header`.

## Hash and verify passwords asynchronously with Argon2id

Your application owns its `users` table in `migrations/`. `ctx.auth.hash_password`, `ctx.auth.verify_password`, and `ctx.auth.verify_password_constant_time` are `async` functions. They offload Argon2id onto `tokio::task::spawn_blocking` with a concurrency semaphore and a 1024-byte password cap so slow hashes never block the async runtime.

Validate password length with `v.password_len("password", &input.password, 8, 128)` rather than `min_len` and `max_len`, which trim the value first and so miscount passwords with leading or trailing spaces. `password_len` also rejects values over `MAX_PASSWORD_BYTES` (1024 bytes) with HTTP 422, so any password that passes validation can be hashed.

Create a user and session cookie atomically inside one transaction:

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

`ctx.auth.hash_password` enforces the fixed `MAX_PASSWORD_BYTES` (1024-byte) Argon2id ceiling; use `Validate::password_len` with your application's preferred minimum and maximum character lengths (for example `8..=128`).

During sign-in, prefer `ctx.auth.verify_password_constant_time(&input.password, stored_hash.as_deref()).await?`. When `stored_hash` is `None`, it still runs an Argon2id check against a dummy hash so callers cannot measure response timing to enumerate registered emails. To verify against a known hash directly, call `ctx.auth.verify_password(&input.password, &stored_hash).await?`. To sign out, call `let clear = ctx.auth.destroy_session(&jar).await?;` and return `jar.add(clear)`.

## Sign in with single-use 6-character magic links

`issue_magic_link` generates a 6-character code from an unambiguous alphabet (omitting `0`, `O`, `1`, and `I`). Every code contains at least one digit, so a mail client that skips an all-letter token can still extract it. The method stores only a keyed domain-separated HMAC bound to `(email, purpose)` in `slabs_magic_links`:

```rust
// Step 1: Issue code and send email
ctx.rate_limit.check(&format!("magic:req:{email}"), 5, 300)?;
let issued = ctx.auth.issue_magic_link(&email, "sign_in", 15).await?;

ctx.mail
    .send(Email {
        from: String::new(),
        to: issued.email.clone(),
        subject: "Your sign-in code".into(),
        text_body: format!("Enter code {} within 15 minutes.", issued.code),
        html_body: None,
    })
    .await?;
```

When the user submits the code, pass `email`, `purpose`, and the submitted code to `consume_magic_link`. It strips non-alphanumeric characters, uppercases the code, verifies the keyed HMAC for `(email, purpose)`, and executes `DELETE ... RETURNING` so every code works at most once. After 5 failed attempts within 15 minutes for the same `(email, purpose)`, Slabs locks out the pair and deletes any pending codes.

```rust
// Step 2: Consume code atomically and start a session
ctx.rate_limit.check(&format!("magic:consume:{email}"), 20, 60)?;
let consumed = ctx
    .auth
    .consume_magic_link(&email, "sign_in", &input.code)
    .await?
    .ok_or_else(|| SlabError::unauthorized("invalid or expired code"))?;

// Look up or create the user for consumed.email, then create a session:
let (_session, cookie) = ctx.auth.create_session(&user_id, &role, 30).await?;
Ok((StatusCode::OK, jar.add(cookie)))
```

## Issue, scope, and verify personal Bearer access tokens

Personal access tokens let CLIs, scripts, and AI agents call your endpoints without browser cookies. Tokens start with `slb_` and are stored only as SHA-256 digests in `slabs_access_tokens` (with an optional `scope` column for tenant or organization isolation).

```rust
// Require a browser session to mint a new token
let session = ctx.auth.require_session(&jar).await?;
let issued = ctx
    .auth
    .issue_access_token(&session.user_id, &session.role, "CI deploy script", "write")
    .await?;
// Return `issued.token` once; plaintext tokens cannot be recovered later.
```

For multi-tenant apps or transactional issuance with per-user caps, use `ctx.auth.issue_access_token_in_tx` (with `IssueAccessTokenOptions`) or the scoped view `ctx.scoped(format!("org:{org_id}")).auth`:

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
ctx.audit
    .record_in_tx(&mut tx, Some(&session.user_id), "token.created", "access_token", &issued.id, &serde_json::json!({"org_id": org_id}))
    .await?;
tx.commit().await?;
```

Manage tokens without writing raw SQL against `slabs_access_tokens` using `list_access_tokens`, `get_access_token`, `rename_access_token_in_tx`, `revoke_access_token_in_tx`, `revoke_access_tokens_for_scope_in_tx`, and `revoke_user_access_tokens_for_scope_in_tx` (and their scoped counterparts on `ScopedAuth`).

Protect API slabs with `require_auth` (read or write) or `require_write_auth` (requires `permission == "write"`). When authenticating with a scoped Bearer token, `principal.scope` carries the token's scope (`None` for cookie sessions and unscoped tokens):

```rust
async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
) -> SlabResult<axum::Json<serde_json::Value>> {
    let principal = ctx.auth.require_write_auth(&jar, &headers).await?;
    Ok(axum::Json(serde_json::json!({
        "user_id": principal.user_id,
        "auth_kind": principal.auth_kind,
        "permission": principal.permission,
        "scope": principal.scope,
    })))
}
```

## Revoke credentials inside a transaction

When a user changes their password, loses access, or deletes their account, revoke their framework-managed credentials inside the same SQLite transaction instead of querying `slabs_*` system tables directly:

- `ctx.auth.revoke_sessions_for_user_in_tx(&mut tx, &user_id).await?` deletes every browser session in `slabs_sessions` for `user_id`, including the one making the request, and returns the number of rows removed.
- `ctx.auth.revoke_access_tokens_for_user_in_tx(&mut tx, &user_id).await?` deletes every personal access token in `slabs_access_tokens` for `user_id` and returns the number of rows removed, expired tokens included.
- `ctx.auth.revoke_all_for_user_in_tx(&mut tx, &user_id).await?` deletes both and returns the total.
- `ctx.auth.revoke_magic_links_in_tx(&mut tx, &email).await?` deletes all pending magic links in `slabs_magic_links` for `email` across every purpose.
- `ctx.auth.count_active_access_tokens(&user_id).await?` counts the tokens that can still authenticate: no `expires_at`, or one later than `ctx.clock`. It reads from the reader pool, so call it before `ctx.db.begin()`.

Revocation takes effect when the transaction commits. Slabs reads sessions and tokens from SQLite on every request and keeps no copy in memory, so a revoked cookie or token fails its next auth guard. If the transaction rolls back, every credential keeps working.

A password change keeps the current browser signed in by creating a fresh session in the same transaction. Ask before deleting tokens, because every integration that uses them stops working:

```rust
let mut tx = ctx.db.begin().await?;
sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?")
    .bind(&new_hash)
    .bind(&session.user_id)
    .execute(&mut *tx)
    .await?;
let sessions_revoked = ctx
    .auth
    .revoke_sessions_for_user_in_tx(&mut tx, &session.user_id)
    .await?;
let tokens_revoked = if input.revoke_tokens {
    ctx.auth
        .revoke_access_tokens_for_user_in_tx(&mut tx, &session.user_id)
        .await?
} else {
    0
};
ctx.auth.revoke_magic_links_in_tx(&mut tx, &email).await?;
ctx.audit
    .record_in_tx(
        &mut tx,
        Some(&session.user_id),
        "account.password_changed",
        "user",
        &session.user_id,
        &serde_json::json!({
            "sessions_revoked": sessions_revoked,
            "tokens_revoked": tokens_revoked,
        }),
    )
    .await?;
let (_, cookie) = ctx
    .auth
    .create_session_in_tx(&mut tx, &session.user_id, &session.role, 30)
    .await?;
tx.commit().await?;

let jar = jar.add(cookie);
```

Deleting an account revokes everything and clears the cookie:

```rust
let mut tx = ctx.db.begin().await?;
ctx.auth
    .revoke_all_for_user_in_tx(&mut tx, &session.user_id)
    .await?;
ctx.auth.revoke_magic_links_in_tx(&mut tx, &email).await?;
sqlx::query("DELETE FROM users WHERE id = ?")
    .bind(&session.user_id)
    .execute(&mut *tx)
    .await?;
tx.commit().await?;

let jar = jar.add(ctx.auth.clear_session_cookie());
```

## Rely on built-in CSRF, CORS, safe redirects, and safe blob responses

Slabs ships defense-in-depth protections enabled by default in `slabs-http`, `slabs-html`, and `slabs-storage`:

- Fetch Metadata and Origin CSRF middleware runs on every cookie-authenticated `POST`, `PUT`, `PATCH`, and `DELETE` request (controlled by `SLABS_CSRF_ENFORCE`, default `true`). It rejects requests with `Sec-Fetch-Site: cross-site` and checks `Origin` against the request `Host` or `SLABS_CORS_ORIGINS`. It also rejects requests that carry neither `Sec-Fetch-Site` nor `Origin`. Every browser in the Baseline Widely Available set sends one of them, so such a request comes from an older browser or a non-browser client. Requests without a `Cookie` header, requests with `Authorization: Bearer`, and routes explicitly marked with `SlabDef::skip_csrf()` bypass this check.
- Cross-origin CORS stays disabled unless you set a comma-separated allowlist in `SLABS_CORS_ORIGINS`.
- For actions that delete data or change permissions, also require an action token, as described in the next section (in a hidden form input via `html::action_token` + `html::verify_action_token`, or in an HTMX `X-CSRF-Token` header via `htmx::action_token_headers` + `html::verify_action_token_header`).
- `htmx::redirect(path)` and `htmx::flash_redirect(&ctx.auth, &headers, jar, path, &flash)` validate that `path` is a safe relative path and fall back to `"/"` on open-redirect inputs such as `//evil.com`. Use `safe_return_path(raw, fallback)` to sanitize user-supplied `next` / `return_to` paths before redirecting, and call `redirect_external(url)` explicitly for deliberate external URLs.
- `json_script("boot-data", &payload)?` renders `<script type="application/json">` and `slabs::json_ld(&value)?` renders `<script type="application/ld+json">`. Both escape `<`, `>`, `&`, U+2028, and U+2029 so user data cannot break out of the script tag.
- `BlobMeta::into_safe_response(bytes, allow_inline_passive)` and `BlobMeta::into_safe_stream_response(body, allow_inline_passive)` set `X-Content-Type-Options: nosniff`, `Content-Security-Policy: default-src 'none'; sandbox`, `Content-Length` (on streamed responses), and force `Content-Disposition: attachment` for active file types such as `image/svg+xml` and `text/html`.

## Require an action token for destructive actions

The Fetch Metadata check stops forms posted from other sites. It does not stop a form that arrives on your own pages through injected HTML, because that request is same-origin. Maud escaping and `html::render_markdown` prevent the injection, and an action token is a second check for the actions where a forged request does the most damage. Use one for account or organization deletion, member removal, role changes, and ownership transfer.

`html::action_token` signs the session id, the HTTP method, and the action path. A token minted for one action or one resource does not verify on another. Tokens expire after four hours, so render them on the page that confirms the action.

Render the token in the confirming form:

```rust
use axum::http::Method;
use slabs::prelude::*;

fn delete_account_form(ctx: &AppCtx, session: &Session) -> Markup {
    let action = "/settings/account/delete";
    let token = html::action_token(&ctx.auth, &session.id, &Method::POST, action);
    maud! {
        form method="post" action=(action) {
            input type="hidden" name="csrf_token" value=(token);
            button type="submit" class="btn-destructive" { "Delete account" }
        }
    }
}
```

Verify it right after the session guard in the slab that handles the submission:

```rust
use axum::{
    extract::State,
    http::{Method, Uri},
    response::{IntoResponse, Redirect, Response},
};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::post("/settings/account/delete", handle).name("settings.delete_account")
}

#[derive(Deserialize)]
struct DeleteAccountForm {
    #[serde(default)]
    csrf_token: String,
}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    uri: Uri,
    SlabForm(input): SlabForm<DeleteAccountForm>,
) -> SlabResult<Response> {
    let session = ctx.auth.require_session(&jar).await?;
    html::verify_action_token(&ctx.auth, &session.id, &Method::POST, uri.path(), &input.csrf_token)?;

    let mut tx = ctx.db.begin().await?;
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(&session.user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Redirect::to("/").into_response())
}
```

For HTMX buttons that send `hx-post`, `hx-delete`, or `hx-patch` without a `<form>` body, emit the `X-CSRF-Token` header with `htmx::action_token_headers` and verify it with `html::verify_action_token_header`:

```rust
// Render:
let action = format!("/members/{member_id}");
let headers_json = htmx::action_token_headers(&ctx.auth, &session.id, &Method::DELETE, &action);
let button = maud! {
    button type="button" hx-delete=(action) hx-headers=(headers_json) { "Remove member" }
};

// Verify in handler:
html::verify_action_token_header(&ctx.auth, &session.id, &Method::DELETE, uri.path(), &headers)?;
```

`slabs manifest` marks both `verify_action_token` and `verify_action_token_header` slabs with `(csrf_token)` next to the auth guard, and `slabs manifest --diff <ref> --fail-on-auth-downgrade` fails when a slab stops verifying its token.

## Mint and verify purpose-bound signed tokens

Use `ctx.auth.sign_token` and `ctx.auth.verify_token` for stateless, expiring tokens such as password resets, email verification links, and signed blob download URLs. `sign_token` encodes `{"p": purpose, "exp": unix_ts, "d": payload}` as unpadded URL-safe base64 and appends `.<hex_hmac_sig>` signed with `SLABS_SECRET_KEY`.

Because `purpose` sits inside the signed envelope, a token minted for `"email_verify"` fails verification on `"password_reset"` or `"blob_download"`. `verify_token` returns HTTP `401 Unauthorized` when the format, HMAC signature, payload shape, purpose, or expiration check fails.

```rust
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Serialize, Deserialize)]
struct ResetClaims {
    user_id: String,
}

// Issue a 15-minute password reset token
let token = ctx.auth.sign_token(
    "password_reset",
    &ResetClaims { user_id: user.id.clone() },
    Duration::from_secs(900),
)?;

// Verify on submission
let claims: ResetClaims = ctx.auth.verify_token("password_reset", &input.token)?;
```

You can pair the same token flow with `Storage::get_scoped_stream` and `BlobMeta::into_safe_stream_response` (or `get` plus `into_safe_response` for small buffers) for time-limited downloads without loading the full blob into RAM:

```rust
let signed_blob_id: String = ctx.auth.verify_token("blob_download", &query.token)?;
if signed_blob_id != path_blob_id {
    return Err(SlabError::unauthorized("token does not match blob"));
}

let (meta, body) = ctx
    .storage
    .get_scoped_stream(&path_blob_id, None)
    .await?
    .ok_or_else(|| SlabError::not_found("blob not found"))?;
Ok(meta.into_safe_stream_response(body, true))
```

When you need signing or verification without a database handle (such as in unit tests), construct a stateless handle with `Auth::for_signing(secret_key, cookie_secure)`.

## Signed URLs, signed cookies, and encrypted columns

`ctx.auth` also provides three purpose-bound primitives that rotate cleanly across `SLABS_PREVIOUS_SECRET_KEYS`:

- **Signed URLs:** `ctx.auth.sign_url("/downloads/blb_123", Duration::from_secs(300))?` appends `expires=<unix>&sig=<hmac>` (preserving existing query parameters and `#fragment`), and `ctx.auth.sign_absolute_url(&ctx.public_base_url(Some(&headers)), "/downloads/blb_123", Duration::from_secs(300))?` produces a full clickable URL for emails. Verify an incoming Axum `Uri` with `ctx.auth.verify_signed_uri(&uri)` or a raw string (relative or absolute) with `ctx.auth.verify_signed_url(&url)`.
- **Signed cookies:** `ctx.auth.sign_cookie("prefs", "compact", Duration::from_secs(86_400))?` creates an `HttpOnly`, `SameSite=Lax` cookie bound to its own cookie name so it cannot be transplanted to another cookie. Read and verify with `ctx.auth.verify_cookie(&jar, "prefs")`.
- **Authenticated encryption (AES-256-GCM):** `ctx.auth.encrypt_str("oauth_token", &access_token)?` encrypts sensitive database columns (OAuth tokens, TOTP seeds, third-party API keys) with a SHA-256 purpose-derived key and a random 12-byte nonce (`v1.<base64url>`). Decrypt with `ctx.auth.decrypt_str("oauth_token", &stored)?`.

```rust
// Signed temporary download link
let url = ctx.auth.sign_url("/downloads/blb_01j...", Duration::from_secs(300))?;
assert!(ctx.auth.verify_signed_url(&url));

// Encrypted third-party token stored in SQLite
let ciphertext = ctx.auth.encrypt_str("github_oauth", &oauth_access_token)?;
let plaintext = ctx.auth.decrypt_str("github_oauth", &ciphertext)?;
```

## Rotate `SLABS_SECRET_KEY` without logging users out

Replacing `SLABS_SECRET_KEY` immediately invalidates every active signed token, CSRF token, and flash cookie signed with the old key. To rotate keys without disruption:

1. Generate a new random key of at least 32 bytes (`openssl rand -hex 32`).
2. Set `SLABS_SECRET_KEY` to the new key and set `SLABS_PREVIOUS_SECRET_KEYS` to the old key (comma-separated if you keep more than one).
3. Deploy the change. Slabs signs all new tokens and cookies with `SLABS_SECRET_KEY` and verifies incoming signatures against `SLABS_SECRET_KEY` first, then each entry in `SLABS_PREVIOUS_SECRET_KEYS`.
4. After your token and cookie lifetimes expire, remove the old key from `SLABS_PREVIOUS_SECRET_KEYS` and redeploy.

In `staging` and `production`, `AppConfig::validate()` rejects any `SLABS_PREVIOUS_SECRET_KEYS` entry shorter than 32 bytes or equal to the development sentinel.

## Show one-shot flash banners across redirects

Use `Flash`, `htmx::flash_redirect`, `htmx::take_flash`, and `html::flash_banner` to carry feedback messages across POST-redirect-GET flows without storing UI state in SQLite.

`Flash` has four constructors (`Flash::success`, `Flash::info`, `Flash::warning`, `Flash::error`). Slabs serializes the message into an HMAC-signed `slabs_flash` cookie (`HttpOnly`, `SameSite=Lax`, `Path=/`, `Max-Age=60`, and `Secure` when `cookie_secure` is `true`).

In your mutation slab, return `htmx::flash_redirect`. It sets the signed cookie and picks the redirect from the request headers. An HTMX request gets HTTP `200 OK` with `HX-Redirect` and no `Location`, so HTMX loads the destination as a full page. A plain form post gets HTTP `303 See Other` with `Location`, so the form still works without JavaScript:

```rust
// slabs/settings/update_profile.rs
async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    SlabForm(input): SlabForm<ProfileForm>,
) -> SlabResult<axum::response::Response> {
    let session = ctx.auth.require_session(&jar).await?;
    // ... update profile in SQLite ...

    Ok(htmx::flash_redirect(
        &ctx.auth,
        &headers,
        jar,
        "/settings",
        &Flash::success("Profile updated."),
    ))
}
```

`htmx::redirect(path)` returns `200 OK` with `HX-Redirect` and no body, so return it only to HTMX requests.

In the destination `GET` slab, call `htmx::take_flash(&ctx.auth, jar)` to verify and clear the cookie in one step, render `html::flash_banner(flash.as_ref())`, and return the updated `jar` alongside your page:

```rust
// slabs/settings/show_settings.rs
async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
) -> SlabResult<(CookieJar, Markup)> {
    let _session = ctx.auth.require_session(&jar).await?;
    let (jar, flash) = htmx::take_flash(&ctx.auth, jar);

    let page = html::Page::new(
        "Settings",
        maud! {
            main class="mx-auto w-full max-w-2xl px-4 sm:px-6 py-6 space-y-4" {
                (html::flash_banner(flash.as_ref()))
                h1 { "Settings" }
            }
        },
    )
    .theme(ctx.config.default_theme)
    .stylesheets(&ctx.assets.stylesheet_urls())
    .render();

    Ok((jar, page))
}
```

`html::flash_banner` renders a Basecoat `<div class="alert" role="status">` (with `data-variant="destructive"` for `FlashKind::Error`) when `flash` is `Some`, or empty markup when `None`. Tampered or expired cookies are discarded silently.

## Enforce rate limits with proxy-aware client IPs

Call `ctx.rate_limit.check(key, max_requests, window_secs)?` at the top of any sensitive handler, or use `check_in(namespace, key, max_requests, window_secs)?` and `check_cost_in(namespace, key, cost, max_requests, window_secs)?` to isolate namespaces and charge weighted costs per operation. When a key exceeds its limit within `window_secs`, Slabs returns HTTP `429 Too Many Requests` with a `Retry-After` header and JSON error body.

For unauthenticated endpoints such as login or password reset, extract the caller IP with the `ClientIp` extractor (which delegates to `slabs::http::client_ip_with_header(&headers, peer, ctx.config.trust_proxy, ctx.config.trusted_proxy_header.as_deref())`) and enforce both IP and account namespaces explicitly:

```rust
async fn handle(
    State(ctx): State<AppCtx>,
    ClientIp(ip): ClientIp,
    SlabJson(input): SlabJson<SignInInput>,
) -> SlabResult<StatusCode> {
    let email = input.email.trim().to_lowercase();
    ctx.rate_limit.check_in("auth_signin_ip", &ip, 20, 300)?;
    ctx.rate_limit.check_in("auth_signin_email", &email, 5, 300)?;
    // Verify credentials and create a session...
    Ok(StatusCode::OK)
}
```

When `SLABS_TRUST_PROXY=false` (the default), `client_ip` ignores forwarding headers and uses the socket peer address so callers cannot spoof `X-Forwarded-For`. When `SLABS_TRUST_PROXY=true`, set `SLABS_TRUSTED_PROXY_HEADER` to pin the single edge header your reverse proxy overwrites (such as `fly-client-ip` on Fly.io or `cf-connecting-ip` behind Cloudflare). On Fly.io, Slabs pins `fly-client-ip` automatically when `SLABS_TRUSTED_PROXY_HEADER` is unset, because Fly sets `FLY_APP_NAME` and the rightmost `X-Forwarded-For` entry there is the app's own address. Elsewhere, an unset `SLABS_TRUSTED_PROXY_HEADER` makes `client_ip` use the rightmost valid IP in `X-Forwarded-For` and ignore edge headers such as `Fly-Client-IP` and `CF-Connecting-IP`, since a proxy that does not set them passes client-supplied values through.

`RateLimiter` stores fixed-window counters in isolated namespaces (up to 64 namespaces with 16,384 keys each) and shares `ctx.clock` for deterministic time travel in tests. When a namespace is full, it drops expired entries first, then evicts keys that are still under their limit, starting with the ones that have used the smallest share of it and, among equals, the newest. Keys that have reached their limit are never evicted, and an older key always outlasts newer keys with the same usage, so an attacker cannot reset a throttle by flooding the namespace with new IPs or emails. Each eviction batch takes at most half of the keys still under their limit, so if at most one key in a full namespace is under its limit, new keys in that namespace get HTTP 429 until a window expires; other namespaces keep working. Windows longer than 31 days are clamped to 31 days.
