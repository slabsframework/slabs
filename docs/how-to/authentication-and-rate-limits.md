# Authenticate with sessions, magic links, and Bearer tokens

Slabs provides explicit authentication helpers on `ctx.auth` and in-memory fixed-window rate limiting on `ctx.rate_limit`. Authentication never runs in hidden middleware; you call the exact check you want on line 1 of each slab handler.

## Choose an authentication guard

| Guard | Accepts | On failure |
| --- | --- | --- |
| `ctx.auth.optional_session(&jar).await?` | `slabs_session` cookie | Returns `Ok(None)` |
| `ctx.auth.require_session(&jar).await?` | Valid `slabs_session` cookie | HTTP 401 `Unauthorized` |
| `ctx.auth.require_admin(&jar).await?` | Valid session with `role == "admin"` | HTTP 401 or HTTP 403 `Forbidden` |
| `ctx.auth.optional_auth(&jar, &headers).await?` | `Authorization: Bearer` token or `slabs_session` cookie | Returns `Ok(None)` |
| `ctx.auth.require_auth(&jar, &headers).await?` | Valid Bearer token or `slabs_session` cookie | HTTP 401 `Unauthorized` |
| `ctx.auth.require_write_auth(&jar, &headers).await?` | Valid Bearer token (`permission == "write"`) or session | HTTP 401 or HTTP 403 `Forbidden` |

Note one important rule: if a request includes an `Authorization: Bearer ...` header, `optional_auth`, `require_auth`, and `require_write_auth` validate only that Bearer token. They do not fall back to the session cookie when the Bearer token is invalid.

## Sign up and sign in with Argon2id passwords and cookies

Your application owns its `users` table in `migrations/`. Use `ctx.auth.hash_password` (Argon2id with a random OS salt) and `ctx.auth.create_session_in_tx` to create a user and session cookie atomically:

```rust
use axum::{extract::State, http::StatusCode, Json};
use axum_extra::extract::CookieJar;
use chrono::Utc;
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
    Json(input): Json<SignUpInput>,
) -> SlabResult<(StatusCode, CookieJar)> {
    let email = input.email.trim().to_lowercase();
    ctx.rate_limit.check(&format!("auth:signup:{email}"), 5, 300)?;

    let user_id = id::new("usr");
    let password_hash = ctx.auth.hash_password(&input.password)?;
    let now = Utc::now().to_rfc3339();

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

To verify a password during sign-in, call `ctx.auth.verify_password(&input.password, &stored_hash)`. To sign out, call `let clear = ctx.auth.destroy_session(&jar).await?;` and return `jar.add(clear)`.

In production behind HTTPS, set `SLABS_COOKIE_SECURE=true` so cookies carry the `Secure` attribute alongside `HttpOnly` and `SameSite=Lax`.

## Sign in with single-use 6-character magic links

`issue_magic_link` generates a 6-character code from an unambiguous alphabet (omitting `0`, `O`, `1`, and `I`) and stores only its SHA-256 hash in `slabs_magic_links`:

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

When the user submits the code, call `consume_magic_link`. It strips non-alphanumeric characters, uppercases the input, hashes with SHA-256, and executes `DELETE ... RETURNING`, guaranteeing every code works at most once:

```rust
// Step 2: Consume code atomically and start a session
ctx.rate_limit.check("magic:consume", 20, 60)?;
let consumed = ctx.auth.consume_magic_link(&input.code).await?;

// Look up or create the user for consumed.email, then create a session:
let (_session, cookie) = ctx.auth.create_session(&user_id, &role, 30).await?;
Ok((StatusCode::OK, jar.add(cookie)))
```

## Issue and verify personal Bearer access tokens

Personal access tokens let CLIs, scripts, and AI agents call your endpoints without browser cookies. Tokens start with `slb_` and are stored only as SHA-256 digests in `slabs_access_tokens`.

```rust
// Require a browser session to mint a new token
let session = ctx.auth.require_session(&jar).await?;
let issued = ctx
    .auth
    .issue_access_token(&session.user_id, &session.role, "CI deploy script", "write")
    .await?;
// Return `issued.token` once; plaintext tokens cannot be recovered later.
```

Protect API slabs with `require_auth` (read or write) or `require_write_auth` (requires `permission == "write"`):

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
    })))
}
```

## Protect forms with CSRF tokens

For browser forms that mutate state without `application/json`, mint an HMAC-signed token bound to the current session ID (or `"anon"` before sign-in) and verify it on submission:

```rust
// Render form
let token = html::csrf_token(&ctx.auth, &session.id);

// Verify on POST
html::verify_csrf(&ctx.auth, &session.id, &form.csrf_token)?;
```

## Mint and verify purpose-bound signed tokens

Use `ctx.auth.sign_token` and `ctx.auth.verify_token` for stateless, expiring tokens such as password resets, email verification links, and signed blob download URLs. `sign_token` encodes `{"p": purpose, "exp": unix_ts, "d": payload}` as unpadded URL-safe base64 and appends `.<hex_hmac_sig>` signed with `SLABS_SECRET_KEY`.

Because `purpose` is checked inside the signed envelope, a token minted for `"email_verify"` fails verification on `"password_reset"` or `"blob_download"`. `verify_token` returns HTTP `401 Unauthorized` when the format, HMAC signature, payload shape, purpose, or expiration check fails.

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

You can use the same pattern for time-limited blob downloads:

```rust
// Mint a 5-minute download token for a blob ID
let token = ctx
    .auth
    .sign_token("blob_download", &blob_id, Duration::from_secs(300))?;
let download_url = format!("/downloads/{blob_id}?token={token}");

// In the download slab handler:
let signed_blob_id: String = ctx.auth.verify_token("blob_download", &query.token)?;
if signed_blob_id != path_blob_id {
    return Err(SlabError::unauthorized("token does not match blob"));
}
```

When you need signing or verification outside a database context (such as in standalone unit tests), construct a stateless handle with `Auth::for_signing(secret_key, cookie_secure)`.

## Show one-shot flash banners across redirects

Use `Flash`, `htmx::flash_redirect`, `htmx::take_flash`, and `html::flash_banner` to carry feedback messages across POST-redirect-GET flows without storing UI state in the database.

`Flash` provides four constructors: `Flash::success`, `Flash::info`, `Flash::warning`, and `Flash::error`. Slabs serializes the message into an HMAC-signed `slabs_flash` cookie (`HttpOnly`, `SameSite=Lax`, `Path=/`, and `Secure` when `SLABS_COOKIE_SECURE=true`).

In your mutation slab, return `htmx::flash_redirect`. It sets the signed cookie and responds with HTTP `303 See Other` carrying both `Location` and `HX-Redirect`, so standard HTML form posts and HTMX requests both follow the redirect cleanly:

```rust
// slabs/settings/update_profile.rs
async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    Form(input): Form<ProfileForm>,
) -> SlabResult<axum::response::Response> {
    let session = ctx.auth.require_session(&jar).await?;
    // ... update profile in SQLite ...

    Ok(htmx::flash_redirect(
        &ctx.auth,
        jar,
        "/settings",
        &Flash::success("Profile updated."),
    ))
}
```

In the destination `GET` slab, call `htmx::take_flash(&ctx.auth, jar)` to verify and clear the cookie in one step, render `html::flash_banner(flash.as_ref())`, and return the updated `jar` alongside your page so the browser deletes the cookie:

```rust
// slabs/settings/show_settings.rs
async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
) -> SlabResult<(CookieJar, Markup)> {
    let _session = ctx.auth.require_session(&jar).await?;
    let (jar, flash) = htmx::take_flash(&ctx.auth, jar);

    let page = html::document(
        "Settings",
        &ctx.assets.stylesheet_urls(),
        &[],
        maud! {
            main class="mx-auto max-w-2xl p-6 space-y-4" {
                (html::flash_banner(flash.as_ref()))
                h1 { "Settings" }
            }
        },
    );

    Ok((jar, page))
}
```

`html::flash_banner` renders a Basecoat `<div class="alert" role="status">` (with `data-variant="destructive"` for `FlashKind::Error`) when `flash` is `Some`, or empty markup when `None`. If a cookie is tampered with or malformed, `take_flash` discards it and returns `None`.

## Enforce rate limits

Call `ctx.rate_limit.check(key, max_requests, window_secs)?` at the top of any sensitive handler. When the key hits `max_requests` within `window_secs`, Slabs returns HTTP 429 (`SlabError::TooManyRequests`) with a `Retry-After` header and JSON payload:

```rust
ctx.rate_limit.check(&format!("cards:create:{}", principal.user_id), 60, 60)?;
```

`RateLimiter` stores fixed-window counters in process memory and prunes expired keys opportunistically once the map exceeds 10,000 entries.
