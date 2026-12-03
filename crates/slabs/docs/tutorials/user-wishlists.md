# User wishlists

Add personal wishlists and shareable wishlist links to the `store` application from [Sign up and settings](sign-up-and-settings.md). You create indexed join tables, enforce per-user ownership so `possible-idor` checks stay clean, return HTMX toggle fragments, and expose a read-only public share link with `.public()`.

## 1. Add the `wishlists` and `wishlist_items` migrations

Generate a new migration:

```bash
slabs new migration create_wishlists
```

Define `wishlists` (with a unique random `share_token` for optional sharing) and `wishlist_items` with composite indexes so every lookup uses an index instead of a full-table `SCAN`:

```sql
CREATE TABLE IF NOT EXISTS wishlists (
    id TEXT PRIMARY KEY NOT NULL,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    share_token TEXT NOT NULL UNIQUE,
    is_public INTEGER NOT NULL DEFAULT 0 CHECK (is_public IN (0, 1)),
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_wishlists_user_created
    ON wishlists (user_id, created_at DESC);

CREATE TABLE IF NOT EXISTS wishlist_items (
    wishlist_id TEXT NOT NULL REFERENCES wishlists(id) ON DELETE CASCADE,
    product_id TEXT NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    added_at TEXT NOT NULL,
    PRIMARY KEY (wishlist_id, product_id)
);

CREATE INDEX IF NOT EXISTS idx_wishlist_items_product
    ON wishlist_items (product_id);
```

Apply the migration and update `schema.sql`:

```bash
DATABASE_URL="sqlite://store.db?mode=rwc" slabs db migrate
```

## 2. Create a user-owned wishlist

Create `slabs/wishlists/create_wishlist.rs`. Generate an unguessable `share_token` using `id::new("shr")` and bind `session.user_id` directly from the verified session:

```rust
use axum::{extract::State, http::StatusCode, Form, Json};
use axum_extra::extract::CookieJar;
use serde::{Deserialize, Serialize};
use slabs::prelude::*;
use sqlx::types::chrono::Utc;

pub fn slab() -> SlabDef {
    SlabDef::post("/wishlists", handle)
        .name("wishlists.create_wishlist")
        .summary("Create a wishlist owned by the signed-in user")
}

#[derive(Debug, Deserialize)]
pub struct Input {
    pub name: String,
    #[serde(default)]
    pub is_public: bool,
}

#[derive(Debug, Serialize)]
pub struct Output {
    pub id: String,
    pub share_token: String,
}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    Form(input): Form<Input>,
) -> SlabResult<(StatusCode, Json<Output>)> {
    let session = ctx.auth.require_session(&jar).await?;
    let name = input.name.trim().to_string();
    if name.is_empty() || name.len() > 100 {
        return Err(SlabError::validation("name", "Wishlist name must be 1 to 100 characters"));
    }

    let wishlist_id = id::new("wls");
    let share_token = id::new("shr");
    let now = Utc::now().to_rfc3339();

    let mut tx = ctx.db.begin().await?;
    sqlx::query(
        "INSERT INTO wishlists (id, user_id, name, share_token, is_public, created_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&wishlist_id)
    .bind(&session.user_id)
    .bind(&name)
    .bind(&share_token)
    .bind(i64::from(input.is_public))
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(Output {
            id: wishlist_id,
            share_token,
        }),
    ))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn requires_authentication_to_create_wishlist() {
        let app = crate::test_app().await;
        app.post_form_with_cookie("/wishlists", "", "name=Birthday")
            .await
            .assert_unauthorized();
    }
}
```

## 3. Toggle items with ownership scoping and HTMX

Create `slabs/wishlists/toggle_item.rs`. Before inserting or deleting a row in `wishlist_items`, verify inside the transaction that `wishlists.user_id = session.user_id` so one user cannot mutate another user's wishlist:

```rust
use axum::{
    extract::{Path, State},
    http::StatusCode,
};
use axum_extra::extract::CookieJar;
use slabs::prelude::*;
use sqlx::types::chrono::Utc;

pub fn slab() -> SlabDef {
    SlabDef::post("/wishlists/{wishlist_id}/items/{product_id}", handle)
        .name("wishlists.toggle_item")
        .summary("Add or remove a product in the user's wishlist")
}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    Path((wishlist_id, product_id)): Path<(String, String)>,
) -> SlabResult<(StatusCode, Markup)> {
    let session = ctx.auth.require_session(&jar).await?;
    let mut tx = ctx.db.begin().await?;

    let owned: Option<(String,)> = sqlx::query_as(
        "SELECT id FROM wishlists WHERE id = ? AND user_id = ?",
    )
    .bind(&wishlist_id)
    .bind(&session.user_id)
    .fetch_optional(&mut *tx)
    .await?;

    if owned.is_none() {
        return Err(SlabError::not_found("wishlist not found"));
    }

    let deleted = sqlx::query(
        "DELETE FROM wishlist_items WHERE wishlist_id = ? AND product_id = ?",
    )
    .bind(&wishlist_id)
    .bind(&product_id)
    .execute(&mut *tx)
    .await?;

    let saved = if deleted.rows_affected() > 0 {
        false
    } else {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO wishlist_items (wishlist_id, product_id, added_at)
             VALUES (?, ?, ?)",
        )
        .bind(&wishlist_id)
        .bind(&product_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        true
    };

    tx.commit().await?;

    let label = if saved { "Saved in wishlist" } else { "Save to wishlist" };
    Ok((
        StatusCode::OK,
        maud! {
            button
                hx-post=(format!("/wishlists/{wishlist_id}/items/{product_id}"))
                hx-swap="outerHTML"
                class="btn" {
                (label)
            }
        },
    ))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn rejects_unauthenticated_toggle() {
        let app = crate::test_app().await;
        app.post_empty_with_cookie("/wishlists/wls_1/items/prd_1", "")
            .await
            .assert_unauthorized();
    }
}
```

Because the query scopes by `user_id`, `[security]` produces zero `possible-idor` warnings.

## 4. Share a public wishlist by token

Create `slabs/wishlists/show_shared.rs` marked `.public()`. Query only wishlists where `share_token = ? AND is_public = 1` so private wishlists return `404 Not Found`:

```rust
use axum::extract::{Path, State};
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::get("/shared/wishlists/{share_token}", handle)
        .name("wishlists.show_shared")
        .summary("Render a publicly shared wishlist by share token")
        .public()
}

#[derive(sqlx::FromRow)]
struct SharedWishlist {
    id: String,
    name: String,
}

#[derive(sqlx::FromRow)]
struct SharedItem {
    id: String,
    name: String,
    price_cents: i64,
}

async fn handle(
    State(ctx): State<AppCtx>,
    Path(share_token): Path<String>,
) -> SlabResult<Markup> {
    let wishlist: SharedWishlist = sqlx::query_as(
        "SELECT id, name FROM wishlists WHERE share_token = ? AND is_public = 1",
    )
    .bind(&share_token)
    .fetch_optional(ctx.db.reader())
    .await?
    .ok_or_else(|| SlabError::not_found("wishlist not found"))?;

    let items: Vec<SharedItem> = sqlx::query_as(
        "SELECT p.id, p.name, p.price_cents
         FROM wishlist_items wi
         INNER JOIN products p ON p.id = wi.product_id
         WHERE wi.wishlist_id = ?
         ORDER BY wi.added_at DESC",
    )
    .bind(&wishlist.id)
    .fetch_all(ctx.db.reader())
    .await?;

    Ok(html::document(
        &wishlist.name,
        &ctx.assets.stylesheet_urls(),
        &ctx.assets.behavior_urls(),
        maud! {
            main class="mx-auto max-w-2xl px-6 py-10 space-y-4" {
                h1 class="text-2xl font-bold" { (wishlist.name) }
                ul class="space-y-2" {
                    @for item in &items {
                        li class="card p-3 flex justify-between" {
                            a href=(format!("/products/{}", item.id)) class="font-medium hover:underline" { (item.name) }
                            span { (format!("${:.2}", item.price_cents as f64 / 100.0)) }
                        }
                    }
                }
            }
        },
    ))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn returns_not_found_for_unknown_share_token() {
        let app = crate::test_app().await;
        app.get("/shared/wishlists/shr_unknown")
            .await
            .assert_not_found();
    }
}
```

## 5. Verify indexes with `--strict-explain`

Run `slabs check --no-docs --strict-explain` to confirm SQLite uses indexes for every query in `wishlists/`:

```bash
slabs fmt
slabs check --no-docs --strict-explain
```

Next, finish the series with [Product reviews](product-reviews.md) to add Markdown reviews, transactional background jobs, and live SSE updates.
