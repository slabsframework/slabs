# Add live updates with SSE, HTMX, and Idiomorph

In this tutorial, you extend a Slabs application so changes made in one browser tab appear immediately in every other open tab. You connect an SSE endpoint using `ctx.realtime.sse_stream`, broadcast rendered Maud HTML with `ctx.realtime.publish_html`, and update the DOM cleanly using HTMX 2 and Idiomorph.

## How Slabs realtime works

`AppCtx.realtime` is an in-process broadcast hub backed by `tokio::sync::broadcast`. Each named topic (for example `"board:brd_123"` or `"room:rm_456"`) maintains a 256-message ring buffer.

- `ctx.realtime.sse_stream(topic)` returns an Axum `Sse` response with a 15-second `"ping"` keep-alive comment. Slow receivers skip lagged events instead of disconnecting.
- `ctx.realtime.publish_html(topic, event, html)` pushes an HTML fragment to every subscriber listening on `topic`.
- `html::document(...)` already loads `/_slabs/vendor/htmx.min.js`, `/_slabs/vendor/htmx-ext-sse.js`, and `/_slabs/vendor/idiomorph-ext.min.js`, and attaches `hx-ext="morph"` on `<body>`.

## Step 1: Add an SSE stream slab

Create `slabs/realtime/notes_sse.rs`. Check authentication or access permissions first if the stream is private, then return `ctx.realtime.sse_stream(...)`.

```rust
use axum::{extract::State, response::IntoResponse};
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::get("/notes/stream", handle)
        .name("realtime.notes_sse")
        .summary("Stream live note HTML fragments over SSE")
}

async fn handle(State(ctx): State<AppCtx>) -> impl IntoResponse {
    ctx.realtime.sse_stream("notes:global")
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    #[tokio::test]
    async fn sse_route_is_registered_in_manifest() {
        let app = crate::test_app().await;
        let res = app.get("/_slabs/manifest").await;
        assert_eq!(res.status, StatusCode::OK);
        assert!(res.text().contains("/notes/stream"));
    }
}
```

## Step 2: Publish HTML after the database commit

Publish to `ctx.realtime` only after `tx.commit().await?` succeeds. That ensures browsers never receive an event for a transaction that rolled back.

Update your mutation slab (`slabs/notes/create_note.rs`):

```rust
use axum::{extract::State, http::StatusCode, Form};
use chrono::Utc;
use serde::Deserialize;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::post("/notes", handle)
        .name("notes.create_note")
        .summary("Insert a note and broadcast it to SSE subscribers")
}

#[derive(Debug, Deserialize)]
pub struct Input {
    pub body: String,
}

async fn handle(
    State(ctx): State<AppCtx>,
    Form(input): Form<Input>,
) -> SlabResult<StatusCode> {
    let body = input.body.trim().to_string();
    if body.is_empty() {
        return Err(SlabError::validation("body", "note body cannot be blank"));
    }

    let note_id = id::new("nte");
    let now = Utc::now().to_rfc3339();

    let mut tx = ctx.db.begin().await?;
    sqlx::query("INSERT INTO notes (id, body, created_at) VALUES (?, ?, ?)")
        .bind(&note_id)
        .bind(&body)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let fragment = maud! {
        article id=(format!("note-{note_id}")) class="card p-3" {
            p class="text-sm" { (body) }
            p class="text-xs text-muted-foreground mt-1" { (now) }
        }
    };

    ctx.realtime
        .publish_html("notes:global", "note_created", fragment.into_string());

    Ok(StatusCode::NO_CONTENT)
}
```

Returning `StatusCode::NO_CONTENT` from the form submission lets the SSE stream insert the new element once for both the sender and every other connected viewer, preventing duplicate rows.

## Step 3: Connect HTMX SSE in your page slab

In `slabs/notes/list_notes.rs`, add `hx-ext="sse"`, `sse-connect="/notes/stream"`, and `sse-swap="note_created"` to the list container:

```rust
section id="notes-list"
        hx-ext="sse"
        sse-connect="/notes/stream"
        sse-swap="note_created"
        hx-swap="afterbegin"
        class="space-y-2" {
    @for note in &notes {
        article id=(format!("note-{}", note.id)) class="card p-3" {
            p class="text-sm" { (note.body) }
            p class="text-xs text-muted-foreground mt-1" { (note.created_at) }
        }
    }
}
```

## Step 4: Morph updated regions with Idiomorph

When an event replaces an entire card, form, or modal body instead of appending a new row, use `hx-swap="morph:innerHTML"` or `hx-swap="morph:outerHTML"`. Idiomorph diffs the incoming HTML against the live DOM and updates only the changed attributes and text nodes. Open inputs keep focus, and scroll positions stay put.

```rust
// Replace an existing card element in place when its status changes
ctx.realtime.publish_html(
    &format!("board:{board_id}"),
    "board_updated",
    rendered_columns.into_string(),
);
```

In the HTML container:

```rust
div id="board-columns"
    hx-ext="sse"
    sse-connect=(format!("/boards/{board_id}/stream"))
    sse-swap="board_updated"
    hx-swap="morph:innerHTML" {
    // Server-rendered columns
}
```

## Step 5: Test realtime broadcasts in isolation

You do not need a browser to verify SSE broadcasts. Subscribe to the topic on `app.ctx.realtime` before calling the mutation slab:

```rust
#[tokio::test]
async fn create_note_broadcasts_html_fragment() {
    let app = crate::test_app().await;
    let mut rx = app.ctx.realtime.subscribe("notes:global");

    let res = app
        .post_form("/notes", &[("body", "Broadcast test")])
        .await;
    assert_eq!(res.status, axum::http::StatusCode::NO_CONTENT);

    let msg = rx.try_recv().expect("expected realtime message");
    assert_eq!(msg.event, "note_created");
    assert!(msg.data.contains("Broadcast test"));
}
```

Run `mise exec -- cargo nextest run` to verify the test passes, then open two browser windows side by side with `slabs dev` to watch notes appear live.
