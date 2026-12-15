# Add live updates with SSE, HTMX, and Idiomorph

Extend your Slabs app so changes made in one browser tab appear immediately in every other open tab. You will add an SSE stream with `ctx.realtime.sse_stream`, broadcast Maud HTML fragments with `ctx.realtime.publish_html`, morph regions in place with Idiomorph, track online participants with `ctx.realtime.track_presence`, and guard WebSocket upgrades with `validate_ws_origin`.

## How Slabs realtime works

`AppCtx.realtime` is an in-process broadcast hub backed by `tokio::sync::broadcast`. Each named topic (such as `"board:brd_123"` or `"room:rm_456"`) holds a 256-message ring buffer.

- `ctx.realtime.sse_stream(topic)` returns an Axum `Sse` response with a 15-second `"ping"` keep-alive comment. Slow receivers skip lagged events instead of disconnecting. Pair `ctx.realtime.acquire_sse_slot(&ip, max_per_ip, max_global)?` with `ctx.realtime.sse_stream_guarded(topic, guard)` on public streams to cap concurrent open connections.
- `ctx.realtime.ws_stream(ws, topic)` drives a managed bidirectional `WebSocket` in one structured async loop with automatic size limits (`MAX_WS_MESSAGE_BYTES` / `MAX_WS_FRAME_BYTES`), 25-second ping keep-alives, optional presence tracking, optional connection slot guards (`.with_guard(ctx.realtime.acquire_ws_slot(...)?)`), optional inbound message throttling (`.max_messages_per_window(10, 10)`), and zero manual `tokio::spawn` tasks.
- `ctx.realtime.publish_html(topic, event, html)` pushes an HTML fragment to every subscriber on `topic`.
- `ctx.realtime.track_presence(topic, user_id, meta)` registers an online participant and returns a `PresenceGuard` that removes the entry automatically when the connection drops.
- `html::document(...)` loads `/_slabs/vendor/htmx.min.js`, `/_slabs/vendor/htmx-ext-sse.js`, and `/_slabs/vendor/idiomorph-ext.min.js`, and attaches `hx-ext="morph"` on `<body>`.

## Step 1. Add an SSE stream slab

Create `slabs/realtime/notes_sse.rs`. Check authentication or room permissions first on private streams, then return `ctx.realtime.sse_stream(...)`.

```rust
use axum::{extract::State, response::IntoResponse};
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::get("/notes/stream", handle)
        .name("realtime.notes_sse")
        .summary("Stream live note HTML fragments over SSE")
        .public()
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

## Step 2. Publish HTML after the database commit

Publish to `ctx.realtime` only after `tx.commit().await?` succeeds. Browsers will never receive an event for a transaction that rolled back.

Create `slabs/notes/create_note.rs` to insert a note and broadcast an HTML fragment after commit:

```rust
use axum::{extract::State, http::StatusCode};
use serde::Deserialize;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::post("/notes", handle)
        .name("notes.create_note")
        .summary("Insert a note and broadcast it to SSE subscribers")
        .public()
}

#[derive(Debug, Deserialize)]
pub struct Input {
    pub body: String,
}

async fn handle(
    State(ctx): State<AppCtx>,
    SlabForm(input): SlabForm<Input>,
) -> SlabResult<StatusCode> {
    let body = input.body.trim().to_string();
    if body.is_empty() {
        return Err(SlabError::validation("body", "note body cannot be blank"));
    }

    let note_id = id::new("nte");
    let now = ctx.clock.now_rfc3339();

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

Returning `StatusCode::NO_CONTENT` from the form post lets the SSE stream insert the new element once for both the sender and every other connected viewer, so the page never renders duplicate rows.

## Step 3. Connect HTMX SSE in your page slab

In a page slab such as `slabs/notes/list_notes.rs`, add `hx-ext="sse"`, `sse-connect="/notes/stream"`, and `sse-swap="note_created"` to the list container:

```rust
section id="notes-list"
        hx-ext="sse"
        sse-connect=(crate::routes::realtime::notes_sse())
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

### Restore live updates after Back or Forward

A browser can keep an entire document in its back/forward cache. The page still owns its DOM, so ordinary HTMX element cleanup never runs. On `pagehide`, the bundled HTMX SSE extension closes its open and connecting streams and cancels pending retries. This frees connections for the next page. Switching tabs leaves the streams alone.

On a persisted `pageshow`, Slabs reconnects each suspended `sse-connect` element and reattaches its `sse-swap` and `hx-trigger="sse:…"` listeners. Streams intentionally closed with `sse-close` stay closed. This behavior ships with `html::Page::new` and `html::document`. For `Page::bare`, enable both `.with_htmx(true)` and `.with_sse(true)`. Applications that construct their own `EventSource` still own its lifetime.

After the restored connection opens, the owner emits the usual `htmx:sseOpen` and then a bubbling `slabs:sse-restored` event with the new source in `event.detail.source`. The latter fires once per restored stream. A fresh page load or a network retry alone does not emit it.

A new connection cannot recover messages sent while the page was away. Refresh the affected read-only region from the server. For example, if `/notes/list` returns the current list contents, add these attributes to a **separate** refresh control outside the list. Leave the composer outside the swap target.

```rust
button type="button"
       hx-get="/notes/list"
       hx-trigger="click, slabs:sse-restored from:#notes-list"
       hx-target="#notes-list"
       hx-swap="innerHTML" {
    "Refresh notes"
}
```

If the app already refreshes on every `htmx:sseOpen`, keep that single refresh path. Remove any manual close and reopen handlers for HTMX streams. Recheck the session and resource permissions on both the stream and snapshot requests. Keep private page caching and sign-out behavior explicit in the app.

## Step 4. Morph updated regions with Idiomorph

When an event replaces a card, form, or modal body instead of appending a new row, use `hx-swap="morph:innerHTML"` or `hx-swap="morph:outerHTML"`. Idiomorph diffs the incoming HTML against the live DOM and patches only changed attributes and text nodes. Open inputs keep focus and scroll positions stay put.

```rust
// Replace an existing board region in place when its columns change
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

## Step 5. Track online presence and guard WebSockets

`ctx.realtime` includes in-memory presence tracking for rooms, boards, and collaborative documents. Hold the returned `PresenceGuard` for the lifetime of the connection so the participant is removed automatically on disconnect.

```rust
use serde_json::json;

let _presence = ctx.realtime.track_presence(
    &format!("room:{room_id}"),
    &session.user_id,
    json!({ "name": user_name }),
);

// List currently connected participants on the topic
let online: Vec<PresenceEntry> = ctx
    .realtime
    .list_presence(&format!("room:{room_id}"));
```

If a slab upgrades a connection to a WebSocket, validate the browser `Origin` header first with `validate_ws_origin` to block Cross-Site WebSocket Hijacking (CSWSH), then hand the `WebSocketUpgrade` to `ctx.realtime.ws_stream(ws, topic)`:

```rust
use axum::{
    extract::{ws::WebSocketUpgrade, Path, State},
    http::HeaderMap,
    response::Response,
};
use axum_extra::extract::CookieJar;
use serde_json::json;
use slabs::prelude::*;

async fn handle(
    State(ctx): State<AppCtx>,
    headers: HeaderMap,
    jar: CookieJar,
    Path(room_id): Path<String>,
    ws: WebSocketUpgrade,
) -> SlabResult<Response> {
    if !validate_ws_origin(&headers, &ctx.config.cors_origins) {
        return Err(SlabError::forbidden("cross-origin websocket blocked"));
    }

    let session = ctx.auth.require_session(&jar).await?;
    let guard = ctx.realtime.acquire_ws_slot(&session.user_id, 4, 256)?;
    let topic = format!("room:{room_id}");

    Ok(ctx
        .realtime
        .ws_stream(ws, &topic)
        .with_guard(guard)
        .max_messages_per_window(10, 10)
        .presence(&session.user_id, json!({ "user_id": session.user_id }))
        .on_text(move |peer, text| async move {
            if text.trim() == "typing" {
                peer.publish_json("presence.typing", &json!({ "user_id": session.user_id }));
            }
        }))
}
```

`validate_ws_origin` requires a valid `Origin` header matching either the request `Host` or an explicit origin configured in `SLABS_CORS_ORIGINS`. `ctx.realtime.ws_stream` applies `MAX_WS_MESSAGE_BYTES` and `MAX_WS_FRAME_BYTES`, sends a WebSocket ping every 25 seconds, skips lagged broadcasts without disconnecting slow clients, formats published topic events as `{"event", "data"}` JSON envelopes (`format_ws_envelope`), and releases the optional `PresenceGuard` when the socket closes. Pass `.into_response()` without `.on_text(...)` / `.on_message(...)` for a broadcast-only WebSocket, or call `peer.send_text(...)` / `peer.send_json(...)` inside your callback to reply directly to that single client.

## Step 6. Test realtime broadcasts and presence in isolation

You do not need a browser to verify SSE broadcasts or presence tracking. Subscribe to the topic on `app.ctx.realtime` before calling the mutation slab:

```rust
#[tokio::test]
async fn create_note_broadcasts_html_fragment() {
    let app = crate::test_app().await;
    let mut rx = app.ctx.realtime.subscribe("notes:global");

    let res = app
        .post_form("/notes", "body=Broadcast+test")
        .await;
    assert_eq!(res.status, axum::http::StatusCode::NO_CONTENT);

    let msg = rx.try_recv().expect("expected realtime message");
    assert_eq!(msg.event, "note_created");
    assert!(msg.data.contains("Broadcast test"));
}
```

Run `mise exec -- cargo nextest run` to verify the test passes, then open two browser windows side by side with `slabs dev` to watch notes appear live.

## Using an AI coding agent?

When adding new live endpoints or auditing HTMX and SSE handlers in your own app, point your agent at the bundled `add-slab` and `review-slab` skills in `.agents/skills/`. See [Use Slabs agent skills in your workflow](../getting-started/agent-skills.md) for details.
