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

Create `slabs/wishlists/create_wishlist.rs`. Parse the form body with `SlabForm`, generate an unguessable `share_token` using `id::new("shr")`, stamp `created_at` with `ctx.clock.now_rfc3339()`, and bind `session.user_id` directly from the verified session:

```rust
use axum::{extract::State, http::StatusCode, Json};
use axum_extra::extract::CookieJar;
use serde::{Deserialize, Serialize};
use slabs::prelude::*;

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
    SlabForm(input): SlabForm<Input>,
) -> SlabResult<(StatusCode, Json<Output>)> {
    let session = ctx.auth.require_session(&jar).await?;
    let name = input.name.trim().to_string();
    if name.is_empty() || name.len() > 100 {
        return Err(SlabError::validation(
            "name",
            "Wishlist name must be 1 to 100 characters",
        ));
    }

    let wishlist_id = id::new("wls");
    let share_token = id::new("shr");
    let now = ctx.clock.now_rfc3339();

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
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct CreatedWishlist {
        id: String,
        share_token: String,
    }

    #[tokio::test]
    async fn creates_user_owned_wishlist_and_rejects_anonymous() {
        let app = crate::test_app().await;

        app.post_form("/wishlists", "name=Birthday")
            .await
            .assert_unauthorized();

        let sign_up = app
            .post_form(
                "/sign-up",
                "email=alice%40example.com&display_name=Alice&password=correct-horse-battery",
            )
            .await;
        sign_up.assert_created();
        let cookie = sign_up.session_cookie().expect("session cookie");

        let created = app
            .post_form_with_cookie("/wishlists", &cookie, "name=Birthday&is_public=true")
            .await;
        created.assert_created();

        let body: CreatedWishlist = created.json();
        assert!(body.id.starts_with("wls_"));
        assert!(body.share_token.starts_with("shr_"));
    }
}
```

## 3. Toggle items with ownership scoping and HTMX

Create `slabs/wishlists/toggle_item.rs`. Inside the transaction, verify both that `wishlists.user_id = session.user_id` (so one user cannot mutate another user's wishlist) and that the product exists before inserting into `wishlist_items`, then render the toggle button using `crate::routes::wishlists::toggle_item(&wishlist_id, &product_id)`:

```rust
use axum::{
    extract::{Path, State},
    http::StatusCode,
};
use axum_extra::extract::CookieJar;
use slabs::prelude::*;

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

    let owned: Option<(String,)> =
        sqlx::query_as("SELECT id FROM wishlists WHERE id = ? AND user_id = ?")
            .bind(&wishlist_id)
            .bind(&session.user_id)
            .fetch_optional(&mut *tx)
            .await?;

    if owned.is_none() {
        return Err(SlabError::not_found("wishlist not found"));
    }

    let deleted =
        sqlx::query("DELETE FROM wishlist_items WHERE wishlist_id = ? AND product_id = ?")
            .bind(&wishlist_id)
            .bind(&product_id)
            .execute(&mut *tx)
            .await?;

    let saved = if deleted.rows_affected() > 0 {
        false
    } else {
        let product_exists: Option<(String,)> =
            sqlx::query_as("SELECT id FROM products WHERE id = ?")
                .bind(&product_id)
                .fetch_optional(&mut *tx)
                .await?;
        if product_exists.is_none() {
            return Err(SlabError::not_found("product not found"));
        }

        let now = ctx.clock.now_rfc3339();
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

    let label = if saved {
        "Saved in wishlist"
    } else {
        "Save to wishlist"
    };
    Ok((
        StatusCode::OK,
        maud! {
            button
                hx-post=(crate::routes::wishlists::toggle_item(&wishlist_id, &product_id))
                hx-swap="outerHTML"
                class="btn w-full sm:w-auto" {
                (label)
            }
        },
    ))
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct CreatedWishlist {
        id: String,
    }

    #[tokio::test]
    async fn toggles_owned_items_and_blocks_other_users() {
        let app = crate::test_app().await;

        app.post_empty_with_cookie("/wishlists/wls_1/items/prd_1", "")
            .await
            .assert_unauthorized();

        let alice_res = app
            .post_form(
                "/sign-up",
                "email=alice%40example.com&display_name=Alice&password=correct-horse-battery",
            )
            .await;
        alice_res.assert_created();
        let alice = alice_res.session_cookie().expect("alice cookie");

        let bob_res = app
            .post_form(
                "/sign-up",
                "email=bob%40example.com&display_name=Bob&password=another-strong-password",
            )
            .await;
        bob_res.assert_created();
        let bob = bob_res.session_cookie().expect("bob cookie");

        sqlx::query(
            "INSERT INTO products (id, name, description, price_cents, inventory_count, created_at, updated_at)
             VALUES ('prd_kettle', 'Kettle', '', 4200, 5, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(app.ctx.db.writer())
        .await
        .expect("seed product");

        let wl_res = app
            .post_form_with_cookie("/wishlists", &alice, "name=Camp+Gear")
            .await;
        wl_res.assert_created();
        let wl: CreatedWishlist = wl_res.json();

        let path = format!("/wishlists/{}/items/prd_kettle", wl.id);
        app.post_empty_with_cookie(&path, &bob)
            .await
            .assert_not_found();

        app.post_empty_with_cookie(&path, &alice)
            .await
            .assert_ok()
            .assert_contains("Saved in wishlist");

        app.post_empty_with_cookie(&path, &alice)
            .await
            .assert_ok()
            .assert_contains("Save to wishlist");
    }
}
```

Because the query scopes by `user_id`, `[security]` produces zero `possible-idor` warnings.

## 4. Share a public wishlist by token

Create `slabs/wishlists/show_shared.rs` marked `.public()`. Query only wishlists where `share_token = ? AND is_public = 1` so private wishlists return `404 Not Found`, render the page with `html::Page` forwarding `ctx.config.default_theme`, and link each product with `crate::routes::products::show_product(&item.id)`:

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

async fn handle(State(ctx): State<AppCtx>, Path(share_token): Path<String>) -> SlabResult<Markup> {
    let wishlist: SharedWishlist =
        sqlx::query_as("SELECT id, name FROM wishlists WHERE share_token = ? AND is_public = 1")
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

    Ok(html::Page::new(
        &wishlist.name,
        maud! {
            main class="mx-auto w-full max-w-2xl px-4 sm:px-6 py-6 sm:py-10 space-y-4" {
                h1 class="text-2xl font-bold" { (wishlist.name) }
                ul class="space-y-2" {
                    @for item in &items {
                        li class="card p-3 flex flex-wrap items-center justify-between gap-2" {
                            a href=(crate::routes::products::show_product(&item.id)) class="font-medium hover:underline" { (item.name) }
                            span { (format!("${:.2}", item.price_cents as f64 / 100.0)) }
                        }
                    }
                }
            }
        },
    )
    .theme(ctx.config.default_theme)
    .stylesheets(&ctx.assets.stylesheet_urls())
    .scripts(&ctx.assets.behavior_urls())
    .render())
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct CreatedWishlist {
        id: String,
        share_token: String,
    }

    #[tokio::test]
    async fn serves_public_wishlist_and_hides_private_or_unknown_tokens() {
        let app = crate::test_app().await;
        app.get("/shared/wishlists/shr_unknown")
            .await
            .assert_not_found();

        let sign_up = app
            .post_form(
                "/sign-up",
                "email=nora%40example.com&display_name=Nora&password=correct-horse-battery",
            )
            .await;
        sign_up.assert_created();
        let cookie = sign_up.session_cookie().expect("session cookie");

        sqlx::query(
            "INSERT INTO products (id, name, description, price_cents, inventory_count, created_at, updated_at)
             VALUES ('prd_pan', 'Cast Iron Pan', '', 6500, 4, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(app.ctx.db.writer())
        .await
        .expect("seed product");

        let private_res = app
            .post_form_with_cookie("/wishlists", &cookie, "name=Private+List")
            .await;
        private_res.assert_created();
        let private_wl: CreatedWishlist = private_res.json();

        app.get(&format!("/shared/wishlists/{}", private_wl.share_token))
            .await
            .assert_not_found();

        let public_res = app
            .post_form_with_cookie("/wishlists", &cookie, "name=Kitchen+Gifts&is_public=true")
            .await;
        public_res.assert_created();
        let public_wl: CreatedWishlist = public_res.json();

        app.post_empty_with_cookie(
            &format!("/wishlists/{}/items/prd_pan", public_wl.id),
            &cookie,
        )
        .await
        .assert_ok();

        app.get(&format!("/shared/wishlists/{}", public_wl.share_token))
            .await
            .assert_ok()
            .assert_contains("Kitchen Gifts")
            .assert_contains("Cast Iron Pan");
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
