# Write an atomic transaction with a background job

Use this guide when an HTTP endpoint must update one or more domain tables and also schedule asynchronous work (sending email, computing aggregates, or calling external APIs) so that either both commit or both roll back.

## Open a `BEGIN IMMEDIATE` transaction

Call `ctx.db.begin().await?` at the start of the write section. In Slabs, `begin()` opens a `BEGIN IMMEDIATE` transaction on the dedicated single-connection SQLite writer pool. Pass `&mut *tx` to `sqlx::query` and `&mut tx` to `ctx.jobs.enqueue_in_tx`.

```rust
// slabs/orders/place_order.rs
use axum::{extract::State, http::StatusCode, Json};
use axum_extra::extract::CookieJar;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::post("/api/orders", handle)
        .name("orders.place_order")
        .summary("Create an order and enqueue a confirmation email atomically")
}

#[derive(Debug, Deserialize)]
pub struct Input {
    pub sku: String,
    pub quantity: i64,
}

#[derive(Debug, Serialize)]
pub struct Output {
    pub order_id: String,
}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    Json(input): Json<Input>,
) -> SlabResult<(StatusCode, Json<Output>)> {
    let session = ctx.auth.require_session(&jar).await?;
    if input.quantity <= 0 {
        return Err(SlabError::validation("quantity", "must be greater than zero"));
    }

    let order_id = id::new("ord");
    let now = Utc::now().to_rfc3339();

    let mut tx = ctx.db.begin().await?;

    sqlx::query(
        "INSERT INTO orders (id, user_id, sku, quantity, created_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&order_id)
    .bind(&session.user_id)
    .bind(input.sku.trim())
    .bind(input.quantity)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    ctx.jobs
        .enqueue_in_tx(
            &mut tx,
            "send_order_receipt",
            json!({ "order_id": order_id, "user_id": session.user_id }),
        )
        .await?;

    tx.commit().await?;

    Ok((StatusCode::CREATED, Json(Output { order_id })))
}
```

If any query fails before `tx.commit().await?`, SQLite rolls back both the `orders` insert and the `slabs_jobs` insert.

## Customize queue name, retries, or delay

Use `enqueue_with_options_in_tx` when a job needs a non-default queue, a custom `max_attempts`, or a delay in seconds:

```rust
ctx.jobs
    .enqueue_with_options_in_tx(
        &mut tx,
        "send_order_receipt",
        "mail",
        json!({ "order_id": order_id }),
        8,   // max_attempts (default is 5)
        30,  // delay_seconds before eligible to run
    )
    .await?;
```

Failed jobs retry with exponential backoff (`2^attempts` seconds, capped at 1024 seconds). Once `attempts >= max_attempts`, the worker sets the job `status` to `"dead"`.

## Dispatch webhooks in the same transaction

If your app notifies external webhook subscribers, call `ctx.webhooks.dispatch_in_tx` before committing:

```rust
ctx.webhooks
    .dispatch_in_tx(
        &mut tx,
        &account_id,
        "order.placed",
        &json!({ "order_id": order_id }),
    )
    .await?;
```

`dispatch_in_tx` inserts signed rows into `slabs_webhook_deliveries` and enqueues `"slabs.deliver_webhook"` jobs on the `"webhooks"` queue inside the same transaction.

## Write the matching background job

Create `jobs/send_order_receipt.rs`. `slabs-build` discovers every `.rs` file in `jobs/` automatically and registers it with `JobRegistry`.

```rust
// jobs/send_order_receipt.rs
use serde_json::Value;
use slabs::prelude::*;

pub fn job() -> JobDef {
    JobDef::new("send_order_receipt", run)
        .queue("default")
        .max_attempts(5)
        .summary("Send an order receipt email")
}

async fn run(ctx: AppCtx, payload: Value) -> SlabResult<()> {
    let order_id = payload
        .get("order_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| SlabError::bad_request("missing order_id"))?;
    let user_id = payload
        .get("user_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| SlabError::bad_request("missing user_id"))?;

    let (email,): (String,) = sqlx::query_as("SELECT email FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_one(ctx.db.reader())
        .await?;

    ctx.mail
        .send(Email {
            from: String::new(),
            to: email,
            subject: format!("Order {order_id} confirmed"),
            text_body: format!("Your order {order_id} is confirmed."),
            html_body: None,
        })
        .await?;

    Ok(())
}
```

Never call `ctx.mail.send(...)` directly inside a database transaction. `Mailer::send` performs network I/O when Resend or SMTP is configured and writes to `slabs_mail_outbox` outside your transaction. Always enqueue a job inside `tx` and send email from the job handler.

## Attach a recurring schedule

To enqueue a job on a fixed interval while the server runs, attach `ScheduleDef::every` in `src/lib.rs`:

```rust
use serde_json::json;
use slabs::{ScheduleDef, SlabsApp};
use std::time::Duration;

let app = SlabsApp::boot(config, &MIGRATOR, collect_slabs(), collect_jobs()).await?;
let app = app.with_schedules(vec![
    ScheduleDef::every(Duration::from_secs(3600), "cleanup_expired", json!({})),
]);
```

## Drain jobs synchronously in tests

In your co-located `#[tokio::test]`, call `app.drain_jobs().await` to execute every ready queued job immediately, or `app.run_job_now("job_name", payload).await` to invoke one handler directly:

```rust
let processed = app.drain_jobs().await;
assert_eq!(processed, 1);

let emails = app.sent_emails().await;
assert_eq!(emails.len(), 1);
assert!(emails[0].subject.contains("confirmed"));
```
