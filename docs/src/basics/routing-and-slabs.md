# Routing and slabs

Every HTTP endpoint lives in its own Rust file at `slabs/<feature>/<action>.rs`. It declares its route with `pub fn slab() -> SlabDef`, defines local input and output structs, runs raw SQL, and ends with co-located `#[cfg(test)] mod tests`.

## Declare a route with `SlabDef`

Export `pub fn slab() -> SlabDef` using `get`, `post`, `put`, `patch`, or `delete`. Use Axum 0.8 path syntax (`{id}`, `{*filepath}`), never `:id` or `*filepath`.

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

## Per-slab options

| Method | Purpose |
| --- | --- |
| `.name("feature.action")` | Route name shown in `slabs manifest` and `/_slabs/manifest`. |
| `.summary("...")` | Short description included in OpenAPI 3.1 exports. |
| `.public()` | Declares that anonymous traffic is allowed (required by `slabs check` whenever a slab has no auth guard, including `optional_session` routes). |
| `.max_body_bytes(bytes)` | Overrides `AppConfig::max_body_bytes` for one upload or webhook route. |
| `.skip_csrf()` | Exempts a non-browser callback route from Fetch Metadata CSRF checks (flagged in `slabs manifest --diff`). |

Every slab under `slabs/` must either call an auth guard (`require_session`, `require_admin`, `require_auth`, `require_write_auth`) on line 1 or declare `.public()`. Omitting both fails `slabs check` with `missing-auth-guard`.

## Validate inputs and return `SlabError`

Validate inputs before opening a transaction. `Validate` collects multiple field errors into one `422 Unprocessable Entity` response:

```rust
let mut v = Validate::new();
let name = input.name.trim();
v.required("name", name);
v.max_len("name", name, 120);
v.finish()?;
```

For single errors, return `SlabError` constructors directly: `validation` (`422`), `bad_request` (`400`), `unauthorized` (`401`), `forbidden` (`403`), `not_found` (`404`), `conflict` (`409`), `payload_too_large` (`413`), and `unsupported_media_type` (`415`). Never call `.unwrap()` or `.expect()` in production handlers.

## Structured extractors and content negotiation

Use `SlabJson<T>`, `SlabForm<T>`, and `SlabQuery<T>` (in `slabs::prelude::*`) instead of raw Axum extractors so parse rejections return structured `SlabError` JSON (`422`, `415`, `413`, `400`) instead of plain text.

When one slab serves both HTML and JSON, use `HtmlOrJson::negotiate(&headers, html_fn, json_fn)` (parses RFC 9110 `Accept` quality weights and sets `Vary: Accept, HX-Request`):

```rust
Ok(HtmlOrJson::negotiate(
    &headers,
    || render_order_page(&order),
    || json!({ "order": order }),
))
```

## Typed reverse route URLs (`crate::routes`)

`slabs::discover_slabs!()` generates `pub mod routes` from every static `SlabDef` path:

```rust
let url = crate::routes::orders::show_order(&order.id);
// Zero-param routes return `&'static str`; parameterized routes percent-encode each segment.
```

Renaming a route path or `{param}` turns stale links and `hx-post` targets into compile-time errors.

## Feature-local helpers and co-located tests

Duplicate small `SELECT` queries and DTO structs freely. When two slabs in one feature share a security invariant or multi-step write state machine, put the helper in `slabs/<feature>/_helpers.rs` (imported via `super::_helpers::...`). Top-level `_`-prefixed files such as `slabs/_layout.rs` import via `crate::discovered_slabs::_layout::...`. `slabs-build` skips `_`-prefixed files as routes.

Put `#[cfg(test)] mod tests` at the bottom of every slab using `crate::test_app().await`, `app.acting_as(user_id, role).await`, and `TestResponse::assert_*` helpers. Run targeted loops while editing:

```bash
slabs check --slab orders/show_order --explain
```
