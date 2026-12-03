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

    let product: Option<(String,)> =
        sqlx::query_as("SELECT name FROM products WHERE id = ?")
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

Create `slabs/reviews/create_review.rs`. Inside one `BEGIN IMMEDIATE` transaction, insert the review, index it into `reviews_fts`, and enqueue `notify_new_review` with `ctx.jobs.enqueue_in_tx(&mut tx, ...)`. After commit, render the sanitized Markdown HTML with `html::render_markdown` and publish the fragment on `ctx.realtime`:

```rust
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Form,
};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use serde_json::json;
use slabs::prelude::*;
use sqlx::types::chrono::Utc;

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
    Form(input): Form<Input>,
) -> SlabResult<(StatusCode, Markup)> {
    let session = ctx.auth.require_session(&jar).await?;
    ctx.rate_limit.check(&format!("review:{}", session.user_id), 10, 300)?;

    let body_md = input.body_md.trim().to_string();
    if !(1..=5).contains(&input.rating) {
        return Err(SlabError::validation("rating", "Rating must be between 1 and 5"));
    }
    if body_md.is_empty() || body_md.len() > 2000 {
        return Err(SlabError::validation("body_md", "Review must be 1 to 2000 characters"));
    }

    let review_id = id::new("rev");
    let now = Utc::now().to_rfc3339();

    let mut tx = ctx.db.begin().await?;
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
    #[tokio::test]
    async fn requires_authentication_to_post_review() {
        let app = crate::test_app().await;
        app.post_form_with_cookie(
            "/products/prd_1/reviews",
            "",
            "rating=5&body_md=Great+mug.",
        )
        .await
        .assert_unauthorized();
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

In `slabs/products/show_product.rs`, connect the reviews list with `hx-ext="sse"`, `sse-connect=(format!("/products/{}/reviews/stream", product.id))`, `sse-swap="review"`, and `hx-swap="afterbegin"`.

## 5. Run final checks and test in an ephemeral sandbox

Run the complete local verification suite and boot an isolated throwaway sandbox seeded from `seeds.sql`:

```bash
slabs fmt
slabs doctor
slabs check --no-docs --strict-explain
slabs dev --ephemeral
```

When you are ready to deploy your Store binary with SQLite and Litestream backups, run `slabs deploy init --target kamal` (or `--target fly` / `--target vps`) and follow [Deployment](../getting-started/deployment.md).
