# Write an atomic transaction with a background job

When an endpoint updates domain tables and schedules background work (email, webhooks, or audit logs), wrap both inside one `BEGIN IMMEDIATE` transaction so they commit or roll back together.

## Open a `BEGIN IMMEDIATE` transaction

Call `ctx.db.begin().await?`, pass `&mut *tx` to `sqlx::query`, and pass `&mut tx` to `ctx.jobs.enqueue_in_tx`:

```rust
// slabs/orders/place_order.rs
use axum::{extract::State, http::StatusCode, Json};
use axum_extra::extract::CookieJar;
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
    SlabJson(input): SlabJson<Input>,
) -> SlabResult<(StatusCode, Json<Output>)> {
    let session = ctx.auth.require_session(&jar).await?;
    if input.quantity <= 0 {
        return Err(SlabError::validation("quantity", "must be greater than zero"));
    }

    let order_id = id::new("ord");
    let now = ctx.clock.now_rfc3339();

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

If anything fails before `tx.commit().await?`, SQLite rolls back both the `orders` insert and the `slabs_jobs` insert.

## Guard shared edits with an Optimistic Offline Lock

When two users edit the same record across separate HTTP requests, add `version INTEGER NOT NULL DEFAULT 1` to the table and require `WHERE id = ? AND version = ?`:

```rust
let mut tx = ctx.db.begin().await?;

let res = sqlx::query(
    "UPDATE cards
     SET title = ?, body = ?, updated_at = ?, version = version + 1
     WHERE id = ? AND version = ?",
)
.bind(input.title.trim())
.bind(&input.body)
.bind(&now)
.bind(&card_id)
.bind(input.version)
.execute(&mut *tx)
.await?;

if res.rows_affected() == 0 {
    return Err(SlabError::conflict(
        "Card was modified by another request. Reload and retry.",
    ));
}

tx.commit().await?;
```

To tell a deleted row (`404`) from a stale version (`409`), run `SELECT 1 FROM cards WHERE id = ?` on `&mut *tx` inside the `rows_affected() == 0` branch. Guard `DELETE` with `WHERE id = ? AND version = ?` as well when the record supports concurrent edits. Skip version locks on append-only tables, atomic counters (`SET count = count + 1`), and CRDT documents. For complex multi-step workflows, see [Verify stateful workflows with Stateright](workflow-verification.md).

## Queues, retries, delays, and dedicated workers

Use `enqueue_with_options_in_tx(&mut tx, job_name, queue, payload, max_attempts, delay_seconds)` for custom queues, retry caps (default `5`), or delays. Failed jobs retry with exponential backoff (`2^attempts` seconds, capped at 1024s) and move to `status = 'dead'` once exhausted.

By default, all jobs share `SLABS_JOB_CONCURRENCY` workers (default `4`). A burst of slow webhook deliveries can block urgent sign-in emails. Reserve dedicated workers per queue with `SLABS_JOB_QUEUE_WORKERS` (or `AppConfig::with_job_queue_workers`):

```bash
SLABS_JOB_CONCURRENCY=4
SLABS_JOB_QUEUE_WORKERS=alerts=1,webhooks=1
```

Here, one worker runs only `.queue("alerts")` jobs, one runs only `"webhooks"` jobs (including built-in `slabs.deliver_webhook`), and two run everything else. Dedicated workers count toward `SLABS_JOB_CONCURRENCY`, and the shared pool always keeps at least one worker.

## Write background jobs and recurring schedules

Create `jobs/send_order_receipt.rs`. `slabs-build` registers `pub fn job() -> JobDef` and optional `pub fn schedule() -> ScheduleDef` automatically:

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
        .send(
            Email {
                from: String::new(),
                to: email,
                subject: format!("Order {order_id} confirmed"),
                text_body: format!("Your order {order_id} is confirmed."),
                html_body: None,
            }
            .html_markup(
                email_layout(
                    "Order confirmed",
                    maud! {
                        h1 { "Order confirmed" }
                        p { "Your order " strong { (order_id) } " is confirmed." }
                    },
                )
                .into_string(),
            ),
        )
        .await?;

    Ok(())
}
```

Never call `ctx.mail.send(...)` inside an open SQL transaction; it performs network I/O and writes outside your transaction. Always enqueue a job inside `tx` and send from the job handler.

Add a recurring schedule in the same file by exporting `schedule()`:

```rust
pub fn schedule() -> ScheduleDef {
    ScheduleDef::every(std::time::Duration::from_secs(3600), "send_daily_digest", serde_json::json!({}))
        .skip_if_running()
}
```

`.skip_if_running()` skips a tick atomically in SQL while an earlier run with the same payload is still pending, running, or waiting to retry. You do not need a custom schedule for framework cleanup; `SlabsApp::serve` runs automatic hourly housekeeping.

In co-located tests, call `app.drain_jobs().await` to run ready jobs synchronously, `app.run_job_now("name", payload).await` to invoke one directly, and `app.sent_emails().await` to inspect sent mail.

## Outbound and inbound webhooks

Dispatch outbound webhooks inside your transaction with `ctx.webhooks.dispatch_in_tx(&mut tx, &account_id, "order.placed", &payload).await?`. It inserts HMAC-SHA256 signed rows into `slabs_webhook_deliveries` and enqueues `"slabs.deliver_webhook"` on the `"webhooks"` queue. Live HTTP delivery (`SLABS_WEBHOOKS_LIVE=true`) blocks private/loopback/metadata IPs at DNS connect time, disables redirects, enforces a 10-second timeout, and caps response reads at 2 KiB.

After `SLABS_WEBHOOK_DISABLE_AFTER_FAILURES` consecutive failed attempts (default `50`; `0` disables auto-disable), Slabs sets `active = 0` and stamps `disabled_at`. A 2xx response resets the counter. Re-enable after the receiver recovers with `ctx.webhooks.scoped(&account_id).reactivate(&webhook_id).await?`.

For inbound provider webhooks, verify raw request bytes before parsing JSON, check the timestamp window, and claim an idempotency key inside your `BEGIN IMMEDIATE` transaction:

```rust
// slabs/webhooks/receive_provider_event.rs
use axum::{body::Bytes, extract::State, http::{HeaderMap, StatusCode}};
use slabs::{prelude::*, webhooks::Webhooks};

pub fn slab() -> SlabDef {
    SlabDef::post("/webhooks/provider", handle)
        .name("webhooks.receive_provider_event")
        .summary("Verify and ingest an inbound provider webhook")
        .public()
        .skip_csrf()
}

async fn handle(
    State(ctx): State<AppCtx>,
    headers: HeaderMap,
    body: Bytes,
) -> SlabResult<StatusCode> {
    let secret = std::env::var("PROVIDER_WEBHOOK_SECRET")
        .map_err(|_| SlabError::internal("missing PROVIDER_WEBHOOK_SECRET"))?;

    let sig = headers
        .get("x-provider-signature")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| SlabError::unauthorized("missing signature"))?;

    if !Webhooks::verify_incoming_hmac_sha256(&secret, &body, sig, "sha256=") {
        return Err(SlabError::unauthorized("invalid webhook signature"));
    }

    let ts: i64 = headers
        .get("x-provider-timestamp")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| SlabError::unauthorized("missing timestamp"))?;

    if !Webhooks::verify_timestamp_window(ts, 300) {
        return Err(SlabError::unauthorized("stale webhook timestamp"));
    }

    let event: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| SlabError::bad_request("invalid JSON payload"))?;
    let event_id = event["id"]
        .as_str()
        .ok_or_else(|| SlabError::bad_request("missing event id"))?;

    let mut tx = ctx.db.begin().await?;
    let claimed = ctx
        .webhooks
        .claim_idempotency_in_tx(&mut tx, "provider", event_id)
        .await?;

    if !claimed {
        tx.commit().await?;
        return Ok(StatusCode::OK);
    }

    // Apply domain updates and enqueue jobs inside `tx`...
    tx.commit().await?;
    Ok(StatusCode::OK)
}
```

Pass `""` as the prefix when a provider sends a bare hex digest. If `tx` rolls back, `claim_idempotency_in_tx` releases the key so retries succeed cleanly.

## Transactional audit logs, validation, and cursor pagination

- **Audit logs.** Call `ctx.audit.record_in_tx(&mut tx, Some(&session.user_id), "room.archived", "room", &room_id, &json!({ ... })).await?` inside your transaction. Query history with `ctx.audit.list_for_target("room", &room_id, 50).await?` or `ctx.audit.list_recent(50).await?`.
- **Multi-field validation.** Accumulate checks with `Validate::new()` (`required`, `min_len`, `max_len`, `password_len`, `email`, `url`, `one_of`, `check`, `push`) and call `.finish()?` to return HTTP `422` with sorted field errors. Use `password_len` for passwords because `min_len`/`max_len` trim whitespace.
- **Keyset pagination.** Extract `SlabQuery(page): SlabQuery<Pagination>`, query `WHERE id < ? ORDER BY id DESC LIMIT ?` with `page.fetch_limit(20, 100)`, and return `CursorPage::from_rows(rows, limit, |row| row.id.clone())` without `OFFSET` or `COUNT(*)`.

## Stream large uploads and downloads

Override `SLABS_MAX_BODY_BYTES` (`4 MiB`) on one upload route with `SlabDef::max_body_bytes(limit)` (and raise `SLABS_MAX_BLOB_BYTES` / `.with_max_blob_bytes(...)` to match), then stream directly to storage without buffering in RAM:

```rust
// Upload
pub fn slab() -> SlabDef {
    SlabDef::post("/api/uploads/video", handle)
        .name("uploads.upload_video")
        .max_body_bytes(50 * 1024 * 1024)
}

let meta = ctx
    .storage
    .put_scoped_stream("videos", "clip.mp4", content_type, body.into_data_stream())
    .await?;

// Download
let (meta, body) = ctx
    .storage
    .get_scoped_stream(&blob_id, Some("videos"))
    .await?
    .ok_or_else(|| SlabError::not_found("video not found"))?;
Ok(meta.into_safe_stream_response(body, true))
```

On local storage, `put_scoped_stream` streams chunks to a temp file, computes SHA-256 incrementally, and deletes the temp file immediately on size overflow or error. For raster image uploads, use `put_image_stream` or `put_scoped_image_stream` (or `slabs::storage::verify_image_magic_bytes` for buffered uploads) to check PNG, JPEG, GIF, and WebP magic bytes before keeping the blob and reject spoofed SVG or HTML uploads. `into_safe_stream_response` sets `X-Content-Type-Options: nosniff`, `Content-Security-Policy: default-src 'none'; sandbox`, `Content-Length`, and forces `Content-Disposition: attachment` on active types such as SVG and HTML. Always prefer `get_scoped_stream` over `get_stream` so blobs stay isolated by scope.
