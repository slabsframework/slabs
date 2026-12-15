# Add live updates with SSE, HTMX, and Idiomorph

Push HTML fragments from one browser tab to every other open tab using `ctx.realtime`, Server-Sent Events (SSE), Idiomorph DOM morphing, online presence, and managed WebSockets.

## How Slabs realtime works

`AppCtx.realtime` is an in-process hub backed by `tokio::sync::broadcast`. Each named topic (such as `"board:brd_123"`) holds a 256-message ring buffer:

- `ctx.realtime.sse_stream(topic)` returns an Axum `Sse` stream with a 15-second `"ping"` keep-alive. Slow clients skip lagged events instead of disconnecting. Pair `acquire_sse_slot(&ip, max_per_ip, max_global)?` with `sse_stream_guarded` on public streams to cap open connections.
- `ctx.realtime.ws_stream(ws, topic)` runs a managed bidirectional WebSocket loop with message and frame size caps (`MAX_WS_MESSAGE_BYTES`, `MAX_WS_FRAME_BYTES`), 25-second pings, optional presence, slot guards (`.with_guard(...)`), and inbound rate limits (`.max_messages_per_window(10, 10)`).
- `ctx.realtime.publish_html(topic, event, html)` broadcasts an HTML fragment to every subscriber on `topic`.
- `ctx.realtime.track_presence(topic, user_id, meta)` tracks online participants and removes them automatically when the returned `PresenceGuard` drops.

## 1. Add an SSE stream slab

Create `slabs/realtime/notes_sse.rs`. On private streams, verify authentication and room permissions on line 1 before returning the stream:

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

## 2. Publish HTML after commit

Publish to `ctx.realtime` only after `tx.commit().await?` succeeds so browsers never see rolled-back writes:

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

Returning `204 No Content` lets the SSE stream insert the row once for both the sender and other viewers, avoiding duplicates.

## 3. Connect HTMX SSE and morph updates

Attach `hx-ext="sse"`, `sse-connect`, and `sse-swap` to the container:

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

When replacing a card, form, or board column in place, use `hx-swap="morph:innerHTML"` or `hx-swap="morph:outerHTML"`. Idiomorph diffs incoming HTML against the live DOM so open inputs keep focus and scroll position stays put.

### Restore live updates after Back or Forward

When a browser stores a page in its back/forward cache, `pagehide` closes active HTMX SSE streams and cancels pending retries. Switching tabs leaves streams open. On a persisted `pageshow`, the bundled extension reconnects each suspended `sse-connect` element (leaving `sse-close` streams closed) and emits `htmx:sseOpen` followed by a bubbling `slabs:sse-restored` event with `event.detail.source`. For `Page::bare`, enable both `.with_htmx(true)` and `.with_sse(true)`.

Because a new stream cannot replay messages sent while away, trigger a read-only refresh from a control outside the composer:

```rust
button type="button"
       hx-get="/notes/list"
       hx-trigger="click, slabs:sse-restored from:#notes-list"
       hx-target="#notes-list"
       hx-swap="innerHTML" {
    "Refresh notes"
}
```

Recheck auth and resource permissions on both the stream and the refresh endpoint.

## 4. Track presence and guard WebSockets

Hold a `PresenceGuard` for the connection's lifetime (`ctx.realtime.track_presence(topic, user_id, meta)`), and list active members with `ctx.realtime.list_presence(topic)`.

Before upgrading a WebSocket, validate the `Origin` header with `validate_ws_origin` to block Cross-Site WebSocket Hijacking (CSWSH), then pass the upgrade to `ctx.realtime.ws_stream`:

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

Published topic events arrive as `{"event", "data"}` JSON envelopes (`format_ws_envelope`). Omit `.on_text(...)` and call `.into_response()` for a broadcast-only socket, or call `peer.send_text(...)` / `peer.send_json(...)` to reply to one client.

## 5. Test broadcasts without a browser

Subscribe on `app.ctx.realtime` before calling the mutation slab:

```rust
#[tokio::test]
async fn create_note_broadcasts_html_fragment() {
    let app = crate::test_app().await;
    let mut rx = app.ctx.realtime.subscribe("notes:global");

    let res = app.post_form("/notes", "body=Broadcast+test").await;
    assert_eq!(res.status, axum::http::StatusCode::NO_CONTENT);

    let msg = rx.try_recv().expect("expected realtime message");
    assert_eq!(msg.event, "note_created");
    assert!(msg.data.contains("Broadcast test"));
}
```
