# Write an atomic transaction with a background job

Use this guide when an HTTP endpoint must update one or more domain tables and schedule background work (email, webhooks, or audit logs) so both commit together or both roll back together.

## Open a `BEGIN IMMEDIATE` transaction

Call `ctx.db.begin().await?` at the start of the write section. `begin()` opens a `BEGIN IMMEDIATE` transaction on the single-connection SQLite writer pool. Pass `&mut *tx` to `sqlx::query` and `&mut tx` to `ctx.jobs.enqueue_in_tx`.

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

If any query fails before `tx.commit().await?`, SQLite rolls back both the `orders` insert and the `slabs_jobs` insert.

## Guard shared edits with an Optimistic Offline Lock

When two users open the same editable record (such as a card, document, or project setting) and submit updates from separate HTTP requests, a plain `UPDATE ... WHERE id = ?` silently overwrites the first save. Prevent lost updates with an opt-in SQL Optimistic Offline Lock.

Add a `version` column to shared editable tables in your migration:

```sql
ALTER TABLE cards ADD COLUMN version INTEGER NOT NULL DEFAULT 1;
```

Include the client's `version` in the request payload, increment it atomically inside `WHERE id = ? AND version = ?`, and return `SlabError::conflict` (`409 Conflict`) when `rows_affected() == 0`:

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

If you need to distinguish a deleted record (`404 Not Found`) from a stale version (`409 Conflict`), run `SELECT 1 FROM cards WHERE id = ?` on `&mut *tx` inside the same `BEGIN IMMEDIATE` transaction's `rows_affected() == 0` branch before choosing between `SlabError::not_found` and `SlabError::conflict`. Keeping the check on `&mut *tx` avoids a TOCTOU race against concurrent writers and avoids acquiring a second pool connection while holding the writer lock.

When the same shared record can also be deleted (or soft-deleted), guard `DELETE` with `WHERE id = ? AND version = ?` (and the same `rows_affected() == 0` check) so a stale client cannot silently destroy a concurrent edit it never observed.

When optimistic locking guards a multi-step state machine (such as checkout/orders, bookings, approvals, or idempotent webhooks), see [Verify stateful workflows with Stateright](workflow-verification.md) to model concurrent interleavings and verify your SQLite queries against the pure transition core.

### When not to use an Optimistic Offline Lock

Keep `version` checks opt-in and only on shared editable records. Skip them for:

- **Append-only rows** such as chat messages, events, audit logs, and ledger entries that are inserted once and never edited in place.
- **Hot counters** such as view counts, vote totals, or stock decrements, where an atomic `UPDATE ... SET count = count + 1 WHERE id = ?` avoids unnecessary conflict retries.
- **CRDT real-time collaborative documents** where concurrent edits merge at the character or operation level instead of rejecting whole-row saves.

## Customize queue name, retries, or delay

Use `enqueue_with_options_in_tx` when a job needs a named queue, a custom `max_attempts`, or a delay in seconds:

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

Failed jobs retry with exponential backoff (`2^attempts` seconds, capped at 1024 seconds). Once `attempts >= max_attempts`, the worker marks the job `status` as `"dead"`.

## Give a queue its own workers

By default every job shares one pool of `SLABS_JOB_CONCURRENCY` workers (default `4`). A burst of slow jobs can occupy all of them. For example, 200 webhook deliveries to a receiver that times out after 10 seconds keep four workers busy for about eight minutes, and sign-in emails wait behind them.

Set `SLABS_JOB_QUEUE_WORKERS` to give named queues their own workers:

```bash
SLABS_JOB_CONCURRENCY=4
SLABS_JOB_QUEUE_WORKERS=alerts=1,webhooks=1
```

With these values, one worker runs only jobs whose `JobDef` uses `.queue("alerts")`, one runs only `"webhooks"` jobs such as the built-in `slabs.deliver_webhook`, and the remaining two run every other job. Dedicated workers count toward `SLABS_JOB_CONCURRENCY`, and the shared pool always keeps at least one worker. Slabs matches jobs to a queue by the `JobDef` registered under the job's name, so `ctx.jobs.enqueue_in_tx(&mut tx, "send_alert", payload)` lands on the `"alerts"` workers when `jobs/send_alert.rs` declares `.queue("alerts")`. Slabs logs a warning and ignores a queue that no registered job uses. Set the same value in code with `AppConfig::with_job_queue_workers("alerts", 1)`.

## Dispatch outbound webhooks in the same transaction

Call `ctx.webhooks.dispatch_in_tx` before committing when an action notifies external webhook subscribers:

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

`dispatch_in_tx` inserts HMAC-SHA256 signed rows into `slabs_webhook_deliveries` and enqueues `"slabs.deliver_webhook"` jobs on the `"webhooks"` queue inside the same transaction. During live HTTP delivery (`SLABS_WEBHOOKS_LIVE=true`), `slabs-webhooks` uses a custom SSRF-safe DNS resolver that blocks loopback, private, link-local, metadata, and IPv4-mapped IPv6 addresses at connect time, disables HTTP redirects, enforces a 10-second timeout, and caps response reads at 2 KiB.

### Disabled webhooks

Each delivery job makes up to 5 attempts. `deliver_http` counts failed attempts per webhook in `slabs_webhooks.consecutive_failures`. A failed attempt is a connection error, a timeout, a non-2xx response, or a URL that the SSRF policy refuses. Any 2xx response resets the count to `0`. When the count reaches `SLABS_WEBHOOK_DISABLE_AFTER_FAILURES` (default `50`, about 10 events in a row that never arrived), Slabs sets the webhook's `active` to `0`, stamps `disabled_at`, and logs a warning. Set the variable to `0` to never disable webhooks.

A disabled webhook gets no new deliveries. Delivery jobs already queued for it finish without contacting the receiver, and each one records `webhook subscription is inactive` as its `last_error`. `WebhookRecord` carries `consecutive_failures` and `disabled_at`, so a settings page can show why a webhook stopped. After the owner fixes the receiver, turn the webhook back on:

```rust
ctx.webhooks.scoped(&account_id).reactivate(&webhook_id).await?;
```

`reactivate` returns `false` when the webhook does not exist in that scope. It does not resend the deliveries that failed while the webhook was disabled.

## Write the matching background job

Create `jobs/send_order_receipt.rs`. `slabs-build` discovers every `.rs` file in `jobs/` at compile time and registers it with `JobRegistry`.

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

Never call `ctx.mail.send(...)` inside an open database transaction. `Mailer::send` performs network I/O when Resend or SMTP is configured and writes to `slabs_mail_outbox` outside your transaction. Always enqueue a job inside `tx` and send email from the job handler.

## Attach a recurring schedule

To enqueue a job on a fixed interval while the server runs, export `pub fn schedule() -> ScheduleDef` directly inside `jobs/<name>.rs`. `slabs-build` discovers every job exporting `schedule()` into `collect_schedules()`, and `slabs new app` wires `.with_schedules(collect_schedules())` in `src/lib.rs` so adding a recurring job edits zero shared files:

```rust
// jobs/send_daily_digest.rs
use serde_json::{json, Value};
use slabs::prelude::*;
use std::time::Duration;

pub fn job() -> JobDef {
    JobDef::new("send_daily_digest", run).summary("Send the daily digest email")
}

pub fn schedule() -> ScheduleDef {
    ScheduleDef::every(Duration::from_secs(3600), "send_daily_digest", json!({})).skip_if_running()
}

async fn run(ctx: AppCtx, _payload: Value) -> SlabResult<()> {
    // ...
    Ok(())
}
```

Each tick enqueues the job on the queue and with the `max_attempts` from its `JobDef`. Without `.skip_if_running()`, a schedule enqueues a new job on every tick, so a run that takes longer than the interval piles up copies. With it, a tick does nothing while an earlier run with the same payload is still pending, running, or waiting to retry. The check and the insert happen in one SQL statement, so two server processes that share the database cannot both enqueue the same tick.

In `src/lib.rs` (already wired by `slabs new app`):

```rust
let app = SlabsApp::boot(config, &MIGRATOR, collect_slabs(), collect_jobs()).await?;
let app = app.with_schedules(collect_schedules());
```

You do not need a custom schedule to purge framework system tables. `SlabsApp::serve` spawns an automatic hourly housekeeping task (`AppCtx::spawn_housekeeping_with_shutdown`) that sweeps expired `slabs_sessions`, `slabs_magic_links`, `slabs_cache`, `slabs_idempotency_keys`, completed `slabs_jobs` older than `SLABS_JOB_RETENTION_DAYS` (default `7`; `0` disables), stale active `slabs_incidents` (`SLABS_INCIDENT_STALE_DAYS`, default `30`), and stale resolved or orphaned `bug_report` blobs in `slabs_blobs` (also gated by `SLABS_INCIDENT_STALE_DAYS`, with a 1-hour grace window for in-flight uploads). Call `ctx.run_housekeeping_once().await` directly in tests or maintenance scripts when you need an immediate pass.

## Drain jobs synchronously in tests

In your co-located `#[tokio::test]`, call `app.drain_jobs().await` to execute every ready queued job right away, or call `app.run_job_now("job_name", payload).await` to invoke one handler directly:

```rust
let processed = app.drain_jobs().await;
assert_eq!(processed, 1);

let emails = app.sent_emails().await;
assert_eq!(emails.len(), 1);
assert!(emails[0].subject.contains("confirmed"));
```

## Validate multiple input fields at once

When an endpoint accepts several fields, collect all errors in one pass with `Validate::new()`. Calling `.finish()?` returns `Ok(())` when every check passes or `Err(SlabError::ValidationErrors(...))` (HTTP `422 Unprocessable Entity`):

```rust
let mut v = Validate::new();
v.required("sku", &input.sku)
    .max_len("sku", &input.sku, 64)
    .email("receipt_email", &input.receipt_email)
    .one_of("priority", &input.priority, &["standard", "rush"])
    .check("quantity", input.quantity > 0, "must be greater than zero");
v.finish()?;
```

`Validate` supports `required`, `min_len`, `max_len`, `password_len`, `email`, `url`, `one_of`, `check`, `push`, `is_empty`, `errors`, and `finish`. `min_len` and `max_len` trim the value first, which suits names and titles. For passwords, use `password_len(field, value, min, max)` (for example `8, 128`): it counts every character, spaces included, and rejects values over `MAX_PASSWORD_BYTES` (1024 bytes), matching `ctx.auth.hash_password`. When validation fails, Slabs responds with HTTP 422 and sorted field keys:

```json
{
  "error": "validation_error",
  "fields": {
    "quantity": ["must be greater than zero"],
    "sku": ["is required"]
  }
}
```

## Paginate lists with keyset cursors

Avoid `OFFSET` scans and extra `COUNT(*)` queries by pairing `Pagination` with `CursorPage::from_rows`. Extract `SlabQuery(page): SlabQuery<Pagination>`, fetch `page.fetch_limit(default, max)` rows (`clamped_limit + 1`), and pass the `Vec` to `CursorPage::from_rows`:

```rust
use axum::{extract::State, Json};
use serde::Serialize;
use slabs::prelude::*;

#[derive(Debug, Serialize, sqlx::FromRow)]
struct OrderRow {
    id: String,
    sku: String,
    created_at: String,
}

async fn handle(
    State(ctx): State<AppCtx>,
    SlabQuery(page): SlabQuery<Pagination>,
) -> SlabResult<Json<CursorPage<OrderRow>>> {
    let limit = usize::try_from(page.clamped_limit(20, 100)).unwrap_or(20);
    let fetch_limit = page.fetch_limit(20, 100);

    let rows: Vec<OrderRow> = if let Some(cursor) = &page.cursor {
        sqlx::query_as(
            "SELECT id, sku, created_at FROM orders
             WHERE id < ?
             ORDER BY id DESC
             LIMIT ?",
        )
        .bind(cursor)
        .bind(fetch_limit)
        .fetch_all(ctx.db.reader())
        .await?
    } else {
        sqlx::query_as(
            "SELECT id, sku, created_at FROM orders
             ORDER BY id DESC
             LIMIT ?",
        )
        .bind(fetch_limit)
        .fetch_all(ctx.db.reader())
        .await?
    };

    let result = CursorPage::from_rows(rows, limit, |row| row.id.clone());
    Ok(Json(result))
}
```

`CursorPage::from_rows` truncates `rows` to `limit`, sets `has_more` to `true` when the extra row existed, and sets `next_cursor` from the last retained row (or `None` on the final page).

## Record transactional audit logs

Call `ctx.audit.record_in_tx` inside an open transaction to write an immutable entry into `slabs_audit_log` atomically with your domain update. If the transaction rolls back, the audit row rolls back too.

```rust
let mut tx = ctx.db.begin().await?;

sqlx::query("UPDATE rooms SET archived_at = ? WHERE id = ?")
    .bind(&now)
    .bind(&room_id)
    .execute(&mut *tx)
    .await?;

ctx.audit
    .record_in_tx(
        &mut tx,
        Some(&session.user_id),
        "room.archived",
        "room",
        &room_id,
        &json!({ "reason": input.reason }),
    )
    .await?;

tx.commit().await?;
```

`record_in_tx` returns the generated `aud_<ulid>` ID. Read audit history on the read pool with `ctx.audit.list_for_target("room", &room_id, 50).await?` or `ctx.audit.list_recent(50).await?`. Both return `Vec<AuditEntry>`.

## Verify inbound webhooks and block replays

When your app receives webhooks from external providers (such as Stripe, GitHub, or another Slabs app), verify the raw request bytes before parsing JSON, check the timestamp window, and claim an idempotency key inside the same database transaction as your domain update:

```rust
// slabs/webhooks/receive_provider_event.rs
use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
};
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

Pass `""` as the `prefix` argument to `verify_incoming_hmac_sha256` when a provider sends a raw hex digest without `"sha256="`. `claim_idempotency_in_tx` runs `INSERT OR IGNORE INTO slabs_idempotency_keys` on `tx`. It returns `Ok(true)` on the first claim and `Ok(false)` on replays. If `tx` rolls back before commit, the key is released so the provider can retry cleanly.

## Stream large uploads and downloads with per-slab body limits

By default, every route enforces `SLABS_MAX_BODY_BYTES` (`4 MiB`). When a single upload endpoint needs to accept larger files (or a strict JSON route needs a tighter cap), override the limit on that route with `SlabDef::max_body_bytes(limit)` without raising the global body limit across your entire app.

Pair `max_body_bytes` with `Storage::put_stream` (or `Storage::put_scoped_stream`) on uploads and `Storage::get_stream` (or `Storage::get_scoped_stream`) plus `BlobMeta::into_safe_stream_response` on downloads so large payloads never buffer completely in RAM:

```rust
// slabs/uploads/upload_video.rs
use axum::{body::Body, extract::State, http::{HeaderMap, StatusCode}, Json};
use axum_extra::extract::CookieJar;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::post("/api/uploads/video", handle)
        .name("uploads.upload_video")
        .max_body_bytes(50 * 1024 * 1024) // 50 MiB for this route only
        .summary("Stream a video upload directly to storage")
}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    headers: HeaderMap,
    body: Body,
) -> SlabResult<(StatusCode, Json<BlobMeta>)> {
    let _session = ctx.auth.require_session(&jar).await?;
    let content_type = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok());

    let meta = ctx
        .storage
        .put_scoped_stream("videos", "clip.mp4", content_type, body.into_data_stream())
        .await?;

    Ok((StatusCode::CREATED, Json(meta)))
}
```

On `StorageBackend::Local`, `put_stream` and `put_scoped_stream` write each chunk directly to a temporary file while computing the SHA-256 checksum incrementally. Every chunk checks `Storage::max_blob_bytes` (`SLABS_MAX_BLOB_BYTES`, default `10 MiB`) and deletes the temporary file immediately on size overflow or stream error before aborting. Because this example accepts uploads up to 50 MiB, also raise the storage cap to match by setting `SLABS_MAX_BLOB_BYTES=52428800` or calling `.with_max_blob_bytes(50 * 1024 * 1024)` on `AppConfig` in `src/main.rs`.

Serve stored blobs back as an HTTP stream with `get_scoped_stream` and `BlobMeta::into_safe_stream_response`:

```rust
// slabs/uploads/download_video.rs
use axum::{extract::{Path, State}, response::Response};
use axum_extra::extract::CookieJar;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::get("/api/uploads/video/{blob_id}", handle)
        .name("uploads.download_video")
        .summary("Stream a scoped video blob with hardened download headers")
}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    Path(blob_id): Path<String>,
) -> SlabResult<Response> {
    let _session = ctx.auth.require_session(&jar).await?;

    let (meta, body) = ctx
        .storage
        .get_scoped_stream(&blob_id, Some("videos"))
        .await?
        .ok_or_else(|| SlabError::not_found("video not found"))?;

    Ok(meta.into_safe_stream_response(body, true))
}
```

`into_safe_stream_response` sets `Content-Type`, safe `Content-Disposition` (forcing `attachment` on active types such as SVG or HTML), `X-Content-Type-Options: nosniff`, `Content-Security-Policy: default-src 'none'; sandbox`, and `Content-Length`. Prefer `get_scoped_stream` over `get_stream` in HTTP handlers so blobs scoped to another subsystem (such as `"bug_report"`) can never be read across scope boundaries.
