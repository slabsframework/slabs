# Multi-tenancy scoping

Slabs does not require multi-tenancy or force one tenancy model. Single-tenant apps need zero extra setup. Multi-tenant apps compose opt-in scoping helpers around whichever isolation strategy fits the product:

- **Shared database with a tenant column.** Domain tables store `organization_id` or `account_id`, and queries filter by it. The active tenant comes from a signed cookie, a URL segment (`/{account_slug}/boards`), or a `Host` subdomain (`acme.example.com`).
- **Database per tenant.** Each tenant gets its own SQLite file and pool selected from a URL segment, subdomain, or session claim.
- **Hybrid public and tenant pages.** Public routes read one published scope while authenticated routes operate on the caller's active tenant.

Every scoping helper below accepts any `&str` scope identifier and makes zero assumptions about your tables, roles, or URLs.

## Scope `AppCtx` subsystems with `ctx.scoped(scope_id)`

Call `ctx.scoped(scope_id)` once you resolve the active tenant. It returns a cheap, cloneable `ScopedCtx` with isolated handles for `auth`, `cache`, `realtime`, `webhooks`, and `storage`:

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

You can also scope individual subsystems (`ctx.auth.scoped(&id)`, `ctx.cache.scoped(&id)`, `ctx.realtime.scoped(&id)`, `ctx.webhooks.scoped(&id)`, `ctx.storage.scoped(&id)`). Unscoped handles stay available for global state.

When deleting a tenant, clear its framework rows inside your transaction:

- `tenant.auth.revoke_access_tokens_in_tx(&mut tx).await?` (or `revoke_user_access_tokens_in_tx(&mut tx, &user_id)` when one member leaves).
- `tenant.cache.clear_scope().await?` removes every cached key in that scope.
- `tenant.webhooks.delete_all_in_tx(&mut tx).await?` deletes that scope's webhook subscriptions and deliveries.
- `tenant.storage.delete(&blob_id).await?` deletes a blob only when its stored `scope` matches.

## Signed tenant cookies

Use `sign_cookie`, `verify_cookie`, and `clear_cookie` when storing the active tenant in a cookie so it matches session cookie flags (`Path=/`, `HttpOnly`, `SameSite=Lax`, and `Secure` when `cookie_secure` is `true`):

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

Always verify tenant membership in SQLite on every request instead of trusting the cookie alone.

## Opt-in static tenancy check in `slabs check`

For shared-database row-level tenancy, add `[package.metadata.slabs.tenancy]` to `Cargo.toml`:

```toml
[package.metadata.slabs.tenancy]
column = "organization_id"
extra_tables = ["slabs_webhooks"]
exempt_tables = ["organization_members"]
```

- When omitted, `slabs check` runs no tenancy checks.
- When `tables = [...]` is omitted, `slabs check` discovers every table in `schema.sql` with `column`, adds `extra_tables`, and removes `exempt_tables`.
- Any `SELECT`, `WITH`, `UPDATE`, or `DELETE` in a non-`.public()` slab touching a tenant table without referencing `column` fails `slabs check` with `unscoped-tenant-query`.
- Annotate intentional cross-tenant queries (such as superadmin audits) with `// slabs:allow-unscoped: <reason>` immediately above the query.

## Testing multi-tenant flows with `TestClient`

`TestApp::client()` persists `Set-Cookie` headers across requests, drops cookies cleared with `Max-Age=0`, and attaches default headers such as `Host`:

```rust,no_run
use slabs_test::TestApp;

async fn test_cookie_and_subdomain_tenants(app: &TestApp) {
    let mut client = app.client();
    let res = client
        .post_form("/signup", "name=Dana+Ops&email=dana@example.com&password=strong-password-1")
        .await;
    assert!(res.cookie("active_org").is_some());
    client.get("/dashboard").await.assert_ok();

    let mut acme = app.client().with_header("host", "acme.example.test");
    acme.get("/").await.assert_ok();
}
```

Inspect individual response cookies with `res.cookie(name)`, `res.cookie_value(name)`, and `res.cookies()`.
