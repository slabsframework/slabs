# Multi-tenancy primitives

Slabs does not require multi-tenancy and does not force a single tenancy model. Single-tenant apps work with zero extra configuration. Multi-tenant apps can choose whichever isolation strategy fits their product and compose the framework's opt-in scoping primitives.

## Choosing a tenancy strategy

Different apps isolate tenants in different ways:

- **Shared database with row-level column.** Domain tables store a tenant column such as `organization_id` or `account_id`, and every query filters by it. The active tenant comes from a signed cookie, a URL segment (`/{account_slug}/boards`), or a `Host` subdomain (`acme.example.com`).
- **Database per tenant.** Each tenant has its own SQLite database file, and requests select the tenant's pool from a URL segment, subdomain, or session claim.
- **Hybrid public and tenant pages.** Public routes serve a specific published scope while authenticated routes operate on the caller's active tenant.

Every primitive below accepts an arbitrary `&str` scope identifier and makes no assumptions about your database tables, roles, or URL layout.

## Scope `AppCtx` subsystems with `ctx.scoped(scope_id)`

Call `ctx.scoped(scope_id)` once you have resolved the active tenant identifier for the request or background job. It returns a cheap, cloneable `ScopedCtx` with isolated handles for `auth`, `cache`, `realtime`, `webhooks`, and `storage`:

```rust,no_run
use axum::extract::State;
use serde_json::json;
use slabs::prelude::*;

async fn handle(State(ctx): State<AppCtx>, org_id: String) -> SlabResult<()> {
    let tenant = ctx.scoped(&org_id);

    // 1. Cache keys are length-prefixed (`s<len>:<scope>:<key>`), preventing cross-tenant collisions.
    tenant.cache.set("status_summary", "ok", 300).await?;
    let _cached = tenant.cache.get("status_summary").await?;

    // 2. Realtime topics and presence channels stay isolated per scope.
    tenant.realtime.publish_text("status", "refresh", "updated");

    // 3. Webhooks bind `scope_id` on registration, dispatch, delivery reads, and idempotency claims.
    let mut tx = ctx.db.begin().await?;
    tenant
        .webhooks
        .dispatch_in_tx(&mut tx, "incident.opened", &json!({ "id": "inc_1" }))
        .await?;
    tx.commit().await?;

    // 4. Storage tags uploads with `scope` and checks `scope` on reads, streams, and deletes.
    let blob = tenant
        .storage
        .put("logo.png", Some("image/png"), bytes::Bytes::from_static(b"png"))
        .await?;
    let _owned = tenant.storage.get(&blob.id).await?;
    Ok(())
}
```

You can also call `.scoped(scope_id)` on individual subsystems (`ctx.auth.scoped(&id)`, `ctx.cache.scoped(&id)`, `ctx.realtime.scoped(&id)`, `ctx.webhooks.scoped(&id)`, `ctx.storage.scoped(&id)`).

When deleting a tenant, clear its framework state cleanly:

- `tenant.auth.revoke_access_tokens_in_tx(&mut tx).await?` revokes every personal access token scoped to that tenant inside your transaction (and `tenant.auth.revoke_user_access_tokens_in_tx(&mut tx, &user_id).await?` revokes one member's tokens when they leave).
- `tenant.cache.clear_scope().await?` removes every cached key in that scope using a primary-key range scan.
- `tenant.webhooks.delete_all_in_tx(&mut tx).await?` removes that scope's webhook subscriptions and cascaded deliveries inside your transaction.
- `tenant.storage.delete(&blob_id).await?` deletes a blob only if its stored `scope` matches.

Unscoped `ctx.auth`, `ctx.cache`, `ctx.realtime`, `ctx.webhooks`, and `ctx.storage` remain available for single-tenant apps and intentionally global state.

## Signed tenant cookies with `sign_cookie`, `verify_cookie`, and `clear_cookie`

If your app stores the active tenant in a cookie, use `Auth`'s signed cookie helpers so the cookie matches session cookie flags (`Path=/`, `HttpOnly`, `SameSite=Lax`, and `Secure` when `cookie_secure` is enabled):

```rust,no_run
use axum_extra::extract::CookieJar;
use slabs::prelude::*;
use std::time::Duration;

fn switch_tenant(ctx: &AppCtx, jar: CookieJar, org_id: &str) -> SlabResult<CookieJar> {
    let cookie = ctx
        .auth
        .sign_cookie("active_org", org_id, Duration::from_secs(60 * 60 * 24 * 30))?;
    Ok(jar.add(cookie))
}

fn clear_tenant(ctx: &AppCtx, jar: CookieJar) -> CookieJar {
    jar.add(ctx.auth.clear_cookie("active_org"))
}
```

`ctx.auth.clear_cookie(name)` marks the cookie for immediate removal (`Max-Age=0`), which prevents stale tenant cookies from persisting after logout or after a user leaves their last organization.

Always verify membership against the database on every request instead of trusting the cookie alone.

## Opt-in static guardrail for row-level tenancy (`slabs check`)

Apps that use a shared database with a tenant column can opt into compile-free static checking in `slabs check` by adding `[package.metadata.slabs.tenancy]` to `Cargo.toml`:

```toml
[package.metadata.slabs.tenancy]
column = "organization_id"
extra_tables = ["slabs_webhooks"]
exempt_tables = ["organization_members"]
```

How the guardrail works:

- If `[package.metadata.slabs.tenancy]` is omitted, `slabs check` runs no tenancy checks. Single-tenant and database-per-tenant apps see zero noise.
- If `tables = [...]` is omitted, `slabs check` reads `schema.sql` and discovers every table that defines `column`, merges `extra_tables`, and removes `exempt_tables`.
- In every non-`.public()` slab, any `SELECT`, `WITH`, `UPDATE`, or `DELETE` touching a tenant-scoped table without referencing `column` fails `slabs check` with `unscoped-tenant-query`.
- For an intentional cross-tenant query (such as an internal superadmin audit route), place `// slabs:allow-unscoped: <reason>` immediately above that query.

## Testing multi-tenant flows with `TestClient`

`TestApp::client()` returns a stateful `TestClient` that persists `Set-Cookie` headers across requests, drops cookies cleared with `Max-Age=0`, and attaches optional default headers such as `Host`:

```rust,no_run
use slabs_test::TestApp;

async fn test_cookie_and_subdomain_tenants(app: &TestApp) {
    // Cookie-based tenant flow: carries both `slabs_session` and `active_org`.
    let mut client = app.client();
    let res = client
        .post_form("/signup", "name=Dana+Ops&email=dana@example.com&password=strong-password-1")
        .await;
    assert!(res.cookie("active_org").is_some());
    client.get("/dashboard").await.assert_ok();

    // Subdomain-based tenant flow: sends `Host: acme.example.test` on every request.
    let mut acme = app.client().with_header("host", "acme.example.test");
    acme.get("/").await.assert_ok();
}
```

On individual `TestResponse` values, use `res.cookie(name)`, `res.cookie_value(name)`, and `res.cookies()` to inspect or forward specific cookies without string manipulation.
