//! In-process topic broadcast hub, presence tracking, and `WebSocket` origin validation for Slabs.
//!
//! [`Realtime`] maps string topic names to [`tokio::sync::broadcast`] channels so HTTP handlers
//! and background jobs can push live updates to connected browsers, tracks Phoenix-style in-memory
//! presence via [`Realtime::track_presence`] / [`Realtime::list_presence`], and validates
//! `WebSocket` upgrade origins against Cross-Site WebSocket Hijacking (CSWSH) via
//! [`validate_ws_origin`].
//!
//! # Delivery, memory bounds, and lag semantics
//!
//! - Single-node and in-memory: messages and presence stay inside one server process and are not
//!   persisted or replicated across nodes.
//! - Zero-leak topics: publishing to a topic with zero active subscribers never allocates a topic
//!   entry and returns `0`. When the last subscriber drops, its drop guard removes the topic from
//!   memory.
//! - Bounded resources: at most [`MAX_TOPICS`] (10,000) concurrent topics and at most
//!   [`MAX_MESSAGE_DATA_BYTES`] (64 KiB) per published payload.
//! - Bounded buffer: each topic holds 256 messages per channel. When a slow receiver falls more
//!   than 256 messages behind, `tokio::sync::broadcast` skips the oldest messages and reports lag.
//! - SSE resilience: [`Realtime::sse_stream`] ignores lag errors so slow clients stay connected,
//!   sanitizes event names against CRLF/NUL injection, and sends a `"ping"` keep-alive comment
//!   every 15 seconds. Direct [`Realtime::subscribe`] callers (such as `WebSocket` loops) receive
//!   a [`Subscription`] wrapping [`tokio::sync::broadcast::Receiver`] and must handle
//!   `RecvError::Lagged` explicitly.
//!
//! # Usage
//!
//! ```rust,no_run
//! use serde::Serialize;
//! use serde_json::json;
//! use slabs_realtime::Realtime;
//!
//! #[derive(Serialize)]
//! struct Ping {
//!     room_id: &'static str,
//! }
//!
//! fn push_updates(realtime: &Realtime) {
//!     let _presence = realtime.track_presence("room:lobby", "usr_1", json!({ "name": "Alice" }));
//!     realtime.publish_html("room:lobby", "message", "<p>Hello</p>");
//!     realtime.publish_json("room:lobby", "ping", &Ping { room_id: "lobby" });
//! }
//!
//! fn sse_handler(realtime: &Realtime) -> impl axum::response::IntoResponse {
//!     realtime.sse_stream("room:lobby")
//! }
//! ```

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{header, HeaderMap, Uri};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::{SinkExt as _, Stream, StreamExt as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use slabs_core::{SlabError, SlabResult};
use std::collections::HashMap;
use std::convert::Infallible;
use std::fmt;
use std::future::Future;
use std::ops::{Deref, DerefMut};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, mpsc, watch};
use tokio_stream::wrappers::BroadcastStream;

/// Maximum number of concurrent active topics tracked in memory.
pub const MAX_TOPICS: usize = 10_000;

/// Maximum allowed byte length of a single published message payload (64 KiB).
pub const MAX_MESSAGE_DATA_BYTES: usize = 64 * 1024;

/// Recommended maximum `WebSocket` message size in bytes (64 KiB) for `WebSocketUpgrade::max_message_size`.
pub const MAX_WS_MESSAGE_BYTES: usize = 64 * 1024;

/// Recommended maximum `WebSocket` frame size in bytes (16 KiB) for `WebSocketUpgrade::max_frame_size`.
pub const MAX_WS_FRAME_BYTES: usize = 16 * 1024;

type TopicMap = Arc<RwLock<HashMap<String, broadcast::Sender<RealtimeMessage>>>>;
type PresenceMap = Arc<RwLock<HashMap<String, HashMap<u64, PresenceEntry>>>>;

#[derive(Debug, Default)]
struct ConnectionSlots {
    total: usize,
    per_key: HashMap<String, usize>,
}

/// RAII guard for a bounded SSE or `WebSocket` connection slot acquired via
/// [`Realtime::acquire_sse_slot`] or [`Realtime::acquire_ws_slot`].
///
/// Dropping the guard decrements both the per-key and global active connection counters.
/// Pass it to [`Realtime::sse_stream_guarded`] or [`WsStream::with_guard`] so the slot is
/// released automatically when the client disconnects.
#[derive(Debug)]
pub struct ConnectionGuard {
    slots: Arc<Mutex<ConnectionSlots>>,
    key: String,
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        let mut guard = self
            .slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.total = guard.total.saturating_sub(1);
        if let Some(count) = guard.per_key.get_mut(&self.key) {
            if *count <= 1 {
                guard.per_key.remove(&self.key);
            } else {
                *count -= 1;
            }
        }
    }
}

fn acquire_connection_slot(
    slots: &Arc<Mutex<ConnectionSlots>>,
    key: &str,
    max_per_key: usize,
    max_global: usize,
    retry_after_secs: u64,
    message: &str,
) -> SlabResult<ConnectionGuard> {
    let mut guard = slots
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if max_global == 0 || max_per_key == 0 {
        return Err(SlabError::too_many_requests(
            retry_after_secs.max(1),
            message,
        ));
    }
    let current_key = guard.per_key.get(key).copied().unwrap_or(0);
    if guard.total >= max_global || current_key >= max_per_key {
        return Err(SlabError::too_many_requests(
            retry_after_secs.max(1),
            message,
        ));
    }
    guard.total += 1;
    *guard.per_key.entry(key.to_owned()).or_insert(0) += 1;
    drop(guard);
    Ok(ConnectionGuard {
        slots: Arc::clone(slots),
        key: key.to_owned(),
    })
}

/// Message delivered over a realtime topic to SSE and `WebSocket` subscribers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RealtimeMessage {
    /// Topic channel name the message was published on.
    pub topic: String,
    /// Named event type sent as the SSE `event:` field.
    pub event: String,
    /// Serialized message body (plain text, HTML fragment, or JSON).
    pub data: String,
}

/// Active presence entry tracked on a realtime topic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceEntry {
    /// Application-defined presence key (for example a user ID or session ID).
    pub key: String,
    /// Arbitrary JSON metadata attached to this presence entry (for example display name or status).
    pub meta: Value,
    /// UTC RFC 3339 timestamp when this presence entry joined.
    pub joined_at: String,
}

/// Drop guard that removes an empty topic channel when the last subscriber disconnects.
#[derive(Debug)]
struct TopicGuard {
    topics: TopicMap,
    topic: String,
    tracked: bool,
}

impl Drop for TopicGuard {
    fn drop(&mut self) {
        if !self.tracked {
            return;
        }
        let mut guard = self
            .topics
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(tx) = guard.get(&self.topic) {
            if tx.receiver_count() == 0 {
                guard.remove(&self.topic);
            }
        }
    }
}

/// Subscribed broadcast receiver that automatically cleans up empty topics when dropped.
#[derive(Debug)]
pub struct Subscription {
    // Field order matters: `rx` drops before `_guard` so `receiver_count()` decrements first.
    rx: broadcast::Receiver<RealtimeMessage>,
    _guard: TopicGuard,
}

impl Subscription {
    /// Receive the next [`RealtimeMessage`] published to the subscribed topic.
    pub async fn recv(&mut self) -> Result<RealtimeMessage, broadcast::error::RecvError> {
        self.rx.recv().await
    }

    /// Attempt to receive a pending [`RealtimeMessage`] without awaiting.
    pub fn try_recv(&mut self) -> Result<RealtimeMessage, broadcast::error::TryRecvError> {
        self.rx.try_recv()
    }
}

impl Deref for Subscription {
    type Target = broadcast::Receiver<RealtimeMessage>;

    fn deref(&self) -> &Self::Target {
        &self.rx
    }
}

impl DerefMut for Subscription {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.rx
    }
}

/// Guard representing an active presence registration on a topic.
///
/// Dropping this guard removes the presence entry and broadcasts an updated `"presence"` JSON
/// event to all subscribers on the topic.
#[derive(Debug)]
pub struct PresenceGuard {
    realtime: Realtime,
    topic: String,
    key: String,
    conn_id: u64,
    tracked: bool,
}

impl Drop for PresenceGuard {
    fn drop(&mut self) {
        if !self.tracked {
            return;
        }
        let remaining = {
            let mut guard = self
                .realtime
                .presence
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(entries) = guard.get_mut(&self.topic) {
                entries.remove(&self.conn_id);
                if entries.is_empty() {
                    guard.remove(&self.topic);
                    Vec::new()
                } else {
                    sorted_presence(entries)
                }
            } else {
                Vec::new()
            }
        };
        self.realtime.publish_json(
            &self.topic,
            "presence",
            &json!({
                "topic": self.topic,
                "action": "leave",
                "key": self.key,
                "entries": remaining,
            }),
        );
    }
}

async fn wait_true(rx: &mut watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
}

struct SseTopicStream {
    // Field order matters: `inner` drops its broadcast receiver before `_guard` checks receiver_count.
    inner: BroadcastStream<RealtimeMessage>,
    shutdown: Pin<Box<dyn Future<Output = ()> + Send>>,
    _guard: TopicGuard,
    _conn_guard: Option<ConnectionGuard>,
}

impl Stream for SseTopicStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.shutdown.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        loop {
            match Pin::new(&mut self.inner).poll_next(cx) {
                Poll::Ready(Some(Ok(msg))) => {
                    let event_name = sanitize_event_name(&msg.event);
                    return Poll::Ready(Some(Ok(Event::default()
                        .event(event_name)
                        .data(msg.data))));
                }
                Poll::Ready(Some(Err(_))) => {
                    // Skip lagged broadcast errors so slow SSE clients stay connected.
                }
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

/// Clonable, in-memory topic broadcast and presence hub for SSE and `WebSockets`.
///
/// Topics are created lazily on subscribe (capped at [`MAX_TOPICS`]) with a 256-message ring
/// buffer per topic and automatically removed when the last subscriber disconnects.
#[derive(Debug, Clone)]
pub struct Realtime {
    topics: TopicMap,
    presence: PresenceMap,
    next_presence_id: Arc<AtomicU64>,
    shutdown_tx: Arc<watch::Sender<bool>>,
    sse_slots: Arc<Mutex<ConnectionSlots>>,
    ws_slots: Arc<Mutex<ConnectionSlots>>,
}

impl Default for Realtime {
    fn default() -> Self {
        let (shutdown_tx, _) = watch::channel(false);
        Self {
            topics: Arc::new(RwLock::new(HashMap::new())),
            presence: Arc::new(RwLock::new(HashMap::new())),
            next_presence_id: Arc::new(AtomicU64::new(1)),
            shutdown_tx: Arc::new(shutdown_tx),
            sse_slots: Arc::new(Mutex::new(ConnectionSlots::default())),
            ws_slots: Arc::new(Mutex::new(ConnectionSlots::default())),
        }
    }
}

impl Realtime {
    /// Create an empty in-memory broadcast and presence hub.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Signal all active [`Realtime::sse_stream`] and [`Realtime::ws_stream`] connections to close
    /// cleanly. Called automatically by `SlabsApp::serve` during graceful shutdown.
    pub fn shutdown(&self) {
        // Use `send_replace` rather than `send` so the stored shutdown flag flips to `true` even
        // when zero subscribers are currently connected; late-arriving SSE/WS streams then close
        // immediately on subscribe instead of hanging.
        let _ = self.shutdown_tx.send_replace(true);
    }

    /// Return a shutdown watch receiver that flips to `true` when [`Realtime::shutdown`] is called.
    #[must_use]
    pub fn shutdown_receiver(&self) -> watch::Receiver<bool> {
        self.shutdown_tx.subscribe()
    }

    /// Return the current number of active topics with at least one subscriber.
    #[must_use]
    pub fn active_topic_count(&self) -> usize {
        self.topics
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// Return the current number of active guarded SSE connections.
    #[must_use]
    pub fn active_sse_connections(&self) -> usize {
        self.sse_slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .total
    }

    /// Return the current number of active guarded `WebSocket` connections.
    #[must_use]
    pub fn active_ws_connections(&self) -> usize {
        self.ws_slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .total
    }

    /// Acquire a bounded SSE connection slot for `key` (typically a client IP or user ID).
    ///
    /// Returns HTTP 429 (`SlabError::TooManyRequests`) when either `key` already holds
    /// `max_per_key` active SSE streams or the server already holds `max_global` active SSE
    /// streams. Pass the returned [`ConnectionGuard`] to [`Realtime::sse_stream_guarded`] so
    /// the slot is released automatically when the stream closes.
    pub fn acquire_sse_slot(
        &self,
        key: &str,
        max_per_key: usize,
        max_global: usize,
    ) -> SlabResult<ConnectionGuard> {
        acquire_connection_slot(
            &self.sse_slots,
            key,
            max_per_key,
            max_global,
            10,
            "too many open live stream connections",
        )
    }

    /// Acquire a bounded `WebSocket` connection slot for `key` (typically a client IP or user ID).
    ///
    /// Returns HTTP 429 (`SlabError::TooManyRequests`) when either `key` already holds
    /// `max_per_key` active `WebSocket` connections or the server already holds `max_global`
    /// active `WebSocket` connections. Pass the returned [`ConnectionGuard`] to
    /// [`WsStream::with_guard`] so the slot is released automatically when the socket closes.
    pub fn acquire_ws_slot(
        &self,
        key: &str,
        max_per_key: usize,
        max_global: usize,
    ) -> SlabResult<ConnectionGuard> {
        acquire_connection_slot(
            &self.ws_slots,
            key,
            max_per_key,
            max_global,
            10,
            "too many open websocket connections",
        )
    }

    fn subscribe_inner(&self, topic: &str) -> (broadcast::Receiver<RealtimeMessage>, TopicGuard) {
        {
            let guard = self
                .topics
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(tx) = guard.get(topic) {
                return (
                    tx.subscribe(),
                    TopicGuard {
                        topics: Arc::clone(&self.topics),
                        topic: topic.to_string(),
                        tracked: true,
                    },
                );
            }
        }

        let mut guard = self
            .topics
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(tx) = guard.get(topic) {
            return (
                tx.subscribe(),
                TopicGuard {
                    topics: Arc::clone(&self.topics),
                    topic: topic.to_string(),
                    tracked: true,
                },
            );
        }

        if guard.len() >= MAX_TOPICS {
            guard.retain(|_, tx| tx.receiver_count() > 0);
        }
        if guard.len() >= MAX_TOPICS {
            let (tx, rx) = broadcast::channel(1);
            drop(tx);
            return (
                rx,
                TopicGuard {
                    topics: Arc::clone(&self.topics),
                    topic: topic.to_string(),
                    tracked: false,
                },
            );
        }

        let (tx, rx) = broadcast::channel(256);
        guard.insert(topic.to_string(), tx);
        (
            rx,
            TopicGuard {
                topics: Arc::clone(&self.topics),
                topic: topic.to_string(),
                tracked: true,
            },
        )
    }

    /// Subscribe to raw broadcast messages on `topic` for custom SSE or `WebSocket` loops.
    ///
    /// Slow receivers that fall more than 256 messages behind receive `RecvError::Lagged`.
    /// Dropping the returned [`Subscription`] removes `topic` when no subscribers remain.
    pub fn subscribe(&self, topic: &str) -> Subscription {
        let (rx, guard) = self.subscribe_inner(topic);
        Subscription { rx, _guard: guard }
    }

    /// Publish a text payload to `topic` under `event` and return the active subscriber count.
    ///
    /// Returns `0` without allocating a topic entry when `topic` has no active subscribers or
    /// when `data` exceeds [`MAX_MESSAGE_DATA_BYTES`] (64 KiB). Strips `\r`, `\n`, and `\0`
    /// from `event` (falling back to `"message"`).
    pub fn publish_text(&self, topic: &str, event: &str, data: impl Into<String>) -> usize {
        let data = data.into();
        if data.len() > MAX_MESSAGE_DATA_BYTES {
            return 0;
        }
        let tx = {
            let guard = self
                .topics
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(tx) = guard.get(topic) else {
                return 0;
            };
            tx.clone()
        };
        let msg = RealtimeMessage {
            topic: topic.to_string(),
            event: sanitize_event_name(event),
            data,
        };
        tx.send(msg).unwrap_or(0)
    }

    /// Serialize `payload` as JSON and publish it to `topic` under `event`.
    ///
    /// Falls back to `"{}"` if serialization fails. Returns the active subscriber count.
    pub fn publish_json<T: Serialize>(&self, topic: &str, event: &str, payload: &T) -> usize {
        let data = serde_json::to_string(payload).unwrap_or_else(|_| "{}".into());
        self.publish_text(topic, event, data)
    }

    /// Publish an HTML fragment to `topic` under `event` for HTMX `sse-swap="<event>"` listeners.
    ///
    /// Returns the active subscriber count.
    pub fn publish_html(&self, topic: &str, event: &str, html: impl Into<String>) -> usize {
        self.publish_text(topic, event, html)
    }

    /// Track an active presence entry for `key` on `topic` and broadcast a `"presence"` update.
    ///
    /// Hold the returned [`PresenceGuard`] for the lifetime of the connection (such as an SSE or
    /// `WebSocket` task). Dropping it removes the entry and broadcasts the departure.
    pub fn track_presence(
        &self,
        topic: &str,
        key: impl Into<String>,
        meta: Value,
    ) -> PresenceGuard {
        let key = key.into();
        let conn_id = self.next_presence_id.fetch_add(1, Ordering::Relaxed);
        let entry = PresenceEntry {
            key: key.clone(),
            meta,
            joined_at: utc_now_rfc3339(),
        };

        let (tracked, entries_snapshot) = {
            let mut guard = self
                .presence
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !guard.contains_key(topic) && guard.len() >= MAX_TOPICS {
                guard.retain(|_, m| !m.is_empty());
            }
            if !guard.contains_key(topic) && guard.len() >= MAX_TOPICS {
                (false, Vec::new())
            } else {
                let map = guard.entry(topic.to_string()).or_default();
                map.insert(conn_id, entry);
                (true, sorted_presence(map))
            }
        };

        if tracked {
            self.publish_json(
                topic,
                "presence",
                &json!({
                    "topic": topic,
                    "action": "join",
                    "key": key,
                    "entries": entries_snapshot,
                }),
            );
        }

        PresenceGuard {
            realtime: self.clone(),
            topic: topic.to_string(),
            key,
            conn_id,
            tracked,
        }
    }

    /// List all currently active [`PresenceEntry`] values tracked on `topic`.
    #[must_use]
    pub fn list_presence(&self, topic: &str) -> Vec<PresenceEntry> {
        let guard = self
            .presence
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.get(topic).map_or_else(Vec::new, sorted_presence)
    }

    /// Build an Axum SSE response subscribed to `topic` with a 15-second `"ping"` keep-alive.
    ///
    /// Lagged broadcast errors are skipped so slow clients remain connected, and the topic is
    /// cleaned up automatically when the SSE stream closes.
    pub fn sse_stream(&self, topic: &str) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
        self.build_sse_stream(topic, None)
    }

    /// Build an Axum SSE response subscribed to `topic` that holds `guard` until the stream
    /// disconnects, releasing the connection slot automatically on drop.
    pub fn sse_stream_guarded(
        &self,
        topic: &str,
        guard: ConnectionGuard,
    ) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
        self.build_sse_stream(topic, Some(guard))
    }

    fn build_sse_stream(
        &self,
        topic: &str,
        conn_guard: Option<ConnectionGuard>,
    ) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
        let (rx, guard) = self.subscribe_inner(topic);
        let mut shutdown_rx = self.shutdown_receiver();
        let stream = SseTopicStream {
            inner: BroadcastStream::new(rx),
            shutdown: Box::pin(async move {
                wait_true(&mut shutdown_rx).await;
            }),
            _guard: guard,
            _conn_guard: conn_guard,
        };
        Sse::new(stream).keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(15))
                .text("ping"),
        )
    }

    /// Return a collision-free scoped handle that namespaces every topic and presence channel
    /// under `scope`.
    ///
    /// Works with any scope identifier (organization ID, account slug, workspace, or room group)
    /// without coupling to a specific tenancy schema.
    #[must_use]
    pub fn scoped(&self, scope: impl Into<String>) -> ScopedRealtime {
        ScopedRealtime {
            realtime: self.clone(),
            scope: scope.into(),
        }
    }

    /// Build a managed `WebSocket` stream subscribed to `topic` without manual `tokio::spawn` tasks.
    ///
    /// Applies [`MAX_WS_MESSAGE_BYTES`] and [`MAX_WS_FRAME_BYTES`] limits, sends periodic
    /// `WebSocket` ping frames (every 25 seconds by default), skips lagged broadcasts without
    /// dropping slow clients, and optionally holds a [`PresenceGuard`] for the lifetime of the
    /// socket. Always validate the upgrade request first with [`validate_ws_origin`].
    ///
    /// Call `.into_response()` for a broadcast-only socket, or chain [`.on_text`](WsStream::on_text)
    /// / [`.on_message`](WsStream::on_message) for bidirectional handling.
    pub fn ws_stream(&self, ws: WebSocketUpgrade, topic: impl Into<String>) -> WsStream {
        WsStream {
            realtime: self.clone(),
            ws,
            topic: topic.into(),
            max_message_size: MAX_WS_MESSAGE_BYTES,
            max_frame_size: MAX_WS_FRAME_BYTES,
            ping_interval: Duration::from_secs(25),
            presence: None,
            conn_guard: None,
            message_rate_limit: None,
        }
    }
}

/// Namespace-isolated view over [`Realtime`] created by [`Realtime::scoped`].
///
/// Every topic name is prefixed with a length-delimited scope tag (`s<len>:<scope>:<topic>`) so
/// events and presence entries cannot leak across scopes.
#[derive(Debug, Clone)]
pub struct ScopedRealtime {
    realtime: Realtime,
    scope: String,
}

impl ScopedRealtime {
    /// Return the scope identifier bound to this realtime view.
    #[must_use]
    pub fn scope(&self) -> &str {
        &self.scope
    }

    /// Return the fully qualified topic name used by the underlying [`Realtime`] hub.
    #[must_use]
    pub fn topic(&self, topic: &str) -> String {
        format!("s{}:{}:{topic}", self.scope.len(), self.scope)
    }

    /// Subscribe to the scoped `topic` and return a [`Subscription`].
    #[must_use]
    pub fn subscribe(&self, topic: &str) -> Subscription {
        let full = self.topic(topic);
        self.realtime.subscribe(&full)
    }

    /// Publish a plain text message to the scoped `topic`.
    pub fn publish_text(&self, topic: &str, event: &str, data: impl Into<String>) -> usize {
        let full = self.topic(topic);
        self.realtime.publish_text(&full, event, data)
    }

    /// Serialize `payload` as JSON and publish it to the scoped `topic`.
    pub fn publish_json<T: Serialize>(&self, topic: &str, event: &str, payload: &T) -> usize {
        let full = self.topic(topic);
        self.realtime.publish_json(&full, event, payload)
    }

    /// Publish an HTML fragment to the scoped `topic`.
    pub fn publish_html(&self, topic: &str, event: &str, html: impl Into<String>) -> usize {
        let full = self.topic(topic);
        self.realtime.publish_html(&full, event, html)
    }

    /// Register a presence entry on the scoped `topic` and return its [`PresenceGuard`].
    #[must_use]
    pub fn track_presence(
        &self,
        topic: &str,
        key: impl Into<String>,
        meta: Value,
    ) -> PresenceGuard {
        let full = self.topic(topic);
        self.realtime.track_presence(&full, key, meta)
    }

    /// List active presence entries currently tracked on the scoped `topic`.
    #[must_use]
    pub fn list_presence(&self, topic: &str) -> Vec<PresenceEntry> {
        let full = self.topic(topic);
        self.realtime.list_presence(&full)
    }

    /// Create an SSE response stream subscribed to the scoped `topic`.
    pub fn sse_stream(&self, topic: &str) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
        let full = self.topic(topic);
        self.realtime.sse_stream(&full)
    }

    /// Create an SSE response stream subscribed to the scoped `topic` that holds `guard` until
    /// disconnect.
    pub fn sse_stream_guarded(
        &self,
        topic: &str,
        guard: ConnectionGuard,
    ) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
        let full = self.topic(topic);
        self.realtime.sse_stream_guarded(&full, guard)
    }

    /// Build a managed `WebSocket` stream subscribed to the scoped `topic`.
    pub fn ws_stream(&self, ws: WebSocketUpgrade, topic: &str) -> WsStream {
        let full = self.topic(topic);
        self.realtime.ws_stream(ws, full)
    }
}

/// Handle passed to [`WsStream::on_text`] and [`WsStream::on_message`] callbacks for a connected
/// `WebSocket` client.
///
/// Cheap to clone and move into `async move` blocks. Use [`WsPeer::publish_json`] /
/// [`WsPeer::publish_text`] to broadcast to every subscriber on the room topic, or
/// [`WsPeer::send_text`] / [`WsPeer::send_json`] to reply directly to this client.
#[derive(Debug, Clone)]
pub struct WsPeer {
    realtime: Realtime,
    topic: String,
    outbound: mpsc::Sender<Message>,
}

impl WsPeer {
    /// Return the realtime topic name this `WebSocket` peer is subscribed to.
    #[must_use]
    pub fn topic(&self) -> &str {
        &self.topic
    }

    /// Return a reference to the underlying [`Realtime`] hub.
    #[must_use]
    pub fn realtime(&self) -> &Realtime {
        &self.realtime
    }

    /// Broadcast a text payload to every subscriber on this peer's topic.
    pub fn publish_text(&self, event: &str, data: impl Into<String>) -> usize {
        self.realtime.publish_text(&self.topic, event, data)
    }

    /// Serialize `payload` as JSON and broadcast it to every subscriber on this peer's topic.
    pub fn publish_json<T: Serialize>(&self, event: &str, payload: &T) -> usize {
        self.realtime.publish_json(&self.topic, event, payload)
    }

    /// Broadcast an HTML fragment to every subscriber on this peer's topic.
    pub fn publish_html(&self, event: &str, html: impl Into<String>) -> usize {
        self.realtime.publish_html(&self.topic, event, html)
    }

    /// Queue a raw `WebSocket` [`Message`] to be sent directly to this client.
    ///
    /// Returns `false` if the client socket has already closed.
    pub async fn send(&self, message: Message) -> bool {
        self.outbound.send(message).await.is_ok()
    }

    /// Queue a UTF-8 text frame to be sent directly to this client.
    ///
    /// Returns `false` if the client socket has already closed.
    pub async fn send_text(&self, text: impl Into<String>) -> bool {
        self.send(Message::Text(text.into().into())).await
    }

    /// Serialize `payload` as JSON and queue it as a text frame for this client.
    ///
    /// Returns `false` if serialization fails or the client socket has already closed.
    pub async fn send_json<T: Serialize>(&self, payload: &T) -> bool {
        let Ok(text) = serde_json::to_string(payload) else {
            return false;
        };
        self.send_text(text).await
    }

    /// Request a clean `WebSocket` close frame for this client.
    ///
    /// Returns `false` if the client socket has already closed.
    pub async fn close(&self) -> bool {
        self.send(Message::Close(None)).await
    }
}

/// Builder returned by [`Realtime::ws_stream`] for driving a topic-backed `WebSocket` in a single
/// structured async loop with zero `tokio::spawn` calls in application slabs.
pub struct WsStream {
    realtime: Realtime,
    ws: WebSocketUpgrade,
    topic: String,
    max_message_size: usize,
    max_frame_size: usize,
    ping_interval: Duration,
    presence: Option<(String, Value)>,
    conn_guard: Option<ConnectionGuard>,
    message_rate_limit: Option<(u64, Duration)>,
}

impl fmt::Debug for WsStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WsStream")
            .field("topic", &self.topic)
            .field("max_message_size", &self.max_message_size)
            .field("max_frame_size", &self.max_frame_size)
            .field("ping_interval", &self.ping_interval)
            .field("has_presence", &self.presence.is_some())
            .field("has_conn_guard", &self.conn_guard.is_some())
            .field("message_rate_limit", &self.message_rate_limit)
            .finish_non_exhaustive()
    }
}

impl WsStream {
    /// Override the maximum incoming `WebSocket` message size in bytes (defaults to
    /// [`MAX_WS_MESSAGE_BYTES`]).
    #[must_use]
    pub const fn max_message_size(mut self, bytes: usize) -> Self {
        self.max_message_size = bytes;
        self
    }

    /// Override the maximum incoming `WebSocket` frame size in bytes (defaults to
    /// [`MAX_WS_FRAME_BYTES`]).
    #[must_use]
    pub const fn max_frame_size(mut self, bytes: usize) -> Self {
        self.max_frame_size = bytes;
        self
    }

    /// Override the keep-alive `WebSocket` ping interval (defaults to 25 seconds).
    #[must_use]
    pub const fn ping_interval(mut self, interval: Duration) -> Self {
        self.ping_interval = interval;
        self
    }

    /// Automatically track a [`PresenceGuard`] for `(key, meta)` on this topic while the
    /// `WebSocket` connection stays open.
    #[must_use]
    pub fn presence(mut self, key: impl Into<String>, meta: Value) -> Self {
        self.presence = Some((key.into(), meta));
        self
    }

    /// Hold a [`ConnectionGuard`] acquired from [`Realtime::acquire_ws_slot`] for the lifetime
    /// of the upgraded `WebSocket` connection, releasing the slot automatically on disconnect.
    #[must_use]
    pub fn with_guard(mut self, guard: ConnectionGuard) -> Self {
        self.conn_guard = Some(guard);
        self
    }

    /// Cap inbound client `WebSocket` messages to at most `max_messages` per `window_secs`
    /// fixed window on this connection. Excess messages within the window are dropped without
    /// disconnecting the client.
    #[must_use]
    pub fn max_messages_per_window(mut self, max_messages: u64, window_secs: u64) -> Self {
        self.message_rate_limit = Some((max_messages, Duration::from_secs(window_secs.max(1))));
        self
    }

    /// Upgrade the connection and invoke `handler` for every incoming non-control `WebSocket`
    /// [`Message`] (`Text` or `Binary`).
    pub fn on_message<F, Fut>(self, handler: F) -> Response
    where
        F: FnMut(WsPeer, Message) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let Self {
            realtime,
            ws,
            topic,
            max_message_size,
            max_frame_size,
            ping_interval,
            presence,
            conn_guard,
            message_rate_limit,
        } = self;

        ws.max_message_size(max_message_size)
            .max_frame_size(max_frame_size)
            .on_upgrade(move |socket| {
                run_ws_loop(
                    socket,
                    realtime,
                    topic,
                    ping_interval,
                    presence,
                    conn_guard,
                    message_rate_limit,
                    handler,
                )
            })
    }

    /// Upgrade the connection and invoke `handler` for every incoming UTF-8 `WebSocket` text frame.
    pub fn on_text<F, Fut>(self, mut handler: F) -> Response
    where
        F: FnMut(WsPeer, String) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.on_message(move |peer, msg| {
            let fut = match msg {
                Message::Text(text) => Some(handler(peer, text.to_string())),
                _ => None,
            };
            async move {
                if let Some(fut) = fut {
                    fut.await;
                }
            }
        })
    }
}

impl IntoResponse for WsStream {
    fn into_response(self) -> Response {
        self.on_message(|_peer, _msg| async {})
    }
}

/// Format a [`RealtimeMessage`] into the standard JSON envelope sent over `WebSocket` text frames:
/// `{"event": "<event>", "data": <parsed JSON or string>}`.
#[must_use]
pub fn format_ws_envelope(msg: &RealtimeMessage) -> String {
    let data = serde_json::from_str::<Value>(&msg.data)
        .unwrap_or_else(|_| Value::String(msg.data.clone()));
    json!({
        "event": msg.event,
        "data": data,
    })
    .to_string()
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal helper bundling WebSocket upgrade state"
)]
async fn run_ws_loop<F, Fut>(
    socket: WebSocket,
    realtime: Realtime,
    topic: String,
    ping_interval_dur: Duration,
    presence: Option<(String, Value)>,
    _conn_guard: Option<ConnectionGuard>,
    message_rate_limit: Option<(u64, Duration)>,
    mut on_message: F,
) where
    F: FnMut(WsPeer, Message) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let mut sub = realtime.subscribe(&topic);
    let _presence_guard = presence.map(|(key, meta)| realtime.track_presence(&topic, key, meta));
    let (direct_tx, mut direct_rx) = mpsc::channel::<Message>(64);
    let (writer_done_tx, mut writer_done_rx) = watch::channel(false);
    let mut writer_shutdown_rx = realtime.shutdown_receiver();
    let mut reader_shutdown_rx = realtime.shutdown_receiver();
    let peer = WsPeer {
        realtime,
        topic,
        outbound: direct_tx,
    };

    let safe_ping = if ping_interval_dur.is_zero() {
        Duration::from_secs(25)
    } else {
        ping_interval_dur
    };
    let mut ping_interval = tokio::time::interval(safe_ping);
    ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ping_interval.tick().await;

    let (mut ws_sink, mut ws_stream) = socket.split();

    let writer = async move {
        loop {
            tokio::select! {
                biased;
                () = wait_true(&mut writer_shutdown_rx) => {
                    let _ = ws_sink.send(Message::Close(None)).await;
                    break;
                }
                maybe_direct = direct_rx.recv() => match maybe_direct {
                    Some(msg) => {
                        let is_close = matches!(msg, Message::Close(_));
                        if ws_sink.send(msg).await.is_err() || is_close {
                            break;
                        }
                    }
                    None => break,
                },
                _ = ping_interval.tick() => {
                    if ws_sink.send(Message::Ping(Vec::new().into())).await.is_err() {
                        break;
                    }
                },
                recv = sub.recv() => match recv {
                    Ok(msg) => {
                        let envelope = format_ws_envelope(&msg);
                        if ws_sink.send(Message::Text(envelope.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        // Skip lagged broadcasts so slow WebSocket clients stay connected.
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                },
            }
        }
        let _ = writer_done_tx.send(true);
    };

    let reader = async move {
        let peer = peer;
        let mut msg_window_start = Instant::now();
        let mut msg_window_count = 0u64;
        loop {
            tokio::select! {
                biased;
                () = wait_true(&mut reader_shutdown_rx) => break,
                () = wait_true(&mut writer_done_rx) => break,
                incoming = ws_stream.next() => match incoming {
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    Some(Ok(msg)) => {
                        if let Some((max_msgs, window)) = message_rate_limit {
                            let now = Instant::now();
                            if now.saturating_duration_since(msg_window_start) >= window {
                                msg_window_start = now;
                                msg_window_count = 0;
                            }
                            if msg_window_count >= max_msgs {
                                continue;
                            }
                            msg_window_count += 1;
                        }
                        on_message(peer.clone(), msg).await;
                    }
                },
            }
        }
        drop(peer);
    };

    tokio::join!(writer, reader);
}

/// Validate `WebSocket` upgrade request headers against Cross-Site WebSocket Hijacking (CSWSH).
///
/// Requires a valid `Origin` header (`scheme://host[:port]` with no path, query, or userinfo).
/// Explicitly allowlisted origins in `allowed_origins` (case-insensitive) are accepted even when
/// `Sec-Fetch-Site: cross-site` is present. Otherwise rejects `Sec-Fetch-Site: cross-site` and
/// requires the `Origin` authority (`host[:port]`) to match the request `Host` header.
#[must_use]
pub fn validate_ws_origin(headers: &HeaderMap, allowed_origins: &[String]) -> bool {
    let Some(origin_raw) = headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("null"))
    else {
        return false;
    };

    let Ok(origin_uri) = origin_raw.parse::<Uri>() else {
        return false;
    };
    let Some(scheme) = origin_uri.scheme_str() else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    if origin_uri.query().is_some()
        || (!origin_uri.path().is_empty() && origin_uri.path() != "/")
        || origin_raw.ends_with('/')
    {
        return false;
    }
    let Some(authority) = origin_uri.authority() else {
        return false;
    };
    if authority.as_str().contains('@') {
        return false;
    }

    if allowed_origins
        .iter()
        .any(|allowed| allowed.trim().eq_ignore_ascii_case(origin_raw))
    {
        return true;
    }

    if headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("cross-site"))
    {
        return false;
    }

    let Some(host_raw) = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
    else {
        return false;
    };

    authorities_match(scheme, authority.as_str(), host_raw)
}

fn authorities_match(scheme: &str, origin_authority: &str, host_header: &str) -> bool {
    if origin_authority.eq_ignore_ascii_case(host_header) {
        return true;
    }
    let default_port = if scheme.eq_ignore_ascii_case("https") {
        ":443"
    } else {
        ":80"
    };
    let norm_origin = origin_authority
        .strip_suffix(default_port)
        .unwrap_or(origin_authority);
    let norm_host = host_header
        .strip_suffix(default_port)
        .unwrap_or(host_header);
    norm_origin.eq_ignore_ascii_case(norm_host)
}

fn sanitize_event_name(event: &str) -> String {
    let clean: String = event
        .chars()
        .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
        .collect();
    if clean.trim().is_empty() {
        "message".to_string()
    } else {
        clean
    }
}

fn sorted_presence(map: &HashMap<u64, PresenceEntry>) -> Vec<PresenceEntry> {
    let mut entries: Vec<PresenceEntry> = map.values().cloned().collect();
    entries.sort_by(|a, b| a.joined_at.cmp(&b.joined_at).then(a.key.cmp(&b.key)));
    entries
}

fn utc_now_rfc3339() -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs();
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;

    // Howard Hinnant's civil_from_days algorithm (days since 1970-01-01).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = u64::try_from(z - era * 146_097).unwrap_or(0);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = i64::try_from(yoe).unwrap_or(0) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };

    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn publish_without_subscribers_does_not_leak_topics() {
        let rt = Realtime::new();
        for i in 0..500 {
            let count = rt.publish_text(&format!("ephemeral:{i}"), "ping", "hi");
            assert_eq!(count, 0);
        }
        assert_eq!(rt.active_topic_count(), 0);
    }

    #[tokio::test]
    async fn dropping_last_subscriber_removes_topic() {
        let rt = Realtime::new();
        {
            let mut sub1 = rt.subscribe("room:1");
            let mut sub2 = rt.subscribe("room:1");
            assert_eq!(rt.active_topic_count(), 1);
            assert_eq!(rt.publish_text("room:1", "msg", "hello"), 2);
            assert_eq!(sub1.recv().await.unwrap().data, "hello");
            assert_eq!(sub2.recv().await.unwrap().data, "hello");
            drop(sub1);
            assert_eq!(rt.active_topic_count(), 1);
        }
        assert_eq!(rt.active_topic_count(), 0);
    }

    #[tokio::test]
    async fn sanitizes_event_names_and_enforces_payload_limit() {
        let rt = Realtime::new();
        let mut sub = rt.subscribe("room:sec");

        assert_eq!(
            rt.publish_text("room:sec", "evil\r\ndata: injected\0", "ok"),
            1
        );
        let msg = sub.recv().await.unwrap();
        assert!(!msg.event.contains('\r'));
        assert!(!msg.event.contains('\n'));
        assert!(!msg.event.contains('\0'));

        assert_eq!(rt.publish_text("room:sec", "\r\n\0", "fallback"), 1);
        let msg2 = sub.recv().await.unwrap();
        assert_eq!(msg2.event, "message");

        let oversized = "a".repeat(MAX_MESSAGE_DATA_BYTES + 1);
        assert_eq!(rt.publish_text("room:sec", "big", oversized), 0);
    }

    #[tokio::test]
    async fn presence_tracks_lists_and_broadcasts_on_join_and_drop() {
        let rt = Realtime::new();
        let mut sub = rt.subscribe("room:lobby");

        {
            let _g1 = rt.track_presence("room:lobby", "usr_1", json!({ "name": "Alice" }));
            let join_msg = sub.recv().await.unwrap();
            assert_eq!(join_msg.event, "presence");
            assert!(join_msg.data.contains("\"action\":\"join\""));
            assert!(join_msg.data.contains("usr_1"));

            let list = rt.list_presence("room:lobby");
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].key, "usr_1");
            assert_eq!(list[0].meta, json!({ "name": "Alice" }));
            assert!(list[0].joined_at.ends_with('Z'));
        }

        let leave_msg = sub.recv().await.unwrap();
        assert_eq!(leave_msg.event, "presence");
        assert!(leave_msg.data.contains("\"action\":\"leave\""));
        assert_eq!(rt.list_presence("room:lobby"), Vec::new());
    }

    #[test]
    fn validate_ws_origin_blocks_cswsh_and_allows_same_or_configured_origin() {
        // Same-origin passes
        let mut same = HeaderMap::new();
        same.insert(header::HOST, HeaderValue::from_static("app.example.com"));
        same.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://app.example.com"),
        );
        same.insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
        assert!(validate_ws_origin(&same, &[]));

        // Cross-site Sec-Fetch-Site rejected even if Origin matches Host
        let mut cross_site = same.clone();
        cross_site.insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
        assert!(!validate_ws_origin(&cross_site, &[]));

        // Mismatched Origin rejected unless allowlisted
        let mut evil = HeaderMap::new();
        evil.insert(header::HOST, HeaderValue::from_static("app.example.com"));
        evil.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://evil.test"),
        );
        assert!(!validate_ws_origin(&evil, &[]));
        assert!(validate_ws_origin(
            &evil,
            &["https://evil.test".to_string()]
        ));

        // Missing or null Origin rejected
        let mut missing = HeaderMap::new();
        missing.insert(header::HOST, HeaderValue::from_static("app.example.com"));
        assert!(!validate_ws_origin(&missing, &[]));
        missing.insert(header::ORIGIN, HeaderValue::from_static("null"));
        assert!(!validate_ws_origin(&missing, &[]));
    }

    #[test]
    fn format_ws_envelope_preserves_json_and_wraps_plain_text() {
        let json_msg = RealtimeMessage {
            topic: "room:1".to_string(),
            event: "presence.typing".to_string(),
            data: r#"{"user":"Ada"}"#.to_string(),
        };
        let parsed: Value = serde_json::from_str(&format_ws_envelope(&json_msg)).unwrap();
        assert_eq!(parsed["event"], "presence.typing");
        assert_eq!(parsed["data"]["user"], "Ada");

        let text_msg = RealtimeMessage {
            topic: "room:1".to_string(),
            event: "notice".to_string(),
            data: "hello world".to_string(),
        };
        let parsed_text: Value = serde_json::from_str(&format_ws_envelope(&text_msg)).unwrap();
        assert_eq!(parsed_text["event"], "notice");
        assert_eq!(parsed_text["data"], "hello world");
    }

    async fn read_ws_text_frame(stream: &mut tokio::net::TcpStream) -> String {
        use tokio::io::AsyncReadExt as _;

        loop {
            let mut header = [0u8; 2];
            stream.read_exact(&mut header).await.unwrap();
            let opcode = header[0] & 0x0f;
            let len_byte = header[1] & 0x7f;
            let payload_len = match len_byte {
                126 => {
                    let mut ext = [0u8; 2];
                    stream.read_exact(&mut ext).await.unwrap();
                    usize::from(u16::from_be_bytes(ext))
                }
                127 => {
                    let mut ext = [0u8; 8];
                    stream.read_exact(&mut ext).await.unwrap();
                    usize::try_from(u64::from_be_bytes(ext)).unwrap()
                }
                n => usize::from(n),
            };
            let mut payload = vec![0u8; payload_len];
            stream.read_exact(&mut payload).await.unwrap();
            if opcode == 0x1 {
                return String::from_utf8(payload).unwrap();
            }
        }
    }

    async fn write_masked_ws_frame(stream: &mut tokio::net::TcpStream, opcode: u8, payload: &[u8]) {
        use tokio::io::AsyncWriteExt as _;

        let mask = [0x12u8, 0x34, 0x56, 0x78];
        let mut frame = Vec::with_capacity(6 + payload.len());
        frame.push(0x80 | (opcode & 0x0f));
        assert!(payload.len() < 126);
        frame.push(0x80 | u8::try_from(payload.len()).unwrap());
        frame.extend_from_slice(&mask);
        for (idx, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask[idx % 4]);
        }
        stream.write_all(&frame).await.unwrap();
    }

    #[tokio::test]
    async fn ws_stream_handles_bidirectional_messages_direct_replies_and_presence_cleanup() {
        use axum::routing::get;
        use axum::Router;
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let rt = Realtime::new();
        let rt_route = rt.clone();
        let app = Router::new().route(
            "/ws",
            get(move |ws: WebSocketUpgrade| {
                let rt = rt_route.clone();
                async move {
                    rt.ws_stream(ws, "room:42")
                        .presence("usr_ada", json!({ "name": "Ada" }))
                        .on_text(|peer, text| async move {
                            if text.trim() == "typing" {
                                peer.publish_json("presence.typing", &json!({ "user": "Ada" }));
                                let _ = peer.send_json(&json!({ "ack": true })).await;
                            }
                        })
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
        let req = format!(
            "GET /ws HTTP/1.1\r\n\
             Host: {addr}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        client.write_all(req.as_bytes()).await.unwrap();

        // Read HTTP 101 response headers until `\r\n\r\n`
        let mut resp_buf = Vec::new();
        let mut byte = [0u8; 1];
        while !resp_buf.ends_with(b"\r\n\r\n") {
            client.read_exact(&mut byte).await.unwrap();
            resp_buf.push(byte[0]);
        }
        let resp_head = String::from_utf8(resp_buf).unwrap();
        assert!(
            resp_head.starts_with("HTTP/1.1 101"),
            "unexpected handshake: {resp_head}"
        );

        // First frame broadcast on connect is the presence join event
        let join_frame = read_ws_text_frame(&mut client).await;
        let join_json: Value = serde_json::from_str(&join_frame).unwrap();
        assert_eq!(join_json["event"], "presence");
        assert_eq!(join_json["data"]["action"], "join");
        assert_eq!(rt.list_presence("room:42").len(), 1);

        // Send a client text frame and verify both the direct ack and the topic broadcast arrive
        write_masked_ws_frame(&mut client, 0x1, b"typing").await;
        let frame_a = read_ws_text_frame(&mut client).await;
        let frame_b = read_ws_text_frame(&mut client).await;
        let frames = [frame_a, frame_b];
        assert!(
            frames.iter().any(|f| f.contains("\"ack\":true")),
            "missing direct ack frame: {frames:?}"
        );
        assert!(
            frames.iter().any(|f| f.contains("\"presence.typing\"")),
            "missing broadcast typing frame: {frames:?}"
        );

        // Send Close frame and verify presence and topic subscription clean up cleanly
        write_masked_ws_frame(&mut client, 0x8, &[]).await;
        drop(client);

        for _ in 0..40 {
            if rt.active_topic_count() == 0 && rt.list_presence("room:42").is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(rt.active_topic_count(), 0);
        assert_eq!(rt.list_presence("room:42"), Vec::new());

        server.abort();
    }

    #[tokio::test]
    async fn shutdown_before_subscribe_persists_flag_and_closes_sse_immediately() {
        use axum::response::IntoResponse as _;

        let rt = Realtime::new();
        // No receivers exist yet; `shutdown()` must still flip the stored watch value to `true`.
        rt.shutdown();
        assert!(*rt.shutdown_receiver().borrow());

        let resp = rt.sse_stream("status:global").into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);
        let bytes = tokio::time::timeout(
            Duration::from_secs(2),
            axum::body::to_bytes(resp.into_body(), 1024),
        )
        .await
        .expect("SSE stream must terminate immediately after prior shutdown()")
        .expect("body read failed");
        assert!(bytes.is_empty());
        assert_eq!(rt.active_topic_count(), 0);
    }

    #[tokio::test]
    async fn scoped_realtime_isolates_topics_and_presence_between_scopes() {
        let rt = Realtime::new();
        let org_a = rt.scoped("org_a");
        let org_b = rt.scoped("org_b");

        assert_ne!(rt.scoped("a").topic("b:c"), rt.scoped("a:b").topic("c"));

        let mut rx_a = org_a.subscribe("status");
        let mut rx_b = org_b.subscribe("status");
        let _guard_a = org_a.track_presence("status", "usr_1", json!({ "name": "Alice" }));
        let _guard_b = org_b.track_presence("status", "usr_2", json!({ "name": "Bob" }));

        assert_eq!(org_a.list_presence("status").len(), 1);
        assert_eq!(org_a.list_presence("status")[0].key, "usr_1");
        assert_eq!(org_b.list_presence("status").len(), 1);
        assert_eq!(org_b.list_presence("status")[0].key, "usr_2");

        // Drain presence join events before publishing a scoped message.
        let _ = rx_a.try_recv();
        let _ = rx_b.try_recv();

        assert_eq!(org_a.publish_text("status", "refresh", "only-a"), 1);
        let msg_a = rx_a.recv().await.unwrap();
        assert_eq!(msg_a.event, "refresh");
        assert_eq!(msg_a.data, "only-a");
        assert!(rx_b.try_recv().is_err());
    }

    #[test]
    fn connection_slots_enforce_per_key_and_global_caps_and_release_on_drop() {
        let rt = Realtime::new();

        let g1 = rt.acquire_sse_slot("1.1.1.1", 2, 3).unwrap();
        let g2 = rt.acquire_sse_slot("1.1.1.1", 2, 3).unwrap();
        assert_eq!(rt.active_sse_connections(), 2);

        // Per-key limit reached for 1.1.1.1
        assert_eq!(
            rt.acquire_sse_slot("1.1.1.1", 2, 3)
                .unwrap_err()
                .status_code(),
            axum::http::StatusCode::TOO_MANY_REQUESTS
        );

        // Another IP can still acquire up to global cap (3)
        let g3 = rt.acquire_sse_slot("2.2.2.2", 2, 3).unwrap();
        assert_eq!(rt.active_sse_connections(), 3);
        assert_eq!(
            rt.acquire_sse_slot("3.3.3.3", 2, 3)
                .unwrap_err()
                .status_code(),
            axum::http::StatusCode::TOO_MANY_REQUESTS
        );

        // Dropping releases slots cleanly
        drop(g1);
        assert_eq!(rt.active_sse_connections(), 2);
        let g4 = rt.acquire_sse_slot("1.1.1.1", 2, 3).unwrap();
        assert_eq!(rt.active_sse_connections(), 3);
        drop((g2, g3, g4));
        assert_eq!(rt.active_sse_connections(), 0);

        // WS slots are tracked independently from SSE slots
        let w1 = rt.acquire_ws_slot("1.1.1.1", 1, 2).unwrap();
        assert_eq!(rt.active_ws_connections(), 1);
        assert_eq!(rt.active_sse_connections(), 0);
        assert!(rt.acquire_ws_slot("1.1.1.1", 1, 2).is_err());
        drop(w1);
        assert_eq!(rt.active_ws_connections(), 0);
    }

    #[tokio::test]
    async fn sse_stream_guarded_releases_slot_when_stream_closes() {
        use axum::response::IntoResponse as _;

        let rt = Realtime::new();
        let guard = rt.acquire_sse_slot("10.0.0.1", 1, 4).unwrap();
        assert_eq!(rt.active_sse_connections(), 1);

        let resp = rt.sse_stream_guarded("alerts", guard).into_response();
        assert_eq!(rt.active_sse_connections(), 1);
        rt.shutdown();
        let _ = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
        assert_eq!(rt.active_sse_connections(), 0);
    }
}
