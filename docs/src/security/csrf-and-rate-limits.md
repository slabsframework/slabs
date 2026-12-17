# CSRF, signing, and rate limits

Slabs applies Fetch Metadata and `Origin` CSRF checks, strict CORS defaults, secret-key rotation, signed cookies and URLs, and namespace-isolated rate limits out of the box.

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
