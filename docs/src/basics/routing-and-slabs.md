# Routing and slabs

In Slabs, each HTTP endpoint is a self-contained Rust file at `slabs/<feature>/<action>.rs`. Every slab declares its own route with `pub fn slab() -> SlabDef`, defines its local request and response types, runs its raw SQL queries, and ends with co-located `#[cfg(test)] mod tests`.

## Declare a route with `SlabDef`

Export `pub fn slab() -> SlabDef` at the top of your slab file using one of the five HTTP method constructors:

- `SlabDef::get(path, handle)`
- `SlabDef::post(path, handle)`
- `SlabDef::put(path, handle)`
- `SlabDef::patch(path, handle)`
- `SlabDef::delete(path, handle)`

Use Axum 0.8 route syntax: `{id}` for path parameters and `{*filepath}` for wildcard suffixes. Never use `:id` or `*filepath`.

```rust
use axum::{extract::{Path, State}, http::StatusCode, Json};
use axum_extra::extract::CookieJar;
use serde::Serialize;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::get("/api/orders/{order_id}", handle)
        .name("orders.show_order")
        .summary("Fetch a single order owned by the signed-in user")
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct OrderOutput {
    pub id: String,
    pub total_cents: i64,
    pub status: String,
}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    Path(order_id): Path<String>,
) -> SlabResult<(StatusCode, Json<OrderOutput>)> {
    let session = ctx.auth.require_session(&jar).await?;

    let order: OrderOutput = sqlx::query_as(
        "SELECT id, total_cents, status
         FROM orders
         WHERE id = ? AND user_id = ?",
    )
    .bind(&order_id)
    .bind(&session.user_id)
    .fetch_optional(ctx.db.reader())
    .await?
    .ok_or_else(|| SlabError::not_found("order not found"))?;

    Ok((StatusCode::OK, Json(order)))
}
```

## Configure per-slab behavior

Chain builder methods directly on `SlabDef` to customize a single endpoint without touching global middleware:

| Method | Purpose |
| --- | --- |
| `.name("feature.action")` | Explicit route name shown in `slabs manifest` and `/_slabs/manifest`. |
| `.summary("...")` | Short description included in OpenAPI 3.1 exports. |
| `.public()` | Declares that the endpoint intentionally accepts unauthenticated requests. Required by `slabs check` whenever a slab does not call `require_session`, `require_admin`, `require_auth`, or `require_write_auth`. |
| `.max_body_bytes(bytes)` | Overrides `AppConfig::max_body_bytes` for one upload or webhook route. |
| `.skip_csrf()` | Exempts a non-browser callback route from Fetch Metadata CSRF checks (flagged in `slabs manifest --diff`). |

## Explicit auth guard or `.public()`

Every slab file under `slabs/` must make its authentication boundary explicit:

- **Protected routes** call `ctx.auth.require_session(&jar).await?`, `require_admin`, `require_auth`, or `require_write_auth` on line 1 of `handle`.
- **Public routes** (including login forms, sign-up handlers, PWA assets, and routes using `optional_session`) call `.public()` on `SlabDef`.

If a slab omits both an auth guard and `.public()`, `slabs check` fails with a hard `[security]` error (`missing-auth-guard`).

## Validate inputs and return `SlabError`

Validate and normalize inputs inside the slab before opening a database transaction. Use `Validate` to accumulate multiple field errors into a single `422 Unprocessable Entity` response:

```rust
let mut v = Validate::new();
let name = input.name.trim();
v.required("name", name);
v.max_len("name", name, 120);
v.finish()?;
```

For single errors, return `SlabError` constructors directly:

- `SlabError::validation("field", "message")` -> HTTP `422`
- `SlabError::bad_request("message")` -> HTTP `400`
- `SlabError::unauthorized("message")` -> HTTP `401`
- `SlabError::forbidden("message")` -> HTTP `403`
- `SlabError::not_found("message")` -> HTTP `404`
- `SlabError::conflict("message")` -> HTTP `409`
- `SlabError::payload_too_large("message")` -> HTTP `413`
- `SlabError::unsupported_media_type("message")` -> HTTP `415`

Never call `.unwrap()` or `.expect()` in handler code outside `#[cfg(test)]`; `slabs check` rejects them as hard errors.

## Structured extractors (`SlabJson`, `SlabForm`, `SlabQuery`) and `HtmlOrJson`

Prefer `SlabJson<T>`, `SlabForm<T>`, and `SlabQuery<T>` (re-exported in `slabs::prelude::*`) over raw `axum::Json` / `axum::Form` / `axum::extract::Query` when you want parse and deserialization rejections to return Slabs' structured `SlabError` JSON envelope (`422` for deserialization mismatches, `415` for missing/wrong `Content-Type`, `413` for oversized bodies, `400` for malformed syntax) instead of plain text.

When a single slab serves both browser HTML and JSON API callers, use `HtmlOrJson::negotiate(&headers, html_fn, json_fn)` (backed by `wants_json(&headers)` with RFC 9110 `q=` quality-weight parsing and automatic `Vary: Accept, HX-Request` headers):

```rust
Ok(HtmlOrJson::negotiate(
    &headers,
    || render_order_page(&order),
    || json!({ "order": order }),
))
```

## Compile-time typed reverse route URLs (`crate::routes`)

`slabs::discover_slabs!()` generates a typed `pub mod routes` module from every static `SlabDef::<method>("<path>", ...)` call:

```rust
let url = crate::routes::orders::show_order(&order.id);
// Zero-param routes return `&'static str`; parameterized routes percent-encode each segment.
```

Renaming a route path or `{param}` turns stale `<a href=...>` links and `hx-post=...` targets into compile-time errors with zero proc macros and zero central route registry.

## Share feature-local helpers without creating `models/`

Duplicate small `SELECT` queries and DTO structs freely across slabs. When two slabs in the same feature share a security invariant or multi-step write state machine, put the shared function in `slabs/<feature>/_helpers.rs`. `slabs-build` declares `_`-prefixed files inside `slabs/<feature>/` as `pub mod _helpers;` (imported via `super::_helpers::...`) and top-level `_`-prefixed files in `slabs/` (such as `slabs/_layout.rs`) as `pub mod _layout;` (imported via `crate::discovered_slabs::_layout::...`) without registering them as routes.

## Co-locate tests in the same file

Place `#[cfg(test)] mod tests` at the bottom of every slab using `crate::test_app().await`. Use `app.acting_as(user_id, role).await` and chainable assertions on `TestResponse` (`assert_ok()`, `assert_created()`, `assert_unauthorized()`, `assert_contains(...)`, `assert_redirect(...)`).

Run targeted checks while editing a single slab:

```bash
slabs check --slab orders/show_order --explain
```
