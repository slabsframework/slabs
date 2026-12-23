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

// Consume atomically via DELETE ... RETURNING
ctx.rate_limit.check(&format!("magic:consume:{email}"), 20, 60)?;
let consumed = ctx
    .auth
    .consume_magic_link(&email, "sign_in", &input.code)
    .await?
    .ok_or_else(|| SlabError::unauthorized("invalid or expired code"))?;
```

`consume_magic_link` counts wrong codes on the `slabs_magic_links` row inside a `BEGIN IMMEDIATE` transaction. After 5 wrong codes within 15 minutes of the first one, it expires the pending code and rejects every code for that `(email, purpose)` until the 15 minutes end, including codes issued in the meantime. Because the count lives in SQLite, the lockout survives restarts and deploys, holds across machines that share the database, and parallel guesses cannot slip past it. Requesting a new code keeps the count, so an attacker cannot reset it by asking for a fresh code. A locked pair returns `None` like any wrong code, so the response never reveals whether an account exists.

The `ctx.rate_limit` checks above are in-memory and reset on restart. Keep them to slow down floods, and rely on the stored lockout to cap guessing.

Tune the expiry, attempt budget, and lockout window per purpose with `issue_magic_link_with` and `slabs::MagicLinkOptions`. For example, a stricter budget for confirming an email change:

```rust
use slabs::MagicLinkOptions;

let issued = ctx
    .auth
    .issue_magic_link_with(
        &new_email,
        "email_change",
        MagicLinkOptions {
            ttl_minutes: 10,
            max_attempts: 3,
            lockout_minutes: 60,
        },
    )
    .await?;
```

`ttl_minutes` and `lockout_minutes` accept `1..=1440`, and `max_attempts` accepts `1..=100`. `MagicLinkOptions::default()` is 15, 5, and 15. Each row stores its own settings, so `consume_magic_link` needs no extra arguments.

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
