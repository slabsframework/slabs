# Create a store

Build a working storefront application in Rust and SQLite. In this first tutorial, you generate a standalone Slabs project, define a `products` table with a UTC-timestamped migration, add self-contained CRUD slabs with Maud and HTMX, and verify everything with `slabs check`.

The next three tutorials extend this same `store` repository by adding new slab, job, and migration files without modifying `src/lib.rs` or a central router.

## 1. Generate the application

Install `slabs-cli` if you have not already, then create the `store` project and check your local environment:

```bash
cargo install slabs-cli
slabs new app store
cd store
slabs doctor
```

`slabs new app` creates `Cargo.toml`, `build.rs` (compile-time discovery), `src/lib.rs`, `src/main.rs`, `migrations/`, `schema.sql`, `assets/input.css`, `.agents/skills/`, and a `Dockerfile`.

## 2. Add the `products` migration

Generate a UTC-timestamped SQL migration file so parallel edits never collide on sequence numbers:

```bash
slabs new migration create_products
```

Open the new file in `migrations/<YYYYMMDDHHMMSS>_create_products.sql` and define the `products` table with an index for storefront ordering:

```sql
CREATE TABLE IF NOT EXISTS products (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    price_cents INTEGER NOT NULL CHECK (price_cents >= 0),
    inventory_count INTEGER NOT NULL DEFAULT 0 CHECK (inventory_count >= 0),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_products_created_at
    ON products (created_at DESC, id DESC);
```

Apply the migration locally and refresh the domain-only `schema.sql` snapshot:

```bash
DATABASE_URL="sqlite://store.db?mode=rwc" slabs db migrate
```

## 3. List and view products

Create `slabs/products/list_products.rs`. Because anyone can browse the storefront catalog, mark `SlabDef` with `.public()`. Run the `SELECT` against `ctx.db.reader()` so reads run concurrently on the 16-connection SQLite WAL reader pool, and render the page with `html::Page` forwarding `ctx.config.default_theme`:

```rust
use axum::extract::State;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::get("/products", handle)
        .name("products.list_products")
        .summary("Render the public product catalog")
        .public()
}

#[derive(sqlx::FromRow)]
struct ProductRow {
    id: String,
    name: String,
    price_cents: i64,
    inventory_count: i64,
}

async fn handle(State(ctx): State<AppCtx>) -> SlabResult<Markup> {
    let products: Vec<ProductRow> = sqlx::query_as(
        "SELECT id, name, price_cents, inventory_count
         FROM products
         ORDER BY created_at DESC, id DESC
         LIMIT 50",
    )
    .fetch_all(ctx.db.reader())
    .await?;

    Ok(html::Page::new(
        "Store",
        maud! {
            main class="mx-auto w-full max-w-3xl px-4 sm:px-6 py-6 sm:py-10 space-y-6" {
                div class="flex flex-wrap items-center justify-between gap-2" {
                    h1 class="text-2xl font-bold" { "Store" }
                }

                form hx-post="/products"
                     hx-target="#products-list"
                     hx-swap="afterbegin"
                     "hx-on::after-request"="this.reset()"
                     class="card p-4 grid grid-cols-1 gap-3 sm:grid-cols-4" {
                    input type="text" name="name" placeholder="Product name" required class="input w-full sm:col-span-2";
                    input type="number" name="price_cents" placeholder="Price (cents)" min="0" required class="input w-full";
                    button type="submit" class="btn w-full sm:w-auto" { "Add product" }
                }

                section id="products-list" class="grid gap-3" {
                    @for p in &products {
                        article id=(format!("product-{}", p.id)) class="card p-4 flex flex-wrap items-center justify-between gap-2" {
                            a href=(format!("/products/{}", p.id)) class="font-semibold hover:underline" { (p.name) }
                            span class="text-sm text-muted-foreground" {
                                (format!("${:.2} ({} in stock)", p.price_cents as f64 / 100.0, p.inventory_count))
                            }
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
    #[tokio::test]
    async fn renders_empty_catalog() {
        let app = crate::test_app().await;
        app.get("/products")
            .await
            .assert_ok()
            .assert_contains("Store");
    }
}
```

Next, create `slabs/products/show_product.rs` using Axum 0.8 `{product_id}` path syntax and the compile-time typed reverse route `crate::routes::products::list_products()` for the catalog link:

```rust
use axum::extract::{Path, State};
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::get("/products/{product_id}", handle)
        .name("products.show_product")
        .summary("Render a single product detail page")
        .public()
}

#[derive(sqlx::FromRow)]
struct ProductDetail {
    id: String,
    name: String,
    description: String,
    price_cents: i64,
    inventory_count: i64,
}

async fn handle(State(ctx): State<AppCtx>, Path(product_id): Path<String>) -> SlabResult<Markup> {
    let product: ProductDetail = sqlx::query_as(
        "SELECT id, name, description, price_cents, inventory_count
         FROM products
         WHERE id = ?",
    )
    .bind(&product_id)
    .fetch_optional(ctx.db.reader())
    .await?
    .ok_or_else(|| SlabError::not_found("product not found"))?;

    Ok(html::Page::new(
        &product.name,
        maud! {
            main class="mx-auto w-full max-w-2xl px-4 sm:px-6 py-6 sm:py-10 space-y-4" {
                a href=(crate::routes::products::list_products()) class="text-sm text-muted-foreground hover:underline" { "Back to catalog" }
                h1 class="text-2xl sm:text-3xl font-bold" { (product.name) }
                p class="text-lg font-medium" { (format!("${:.2}", product.price_cents as f64 / 100.0)) }
                p class="text-muted-foreground" { (product.description) }
                p class="text-sm" { (format!("Inventory: {}", product.inventory_count)) }
                div id=(format!("product-actions-{}", product.id)) {}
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
    #[tokio::test]
    async fn shows_existing_product_and_returns_not_found_for_missing() {
        let app = crate::test_app().await;
        app.get("/products/prd_missing").await.assert_not_found();

        sqlx::query(
            "INSERT INTO products (id, name, description, price_cents, inventory_count, created_at, updated_at)
             VALUES ('prd_1', 'Enamel Kettle', 'Heavy-gauge steel', 4800, 12, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(app.ctx.db.writer())
        .await
        .expect("seed product");

        app.get("/products/prd_1")
            .await
            .assert_ok()
            .assert_contains("Enamel Kettle")
            .assert_contains("$48.00");
    }
}
```

## 4. Create, update, and delete products

Create `slabs/products/create_product.rs`. Parse the form body with `SlabForm`, validate fields with `Validate`, generate a prefixed ULID (`id::new("prd")`) and timestamp (`ctx.clock.now_rfc3339()`), insert inside `ctx.db.begin().await?`, and return an HTML fragment linking to `crate::routes::products::show_product(&product_id)`. (In Tutorial 2, you replace `.public()` with `ctx.auth.require_admin(&jar).await?`.)

```rust
use axum::{extract::State, http::StatusCode};
use serde::Deserialize;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::post("/products", handle)
        .name("products.create_product")
        .summary("Create a product and return its catalog card")
        .public()
}

#[derive(Debug, Deserialize)]
pub struct Input {
    pub name: String,
    pub price_cents: i64,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub inventory_count: i64,
}

async fn handle(
    State(ctx): State<AppCtx>,
    SlabForm(input): SlabForm<Input>,
) -> SlabResult<(StatusCode, Markup)> {
    let name = input.name.trim().to_string();
    let description = input.description.trim().to_string();

    let mut v = Validate::new();
    v.required("name", &name);
    v.max_len("name", &name, 140);
    v.check(
        "price_cents",
        input.price_cents >= 0,
        "Price must be non-negative",
    );
    v.check(
        "inventory_count",
        input.inventory_count >= 0,
        "Inventory must be non-negative",
    );
    v.finish()?;

    let product_id = id::new("prd");
    let now = ctx.clock.now_rfc3339();

    let mut tx = ctx.db.begin().await?;
    sqlx::query(
        "INSERT INTO products (id, name, description, price_cents, inventory_count, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&product_id)
    .bind(&name)
    .bind(&description)
    .bind(input.price_cents)
    .bind(input.inventory_count)
    .bind(&now)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let card = maud! {
        article id=(format!("product-{product_id}")) class="card p-4 flex flex-wrap items-center justify-between gap-2" {
            a href=(crate::routes::products::show_product(&product_id)) class="font-semibold hover:underline" { (name) }
            span class="text-sm text-muted-foreground" {
                (format!("${:.2} ({} in stock)", input.price_cents as f64 / 100.0, input.inventory_count))
            }
        }
    };

    Ok((StatusCode::CREATED, card))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn creates_product_and_rejects_blank_name() {
        let app = crate::test_app().await;

        app.post_form("/products", "name=%20%20%20&price_cents=1500")
            .await
            .assert_unprocessable();

        app.post_form("/products", "name=Cast+Iron+Mug&price_cents=2400")
            .await
            .assert_created()
            .assert_contains("Cast Iron Mug");

        app.get("/products")
            .await
            .assert_ok()
            .assert_contains("Cast Iron Mug");
    }
}
```

Next, create `slabs/products/update_product.rs` to parse JSON with `SlabJson`, stamp `updated_at` with `ctx.clock.now_rfc3339()`, update the product inside a transaction, and return `404 Not Found` if `rows_affected() == 0`:

```rust
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::patch("/products/{product_id}", handle)
        .name("products.update_product")
        .summary("Update an existing product's details")
        .public()
}

#[derive(Debug, Deserialize)]
pub struct Input {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub price_cents: i64,
    pub inventory_count: i64,
}

#[derive(Debug, Serialize)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub price_cents: i64,
    pub inventory_count: i64,
}

async fn handle(
    State(ctx): State<AppCtx>,
    Path(product_id): Path<String>,
    SlabJson(input): SlabJson<Input>,
) -> SlabResult<(StatusCode, Json<Output>)> {
    let name = input.name.trim().to_string();
    let description = input.description.trim().to_string();

    let mut v = Validate::new();
    v.required("name", &name);
    v.max_len("name", &name, 140);
    v.check(
        "price_cents",
        input.price_cents >= 0,
        "Price must be non-negative",
    );
    v.check(
        "inventory_count",
        input.inventory_count >= 0,
        "Inventory must be non-negative",
    );
    v.finish()?;

    let now = ctx.clock.now_rfc3339();
    let mut tx = ctx.db.begin().await?;
    let updated = sqlx::query(
        "UPDATE products
         SET name = ?, description = ?, price_cents = ?, inventory_count = ?, updated_at = ?
         WHERE id = ?",
    )
    .bind(&name)
    .bind(&description)
    .bind(input.price_cents)
    .bind(input.inventory_count)
    .bind(&now)
    .bind(&product_id)
    .execute(&mut *tx)
    .await?;

    if updated.rows_affected() == 0 {
        return Err(SlabError::not_found("product not found"));
    }
    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(Output {
            id: product_id,
            name,
            price_cents: input.price_cents,
            inventory_count: input.inventory_count,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[tokio::test]
    async fn updates_existing_product_and_rejects_missing() {
        let app = crate::test_app().await;

        app.patch_json_with_cookie(
            "/products/prd_missing",
            "",
            &json!({ "name": "Mug", "price_cents": 1200, "inventory_count": 3 }),
        )
        .await
        .assert_not_found();

        sqlx::query(
            "INSERT INTO products (id, name, description, price_cents, inventory_count, created_at, updated_at)
             VALUES ('prd_edit', 'Old Mug', '', 1200, 3, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(app.ctx.db.writer())
        .await
        .expect("seed product");

        app.patch_json_with_cookie(
            "/products/prd_edit",
            "",
            &json!({ "name": "Stoneware Mug", "description": "Glazed", "price_cents": 1800, "inventory_count": 9 }),
        )
        .await
        .assert_ok()
        .assert_contains("Stoneware Mug");
    }
}
```

Create `slabs/products/delete_product.rs` to delete a product inside a transaction and return `204 No Content`:

```rust
use axum::{
    extract::{Path, State},
    http::StatusCode,
};
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::delete("/products/{product_id}", handle)
        .name("products.delete_product")
        .summary("Delete a product by id")
        .public()
}

async fn handle(
    State(ctx): State<AppCtx>,
    Path(product_id): Path<String>,
) -> SlabResult<StatusCode> {
    let mut tx = ctx.db.begin().await?;
    let deleted = sqlx::query("DELETE FROM products WHERE id = ?")
        .bind(&product_id)
        .execute(&mut *tx)
        .await?;

    if deleted.rows_affected() == 0 {
        return Err(SlabError::not_found("product not found"));
    }
    tx.commit().await?;

    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn deletes_existing_product_and_returns_not_found_for_missing() {
        let app = crate::test_app().await;

        app.delete_with_cookie("/products/prd_missing", "")
            .await
            .assert_not_found();

        sqlx::query(
            "INSERT INTO products (id, name, description, price_cents, inventory_count, created_at, updated_at)
             VALUES ('prd_del', 'Camp Cup', '', 900, 2, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(app.ctx.db.writer())
        .await
        .expect("seed product");

        app.delete_with_cookie("/products/prd_del", "")
            .await
            .assert_no_content();

        app.get("/products/prd_del").await.assert_not_found();
    }
}
```

## 5. Verify with `slabs check` and run locally

Format every discovered slab file, run the full static security, SQL schema, query-plan, Clippy, and test gate, and boot the dev server:

```bash
slabs fmt
slabs check --no-docs --strict-explain
slabs dev
```

Open `http://127.0.0.1:3000/products` and add a product. Next, continue to [Sign up and settings](sign-up-and-settings.md) to add users, sessions, admin guards, and profile settings.
