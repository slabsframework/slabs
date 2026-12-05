# Product reviews

Finish the `store` application by adding customer product reviews rendered safely from Markdown, an atomic background job that notifies store admins, live Server-Sent Events (SSE) updates when new reviews arrive, and ephemeral sandbox verification.

## 1. Add the `reviews` migration and FTS5 index

Generate a new UTC-timestamped migration:

```bash
slabs new migration create_reviews
```

Define the `reviews` table (one review per user per product, rating 1 to 5), an index for product detail queries, and an FTS5 virtual table for review search:

```sql
CREATE TABLE IF NOT EXISTS reviews (
    id TEXT PRIMARY KEY NOT NULL,
    product_id TEXT NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    rating INTEGER NOT NULL CHECK (rating BETWEEN 1 AND 5),
    body_md TEXT NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE (product_id, user_id)
);

CREATE INDEX IF NOT EXISTS idx_reviews_product_created
    ON reviews (product_id, created_at DESC, id DESC);

CREATE VIRTUAL TABLE IF NOT EXISTS reviews_fts
    USING fts5(review_id UNINDEXED, body_md, tokenize='porter unicode61');
```

Apply the migration and refresh `schema.sql`:

```bash
DATABASE_URL="sqlite://store.db?mode=rwc" slabs db migrate
```

## 2. Create the background notification job

Generate a background job file without touching `src/lib.rs`:

```bash
slabs new job notify_new_review
```

Implement `jobs/notify_new_review.rs` to send a summary email through `ctx.mail`:

```rust
use serde::Deserialize;
use serde_json::Value;
use slabs::prelude::*;

pub fn job() -> JobDef {
    JobDef::new("notify_new_review", run)
        .summary("Notify the store owner when a customer posts a review")
}

#[derive(Debug, Deserialize)]
struct Payload {
    product_id: String,
    rating: i64,
    reviewer_id: String,
}

async fn run(ctx: AppCtx, raw: Value) -> SlabResult<()> {
    let payload: Payload = serde_json::from_value(raw)
        .map_err(|e| SlabError::bad_request(format!("invalid job payload: {e}")))?;

    let product: Option<(String,)> = sqlx::query_as("SELECT name FROM products WHERE id = ?")
        .bind(&payload.product_id)
        .fetch_optional(ctx.db.reader())
        .await?;

    if let Some((product_name,)) = product {
        ctx.mail
            .send(Email {
                from: String::new(),
                to: "owner@example.com".into(),
                subject: format!("New {}-star review on {product_name}", payload.rating),
                text_body: format!(
                    "User {} left a {}-star review on {product_name}.",
                    payload.reviewer_id, payload.rating
                ),
                html_body: None,
            })
            .await?;
    }

    Ok(())
}
```

## 3. Submit reviews atomically with safe Markdown and SSE

Create `slabs/reviews/create_review.rs`. Parse the form body with `SlabForm`, stamp `created_at` with `ctx.clock.now_rfc3339()`, and inside one `BEGIN IMMEDIATE` transaction verify the product exists, reject a duplicate review from the same user with `409 Conflict`, insert the review, index it into `reviews_fts`, and enqueue `notify_new_review` with `ctx.jobs.enqueue_in_tx(&mut tx, ...)`. After commit, render the sanitized Markdown HTML with `html::render_markdown` and publish the fragment on `ctx.realtime`:

```rust
use axum::{
    extract::{Path, State},
    http::StatusCode,
};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use serde_json::json;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::post("/products/{product_id}/reviews", handle)
        .name("reviews.create_review")
        .summary("Create a product review, enqueue notification, and broadcast over SSE")
}

#[derive(Debug, Deserialize)]
pub struct Input {
    pub rating: i64,
    pub body_md: String,
}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    Path(product_id): Path<String>,
    SlabForm(input): SlabForm<Input>,
) -> SlabResult<(StatusCode, Markup)> {
    let session = ctx.auth.require_session(&jar).await?;
    ctx.rate_limit
        .check(&format!("review:{}", session.user_id), 10, 300)?;

    let body_md = input.body_md.trim().to_string();
    if !(1..=5).contains(&input.rating) {
        return Err(SlabError::validation(
            "rating",
            "Rating must be between 1 and 5",
        ));
    }
    if body_md.is_empty() || body_md.len() > 2000 {
        return Err(SlabError::validation(
            "body_md",
            "Review must be 1 to 2000 characters",
        ));
    }

    let review_id = id::new("rev");
    let now = ctx.clock.now_rfc3339();

    let mut tx = ctx.db.begin().await?;
    let product_exists: Option<(String,)> = sqlx::query_as("SELECT id FROM products WHERE id = ?")
        .bind(&product_id)
        .fetch_optional(&mut *tx)
        .await?;
    if product_exists.is_none() {
        return Err(SlabError::not_found("product not found"));
    }

    let duplicate: Option<(String,)> =
        sqlx::query_as("SELECT id FROM reviews WHERE product_id = ? AND user_id = ?")
            .bind(&product_id)
            .bind(&session.user_id)
            .fetch_optional(&mut *tx)
            .await?;
    if duplicate.is_some() {
        return Err(SlabError::conflict(
            "you have already reviewed this product",
        ));
    }

    sqlx::query(
        "INSERT INTO reviews (id, product_id, user_id, rating, body_md, created_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&review_id)
    .bind(&product_id)
    .bind(&session.user_id)
    .bind(input.rating)
    .bind(&body_md)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    sqlx::query("INSERT INTO reviews_fts (review_id, body_md) VALUES (?, ?)")
        .bind(&review_id)
        .bind(&body_md)
        .execute(&mut *tx)
        .await?;

    ctx.jobs
        .enqueue_in_tx(
            &mut tx,
            "notify_new_review",
            json!({
                "product_id": product_id,
                "rating": input.rating,
                "reviewer_id": session.user_id,
            }),
        )
        .await?;

    tx.commit().await?;

    let rendered_body = html::render_markdown(&body_md);
    let fragment = maud! {
        article id=(format!("review-{review_id}")) class="card p-4 space-y-2" {
            div class="text-sm font-semibold" { (format!("{} / 5 stars", input.rating)) }
            div class="prose text-sm" { (rendered_body) }
        }
    };

    ctx.realtime.publish_html(
        &format!("product:{product_id}:reviews"),
        "review",
        fragment.clone().into_string(),
    );

    Ok((StatusCode::CREATED, fragment))
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    #[tokio::test]
    async fn sanitizes_markdown_indexes_fts_enqueues_mail_and_blocks_duplicates() {
        let app = crate::test_app().await;

        app.post_form("/products/prd_1/reviews", "rating=5&body_md=Great+mug.")
            .await
            .assert_unauthorized();

        let sign_up = app
            .post_form(
                "/sign-up",
                "email=sam%40example.com&display_name=Sam&password=correct-horse-battery",
            )
            .await;
        sign_up.assert_created();
        let cookie = sign_up.session_cookie().expect("session cookie");

        sqlx::query(
            "INSERT INTO products (id, name, description, price_cents, inventory_count, created_at, updated_at)
             VALUES ('prd_mug', 'Cast Iron Mug', '', 2400, 8, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(app.ctx.db.writer())
        .await
        .expect("seed product");

        let created = app
            .post_form_with_cookie(
                "/products/prd_mug/reviews",
                &cookie,
                "rating=5&body_md=**Sturdy**+mug+%3Cscript%3Ealert(1)%3C%2Fscript%3E",
            )
            .await;
        created.assert_created();
        let html = created.text();
        assert!(html.contains("<strong>Sturdy</strong>"));
        assert!(!html.contains("<script>"));

        app.post_form_with_cookie(
            "/products/prd_mug/reviews",
            &cookie,
            "rating=4&body_md=Duplicate",
        )
        .await
        .assert_status(StatusCode::CONFLICT);

        let fts_hits: Vec<(String,)> =
            sqlx::query_as("SELECT review_id FROM reviews_fts WHERE reviews_fts MATCH ?")
                .bind(slabs::db::fts5_query("sturdy").expect("fts query"))
                .fetch_all(app.ctx.db.reader())
                .await
                .expect("query reviews_fts");
        assert_eq!(fts_hits.len(), 1);

        let drained = app.drain_jobs().await;
        assert_eq!(drained, 1);

        let emails = app.sent_emails().await;
        assert_eq!(emails.len(), 1);
        assert!(emails[0]
            .subject
            .contains("New 5-star review on Cast Iron Mug"));
    }
}
```

## 4. Stream new reviews live with SSE

Create `slabs/reviews/stream_reviews.rs` marked `.public()` so shoppers viewing a product page receive new reviews live via HTMX's built-in `hx-ext="sse"`:

```rust
use axum::extract::{Path, State};
use axum::response::IntoResponse;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::get("/products/{product_id}/reviews/stream", handle)
        .name("reviews.stream_reviews")
        .summary("Stream new product reviews over Server-Sent Events")
        .public()
}

async fn handle(State(ctx): State<AppCtx>, Path(product_id): Path<String>) -> impl IntoResponse {
    ctx.realtime
        .sse_stream(&format!("product:{product_id}:reviews"))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn exposes_sse_route() {
        let app = crate::test_app().await;
        let res = app.get("/_slabs/manifest").await;
        res.assert_ok();
        let meta: slabs::AppManifest = res.json();
        assert!(meta
            .routes
            .iter()
            .any(|r| r.name == "reviews.stream_reviews"));
    }
}
```

Update `slabs/products/show_product.rs` to load existing reviews via the `idx_reviews_product_created` index, render each review with `html::render_markdown`, wire the catalog link, review form (`hx-post`), and SSE stream (`sse-connect`) using compile-time typed `crate::routes::...` helpers, and render the page with `html::Page`:

```rust
use axum::extract::{Path, State};
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::get("/products/{product_id}", handle)
        .name("products.show_product")
        .summary("Render a single product detail page with live reviews")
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

#[derive(sqlx::FromRow)]
struct ReviewRow {
    id: String,
    rating: i64,
    body_md: String,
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

    let reviews: Vec<ReviewRow> = sqlx::query_as(
        "SELECT id, rating, body_md
         FROM reviews
         WHERE product_id = ?
         ORDER BY created_at DESC, id DESC
         LIMIT 50",
    )
    .bind(&product.id)
    .fetch_all(ctx.db.reader())
    .await?;

    Ok(html::Page::new(
        &product.name,
        maud! {
            main class="mx-auto w-full max-w-2xl px-4 sm:px-6 py-6 sm:py-10 space-y-6" {
                a href=(crate::routes::products::list_products()) class="text-sm text-muted-foreground hover:underline" { "Back to catalog" }
                h1 class="text-2xl sm:text-3xl font-bold" { (product.name) }
                p class="text-lg font-medium" { (format!("${:.2}", product.price_cents as f64 / 100.0)) }
                p class="text-muted-foreground" { (product.description) }
                p class="text-sm" { (format!("Inventory: {}", product.inventory_count)) }
                div id=(format!("product-actions-{}", product.id)) {}

                section class="space-y-4 pt-4 border-t" {
                    h2 class="text-xl font-semibold" { "Customer reviews" }

                    form hx-post=(crate::routes::reviews::create_review(&product.id))
                         hx-swap="none"
                         "hx-on::after-request"="this.reset()"
                         class="card p-4 space-y-3" {
                        input type="number" name="rating" min="1" max="5" value="5" required class="input w-24";
                        textarea name="body_md" rows="3" placeholder="Write a review in Markdown..." required class="textarea w-full" {}
                        button type="submit" class="btn w-full sm:w-auto" { "Post review" }
                    }

                    div id=(format!("reviews-list-{}", product.id))
                        hx-ext="sse"
                        sse-connect=(crate::routes::reviews::stream_reviews(&product.id))
                        sse-swap="review"
                        hx-swap="afterbegin"
                        class="space-y-3" {
                        @for review in &reviews {
                            article id=(format!("review-{}", review.id)) class="card p-4 space-y-2" {
                                div class="text-sm font-semibold" { (format!("{} / 5 stars", review.rating)) }
                                div class="prose text-sm" { (html::render_markdown(&review.body_md)) }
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
    async fn renders_product_reviews_and_sse_stream_attributes() {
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
            .assert_contains("/products/prd_1/reviews/stream");
    }
}
```

## 5. Run final checks and test in an ephemeral sandbox

Run the complete local verification suite and boot an isolated throwaway sandbox seeded from `seeds.sql`:

```bash
slabs fmt
slabs doctor
slabs check --no-docs --strict-explain
slabs dev --ephemeral
```

When you are ready to deploy your Store binary with SQLite and Litestream backups, run `slabs deploy init --target kamal` (or `--target fly` / `--target vps`) and follow [Deployment](../getting-started/deployment.md).
