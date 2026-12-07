//! HTTP router assembly, shared application context, background job dispatch, rate limiting, and built-in endpoints for Slabs.
//!
//! # What this crate owns
//!
//! - Types: [`AppCtx`], [`ClientIp`], [`SlabDef`], [`JobDef`], [`JobHandlerFn`], [`ScheduleDef`], [`JobRegistry`], and [`RateLimiter`].
//! - Crawler discovery files: [`Sitemap`] and [`SitemapUrl`] for `sitemap.xml`, and [`RobotsTxt`] and [`RobotsGroup`] for `robots.txt`. Their `respond` methods set `Cache-Control` from [`AppCtx::cache_control_for_public_urls`].
//! - Helpers: [`client_ip`] for proxy-aware IP extraction, and [`build_router`], which combines discovered slabs, built-in endpoints, and the Tower middleware stack into an [`axum::Router`].
//! - Built-in routes mounted automatically by [`build_router`]:
//!   - `GET /health` and `GET /_slabs/health`: pings the database with `SELECT 1` and returns `{"status": "ok", "app": "<app_name>"}`.
//!   - `GET /health/live`: liveness probe returning `200 OK` JSON `{"status": "ok"}`.
//!   - `GET /health/ready`: readiness probe returning `503 Service Unavailable` when draining or when `SELECT 1` on the read pool fails, otherwise `200 OK`.
//!   - `GET /_slabs/metrics`: Prometheus text (or JSON when `Accept: application/json`) metrics covering HTTP counts, per-route latency histograms (`p50`/`p95`/`p99`), open incident count, job queue stats, and active realtime topics. In staging/production, returns `404` unless `metrics_token` is set, and requires `Authorization: Bearer <token>` in constant time.
//!   - `GET /_slabs/incidents`, `GET /_slabs/incidents/{id}`, `GET /_slabs/incidents/{id}/attachments/{blob_id}`, and `POST /_slabs/incidents/{id}/resolve`: agent-oriented runtime incident inbox guarded by dev/test mode or constant-time `SLABS_METRICS_TOKEN` (`Authorization: Bearer <token>`).
//!   - Dev/test only (`env.is_dev_or_test()`): `GET /_slabs/manifest`, `GET /_slabs/openapi.json`, and `GET /_slabs/mail`.
//!   - `GET /_slabs/vendor/{*path}`: serves embedded `basecoat.min.css` (with `@view-transition { navigation: auto; }`), `basecoat.min.js`, `htmx.min.js`, `htmx-ext-sse.js`, `idiomorph-ext.min.js`, `alpine.min.js`, and `sw-register.js` with `ETag` and `Cache-Control: public, max-age=86400`.
//!   - `GET /assets/{hash}/{*path}`: serves content-hashed static files from `ctx.assets` with `Cache-Control: public, max-age=31536000, immutable` and a sandbox CSP on SVG/HTML/XHTML assets.
//!   - Static HTML error pages for browser `Accept: text/html` responses (404, 422, 500, and the other statuses `SlabError` returns). `public/{status}.html` replaces a built-in page; `public/500.html` also covers other 5xx responses. JSON clients and responses that are already `text/html` are unchanged.
//!
//! # Agent invariants
//!
//! - Use Axum 0.8 `{param}` and `{*wildcard}` path syntax in [`SlabDef`] constructors. Do not use `:param` or `*wildcard`.
//! - Multiple slabs may register the same path with different HTTP verbs (for example `GET /api/rooms` and `POST /api/rooms`). [`build_router`] groups slabs by path and merges each [`axum::routing::MethodRouter`] automatically.
//! - Call `ctx.rate_limit.check(key, max_requests, window_secs)?` explicitly in auth or sensitive slabs. `RateLimiter` is bounded in memory (50,000 entries max) and returns HTTP 429 (`SlabError::TooManyRequests`) with a `Retry-After` header.
//! - Pass a [`tokio::sync::watch::Receiver<bool>`] to [`JobRegistry::spawn_workers_with_shutdown`] and [`JobRegistry::spawn_schedules_with_shutdown`] so workers and schedules stop cleanly during shutdown.
//! - [`JobRegistry::new`] always registers the built-in `slabs.deliver_webhook` handler unless an application job overrides that name.
//!
//! # Example
//!
//! ```rust,no_run
//! use axum::{extract::{Path, State}, Json};
//! use serde_json::{json, Value};
//! use slabs_core::SlabResult;
//! use slabs_http::{build_router, AppCtx, SlabDef};
//!
//! pub fn slab() -> SlabDef {
//!     SlabDef::post("/api/rooms/{room_id}/messages", handle)
//!         .name("messages.create")
//!         .summary("Post a message to a room")
//! }
//!
//! async fn handle(
//!     State(ctx): State<AppCtx>,
//!     Path(room_id): Path<String>,
//! ) -> SlabResult<Json<Value>> {
//!     ctx.rate_limit.check(&format!("room_msg:{room_id}"), 30, 60)?;
//!     Ok(Json(json!({ "room_id": room_id })))
//! }
//!
//! fn assemble(ctx: AppCtx) -> axum::Router {
//!     build_router(ctx, vec![slab()], &[])
//! }
//! ```

use axum::{
    body::Bytes,
    extract::{
        rejection::{FormRejection, JsonRejection, QueryRejection},
        ConnectInfo, DefaultBodyLimit, Form, FromRequest, FromRequestParts, MatchedPath, Path,
        Query, Request, State,
    },
    handler::Handler,
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put, MethodRouter},
    Json, Router,
};
use chrono::{DateTime, Duration as ChronoDuration, SecondsFormat, Utc};
use futures_util::{future::BoxFuture, FutureExt as _};
use hmac::{Hmac, Mac as _};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use slabs_assets::Assets;
use slabs_auth::Auth;
use slabs_cache::{Cache, ScopedCache};
use slabs_core::{
    AppConfig, AppEnv, AppManifest, Clock, JobMeta, RouteMeta, SlabError, SlabResult,
};
use slabs_db::{AuditLog, Db, IncidentInput, IncidentOutcome, IncidentRecord, Incidents};
use slabs_jobs::{ClaimFilter, JobRecord, Jobs, WorkerPool};
use slabs_mail::{Email, MailTransport, Mailer};
use slabs_realtime::{Realtime, ScopedRealtime};
use slabs_storage::{S3Config, ScopedStorage, Storage, StorageBackend};
use slabs_webhooks::{ScopedWebhooks, Webhooks};
use std::collections::{btree_map::Entry, BTreeMap, HashMap, HashSet};
use std::fmt::{self, Write as _};
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tower_http::{
    compression::CompressionLayer,
    cors::{AllowOrigin, CorsLayer},
    limit::RequestBodyLimitLayer,
    request_id::{MakeRequestId, PropagateRequestIdLayer, RequestId, SetRequestIdLayer},
    set_header::SetResponseHeaderLayer,
    trace::TraceLayer,
};

mod discovery;
mod error_pages;

pub use discovery::{RobotsGroup, RobotsTxt, Sitemap, SitemapUrl};

type HmacSha256 = Hmac<Sha256>;

const MAX_RATE_LIMIT_NAMESPACES: usize = 64;
const MAX_RATE_LIMIT_KEYS_PER_NAMESPACE: usize = 16_384;
const MAX_RATE_LIMIT_WINDOW_SECS: u64 = 31 * 24 * 60 * 60;
const RATE_LIMIT_EVICTION_BATCH: usize = MAX_RATE_LIMIT_KEYS_PER_NAMESPACE / 16;
const INCIDENT_PROTOCOL_VERSION: &str = "slabs.incident.v1";
const MAX_TRACKED_ROUTES: usize = 2048;
const HOUSEKEEPING_STARTUP_DELAY_SECS: u64 = 5;
const HOUSEKEEPING_INTERVAL_SECS: u64 = 3600;
const LATENCY_BUCKETS_MS: [u64; 8] = [10, 25, 50, 100, 250, 500, 1000, 2500];
const BASECOAT_CSS: &str = concat!(
    "@view-transition { navigation: auto; }\n",
    "@media (prefers-reduced-motion: reduce) { @view-transition { navigation: none; } ",
    "::view-transition-group(*) { animation: none; } }\n",
    include_str!("../assets/vendor/basecoat.min.css"),
    "\n",
    include_str!("../assets/vendor/basecoat-system-dark.css")
);

/// Generates time-sortable prefixed ULID `X-Request-Id` headers (`req_01j...`).
#[derive(Clone, Default)]
struct MakeUlidRequestId;

impl MakeRequestId for MakeUlidRequestId {
    fn make_request_id<B>(&mut self, _request: &http::Request<B>) -> Option<RequestId> {
        let id = slabs_core::id::new("req");
        HeaderValue::from_str(&id).ok().map(RequestId::new)
    }
}

#[derive(Debug, Clone, Copy)]
struct RateLimitBucket {
    used: u64,
    limit: u64,
    expires_at: DateTime<Utc>,
}

impl RateLimitBucket {
    const fn is_exhausted(&self) -> bool {
        self.used >= self.limit
    }

    /// Share of the limit already used, as a fixed-point fraction for ordering evictions.
    fn usage_ratio(&self) -> u128 {
        (u128::from(self.used) << 32) / u128::from(self.limit.max(1))
    }
}

#[derive(Debug, Default)]
struct RateLimiterState {
    namespaces: HashMap<String, HashMap<String, RateLimitBucket>>,
}

/// Explicit in-memory fixed-window rate limiter for auth and sensitive slabs.
///
/// Keys live in isolated namespaces (up to 64 namespaces with 16,384 keys each), so traffic on
/// one endpoint cannot evict or lock out the buckets of another. When a namespace is full,
/// expired buckets are dropped first, then the least-used bucket that is still under its limit.
/// Buckets that have reached their limit are never evicted, so flooding a namespace with fresh
/// keys cannot reset a throttled caller. If every bucket in a full namespace is at its limit,
/// new keys in that namespace are rejected with HTTP 429 until windows expire. Windows are
/// clamped to `1..=31` days. Shares the application [`Clock`] so tests can advance time
/// deterministically.
#[derive(Debug, Clone)]
pub struct RateLimiter {
    clock: Clock,
    state: Arc<Mutex<RateLimiterState>>,
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl RateLimiter {
    /// Create a new empty in-memory rate limiter backed by [`Clock::system`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_clock(Clock::system())
    }

    /// Create a new empty in-memory rate limiter backed by an injectable [`Clock`].
    #[must_use]
    pub fn with_clock(clock: Clock) -> Self {
        Self {
            clock,
            state: Arc::new(Mutex::new(RateLimiterState::default())),
        }
    }

    /// Increment the counter for `key` in the default namespace by `1` and return the remaining
    /// quota for the current window.
    ///
    /// Returns HTTP 429 (`SlabError::TooManyRequests`) with a `Retry-After` duration when `key`
    /// reaches `max_requests` within `window_secs`.
    pub fn check(&self, key: &str, max_requests: u64, window_secs: u64) -> SlabResult<u64> {
        self.check_cost_in("", key, 1, max_requests, window_secs)
    }

    /// Charge `cost` units against `key` in the default namespace and return the remaining quota
    /// for the current window.
    pub fn check_cost(
        &self,
        key: &str,
        cost: u64,
        max_requests: u64,
        window_secs: u64,
    ) -> SlabResult<u64> {
        self.check_cost_in("", key, cost, max_requests, window_secs)
    }

    /// Increment the counter for `key` inside an isolated `namespace` by `1` and return the
    /// remaining quota for the current window.
    ///
    /// Each namespace keeps its own key cap, so high-cardinality traffic on a public endpoint
    /// cannot evict or starve auth and admin buckets.
    pub fn check_in(
        &self,
        namespace: &str,
        key: &str,
        max_requests: u64,
        window_secs: u64,
    ) -> SlabResult<u64> {
        self.check_cost_in(namespace, key, 1, max_requests, window_secs)
    }

    /// Charge `cost` units against `key` inside an isolated `namespace` and return the remaining
    /// quota for the current window.
    ///
    /// A `cost` of `0` reports the remaining quota without charging it.
    pub fn check_cost_in(
        &self,
        namespace: &str,
        key: &str,
        cost: u64,
        max_requests: u64,
        window_secs: u64,
    ) -> SlabResult<u64> {
        let now = self.clock.now();
        let window_secs = window_secs.clamp(1, MAX_RATE_LIMIT_WINDOW_SECS);
        // Clamped to 31 days, so the conversion and the addition below cannot overflow.
        let window = ChronoDuration::seconds(i64::try_from(window_secs).unwrap_or(i64::MAX));
        let retry_after = |expires_at: DateTime<Utc>| {
            u64::try_from((expires_at - now).num_seconds().max(1)).unwrap_or(window_secs)
        };
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        if !guard.namespaces.contains_key(namespace)
            && guard.namespaces.len() >= MAX_RATE_LIMIT_NAMESPACES
        {
            guard.namespaces.retain(|_, buckets| {
                buckets.retain(|_, bucket| bucket.expires_at > now);
                !buckets.is_empty()
            });
            if guard.namespaces.len() >= MAX_RATE_LIMIT_NAMESPACES {
                // Namespaces are chosen by application code, so running out of them is a
                // programming error rather than an attack; refuse instead of dropping live state.
                tracing::error!(
                    namespace,
                    max = MAX_RATE_LIMIT_NAMESPACES,
                    "rate limiter namespace cap reached"
                );
                return Err(SlabError::too_many_requests(
                    window_secs,
                    "rate limit exceeded, please try again shortly",
                ));
            }
        }

        let buckets = guard.namespaces.entry(namespace.to_owned()).or_default();

        if let Some(bucket) = buckets.get_mut(key) {
            if bucket.expires_at <= now {
                bucket.used = 0;
                bucket.expires_at = now + window;
            }
            bucket.limit = max_requests;
            if bucket.used.saturating_add(cost) > max_requests
                || (cost == 0 && bucket.used >= max_requests)
            {
                return Err(SlabError::too_many_requests(
                    retry_after(bucket.expires_at),
                    "rate limit exceeded, please try again shortly",
                ));
            }
            bucket.used += cost;
            return Ok(max_requests - bucket.used);
        }

        if max_requests == 0 || cost > max_requests {
            return Err(SlabError::too_many_requests(
                window_secs,
                "rate limit exceeded, please try again shortly",
            ));
        }

        if cost == 0 {
            return Ok(max_requests);
        }

        if buckets.len() >= MAX_RATE_LIMIT_KEYS_PER_NAMESPACE {
            buckets.retain(|_, bucket| bucket.expires_at > now);
        }
        if buckets.len() >= MAX_RATE_LIMIT_KEYS_PER_NAMESPACE {
            // Evict a batch of buckets that are still under their limit, starting with the ones
            // that have used the smallest share of it and, among equals, the newest. An attacker's
            // own flood keys are therefore always evicted before an older bucket with the same
            // usage, and at most half of the candidates go per batch, so every evicted bucket
            // leaves behind at least one bucket that has used as much of its limit. When fewer
            // than two candidates remain, the new key is refused instead. Batching means a flood
            // pays for one scan per batch instead of one per request.
            let mut candidates: Vec<(u128, std::cmp::Reverse<DateTime<Utc>>, String)> = buckets
                .iter()
                .filter(|(_, bucket)| !bucket.is_exhausted())
                .map(|(k, bucket)| {
                    (
                        bucket.usage_ratio(),
                        std::cmp::Reverse(bucket.expires_at),
                        k.clone(),
                    )
                })
                .collect();
            let batch = RATE_LIMIT_EVICTION_BATCH.min(candidates.len() / 2);
            if batch == 0 {
                let soonest = buckets
                    .values()
                    .map(|bucket| bucket.expires_at)
                    .min()
                    .unwrap_or(now + window);
                return Err(SlabError::too_many_requests(
                    retry_after(soonest),
                    "rate limit exceeded, please try again shortly",
                ));
            }
            candidates.select_nth_unstable(batch - 1);
            candidates.truncate(batch);
            for (_, _, evict_key) in candidates {
                buckets.remove(&evict_key);
            }
        }

        buckets.insert(
            key.to_owned(),
            RateLimitBucket {
                used: cost,
                limit: max_requests,
                expires_at: now + window,
            },
        );
        Ok(max_requests - cost)
    }

    /// Enforce both a per-IP rate limit and a per-account rate limit in a single call.
    ///
    /// Checks `ip_key` against `ip_limit` first (so an already-blocked IP cannot burn a victim's
    /// account quota), then checks `account_key` against `account_limit`, both over `window_secs`.
    pub fn check_pair(
        &self,
        ip_key: &str,
        ip_limit: u32,
        account_key: &str,
        account_limit: u32,
        window_secs: u64,
    ) -> SlabResult<()> {
        self.check(ip_key, u64::from(ip_limit), window_secs)?;
        self.check(account_key, u64::from(account_limit), window_secs)?;
        Ok(())
    }
}

/// Axum request-parts extractor resolving the client's IP address via [`client_ip`].
///
/// Honors proxy headers only when `state.config.trust_proxy` is `true`, otherwise reads the
/// socket peer address from [`ConnectInfo`]. Falls back gracefully to `"127.0.0.1"` in unit
/// tests where `ConnectInfo` is not attached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientIp(pub String);

impl FromRequestParts<AppCtx> for ClientIp {
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &AppCtx,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0);
        let ip = client_ip_with_header(
            &parts.headers,
            peer,
            state.config.trust_proxy,
            state.config.trusted_proxy_header.as_deref(),
        );
        std::future::ready(if ip == "unknown" {
            Ok(Self("127.0.0.1".to_string()))
        } else {
            Ok(Self(ip))
        })
    }
}

/// JSON body extractor that converts Axum rejections into Slabs' structured [`SlabError`] JSON envelope.
///
/// Maps data/deserialization mismatches to HTTP `422` (`validation_error`) and syntax/content-type
/// failures to HTTP `400` (`bad_request`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SlabJson<T>(pub T);

impl<S, T> FromRequest<S> for SlabJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = SlabError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(JsonRejection::JsonDataError(err)) => {
                Err(SlabError::validation("body", err.body_text()))
            }
            Err(JsonRejection::MissingJsonContentType(err)) => {
                Err(SlabError::unsupported_media_type(err.body_text()))
            }
            Err(JsonRejection::BytesRejection(err))
                if err.status() == StatusCode::PAYLOAD_TOO_LARGE =>
            {
                Err(SlabError::payload_too_large(err.body_text()))
            }
            Err(err) => Err(SlabError::bad_request(err.body_text())),
        }
    }
}

/// URL-encoded form extractor that converts Axum rejections into Slabs' structured [`SlabError`] envelope.
///
/// Maps deserialization failures to HTTP `422` (`validation_error`), missing/wrong `Content-Type`
/// to HTTP `415` (`unsupported_media_type`), oversized bodies to HTTP `413` (`payload_too_large`),
/// and other body failures to HTTP `400` (`bad_request`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SlabForm<T>(pub T);

impl<S, T> FromRequest<S> for SlabForm<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = SlabError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Form::<T>::from_request(req, state).await {
            Ok(Form(value)) => Ok(Self(value)),
            Err(
                err @ (FormRejection::FailedToDeserializeForm(_)
                | FormRejection::FailedToDeserializeFormBody(_)),
            ) => Err(SlabError::validation("form", err.body_text())),
            Err(FormRejection::InvalidFormContentType(err)) => {
                Err(SlabError::unsupported_media_type(err.body_text()))
            }
            Err(FormRejection::BytesRejection(err))
                if err.status() == StatusCode::PAYLOAD_TOO_LARGE =>
            {
                Err(SlabError::payload_too_large(err.body_text()))
            }
            Err(err) => Err(SlabError::bad_request(err.body_text())),
        }
    }
}

/// Query-string extractor that converts Axum rejections into Slabs' structured [`SlabError::BadRequest`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SlabQuery<T>(pub T);

impl<S, T> FromRequestParts<S> for SlabQuery<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = SlabError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        match Query::<T>::from_request_parts(parts, state).await {
            Ok(Query(value)) => Ok(Self(value)),
            Err(err) => Err(map_query_rejection(&err)),
        }
    }
}

fn map_query_rejection(err: &QueryRejection) -> SlabError {
    SlabError::bad_request(err.body_text())
}

/// Returns `true` when the client prefers JSON over HTML based on `Accept` (honoring `q=`
/// quality weights) and `HX-Request` headers.
///
/// HTMX requests (`HX-Request: true`) always return `false` so fragment swaps receive HTML.
#[must_use]
pub fn wants_json(headers: &HeaderMap) -> bool {
    slabs_html::htmx::wants_json(headers)
}

/// Content-negotiated response returning either server-rendered Maud HTML or JSON from one slab.
///
/// Sets `Vary: Accept, HX-Request` so intermediate caches do not mix HTML and JSON variants.
/// Use this to keep write state machines and security guards in one file instead of duplicating
/// them across separate HTML and JSON endpoints.
#[derive(Debug)]
pub enum HtmlOrJson<T> {
    /// Server-rendered Maud HTML response (`text/html; charset=utf-8`).
    Html(slabs_html::Markup),
    /// Serialized JSON response (`application/json`).
    Json(T),
}

impl<T> HtmlOrJson<T> {
    /// Evaluate `json_fn` when [`wants_json`] is `true`, otherwise evaluate `html_fn`.
    pub fn negotiate(
        headers: &HeaderMap,
        html_fn: impl FnOnce() -> slabs_html::Markup,
        json_fn: impl FnOnce() -> T,
    ) -> Self {
        if wants_json(headers) {
            Self::Json(json_fn())
        } else {
            Self::Html(html_fn())
        }
    }
}

impl<T: Serialize> IntoResponse for HtmlOrJson<T> {
    fn into_response(self) -> Response {
        let mut resp = match self {
            Self::Html(markup) => markup.into_response(),
            Self::Json(value) => Json(value).into_response(),
        };
        resp.headers_mut()
            .insert(header::VARY, HeaderValue::from_static("Accept, HX-Request"));
        resp
    }
}

/// Resolve the client's IP address for logging and rate-limit keys.
///
/// When `trust_proxy` is `true`, uses the rightmost valid IP address in `X-Forwarded-For` before
/// falling back to `peer`. Edge headers such as `Fly-Client-IP` and `CF-Connecting-IP` are ignored
/// unless explicitly pinned via [`client_ip_with_header`] or `SLABS_TRUSTED_PROXY_HEADER`, because
/// a proxy that does not set them passes client-supplied values through and would let callers
/// pick their own rate-limit key. When `trust_proxy` is `false`, proxy headers are ignored and
/// only `peer` is used. Returns `"unknown"` when no valid IP can be determined.
#[must_use]
pub fn client_ip(headers: &HeaderMap, peer: Option<SocketAddr>, trust_proxy: bool) -> String {
    client_ip_with_header(headers, peer, trust_proxy, None)
}

/// Resolve the client's IP address with an optional pinned reverse-proxy header name (such as
/// `"fly-client-ip"` or `"cf-connecting-ip"`).
///
/// - When `trust_proxy` is `false`, proxy headers are ignored and only `peer` is used.
/// - When `trust_proxy` is `true` and `trusted_header` is `Some(header_name)`, only that single
///   header is inspected (using rightmost valid IP if `header_name` is `"x-forwarded-for"`,
///   otherwise parsing the trimmed single header value as an [`IpAddr`]) before falling back to
///   `peer`.
/// - When `trust_proxy` is `true` and `trusted_header` is `None`, uses the rightmost valid IP in
///   `X-Forwarded-For` and ignores edge headers such as `Fly-Client-IP` and `CF-Connecting-IP`.
#[must_use]
pub fn client_ip_with_header(
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
    trust_proxy: bool,
    trusted_header: Option<&str>,
) -> String {
    if trust_proxy {
        if let Some(header_name) = trusted_header.map(str::trim).filter(|s| !s.is_empty()) {
            if header_name.eq_ignore_ascii_case("x-forwarded-for") {
                if let Some(ip) = parse_rightmost_xff(headers) {
                    return ip;
                }
            } else if let Some(ip) = parse_single_ip_header(headers, header_name) {
                return ip;
            }
        } else if let Some(ip) = parse_rightmost_xff(headers) {
            return ip;
        }
    }

    peer.map_or_else(|| "unknown".to_string(), |addr| addr.ip().to_string())
}

fn parse_single_ip_header(headers: &HeaderMap, header_name: &str) -> Option<String> {
    headers
        .get(header_name)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<IpAddr>().ok())
        .map(|ip| ip.to_string())
}

fn parse_rightmost_xff(headers: &HeaderMap) -> Option<String> {
    let xff = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())?;
    for part in xff.rsplit(',') {
        if let Ok(ip) = part.trim().parse::<IpAddr>() {
            return Some(ip.to_string());
        }
    }
    None
}

#[derive(Debug, Clone)]
struct RouteHistogram {
    source_file: String,
    requests: u64,
    errors_5xx: u64,
    slow_requests: u64,
    latency_ms_total: u64,
    max_latency_ms: u64,
    buckets: [u64; 9],
}

impl RouteHistogram {
    fn new(source_file: String) -> Self {
        Self {
            source_file,
            requests: 0,
            errors_5xx: 0,
            slow_requests: 0,
            latency_ms_total: 0,
            max_latency_ms: 0,
            buckets: [0; 9],
        }
    }

    fn observe(&mut self, elapsed_ms: u64, is_5xx: bool, is_slow: bool) {
        self.requests = self.requests.saturating_add(1);
        if is_5xx {
            self.errors_5xx = self.errors_5xx.saturating_add(1);
        }
        if is_slow {
            self.slow_requests = self.slow_requests.saturating_add(1);
        }
        self.latency_ms_total = self.latency_ms_total.saturating_add(elapsed_ms);
        if elapsed_ms > self.max_latency_ms {
            self.max_latency_ms = elapsed_ms;
        }
        let bucket_idx = LATENCY_BUCKETS_MS
            .iter()
            .position(|&bound| elapsed_ms <= bound)
            .unwrap_or(LATENCY_BUCKETS_MS.len());
        self.buckets[bucket_idx] = self.buckets[bucket_idx].saturating_add(1);
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "histogram quantile target is bounded by positive u64 request counts"
    )]
    fn percentile_ms(&self, quantile: f64) -> u64 {
        if self.requests == 0 {
            return 0;
        }
        let target = ((self.requests as f64) * quantile).ceil().max(1.0) as u64;
        let mut cumulative = 0u64;
        for (idx, &count) in self.buckets.iter().enumerate() {
            cumulative = cumulative.saturating_add(count);
            if cumulative >= target {
                return LATENCY_BUCKETS_MS
                    .get(idx)
                    .map_or(self.max_latency_ms, |&bound| bound.min(self.max_latency_ms));
            }
        }
        self.max_latency_ms
    }

    fn p50_ms(&self) -> u64 {
        self.percentile_ms(0.50)
    }

    fn p95_ms(&self) -> u64 {
        self.percentile_ms(0.95)
    }

    fn p99_ms(&self) -> u64 {
        self.percentile_ms(0.99)
    }

    #[allow(
        clippy::cast_precision_loss,
        reason = "approximate millisecond latency average for metrics reporting"
    )]
    fn avg_latency_ms(&self) -> f64 {
        if self.requests > 0 {
            self.latency_ms_total as f64 / self.requests as f64
        } else {
            0.0
        }
    }
}

#[derive(Debug, Clone)]
struct RouteMetricSnapshot {
    method: String,
    route: String,
    source_file: String,
    requests: u64,
    errors_5xx: u64,
    slow_requests: u64,
    avg_latency_ms: f64,
    p50_ms: u64,
    p95_ms: u64,
    p99_ms: u64,
    max_latency_ms: u64,
}

#[derive(Debug, Default)]
struct HttpMetrics {
    requests: AtomicU64,
    errors_5xx: AtomicU64,
    latency_ms: AtomicU64,
    route_sources: OnceLock<HashMap<(String, String), String>>,
    routes: Mutex<HashMap<(String, String), RouteHistogram>>,
}

impl HttpMetrics {
    fn set_route_sources(&self, sources: HashMap<(String, String), String>) {
        let _ = self.route_sources.set(sources);
    }

    fn source_file(&self, method: &str, route: &str) -> String {
        self.route_sources
            .get()
            .and_then(|map| map.get(&(method.to_ascii_uppercase(), route.to_owned())))
            .cloned()
            .unwrap_or_else(|| format!("route:{route}"))
    }

    fn record_request(
        &self,
        method: &str,
        route: &str,
        source_file: &str,
        elapsed_ms: u64,
        is_5xx: bool,
        is_slow: bool,
    ) {
        self.requests.fetch_add(1, Ordering::Relaxed);
        self.latency_ms.fetch_add(elapsed_ms, Ordering::Relaxed);
        if is_5xx {
            self.errors_5xx.fetch_add(1, Ordering::Relaxed);
        }

        let key = (method.to_ascii_uppercase(), route.to_owned());
        let mut guard = self
            .routes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(hist) = guard.get_mut(&key) {
            hist.observe(elapsed_ms, is_5xx, is_slow);
        } else if guard.len() < MAX_TRACKED_ROUTES {
            let mut hist = RouteHistogram::new(source_file.to_owned());
            hist.observe(elapsed_ms, is_5xx, is_slow);
            guard.insert(key, hist);
        }
    }

    fn route_snapshots(&self) -> Vec<RouteMetricSnapshot> {
        let guard = self
            .routes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut snapshots: Vec<RouteMetricSnapshot> = guard
            .iter()
            .map(|((method, route), hist)| RouteMetricSnapshot {
                method: method.clone(),
                route: route.clone(),
                source_file: hist.source_file.clone(),
                requests: hist.requests,
                errors_5xx: hist.errors_5xx,
                slow_requests: hist.slow_requests,
                avg_latency_ms: hist.avg_latency_ms(),
                p50_ms: hist.p50_ms(),
                p95_ms: hist.p95_ms(),
                p99_ms: hist.p99_ms(),
                max_latency_ms: hist.max_latency_ms,
            })
            .collect();
        snapshots.sort_by(|a, b| {
            b.p95_ms
                .cmp(&a.p95_ms)
                .then_with(|| b.max_latency_ms.cmp(&a.max_latency_ms))
                .then_with(|| a.route.cmp(&b.route))
                .then_with(|| a.method.cmp(&b.method))
        });
        snapshots
    }
}

fn derive_slab_source_file(slab: &SlabDef) -> String {
    let name = slab.name.trim();
    if name.contains("::") && !name.contains(' ') && !name.contains('/') {
        format!("slabs/{}.rs", name.replace("::", "/"))
    } else if name.contains('.') && !name.contains(' ') && !name.contains('/') {
        format!("slabs/{}.rs", name.replace('.', "/"))
    } else {
        format!("route:{}", slab.path)
    }
}

/// Shared runtime context passed to every HTTP slab handler and background job.
///
/// Every field is an explicit subsystem handle backed by `SQLite` or in-process state, with no ORM
/// or hidden middleware state.
#[derive(Debug, Clone)]
pub struct AppCtx {
    /// Runtime application configuration loaded from environment variables or defaults.
    pub config: AppConfig,
    /// Injectable UTC clock shared across auth, cache, jobs, and slab handlers.
    pub clock: Clock,
    /// Shared database connection pool.
    pub db: Db,
    /// Authentication, session, magic-link, and access-token helper.
    pub auth: Auth,
    /// Durable SQLite-backed background job queue.
    pub jobs: Jobs,
    /// Outbound email delivery and development outbox mailer.
    pub mail: Mailer,
    /// Local or S3-compatible blob storage handle.
    pub storage: Storage,
    /// SQLite-backed key/value cache.
    pub cache: Cache,
    /// In-process topic broadcast and presence hub for SSE and `WebSocket` updates.
    pub realtime: Realtime,
    /// Outbound signed webhook subscription and delivery manager.
    pub webhooks: Webhooks,
    /// Content-hashed static asset registry.
    pub assets: Assets,
    /// In-memory fixed-window rate limiter.
    pub rate_limit: RateLimiter,
    /// Transactional SQLite-backed audit log.
    pub audit: AuditLog,
    /// Deduplicated SQLite-backed runtime incident tracker.
    pub incidents: Incidents,
    http_client: Arc<OnceLock<reqwest::Client>>,
    draining: Arc<AtomicBool>,
    has_read_only_mode: Arc<AtomicBool>,
    read_only_mode: Arc<RwLock<Option<ReadOnlyMode>>>,
    metrics: Arc<HttpMetrics>,
}

/// Scope-bound view over [`AppCtx`] subsystems created by [`AppCtx::scoped`].
///
/// Namespaces cache keys, realtime topics and presence channels, outbound webhook scopes, and
/// blob storage reads/writes under a single scope identifier without prescribing a tenancy schema.
#[derive(Debug, Clone)]
pub struct ScopedCtx {
    scope: String,
    /// Namespace-isolated cache view.
    pub cache: ScopedCache,
    /// Namespace-isolated realtime broadcast and presence view.
    pub realtime: ScopedRealtime,
    /// Scope-bound webhook registration, dispatch, and delivery view.
    pub webhooks: ScopedWebhooks,
    /// Scope-bound blob storage view.
    pub storage: ScopedStorage,
}

impl ScopedCtx {
    /// Return the scope identifier bound to this context view.
    #[must_use]
    pub fn scope(&self) -> &str {
        &self.scope
    }
}

fn resolve_mail_from(env_val: Option<&str>, app_name: &str) -> String {
    env_val
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("noreply@{app_name}.local"), ToOwned::to_owned)
}

fn is_valid_host_header(host: &str) -> bool {
    !host.is_empty()
        && !host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | '@'))
}

fn parse_configured_public_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    if rest.is_empty() || rest.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    Some(trimmed.to_owned())
}

fn fallback_base_url_from_bind(config: &AppConfig) -> String {
    let bind = config.bind_addr.trim();
    let host = if matches!(bind, "0.0.0.0:0" | "127.0.0.1:0" | "0.0.0.0") {
        "127.0.0.1:3000".to_owned()
    } else if matches!(bind, "[::]:0" | "[::1]:0" | "[::]" | "::") {
        "[::1]:3000".to_owned()
    } else if let Some(rest) = bind.strip_prefix("0.0.0.0:") {
        format!("127.0.0.1:{rest}")
    } else if let Some(rest) = bind.strip_prefix("[::]:") {
        format!("[::1]:{rest}")
    } else if is_valid_host_header(bind) {
        bind.to_owned()
    } else {
        "127.0.0.1:3000".to_owned()
    };

    let is_loopback =
        host.starts_with("127.0.0.1") || host.starts_with("localhost") || host.starts_with("[::1]");
    let proto = if config.cookie_secure && !is_loopback {
        "https"
    } else {
        "http"
    };
    format!("{proto}://{host}")
}

impl AppCtx {
    /// Initialize database connections and all framework subsystems from `config`.
    ///
    /// In [`AppEnv::Test`], external mail and S3 environment variables are ignored so parallel
    /// tests stay isolated from ambient shell configuration.
    pub async fn connect(config: AppConfig) -> SlabResult<Self> {
        let clock = Clock::system();
        let db = Db::connect(&config.database_url).await?;
        let auth = Auth::new(db.clone(), config.secret_key.clone(), config.cookie_secure)
            .with_previous_secret_keys(config.previous_secret_keys.clone())
            .with_max_password_chars(config.max_password_chars)
            .with_clock(clock.clone());
        let jobs = Jobs::new(db.clone()).with_clock(clock.clone());
        let mail_from = resolve_mail_from(
            std::env::var("SLABS_MAIL_FROM").ok().as_deref(),
            &config.app_name,
        );
        let mail_transport = if config.env == AppEnv::Test {
            MailTransport::OutboxOnly
        } else {
            MailTransport::from_env()
        };
        let mail = Mailer::with_transport(db.clone(), mail_from, mail_transport)
            .with_env(config.env)
            .with_quotas(
                config.mail_max_per_hour,
                config.mail_max_per_day,
                config.mail_max_per_scope_day,
            )
            .with_clock(clock.clone());
        let storage_backend = if config.env == AppEnv::Test {
            StorageBackend::Local {
                root_dir: config.storage_dir.clone(),
            }
        } else {
            match S3Config::from_env() {
                Some(s3) => StorageBackend::S3(s3),
                None => StorageBackend::Local {
                    root_dir: config.storage_dir.clone(),
                },
            }
        };
        let storage = Storage::with_backend(db.clone(), storage_backend)
            .with_max_blob_bytes(config.max_blob_bytes)
            .with_clock(clock.clone());
        let cache = Cache::new(db.clone()).with_clock(clock.clone());
        let realtime = Realtime::new();
        let webhooks = Webhooks::new(db.clone(), jobs.clone())
            .with_allow_local(config.webhooks_allow_local)
            .with_disable_after_failures(config.webhook_disable_after_failures)
            .with_clock(clock.clone());
        let assets = Assets::from_dir(&config.assets_dir);
        let rate_limit = RateLimiter::with_clock(clock.clone());
        let audit = AuditLog::new(db.clone()).with_clock(clock.clone());
        let notify_config = IncidentNotifierConfig {
            app_name: config.app_name.clone(),
            env: config.env,
            webhook_url: config.incident_webhook_url.clone(),
            webhook_secret: config.incident_webhook_secret.clone(),
            webhooks_allow_local: config.webhooks_allow_local,
            notify_emails: config.incident_notify_emails.clone(),
        };
        let notify_mail = mail.clone();
        let incidents = Incidents::new(db.clone())
            .with_clock(clock.clone())
            .with_on_transition(move |record, outcome| {
                let event = match outcome {
                    IncidentOutcome::Opened => "incident.opened",
                    IncidentOutcome::Reopened => "incident.reopened",
                    IncidentOutcome::Incremented => return,
                };
                spawn_incident_webhook_from_config(&notify_config, event, &record);
                spawn_incident_email_notifications(&notify_config, &notify_mail, event, &record);
            });

        Ok(Self {
            config,
            clock,
            db,
            auth,
            jobs,
            mail,
            storage,
            cache,
            realtime,
            webhooks,
            assets,
            rate_limit,
            audit,
            incidents,
            http_client: Arc::new(OnceLock::new()),
            draining: Arc::new(AtomicBool::new(false)),
            has_read_only_mode: Arc::new(AtomicBool::new(false)),
            read_only_mode: Arc::new(RwLock::new(None)),
            metrics: Arc::new(HttpMetrics::default()),
        })
    }

    /// Return a scope-bound view ([`ScopedCtx`]) over [`AppCtx::cache`], [`AppCtx::realtime`],
    /// [`AppCtx::webhooks`], and [`AppCtx::storage`] for `scope`.
    ///
    /// Mechanism-agnostic: `scope` can come from a cookie, URL segment, `Host` header, session
    /// claim, or per-tenant database identifier.
    #[must_use]
    pub fn scoped(&self, scope: impl Into<String>) -> ScopedCtx {
        let scope = scope.into();
        ScopedCtx {
            cache: self.cache.scoped(scope.clone()),
            realtime: self.realtime.scoped(scope.clone()),
            webhooks: self.webhooks.scoped(scope.clone()),
            storage: self.storage.scoped(scope.clone()),
            scope,
        }
    }

    /// Return a lazily initialized, SSRF-hardened [`reqwest::Client`] for outbound HTTP requests
    /// from slabs and background jobs.
    ///
    /// Configured with a 10-second connect timeout, 30-second total timeout, no automatic
    /// redirects, and Slabs' global-IP-only DNS resolver blocking loopback, private, link-local,
    /// CGNAT, ULA, and IPv4-mapped internal addresses.
    #[must_use]
    pub fn http_client(&self) -> &reqwest::Client {
        self.http_client
            .get_or_init(slabs_webhooks::build_ssrf_safe_http_client)
    }

    /// Resolve the application's absolute public origin (scheme and host, without trailing slash)
    /// for building clickable links in emails, webhooks, and background jobs.
    ///
    /// Precedence:
    /// 1. Configured `SLABS_PUBLIC_URL` (`self.config.public_url`), when valid `http://` or `https://`.
    /// 2. Incoming request `X-Forwarded-Host` (only when `self.config.trust_proxy` is `true`) or
    ///    `Host` header, paired with `https` if `self.config.cookie_secure` or `X-Forwarded-Proto`
    ///    is `https`.
    /// 3. Loopback-normalized fallback derived from `self.config.bind_addr` (`0.0.0.0` / `:0`
    ///    becomes `127.0.0.1:3000`).
    ///
    /// Without `SLABS_PUBLIC_URL`, whoever sends the request picks the host. Keep responses that
    /// embed these URLs out of shared caches with [`AppCtx::cache_control_for_public_urls`], and
    /// set `SLABS_PUBLIC_URL` in staging and production.
    #[must_use]
    pub fn public_base_url(&self, headers: Option<&HeaderMap>) -> String {
        if let Some(raw) = self.config.public_url.as_deref() {
            if let Some(parsed) = parse_configured_public_url(raw) {
                return parsed;
            }
        }

        if let Some(headers) = headers {
            let forwarded_host = if self.config.trust_proxy {
                headers
                    .get("x-forwarded-host")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.split(',').next())
                    .map(str::trim)
                    .filter(|h| is_valid_host_header(h))
            } else {
                None
            };
            let host = forwarded_host.or_else(|| {
                headers
                    .get(header::HOST)
                    .and_then(|v| v.to_str().ok())
                    .map(str::trim)
                    .filter(|h| is_valid_host_header(h))
            });

            if let Some(host) = host {
                let proto = if self.config.cookie_secure
                    || headers
                        .get("x-forwarded-proto")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.split(',').next())
                        .is_some_and(|p| p.trim().eq_ignore_ascii_case("https"))
                {
                    "https"
                } else {
                    "http"
                };
                return format!("{proto}://{host}");
            }
        }

        fallback_base_url_from_bind(&self.config)
    }

    /// Resolve a relative application path (or existing `http://` / `https://` URL) into a full
    /// clickable URL using [`AppCtx::public_base_url`].
    #[must_use]
    pub fn public_url(&self, headers: Option<&HeaderMap>, path_or_url: &str) -> String {
        let trimmed = path_or_url.trim();
        if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            return trimmed.to_owned();
        }
        let base = self.public_base_url(headers);
        if trimmed.starts_with('/') {
            format!("{base}{trimmed}")
        } else {
            format!("{base}/{trimmed}")
        }
    }

    /// Returns `true` when a valid `SLABS_PUBLIC_URL` fixes the origin that
    /// [`AppCtx::public_base_url`] and [`AppCtx::public_url`] return.
    ///
    /// When it returns `false`, absolute URLs come from the request's `Host` header (or
    /// `X-Forwarded-Host` behind a trusted proxy), so two requests can produce different URLs.
    #[must_use]
    pub fn has_pinned_public_url(&self) -> bool {
        self.config
            .public_url
            .as_deref()
            .and_then(parse_configured_public_url)
            .is_some()
    }

    /// `Cache-Control` value for a response whose body embeds URLs from [`AppCtx::public_url`],
    /// such as `sitemap.xml`, `robots.txt`, or a page with a canonical link.
    ///
    /// Returns `public, max-age=<seconds>` when [`AppCtx::has_pinned_public_url`] is `true`, and
    /// `no-store` otherwise. Without a pinned origin, a CDN that stores the response would serve
    /// the host from one request's `Host` header to every later visitor.
    #[must_use]
    pub fn cache_control_for_public_urls(&self, max_age: Duration) -> HeaderValue {
        if !self.has_pinned_public_url() {
            return HeaderValue::from_static("no-store");
        }
        HeaderValue::try_from(format!("public, max-age={}", max_age.as_secs()))
            .unwrap_or_else(|_| HeaderValue::from_static("no-store"))
    }

    /// Mark this server instance as draining so `GET /health/ready` immediately returns HTTP `503`.
    pub fn set_draining(&self) {
        self.draining.store(true, Ordering::SeqCst);
    }

    /// Return `true` when this server instance has entered graceful shutdown draining.
    #[must_use]
    pub fn is_draining(&self) -> bool {
        self.draining.load(Ordering::SeqCst)
    }

    /// Enable, replace, or clear a [`ReadOnlyMode`] policy enforced inside [`build_router`].
    ///
    /// Prefer calling `SlabsApp::with_read_only_mode(mode)` during startup. Rejections run inside
    /// the static error-page, security-header, tracing, and compression middleware stack.
    pub fn set_read_only_mode(&self, mode: Option<ReadOnlyMode>) {
        let enabled = mode.is_some();
        let mut guard = self
            .read_only_mode
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = mode;
        drop(guard);
        self.has_read_only_mode.store(enabled, Ordering::Release);
    }

    fn check_read_only(&self, method: &Method, path: &str) -> Option<String> {
        if !self.has_read_only_mode.load(Ordering::Acquire) {
            return None;
        }
        let guard = self
            .read_only_mode
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mode = guard.as_ref()?;
        if mode.allows(method, path) {
            None
        } else {
            Some(mode.rejection_message().to_owned())
        }
    }

    /// Runs one pass of automatic system-table maintenance, sweeping expired sessions,
    /// expired magic links, expired cache entries, expired webhook idempotency keys,
    /// old completed jobs, stale active incidents, and stale or orphaned `bug_report` blobs.
    ///
    /// Individual sweep failures are logged without aborting the remaining sweeps.
    pub async fn run_housekeeping_once(&self) -> HousekeepingReport {
        let mut report = HousekeepingReport::default();

        match self.auth.cleanup_expired_sessions().await {
            Ok(n) => report.expired_sessions = n,
            Err(err) => {
                tracing::error!(error = %err, "housekeeping failed to clean expired sessions");
            }
        }
        match self.auth.cleanup_expired_magic_links().await {
            Ok(n) => report.expired_magic_links = n,
            Err(err) => {
                tracing::error!(error = %err, "housekeeping failed to clean expired magic links");
            }
        }
        match self.cache.purge_expired().await {
            Ok(n) => report.expired_cache = n,
            Err(err) => {
                tracing::error!(error = %err, "housekeeping failed to purge expired cache entries");
            }
        }
        match self.webhooks.purge_expired_idempotency_keys().await {
            Ok(n) => report.expired_idempotency_keys = n,
            Err(err) => {
                tracing::error!(error = %err, "housekeeping failed to purge expired idempotency keys");
            }
        }
        match self
            .jobs
            .purge_completed(self.config.job_retention_days)
            .await
        {
            Ok(n) => report.purged_jobs = n,
            Err(err) => {
                tracing::error!(error = %err, "housekeeping failed to purge completed jobs");
            }
        }
        match self
            .audit
            .purge_older_than(self.config.audit_retention_days)
            .await
        {
            Ok(n) => report.purged_audit_logs = n,
            Err(err) => {
                tracing::error!(error = %err, "housekeeping failed to purge audit logs");
            }
        }
        match self
            .mail
            .purge_older_than(self.config.mail_outbox_retention_days)
            .await
        {
            Ok(n) => report.purged_mail_outbox = n,
            Err(err) => {
                tracing::error!(error = %err, "housekeeping failed to purge mail outbox");
            }
        }
        match self
            .webhooks
            .purge_deliveries_older_than(self.config.webhook_delivery_retention_days)
            .await
        {
            Ok(n) => report.purged_webhook_deliveries = n,
            Err(err) => {
                tracing::error!(error = %err, "housekeeping failed to purge webhook deliveries");
            }
        }
        if self.config.incident_stale_days > 0 {
            match self
                .incidents
                .close_stale(self.config.incident_stale_days)
                .await
            {
                Ok(n) => report.closed_stale_incidents = n,
                Err(err) => {
                    tracing::error!(error = %err, "housekeeping failed to close stale incidents");
                }
            }
            match self.cleanup_stale_bug_report_blobs().await {
                Ok(n) => report.purged_bug_report_blobs = n,
                Err(err) => {
                    tracing::error!(
                        error = %err,
                        "housekeeping failed to clean stale bug_report blobs"
                    );
                }
            }
        }

        if report.total() > 0 {
            tracing::info!(
                expired_sessions = report.expired_sessions,
                expired_magic_links = report.expired_magic_links,
                expired_cache = report.expired_cache,
                expired_idempotency_keys = report.expired_idempotency_keys,
                purged_jobs = report.purged_jobs,
                purged_audit_logs = report.purged_audit_logs,
                purged_mail_outbox = report.purged_mail_outbox,
                purged_webhook_deliveries = report.purged_webhook_deliveries,
                closed_stale_incidents = report.closed_stale_incidents,
                purged_bug_report_blobs = report.purged_bug_report_blobs,
                "system table housekeeping sweep completed"
            );
        }

        report
    }

    async fn cleanup_stale_bug_report_blobs(&self) -> SlabResult<u64> {
        const BUG_REPORT_ORPHAN_GRACE_HOURS: i64 = 1;

        let retention_days = self.config.incident_stale_days;
        if retention_days == 0 {
            return Ok(0);
        }

        let blobs = self.storage.list_ids_by_scope("bug_report").await?;
        if blobs.is_empty() {
            return Ok(0);
        }

        let (preserved, stale_resolved) = self
            .incidents
            .partition_attachment_blobs(retention_days)
            .await?;

        let grace_cutoff_dt = self
            .clock
            .now()
            .checked_sub_signed(chrono::Duration::hours(BUG_REPORT_ORPHAN_GRACE_HOURS))
            .ok_or_else(|| {
                SlabError::internal("orphan bug_report blob cutoff timestamp overflow")
            })?;
        let grace_cutoff = grace_cutoff_dt.to_rfc3339_opts(SecondsFormat::Micros, true);

        let mut deleted = 0u64;
        for (blob_id, created_at) in blobs {
            if preserved.contains(&blob_id) {
                continue;
            }
            let eligible =
                stale_resolved.contains(&blob_id) || created_at.as_str() < grace_cutoff.as_str();
            if !eligible {
                continue;
            }
            match self.storage.delete(&blob_id).await {
                Ok(()) => deleted += 1,
                Err(err) => {
                    tracing::warn!(
                        blob_id = %blob_id,
                        error = %err,
                        "housekeeping failed to delete stale bug_report blob"
                    );
                }
            }
        }

        Ok(deleted)
    }

    /// Spawn a background housekeeping task that runs 5 seconds after startup and every hour
    /// thereafter, stopping cleanly when `shutdown` is signaled.
    pub fn spawn_housekeeping_with_shutdown(
        &self,
        shutdown: &watch::Receiver<bool>,
    ) -> JoinHandle<()> {
        let ctx = self.clone();
        let mut rx = shutdown.clone();
        tokio::spawn(async move {
            let startup_delay = Duration::from_secs(HOUSEKEEPING_STARTUP_DELAY_SECS);
            let interval = Duration::from_secs(HOUSEKEEPING_INTERVAL_SECS);

            tokio::select! {
                () = tokio::time::sleep(startup_delay) => {}
                changed = rx.changed() => {
                    if changed.is_err() || *rx.borrow() {
                        return;
                    }
                }
            }

            loop {
                if *rx.borrow() {
                    break;
                }
                let _ = ctx.run_housekeeping_once().await;

                tokio::select! {
                    () = tokio::time::sleep(interval) => {}
                    changed = rx.changed() => {
                        if changed.is_err() || *rx.borrow() {
                            break;
                        }
                    }
                }
            }
        })
    }
}

/// Counts of rows swept during one [`AppCtx::run_housekeeping_once`] pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HousekeepingReport {
    /// Expired rows removed from `slabs_sessions`.
    pub expired_sessions: u64,
    /// Expired rows removed from `slabs_magic_links`.
    pub expired_magic_links: u64,
    /// Expired rows removed from `slabs_cache`.
    pub expired_cache: u64,
    /// Expired rows removed from `slabs_idempotency_keys`.
    pub expired_idempotency_keys: u64,
    /// Old completed rows removed from `slabs_jobs`.
    pub purged_jobs: u64,
    /// Old rows removed from `slabs_audit_log`.
    pub purged_audit_logs: u64,
    /// Old rows removed from `slabs_mail_outbox`.
    pub purged_mail_outbox: u64,
    /// Old rows removed from `slabs_webhook_deliveries`.
    pub purged_webhook_deliveries: u64,
    /// Stale active incidents auto-resolved in `slabs_incidents`.
    pub closed_stale_incidents: u64,
    /// Stale or orphaned `bug_report`-scoped blobs deleted from `slabs_blobs` and object storage.
    pub purged_bug_report_blobs: u64,
}

impl HousekeepingReport {
    /// Total number of rows cleaned or closed across all system tables.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.expired_sessions
            + self.expired_magic_links
            + self.expired_cache
            + self.expired_idempotency_keys
            + self.purged_jobs
            + self.purged_audit_logs
            + self.purged_mail_outbox
            + self.purged_webhook_deliveries
            + self.closed_stale_incidents
            + self.purged_bug_report_blobs
    }
}

/// Self-contained HTTP Transaction Script definition returned by `pub fn slab() -> SlabDef`.
///
/// Route paths use Axum 0.8 `{param}` and `{*wildcard}` syntax.
#[derive(Debug)]
pub struct SlabDef {
    /// HTTP method handled by this slab (e.g. `"GET"`, `"POST"`).
    pub method: String,
    /// Route path pattern registered on the Axum router.
    pub path: String,
    /// Logical slab name (commonly `<feature>.<action>`).
    pub name: String,
    /// Feature grouping label for manifest inspection.
    pub feature: String,
    /// Short human-readable description of the endpoint.
    pub summary: String,
    /// Optional JSON Schema describing the expected request body for `OpenAPI` export.
    pub input_schema: Option<Value>,
    /// Optional JSON Schema describing the response body for `OpenAPI` export.
    pub output_schema: Option<Value>,
    /// When `true`, exempts this slab's `(method, path)` from browser Fetch Metadata / Origin CSRF checks.
    ///
    /// Only enable on server-to-server inbound webhook receivers that verify their own HMAC signature.
    pub skip_csrf: bool,
    /// Optional per-slab request body size limit in bytes overriding `SLABS_MAX_BODY_BYTES`.
    pub max_body_bytes: Option<usize>,
    /// When `true`, explicitly marks this slab as public (unauthenticated) for `slabs check` and manifest metadata.
    pub public: bool,
    /// Axum method router wrapping the slab's handler.
    pub router: MethodRouter<AppCtx>,
}

impl SlabDef {
    /// Define a `GET` slab at `path`.
    pub fn get<H, T>(path: impl Into<String>, handler: H) -> Self
    where
        H: Handler<T, AppCtx>,
        T: 'static,
    {
        Self::new("GET", path, get(handler))
    }

    /// Define a `POST` slab at `path`.
    pub fn post<H, T>(path: impl Into<String>, handler: H) -> Self
    where
        H: Handler<T, AppCtx>,
        T: 'static,
    {
        Self::new("POST", path, post(handler))
    }

    /// Define a `PUT` slab at `path`.
    pub fn put<H, T>(path: impl Into<String>, handler: H) -> Self
    where
        H: Handler<T, AppCtx>,
        T: 'static,
    {
        Self::new("PUT", path, put(handler))
    }

    /// Define a `PATCH` slab at `path`.
    pub fn patch<H, T>(path: impl Into<String>, handler: H) -> Self
    where
        H: Handler<T, AppCtx>,
        T: 'static,
    {
        Self::new("PATCH", path, patch(handler))
    }

    /// Define a `DELETE` slab at `path`.
    pub fn delete<H, T>(path: impl Into<String>, handler: H) -> Self
    where
        H: Handler<T, AppCtx>,
        T: 'static,
    {
        Self::new("DELETE", path, delete(handler))
    }

    fn new(method: &str, path: impl Into<String>, router: MethodRouter<AppCtx>) -> Self {
        let path = path.into();
        Self {
            method: method.to_string(),
            name: format!("{method} {path}"),
            feature: "default".to_string(),
            summary: String::new(),
            input_schema: None,
            output_schema: None,
            skip_csrf: false,
            max_body_bytes: None,
            public: false,
            path,
            router,
        }
    }

    /// Set the slab's logical name, automatically deriving `feature` from a `<feature>.<action>` prefix.
    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        let n = name.into();
        if let Some((feat, _)) = n.split_once('.') {
            self.feature = feat.to_string();
        }
        self.name = n;
        self
    }

    /// Explicitly set the slab's feature group name.
    #[must_use]
    pub fn feature(mut self, feature: impl Into<String>) -> Self {
        self.feature = feature.into();
        self
    }

    /// Set a short human-readable summary for the route manifest.
    #[must_use]
    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }

    /// Attach a JSON Schema describing the expected request body for `/_slabs/openapi.json`.
    #[must_use]
    pub fn input_schema(mut self, schema: Value) -> Self {
        self.input_schema = Some(schema);
        self
    }

    /// Attach a JSON Schema describing the response body for `/_slabs/openapi.json`.
    #[must_use]
    pub fn output_schema(mut self, schema: Value) -> Self {
        self.output_schema = Some(schema);
        self
    }

    /// Opt this route out of browser CSRF checks (Fetch Metadata and `Origin` verification).
    ///
    /// Use only on inbound server-to-server webhook receivers that validate an HMAC signature.
    #[must_use]
    pub fn skip_csrf(mut self) -> Self {
        self.skip_csrf = true;
        self
    }

    /// Override the request body size limit (in bytes) for this slab.
    ///
    /// Takes precedence over `SLABS_MAX_BODY_BYTES`, allowing upload slabs to accept larger
    /// payloads (or stricter endpoints to enforce tighter caps) without changing the global limit.
    #[must_use]
    pub fn max_body_bytes(mut self, max_bytes: usize) -> Self {
        self.max_body_bytes = Some(max_bytes);
        self
    }

    /// Mark this slab as intentionally public (unauthenticated).
    ///
    /// Use on login, sign-up, public pages, PWA manifest/service worker, and HMAC-verified
    /// webhook receivers so `slabs check` knows omitting `ctx.auth.require_*` is deliberate.
    #[must_use]
    pub fn public(mut self) -> Self {
        self.public = true;
        self
    }

    /// Extract serializable route metadata for the application manifest.
    pub fn meta(&self) -> RouteMeta {
        RouteMeta {
            name: self.name.clone(),
            method: self.method.clone(),
            path: self.path.clone(),
            summary: self.summary.clone(),
            feature: self.feature.clone(),
            input_schema: self.input_schema.clone(),
            output_schema: self.output_schema.clone(),
            public: self.public,
        }
    }
}

/// Type-erased async handler function stored in a [`JobDef`].
pub type JobHandlerFn =
    Arc<dyn Fn(AppCtx, Value) -> BoxFuture<'static, SlabResult<()>> + Send + Sync>;

/// Self-contained Background Job Transaction Script definition returned by `pub fn job() -> JobDef`.
#[derive(Clone)]
pub struct JobDef {
    /// Unique job identifier used when enqueueing and dispatching.
    pub name: String,
    /// Queue name this job belongs to (defaults to `"default"`).
    pub queue: String,
    /// Maximum execution attempts before marking the job dead.
    pub max_attempts: i64,
    /// Short human-readable summary of the job.
    pub summary: String,
    /// Async handler invoked with [`AppCtx`] and the JSON payload.
    pub handler: JobHandlerFn,
}

impl fmt::Debug for JobDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobDef")
            .field("name", &self.name)
            .field("queue", &self.queue)
            .field("max_attempts", &self.max_attempts)
            .field("summary", &self.summary)
            .field("handler", &"<fn>")
            .finish()
    }
}

impl JobDef {
    /// Create a new [`JobDef`] with the given `name` and async `handler`.
    #[must_use]
    pub fn new<F, Fut>(name: impl Into<String>, handler: F) -> Self
    where
        F: Fn(AppCtx, Value) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = SlabResult<()>> + Send + 'static,
    {
        Self {
            name: name.into(),
            queue: "default".to_string(),
            max_attempts: 5,
            summary: String::new(),
            handler: Arc::new(move |ctx, payload| Box::pin(handler(ctx, payload))),
        }
    }

    /// Override the queue name for this job.
    #[must_use]
    pub fn queue(mut self, queue: impl Into<String>) -> Self {
        self.queue = queue.into();
        self
    }

    /// Override the maximum number of retry attempts for this job.
    #[must_use]
    pub fn max_attempts(mut self, attempts: i64) -> Self {
        self.max_attempts = attempts;
        self
    }

    /// Set a short human-readable summary for the job manifest.
    #[must_use]
    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }

    /// Extract serializable job metadata for the application manifest.
    pub fn meta(&self) -> JobMeta {
        JobMeta {
            name: self.name.clone(),
            queue: self.queue.clone(),
            max_attempts: self.max_attempts,
            summary: self.summary.clone(),
        }
    }
}

/// Recurring maintenance schedule that enqueues a registered job on a fixed interval.
///
/// Each tick enqueues the job on its [`JobDef`] queue with its `max_attempts`.
#[derive(Debug, Clone)]
pub struct ScheduleDef {
    /// Registered job name to enqueue on each tick.
    pub job_name: String,
    /// Interval between scheduled enqueues.
    pub every: Duration,
    /// JSON payload enqueued on each scheduled run.
    pub payload: Value,
    /// Skip a tick while an earlier run with the same payload is still queued, running, or
    /// waiting to retry (see [`ScheduleDef::skip_if_running`]).
    pub skip_if_running: bool,
}

impl ScheduleDef {
    /// Create a recurring schedule that enqueues `job_name` with `payload` on every `every` interval.
    #[must_use]
    pub fn every(every: Duration, job_name: impl Into<String>, payload: Value) -> Self {
        Self {
            job_name: job_name.into(),
            every,
            payload,
            skip_if_running: false,
        }
    }

    /// Skip a tick while an earlier run of this schedule is still queued, running, or waiting to
    /// retry, so runs never stack up when one takes longer than `every`.
    ///
    /// The check and insert happen in one statement via [`Jobs::enqueue_unless_active`], so it
    /// holds across processes sharing the database.
    #[must_use]
    pub const fn skip_if_running(mut self) -> Self {
        self.skip_if_running = true;
        self
    }
}

/// Dispatches `SQLite`-queued jobs to discovered [`JobDef`] handlers.
#[derive(Debug, Clone)]
pub struct JobRegistry {
    handlers: Arc<HashMap<String, JobDef>>,
}

impl JobRegistry {
    /// Build a registry from discovered `jobs`, including the built-in `slabs.deliver_webhook` handler.
    #[must_use]
    pub fn new(jobs: Vec<JobDef>) -> Self {
        let mut map = HashMap::new();
        // Built-in dev-safe webhook delivery job (records delivery as 200 in outbox unless overridden)
        map.insert(
            "slabs.deliver_webhook".to_string(),
            JobDef::new("slabs.deliver_webhook", default_deliver_webhook)
                .queue("webhooks")
                .summary("Built-in webhook delivery handler"),
        );
        for job in jobs {
            map.insert(job.name.clone(), job);
        }
        Self {
            handlers: Arc::new(map),
        }
    }

    /// Execute a registered job directly by name (ideal for testing scheduled/maintenance jobs).
    pub async fn run_now(&self, ctx: &AppCtx, job_name: &str, payload: Value) -> SlabResult<()> {
        let def = self
            .handlers
            .get(job_name)
            .ok_or_else(|| SlabError::not_found(format!("no job handler `{job_name}`")))?;
        (def.handler)(ctx.clone(), payload).await
    }

    /// Dispatch a claimed [`JobRecord`] to its registered handler.
    ///
    /// If the stored JSON payload cannot be parsed (a poison pill), immediately dead-letters the
    /// job via [`Jobs::mark_dead`], records a `job_dead` incident (firing the incident webhook on
    /// `Opened` or `Reopened`), and returns an error so it cannot stall the queue.
    pub async fn dispatch(&self, ctx: &AppCtx, job: &JobRecord) -> SlabResult<()> {
        let Some(def) = self.handlers.get(&job.job_name) else {
            return Err(SlabError::not_found(format!(
                "no job handler registered for `{}`",
                job.job_name
            )));
        };

        let payload: Value = match serde_json::from_str(&job.payload_json) {
            Ok(v) => v,
            Err(e) => {
                let msg = format!("invalid job payload: {e}");
                let _ = ctx.jobs.mark_dead_attempt(job, &msg).await;
                record_poison_pill_job_incident(ctx, job, &msg).await;
                return Err(SlabError::bad_request(msg));
            }
        };

        (def.handler)(ctx.clone(), payload).await
    }

    /// Claim and execute the next ready job from the queue, returning `Ok(true)` if a job was processed.
    pub async fn run_next(&self, ctx: &AppCtx) -> SlabResult<bool> {
        let Some(record) = ctx.jobs.claim_next().await? else {
            return Ok(false);
        };

        let Some(def) = self.handlers.get(&record.job_name) else {
            let msg = format!("no job handler registered for `{}`", record.job_name);
            ctx.jobs.mark_failed(&record, &msg).await?;
            return Ok(true);
        };

        let payload: Value = match serde_json::from_str(&record.payload_json) {
            Ok(v) => v,
            Err(e) => {
                let msg = format!("invalid job payload: {e}");
                let _ = ctx.jobs.mark_dead_attempt(&record, &msg).await;
                record_poison_pill_job_incident(ctx, &record, &msg).await;
                return Err(SlabError::bad_request(msg));
            }
        };

        match (def.handler)(ctx.clone(), payload).await {
            Ok(()) => {
                let _ = ctx.jobs.mark_done_attempt(&record).await?;
            }
            Err(err) => {
                tracing::warn!(job_id = %record.id, job_name = %record.job_name, error = %err, "job execution failed");
                ctx.jobs.mark_failed(&record, &err.to_string()).await?;
            }
        }

        Ok(true)
    }

    /// Repeatedly run ready jobs until the queue is empty, returning the number of jobs processed.
    pub async fn drain_ready(&self, ctx: &AppCtx) -> SlabResult<usize> {
        let mut processed = 0;
        while self.run_next(ctx).await? {
            processed += 1;
        }
        Ok(processed)
    }

    /// Spawn background job worker tasks without an external shutdown signal.
    pub fn spawn_workers(&self, ctx: &AppCtx) {
        static NEVER_SHUTDOWN: OnceLock<watch::Sender<bool>> = OnceLock::new();
        let rx = NEVER_SHUTDOWN
            .get_or_init(|| watch::channel(false).0)
            .subscribe();
        let _ = self.spawn_workers_with_shutdown(ctx, &rx);
    }

    /// Split `job_concurrency` workers into a shared pool plus one dedicated pool per entry in
    /// `queue_workers` (`SLABS_JOB_QUEUE_WORKERS`).
    ///
    /// A dedicated pool claims only jobs whose registered [`JobDef`] queue matches, and the shared
    /// pool (listed first, at least one worker) claims every other job. Queues with no registered
    /// job are skipped with a warning.
    #[must_use]
    pub fn worker_pools(
        &self,
        job_concurrency: usize,
        queue_workers: &BTreeMap<String, usize>,
    ) -> Vec<WorkerPool> {
        let mut dedicated = Vec::new();
        let mut dedicated_names = Vec::new();
        for (queue, &workers) in queue_workers {
            if workers == 0 {
                continue;
            }
            let mut names: Vec<String> = self
                .handlers
                .values()
                .filter(|def| &def.queue == queue)
                .map(|def| def.name.clone())
                .collect();
            if names.is_empty() {
                tracing::warn!(
                    queue = %queue,
                    "SLABS_JOB_QUEUE_WORKERS names a queue that no registered job uses; ignoring it"
                );
                continue;
            }
            names.sort();
            dedicated_names.extend(names.iter().cloned());
            dedicated.push(WorkerPool::new(
                queue.clone(),
                workers,
                ClaimFilter::Only(names),
            ));
        }
        let reserved: usize = dedicated.iter().map(|pool| pool.concurrency).sum();
        let shared_filter = if dedicated_names.is_empty() {
            ClaimFilter::Any
        } else {
            dedicated_names.sort();
            ClaimFilter::Except(dedicated_names)
        };
        let mut pools = vec![WorkerPool::new(
            "general",
            job_concurrency.saturating_sub(reserved).max(1),
            shared_filter,
        )];
        pools.extend(dedicated);
        pools
    }

    /// Spawn background job worker tasks that stop cleanly when `shutdown` is signaled.
    ///
    /// Splits workers into pools with [`JobRegistry::worker_pools`] and delegates execution to
    /// [`Jobs::spawn_worker_pools_with_telemetry`] for lease reclamation, timeouts, panic
    /// isolation, dead-letter incident capture, and slow-job tracking, returning the spawned
    /// [`JoinHandle`]s for graceful drain.
    pub fn spawn_workers_with_shutdown(
        &self,
        ctx: &AppCtx,
        shutdown: &watch::Receiver<bool>,
    ) -> Vec<JoinHandle<()>> {
        let pools = self.worker_pools(
            ctx.config.job_concurrency.max(1),
            &ctx.config.job_queue_workers,
        );
        if pools.len() > 1 {
            for pool in &pools {
                tracing::info!(
                    pool = %pool.name,
                    workers = pool.concurrency,
                    "starting dedicated job worker pool"
                );
            }
        }
        let poll_interval = Duration::from_millis(ctx.config.job_poll_interval_ms.max(50));
        let registry = self.clone();
        let worker_ctx = ctx.clone();

        ctx.jobs.spawn_worker_pools_with_telemetry(
            &pools,
            poll_interval,
            shutdown,
            move |job| {
                let registry = registry.clone();
                let worker_ctx = worker_ctx.clone();
                async move { registry.dispatch(&worker_ctx, &job).await }
            },
            Some(ctx.incidents.clone()),
            ctx.config.slow_job_ms,
            ctx.config.git_sha.clone(),
        )
    }

    /// Spawn recurring schedule tasks without an external shutdown signal.
    pub fn spawn_schedules(&self, ctx: &AppCtx, schedules: Vec<ScheduleDef>) {
        static NEVER_SHUTDOWN: OnceLock<watch::Sender<bool>> = OnceLock::new();
        let rx = NEVER_SHUTDOWN
            .get_or_init(|| watch::channel(false).0)
            .subscribe();
        let _ = self.spawn_schedules_with_shutdown(ctx, schedules, &rx);
    }

    /// Spawn recurring schedule tasks that stop cleanly when `shutdown` is signaled, returning
    /// their [`JoinHandle`]s.
    pub fn spawn_schedules_with_shutdown(
        &self,
        ctx: &AppCtx,
        schedules: Vec<ScheduleDef>,
        shutdown: &watch::Receiver<bool>,
    ) -> Vec<JoinHandle<()>> {
        let mut handles = Vec::with_capacity(schedules.len());
        for schedule in schedules {
            let sched_ctx = ctx.clone();
            let mut rx = shutdown.clone();
            let (queue, max_attempts) = self.handlers.get(&schedule.job_name).map_or_else(
                || {
                    tracing::warn!(
                        job = %schedule.job_name,
                        "schedule names a job with no registered handler"
                    );
                    ("default".to_string(), 5)
                },
                |def| (def.queue.clone(), def.max_attempts),
            );
            handles.push(tokio::spawn(async move {
                let mut ticker = tokio::time::interval(schedule.every);
                ticker.tick().await;
                loop {
                    tokio::select! {
                        _ = ticker.tick() => {
                            if let Err(err) = enqueue_scheduled(
                                &sched_ctx,
                                &schedule,
                                &queue,
                                max_attempts,
                            )
                            .await
                            {
                                tracing::error!(
                                    job = %schedule.job_name,
                                    error = %err,
                                    "failed to enqueue scheduled job"
                                );
                            }
                        }
                        changed = rx.changed() => {
                            if changed.is_err() || *rx.borrow() {
                                break;
                            }
                        }
                    }
                }
            }));
        }
        handles
    }
}

/// Enqueue one tick of `schedule` on `queue`, skipping it while an earlier run is active when
/// the schedule opted into [`ScheduleDef::skip_if_running`].
async fn enqueue_scheduled(
    ctx: &AppCtx,
    schedule: &ScheduleDef,
    queue: &str,
    max_attempts: i64,
) -> SlabResult<()> {
    if schedule.skip_if_running {
        let inserted = ctx
            .jobs
            .enqueue_unless_active(
                &schedule.job_name,
                queue,
                schedule.payload.clone(),
                max_attempts,
            )
            .await?;
        if inserted.is_none() {
            tracing::info!(
                job = %schedule.job_name,
                "skipped scheduled job; the previous run is still queued or running"
            );
        }
        return Ok(());
    }
    let mut tx = ctx.db.begin().await?;
    ctx.jobs
        .enqueue_with_options_in_tx(
            &mut tx,
            &schedule.job_name,
            queue,
            schedule.payload.clone(),
            max_attempts,
            0,
        )
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn default_deliver_webhook(ctx: AppCtx, payload: Value) -> SlabResult<()> {
    let delivery_id = payload
        .get("delivery_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| SlabError::bad_request("missing delivery_id"))?;
    if ctx.config.webhooks_live {
        match ctx
            .webhooks
            .deliver_http(delivery_id, ctx.config.webhooks_allow_local)
            .await
        {
            // An inactive webhook or a URL the SSRF policy refuses fails the same way on every
            // retry. The delivery row already records the error, so finish the job instead of
            // retrying it into a dead-letter incident.
            Err(SlabError::Forbidden(reason)) => {
                tracing::info!(delivery_id, reason = %reason, "webhook delivery not attempted");
            }
            other => {
                other?;
            }
        }
    } else {
        // Dev/test safe mode: marks signed delivery recorded in outbox without external HTTP calls.
        ctx.webhooks.mark_delivered(delivery_id, 200).await?;
    }
    Ok(())
}

/// Assemble the full [`axum::Router`] from discovered slabs, built-in endpoints, and middleware.
///
/// Slabs registered on the same path with different HTTP methods are merged into one
/// [`MethodRouter`]. Mounts health probes (`/health`, `/health/live`, `/health/ready`,
/// `/_slabs/health`), `/_slabs/metrics`, `/_slabs/vendor/*`, `/assets/{hash}/{*path}`, and
/// dev-only endpoints (`/_slabs/manifest`, `/_slabs/openapi.json`, `/_slabs/mail`) when
/// `ctx.config.env.is_dev_or_test()`, then applies the hardened Tower middleware stack.
pub fn build_router(ctx: AppCtx, slabs: Vec<SlabDef>, jobs: &[JobDef]) -> Router {
    let manifest = Arc::new(AppManifest {
        app_name: ctx.config.app_name.clone(),
        routes: slabs.iter().map(SlabDef::meta).collect(),
        jobs: jobs.iter().map(JobDef::meta).collect(),
    });

    let max_body_bytes = ctx.config.max_body_bytes;
    let mut grouped: BTreeMap<String, MethodRouter<AppCtx>> = BTreeMap::new();
    let mut skip_csrf_routes: HashSet<(String, String)> = HashSet::new();
    let mut route_sources: HashMap<(String, String), String> = HashMap::new();
    for slab in slabs {
        if slab.skip_csrf {
            skip_csrf_routes.insert((slab.method.to_ascii_uppercase(), slab.path.clone()));
        }
        let source_file = derive_slab_source_file(&slab);
        route_sources.insert(
            (slab.method.to_ascii_uppercase(), slab.path.clone()),
            source_file,
        );
        let limit = slab.max_body_bytes.unwrap_or(max_body_bytes);
        let slab_router: MethodRouter<AppCtx> = slab
            .router
            .layer::<_, std::convert::Infallible>(DefaultBodyLimit::max(limit))
            .layer(RequestBodyLimitLayer::new(limit));
        match grouped.entry(slab.path) {
            Entry::Occupied(mut existing) => {
                let taken = std::mem::take(existing.get_mut());
                *existing.get_mut() = taken.merge(slab_router);
            }
            Entry::Vacant(slot) => {
                slot.insert(slab_router);
            }
        }
    }
    ctx.metrics.set_route_sources(route_sources);

    let has_custom_health = grouped.contains_key("/health");
    let has_custom_health_live = grouped.contains_key("/health/live");
    let has_custom_health_ready = grouped.contains_key("/health/ready");

    let mut router: Router<AppCtx> = Router::new();
    for (path, method_router) in grouped {
        router = router.route(&path, method_router);
    }

    let mut system_router: Router<AppCtx> = Router::new();
    if !has_custom_health {
        system_router = system_router.route("/health", get(health_handler));
    }
    if !has_custom_health_live {
        system_router = system_router.route("/health/live", get(health_live_handler));
    }
    if !has_custom_health_ready {
        system_router = system_router.route("/health/ready", get(health_ready_handler));
    }

    system_router = system_router
        .route("/_slabs/health", get(health_handler))
        .route("/_slabs/metrics", get(metrics_handler))
        .route("/_slabs/incidents", get(list_incidents_handler))
        .route("/_slabs/incidents/{id}", get(get_incident_handler))
        .route(
            "/_slabs/incidents/{id}/attachments/{blob_id}",
            get(incident_attachment_handler),
        )
        .route(
            "/_slabs/incidents/{id}/resolve",
            post(resolve_incident_handler),
        )
        .route("/_slabs/vendor/basecoat.min.css", get(vendor_basecoat_css))
        .route("/_slabs/vendor/basecoat.min.js", get(vendor_basecoat_js))
        .route("/_slabs/vendor/htmx.min.js", get(vendor_htmx_js))
        .route("/_slabs/vendor/htmx-ext-sse.js", get(vendor_htmx_sse_js))
        .route(
            "/_slabs/vendor/idiomorph-ext.min.js",
            get(vendor_idiomorph_js),
        )
        .route("/_slabs/vendor/alpine.min.js", get(vendor_alpine_js))
        .route("/_slabs/vendor/sw-register.js", get(vendor_sw_register_js))
        .route("/assets/{hash}/{*path}", get(serve_asset_handler));

    if ctx.config.env.is_dev_or_test() {
        let openapi_manifest = manifest.clone();
        system_router = system_router
            .route(
                "/_slabs/manifest",
                get(move || {
                    let m = manifest.clone();
                    async move { Json((*m).clone()) }
                }),
            )
            .route(
                "/_slabs/openapi.json",
                get(move || {
                    let m = openapi_manifest.clone();
                    async move { Json(m.to_openapi_3_1()) }
                }),
            )
            .route("/_slabs/mail", get(dev_mail_outbox_handler));
    }

    router = router.merge(
        system_router
            .layer(DefaultBodyLimit::max(max_body_bytes))
            .layer(RequestBodyLimitLayer::new(max_body_bytes)),
    );

    let cookie_secure = ctx.config.cookie_secure;
    let cors_origins: Vec<HeaderValue> = ctx
        .config
        .cors_origins
        .iter()
        .filter_map(|o| {
            let trimmed = o.trim();
            if trimmed.is_empty() {
                None
            } else {
                HeaderValue::from_str(trimmed).ok()
            }
        })
        .collect();

    let x_request_id = HeaderName::from_static("x-request-id");
    let state_ctx = ctx.clone();
    let csrf_state = CsrfState {
        ctx: state_ctx.clone(),
        skip_routes: Arc::new(skip_csrf_routes),
    };

    let read_only_ctx = ctx.clone();
    let error_pages = error_pages::ErrorPages::load(&ctx.config.public_dir, ctx.config.env);
    let mut app = router
        .route_layer(middleware::from_fn_with_state(
            state_ctx,
            metrics_middleware,
        ))
        .route_layer(middleware::from_fn_with_state(csrf_state, csrf_middleware))
        .with_state(ctx)
        .layer(middleware::from_fn_with_state(
            read_only_ctx,
            app_read_only_middleware,
        ))
        .layer(middleware::from_fn_with_state(
            error_pages,
            error_pages::error_page_middleware,
        ))
        .layer(CompressionLayer::new())
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("SAMEORIGIN"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::REFERRER_POLICY,
            HeaderValue::from_static("strict-origin-when-cross-origin"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            HeaderName::from_static("permissions-policy"),
            HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
        ));

    if cookie_secure {
        app = app.layer(SetResponseHeaderLayer::if_not_present(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000; includeSubDomains"),
        ));
    }

    if !cors_origins.is_empty() {
        let cors = CorsLayer::new()
            .allow_origin(AllowOrigin::list(cors_origins))
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
                Method::OPTIONS,
            ])
            .allow_headers([
                header::AUTHORIZATION,
                header::CONTENT_TYPE,
                header::ACCEPT,
                HeaderName::from_static("hx-request"),
                HeaderName::from_static("hx-target"),
                HeaderName::from_static("hx-current-url"),
                HeaderName::from_static("x-csrf-token"),
                HeaderName::from_static("x-request-id"),
            ])
            .allow_credentials(true);
        app = app.layer(cors);
    }

    let trace_layer = TraceLayer::new_for_http().make_span_with(|request: &Request| {
        let request_id = request
            .headers()
            .get("x-request-id")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if request.uri().query().is_none() {
            let safe_path = slabs_core::redact::redact_text(request.uri().path());
            tracing::info_span!(
                "http_request",
                method = %request.method(),
                uri = %safe_path,
                version = ?request.version(),
                request_id = %request_id,
            )
        } else {
            let raw_uri = request.uri().to_string();
            let safe_uri = slabs_core::redact::redact_uri_str(&raw_uri);
            tracing::info_span!(
                "http_request",
                method = %request.method(),
                uri = %safe_uri,
                version = ?request.version(),
                request_id = %request_id,
            )
        }
    });

    app.layer(PropagateRequestIdLayer::new(x_request_id.clone()))
        .layer(trace_layer)
        .layer(SetRequestIdLayer::new(x_request_id, MakeUlidRequestId))
        .layer(middleware::from_fn(sanitize_request_id_middleware))
}

async fn sanitize_request_id_middleware(mut request: Request, next: Next) -> Response {
    let x_request_id = HeaderName::from_static("x-request-id");
    let invalid = request.headers().get(&x_request_id).is_some_and(|val| {
        val.to_str().map_or(true, |s| {
            s.is_empty()
                || s.len() > 64
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
    });
    if invalid {
        request.headers_mut().remove(&x_request_id);
    }
    next.run(request).await
}

fn panic_payload_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "handler panicked".to_owned()
    }
}

#[derive(Clone)]
struct IncidentNotifierConfig {
    app_name: String,
    env: AppEnv,
    webhook_url: Option<String>,
    webhook_secret: Option<String>,
    webhooks_allow_local: bool,
    notify_emails: Vec<String>,
}

fn incident_webhook_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("failed to build incident webhook HTTP client")
    })
}

fn sign_incident_webhook(secret: &str, body: &[u8]) -> String {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts keys of any size");
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

fn spawn_incident_webhook_from_config(
    cfg: &IncidentNotifierConfig,
    event: &'static str,
    record: &IncidentRecord,
) {
    let Some(raw_url) = cfg.webhook_url.as_deref() else {
        return;
    };
    let validated_url = match Webhooks::validate_url_with_policy(raw_url, cfg.webhooks_allow_local)
    {
        Ok(url) => url,
        Err(err) => {
            tracing::warn!(
                error = %err,
                "skipped incident webhook notification because URL failed SSRF validation"
            );
            return;
        }
    };

    let payload = json!({
        "protocol": INCIDENT_PROTOCOL_VERSION,
        "event": event,
        "sent_at": Utc::now().to_rfc3339_opts(SecondsFormat::Micros, true),
        "app": cfg.app_name,
        "env": cfg.env.as_str(),
        "incident": record,
    });
    let Ok(body_bytes) = serde_json::to_vec(&payload) else {
        tracing::warn!("failed to serialize incident webhook payload");
        return;
    };
    let signature = cfg
        .webhook_secret
        .as_deref()
        .map(|secret| sign_incident_webhook(secret, &body_bytes));

    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        tracing::warn!(
            incident_id = %record.id,
            event,
            "skipped incident webhook notification because no Tokio runtime is active"
        );
        return;
    };
    handle.spawn(async move {
        let client = incident_webhook_client();
        let mut req = client
            .post(&validated_url)
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-slabs-event", event)
            .header("x-slabs-protocol", INCIDENT_PROTOCOL_VERSION)
            .body(body_bytes);
        if let Some(sig) = signature {
            req = req.header("x-slabs-signature", sig);
        }
        if let Err(err) = req.send().await {
            tracing::warn!(error = %err, event, "incident webhook notification failed");
        }
    });
}

fn spawn_incident_webhook(ctx: &AppCtx, event: &'static str, record: &IncidentRecord) {
    let cfg = IncidentNotifierConfig {
        app_name: ctx.config.app_name.clone(),
        env: ctx.config.env,
        webhook_url: ctx.config.incident_webhook_url.clone(),
        webhook_secret: ctx.config.incident_webhook_secret.clone(),
        webhooks_allow_local: ctx.config.webhooks_allow_local,
        notify_emails: Vec::new(),
    };
    spawn_incident_webhook_from_config(&cfg, event, record);
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut iter = text.chars();
    let prefix: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

fn sanitize_email_header_line(raw: &str, max_chars: usize) -> String {
    let collapsed: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || c.is_whitespace() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let trimmed = collapsed.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&trimmed, max_chars)
}

fn format_incident_email(
    app_name: &str,
    env: AppEnv,
    event: &str,
    record: &IncidentRecord,
) -> (String, String, String) {
    let safe_app = sanitize_email_header_line(app_name, 48);
    let safe_kind = sanitize_email_header_line(&record.kind, 32);
    let short_err = sanitize_email_header_line(&record.error_message, 90);
    let env_str = env.as_str();
    let subject = format!("[{safe_app} ({env_str})] {event} ({safe_kind}): {short_err}");

    let route_display = record.route_pattern.as_deref().unwrap_or("(none)");
    let sha_display = record.git_sha.as_deref().unwrap_or("(unset)");
    let detail_excerpt = record
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| truncate_chars(s, 600));
    let inspect_cmd = format!("slabs incidents show {}", record.id);

    let mut text_body = format!(
        "{app_name} — {event} ({status})\n\n\
         Incident ID: {id}\n\
         Kind: {kind}\n\
         Event: {event}\n\
         Status: {status}\n\
         Environment: {env_str}\n\
         Source file: {source_file}\n\
         Route: {route_display}\n\
         Git SHA: {sha_display}\n\
         Occurrences: {occurrences}\n\
         Error: {error_message}\n",
        status = record.status,
        id = record.id,
        kind = record.kind,
        source_file = record.source_file,
        occurrences = record.occurrences,
        error_message = record.error_message,
    );
    if let Some(ref excerpt) = detail_excerpt {
        let _ = write!(text_body, "\nDetail:\n{excerpt}\n");
    }
    let _ = write!(text_body, "\nInspect:\n{inspect_cmd}\n");

    let badge_style = if event == "incident.reopened" {
        "display:inline-block;padding:3px 8px;border-radius:999px;font-size:12px;font-weight:600;background:#fef3c7;color:#92400e;"
    } else if matches!(record.kind.as_str(), "http_5xx" | "panic" | "job_dead") {
        "display:inline-block;padding:3px 8px;border-radius:999px;font-size:12px;font-weight:600;background:#fee2e2;color:#991b1b;"
    } else {
        "display:inline-block;padding:3px 8px;border-radius:999px;font-size:12px;font-weight:600;background:#e4e4e7;color:#27272a;"
    };

    let body_markup = maud::html! {
        p style="margin:0 0 12px;" {
            span style=(badge_style) { (event) " · " (record.kind) }
        }
        h1 style="margin:0 0 12px;font-size:18px;line-height:1.35;color:#18181b;" {
            (record.error_message)
        }
        table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="border-collapse:collapse;margin:16px 0;font-size:13px;" {
            tr {
                td style="padding:6px 10px 6px 0;color:#71717a;white-space:nowrap;vertical-align:top;" { "Incident ID" }
                td style="padding:6px 0;color:#18181b;word-break:break-all;" {
                    code style="font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:12px;" { (record.id) }
                }
            }
            tr {
                td style="padding:6px 10px 6px 0;color:#71717a;white-space:nowrap;vertical-align:top;" { "Event / Status" }
                td style="padding:6px 0;color:#18181b;" { (event) " (" (record.status) ")" }
            }
            tr {
                td style="padding:6px 10px 6px 0;color:#71717a;white-space:nowrap;vertical-align:top;" { "Kind" }
                td style="padding:6px 0;color:#18181b;" {
                    code style="font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:12px;" { (record.kind) }
                }
            }
            tr {
                td style="padding:6px 10px 6px 0;color:#71717a;white-space:nowrap;vertical-align:top;" { "Environment" }
                td style="padding:6px 0;color:#18181b;" { (app_name) " (" (env_str) ")" }
            }
            tr {
                td style="padding:6px 10px 6px 0;color:#71717a;white-space:nowrap;vertical-align:top;" { "Source file" }
                td style="padding:6px 0;color:#18181b;word-break:break-all;" {
                    code style="font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:12px;" { (record.source_file) }
                }
            }
            tr {
                td style="padding:6px 10px 6px 0;color:#71717a;white-space:nowrap;vertical-align:top;" { "Route" }
                td style="padding:6px 0;color:#18181b;word-break:break-all;" {
                    code style="font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:12px;" { (route_display) }
                }
            }
            tr {
                td style="padding:6px 10px 6px 0;color:#71717a;white-space:nowrap;vertical-align:top;" { "Git SHA" }
                td style="padding:6px 0;color:#18181b;word-break:break-all;" {
                    code style="font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:12px;" { (sha_display) }
                }
            }
            tr {
                td style="padding:6px 10px 6px 0;color:#71717a;white-space:nowrap;vertical-align:top;" { "Occurrences" }
                td style="padding:6px 0;color:#18181b;" { (record.occurrences) }
            }
        }
        @if let Some(ref excerpt) = detail_excerpt {
            p style="margin:16px 0 6px;font-size:12px;font-weight:600;text-transform:uppercase;letter-spacing:0.04em;color:#71717a;" {
                "Detail"
            }
            pre style="margin:0 0 16px;padding:12px;background:#f4f4f5;border:1px solid #e4e4e7;border-radius:6px;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:12px;line-height:1.5;white-space:pre-wrap;word-break:break-word;color:#18181b;" {
                (excerpt)
            }
        }
        p style="margin:16px 0 6px;font-size:12px;font-weight:600;text-transform:uppercase;letter-spacing:0.04em;color:#71717a;" {
            "Inspect with Slabs CLI"
        }
        pre style="margin:0;padding:10px 12px;background:#18181b;border-radius:6px;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:12px;color:#fafafa;white-space:pre-wrap;word-break:break-all;" {
            (inspect_cmd)
        }
    };

    let html_body = slabs_html::email_layout(&subject, body_markup).into_string();
    (subject, text_body, html_body)
}

fn spawn_incident_email_notifications(
    cfg: &IncidentNotifierConfig,
    mail: &Mailer,
    event: &'static str,
    record: &IncidentRecord,
) {
    if cfg.notify_emails.is_empty() {
        return;
    }
    let recipients: Vec<String> = cfg
        .notify_emails
        .iter()
        .flat_map(|entry| AppConfig::parse_incident_notify_emails(entry))
        .fold(Vec::new(), |mut acc, addr| {
            if !acc.contains(&addr) {
                acc.push(addr);
            }
            acc
        });
    if recipients.is_empty() {
        return;
    }

    let (subject, text_body, html_body) =
        format_incident_email(&cfg.app_name, cfg.env, event, record);

    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        tracing::warn!(
            incident_id = %record.id,
            event,
            "skipped incident email notification because no Tokio runtime is active"
        );
        return;
    };
    let mail = mail.clone();
    let incident_id = record.id.clone();
    handle.spawn(async move {
        for to in recipients {
            let email = Email {
                from: String::new(),
                to: to.clone(),
                subject: subject.clone(),
                text_body: text_body.clone(),
                html_body: Some(html_body.clone()),
            };
            if let Err(err) = mail.send(email).await {
                tracing::warn!(
                    incident_id = %incident_id,
                    recipient = %to,
                    event,
                    error = %err,
                    "incident email notification failed"
                );
            }
        }
    });
}

async fn record_and_notify_incident(ctx: &AppCtx, input: IncidentInput) -> Option<IncidentRecord> {
    match ctx.incidents.record_with_outcome(input).await {
        Ok((record, _outcome)) => Some(record),
        Err(err) => {
            tracing::error!(error = %err, "failed to persist runtime incident");
            None
        }
    }
}

async fn record_poison_pill_job_incident(ctx: &AppCtx, job: &JobRecord, msg: &str) {
    let input = IncidentInput {
        kind: "job_dead".into(),
        source_file: format!("jobs/{}.rs", job.job_name),
        route_pattern: Some(job.job_name.clone()),
        status_code: None,
        error_message: msg.to_owned(),
        detail: Some(format!(
            "job {} ({}) dead-lettered due to invalid JSON payload: {msg}",
            job.id, job.job_name
        )),
        context_json: json!({
            "job_id": job.id,
            "job_type": job.job_name,
            "attempts": job.attempts,
            "max_attempts": job.max_attempts,
            "env": ctx.config.env.as_str(),
            "git_sha": ctx.config.git_sha,
        }),
        git_sha: ctx.config.git_sha.clone(),
        custom_fingerprint: None,
    };
    let _ = record_and_notify_incident(ctx, input).await;
}

async fn metrics_middleware(State(ctx): State<AppCtx>, request: Request, next: Next) -> Response {
    let method = request.method().as_str().to_owned();
    let raw_path = request.uri().path().to_owned();
    let route_pattern = request
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| raw_path.clone(), |m| m.as_str().to_owned());
    let request_id = request
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let is_ws_upgrade = request
        .headers()
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let source_file = ctx.metrics.source_file(&method, &route_pattern);
    let started = Instant::now();

    match AssertUnwindSafe(next.run(request)).catch_unwind().await {
        Ok(response) => {
            let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            let status = response.status();
            let is_5xx = status.is_server_error();
            let is_sse = response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.to_ascii_lowercase().starts_with("text/event-stream"));
            let is_stream = is_ws_upgrade || status == StatusCode::SWITCHING_PROTOCOLS || is_sse;
            let is_internal_route = raw_path.starts_with("/_slabs/");
            let is_slow =
                !is_internal_route && !is_stream && elapsed_ms >= ctx.config.slow_request_ms;

            ctx.metrics.record_request(
                &method,
                &route_pattern,
                &source_file,
                elapsed_ms,
                is_5xx,
                is_slow,
            );

            if is_5xx {
                tracing::error!(
                    slab_file = %source_file,
                    method = %method,
                    route = %route_pattern,
                    status = status.as_u16(),
                    latency_ms = elapsed_ms,
                    request_id = %request_id,
                    git_sha = ctx.config.git_sha.as_deref().unwrap_or(""),
                    "HTTP 5xx response"
                );
                let input = IncidentInput {
                    kind: "http_5xx".into(),
                    source_file: source_file.clone(),
                    route_pattern: Some(route_pattern.clone()),
                    status_code: Some(i64::from(status.as_u16())),
                    error_message: format!(
                        "HTTP {} on {} {}",
                        status.as_u16(),
                        method,
                        route_pattern
                    ),
                    detail: Some(format!(
                        "{method} {route_pattern} returned {} in {elapsed_ms}ms",
                        status.as_u16()
                    )),
                    context_json: json!({
                        "method": method,
                        "request_id": request_id,
                        "latency_ms": elapsed_ms,
                        "status": status.as_u16(),
                        "env": ctx.config.env.as_str(),
                        "git_sha": ctx.config.git_sha,
                    }),
                    git_sha: ctx.config.git_sha.clone(),
                    custom_fingerprint: None,
                };
                let _ = record_and_notify_incident(&ctx, input).await;
            }

            if is_slow {
                tracing::warn!(
                    slab_file = %source_file,
                    method = %method,
                    route = %route_pattern,
                    status = status.as_u16(),
                    latency_ms = elapsed_ms,
                    request_id = %request_id,
                    git_sha = ctx.config.git_sha.as_deref().unwrap_or(""),
                    "slow HTTP request"
                );
                let input = IncidentInput {
                    kind: "slow_request".into(),
                    source_file,
                    route_pattern: Some(route_pattern.clone()),
                    status_code: Some(i64::from(status.as_u16())),
                    error_message: format!(
                        "slow request on {} {} exceeded {}ms threshold",
                        method, route_pattern, ctx.config.slow_request_ms
                    ),
                    detail: Some(format!(
                        "{method} {route_pattern} took {elapsed_ms}ms (threshold {}ms, status {})",
                        ctx.config.slow_request_ms,
                        status.as_u16()
                    )),
                    context_json: json!({
                        "method": method,
                        "request_id": request_id,
                        "latency_ms": elapsed_ms,
                        "threshold_ms": ctx.config.slow_request_ms,
                        "status": status.as_u16(),
                        "env": ctx.config.env.as_str(),
                        "git_sha": ctx.config.git_sha,
                    }),
                    git_sha: ctx.config.git_sha.clone(),
                    custom_fingerprint: None,
                };
                let _ = record_and_notify_incident(&ctx, input).await;
            }

            response
        }
        Err(panic_payload) => {
            let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            let panic_msg = panic_payload_message(panic_payload.as_ref());
            let is_slow =
                !raw_path.starts_with("/_slabs/") && elapsed_ms >= ctx.config.slow_request_ms;

            tracing::error!(
                slab_file = %source_file,
                method = %method,
                route = %route_pattern,
                status = StatusCode::INTERNAL_SERVER_ERROR.as_u16(),
                latency_ms = elapsed_ms,
                request_id = %request_id,
                git_sha = ctx.config.git_sha.as_deref().unwrap_or(""),
                panic = %panic_msg,
                "HTTP handler panicked"
            );

            ctx.metrics.record_request(
                &method,
                &route_pattern,
                &source_file,
                elapsed_ms,
                true,
                is_slow,
            );

            let input = IncidentInput {
                kind: "panic".into(),
                source_file,
                route_pattern: Some(route_pattern.clone()),
                status_code: Some(500),
                error_message: panic_msg.clone(),
                detail: Some(format!(
                    "HTTP {method} {route_pattern} panicked: {panic_msg}"
                )),
                context_json: json!({
                    "method": method,
                    "request_id": request_id,
                    "latency_ms": elapsed_ms,
                    "env": ctx.config.env.as_str(),
                    "git_sha": ctx.config.git_sha,
                }),
                git_sha: ctx.config.git_sha.clone(),
                custom_fingerprint: None,
            };
            let _ = record_and_notify_incident(&ctx, input).await;

            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "internal_error", "message": "internal server error" })),
            )
                .into_response()
        }
    }
}

#[derive(Clone)]
struct CsrfState {
    ctx: AppCtx,
    skip_routes: Arc<HashSet<(String, String)>>,
}

async fn csrf_middleware(State(state): State<CsrfState>, request: Request, next: Next) -> Response {
    if !state.ctx.config.csrf_enforce {
        return next.run(request).await;
    }

    if !matches!(
        *request.method(),
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    ) {
        return next.run(request).await;
    }

    let headers = request.headers();
    if !headers.contains_key(header::COOKIE) {
        return next.run(request).await;
    }

    if headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.len() > 7 && v[..7].eq_ignore_ascii_case("bearer "))
    {
        return next.run(request).await;
    }

    if !state.skip_routes.is_empty() {
        let method = request.method().as_str().to_ascii_uppercase();
        let matched_path = request
            .extensions()
            .get::<MatchedPath>()
            .map_or_else(|| request.uri().path(), MatchedPath::as_str);
        if state
            .skip_routes
            .contains(&(method, matched_path.to_owned()))
        {
            return next.run(request).await;
        }
    }

    let origin_header = headers
        .get(header::ORIGIN)
        .map(|val| val.to_str().map(str::trim));

    if let Some(Ok(origin_raw)) = origin_header {
        if state
            .ctx
            .config
            .cors_origins
            .iter()
            .any(|allowed| allowed.trim().eq_ignore_ascii_case(origin_raw))
        {
            return next.run(request).await;
        }
    }

    if headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("cross-site"))
    {
        return SlabError::forbidden("cross-site request blocked by fetch metadata policy")
            .into_response();
    }

    let Some(origin_res) = origin_header else {
        if headers.contains_key("sec-fetch-site") {
            return next.run(request).await;
        }
        // The Fetch standard has browsers send `Origin` on every POST, PUT, PATCH, and DELETE,
        // and `Sec-Fetch-Site` is Baseline Widely Available. A cookie-bearing mutation with
        // neither header comes from a client outside the supported browser baseline, so fail
        // closed. Non-browser clients send `Authorization: Bearer`, which skips this check above.
        return SlabError::forbidden(
            "state-changing request without Sec-Fetch-Site or Origin header blocked",
        )
        .into_response();
    };
    let Ok(origin_raw) = origin_res else {
        return SlabError::forbidden("invalid Origin header").into_response();
    };
    if !is_allowed_origin(origin_raw, headers, &state.ctx.config.cors_origins) {
        return SlabError::forbidden("cross-origin request blocked").into_response();
    }

    next.run(request).await
}

fn is_allowed_origin(origin_raw: &str, headers: &HeaderMap, cors_origins: &[String]) -> bool {
    if origin_raw.is_empty() || origin_raw.eq_ignore_ascii_case("null") {
        return false;
    }
    if cors_origins
        .iter()
        .any(|allowed| allowed.trim().eq_ignore_ascii_case(origin_raw))
    {
        return true;
    }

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

fn constant_time_eq_sha256(a: &[u8], b: &[u8]) -> bool {
    let ha = Sha256::digest(a);
    let hb = Sha256::digest(b);
    let mut diff = 0u8;
    for (x, y) in ha.iter().zip(hb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

async fn health_handler(State(ctx): State<AppCtx>) -> SlabResult<Json<Value>> {
    ctx.db.ping().await?;
    Ok(Json(json!({
        "status": "ok",
        "app": ctx.config.app_name,
    })))
}

async fn health_live_handler() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

async fn health_ready_handler(State(ctx): State<AppCtx>) -> Response {
    if ctx.is_draining() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "draining" })),
        )
            .into_response();
    }
    match ctx.db.ping().await {
        Ok(()) => (StatusCode::OK, Json(json!({ "status": "ok" }))).into_response(),
        Err(err) => {
            tracing::warn!(error = %err, "readiness probe database check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "status": "unavailable" })),
            )
                .into_response()
        }
    }
}

fn is_metrics_authorized(ctx: &AppCtx, headers: &HeaderMap) -> Result<(), StatusCode> {
    if let Some(expected) = &ctx.config.metrics_token {
        let provided = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| {
                v.get(..7)
                    .filter(|prefix| prefix.eq_ignore_ascii_case("bearer "))
                    .map(|_| &v[7..])
            });
        match provided {
            Some(token) if constant_time_eq_sha256(token.as_bytes(), expected.as_bytes()) => Ok(()),
            _ => Err(StatusCode::UNAUTHORIZED),
        }
    } else if ctx.config.env.is_prod_like() {
        Err(StatusCode::NOT_FOUND)
    } else {
        Ok(())
    }
}

fn escape_prom_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out
}

async fn metrics_handler(State(ctx): State<AppCtx>, headers: HeaderMap) -> Response {
    if let Err(status) = is_metrics_authorized(&ctx, &headers) {
        return status.into_response();
    }

    let requests_total = ctx.metrics.requests.load(Ordering::Relaxed);
    let errors_5xx_total = ctx.metrics.errors_5xx.load(Ordering::Relaxed);
    let latency_ms_total = ctx.metrics.latency_ms.load(Ordering::Relaxed);
    #[allow(
        clippy::cast_precision_loss,
        reason = "approximate millisecond latency average for metrics reporting"
    )]
    let avg_latency_ms = if requests_total > 0 {
        latency_ms_total as f64 / requests_total as f64
    } else {
        0.0
    };
    let job_stats = ctx.jobs.stats().await.unwrap_or_default();
    let realtime_topics = ctx.realtime.active_topic_count();
    let open_incidents = ctx.incidents.count_open().await.unwrap_or(0);
    let route_snapshots = ctx.metrics.route_snapshots();

    let wants_json = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("application/json"));

    if wants_json {
        let routes_json: Vec<Value> = route_snapshots
            .iter()
            .map(|r| {
                json!({
                    "method": r.method,
                    "route": r.route,
                    "source_file": r.source_file,
                    "requests": r.requests,
                    "errors_5xx": r.errors_5xx,
                    "slow_requests": r.slow_requests,
                    "avg_latency_ms": r.avg_latency_ms,
                    "p50_ms": r.p50_ms,
                    "p95_ms": r.p95_ms,
                    "p99_ms": r.p99_ms,
                    "max_latency_ms": r.max_latency_ms,
                })
            })
            .collect();
        return (
            StatusCode::OK,
            Json(json!({
                "http": {
                    "requests_total": requests_total,
                    "errors_5xx_total": errors_5xx_total,
                    "latency_ms_total": latency_ms_total,
                    "avg_latency_ms": avg_latency_ms,
                },
                "routes": routes_json,
                "open_incidents": open_incidents,
                "jobs": {
                    "pending": job_stats.pending,
                    "running": job_stats.running,
                    "dead": job_stats.dead,
                    "completed": job_stats.completed,
                },
                "realtime": {
                    "active_topics": realtime_topics,
                },
            })),
        )
            .into_response();
    }

    let mut body = String::with_capacity(1024);
    let _ = writeln!(
        body,
        "# HELP slabs_http_requests_total Total HTTP requests handled."
    );
    let _ = writeln!(body, "# TYPE slabs_http_requests_total counter");
    let _ = writeln!(body, "slabs_http_requests_total {requests_total}");
    let _ = writeln!(
        body,
        "# HELP slabs_http_errors_5xx_total Total HTTP 5xx responses."
    );
    let _ = writeln!(body, "# TYPE slabs_http_errors_5xx_total counter");
    let _ = writeln!(body, "slabs_http_errors_5xx_total {errors_5xx_total}");
    let _ = writeln!(
        body,
        "# HELP slabs_http_latency_ms_total Cumulative HTTP latency in milliseconds."
    );
    let _ = writeln!(body, "# TYPE slabs_http_latency_ms_total counter");
    let _ = writeln!(body, "slabs_http_latency_ms_total {latency_ms_total}");
    let _ = writeln!(
        body,
        "# HELP slabs_http_latency_avg_ms Average HTTP latency in milliseconds."
    );
    let _ = writeln!(body, "# TYPE slabs_http_latency_avg_ms gauge");
    let _ = writeln!(body, "slabs_http_latency_avg_ms {avg_latency_ms:.3}");
    let _ = writeln!(body, "# HELP slabs_jobs_pending Pending background jobs.");
    let _ = writeln!(body, "# TYPE slabs_jobs_pending gauge");
    let _ = writeln!(body, "slabs_jobs_pending {}", job_stats.pending);
    let _ = writeln!(body, "# HELP slabs_jobs_running Running background jobs.");
    let _ = writeln!(body, "# TYPE slabs_jobs_running gauge");
    let _ = writeln!(body, "slabs_jobs_running {}", job_stats.running);
    let _ = writeln!(
        body,
        "# HELP slabs_jobs_dead Dead-lettered background jobs."
    );
    let _ = writeln!(body, "# TYPE slabs_jobs_dead gauge");
    let _ = writeln!(body, "slabs_jobs_dead {}", job_stats.dead);
    let _ = writeln!(
        body,
        "# HELP slabs_jobs_completed Completed background jobs."
    );
    let _ = writeln!(body, "# TYPE slabs_jobs_completed counter");
    let _ = writeln!(body, "slabs_jobs_completed {}", job_stats.completed);
    let _ = writeln!(
        body,
        "# HELP slabs_realtime_active_topics Active realtime pub/sub topics."
    );
    let _ = writeln!(body, "# TYPE slabs_realtime_active_topics gauge");
    let _ = writeln!(body, "slabs_realtime_active_topics {realtime_topics}");
    let _ = writeln!(body, "# HELP slabs_incidents_open Open runtime incidents.");
    let _ = writeln!(body, "# TYPE slabs_incidents_open gauge");
    let _ = writeln!(body, "slabs_incidents_open {open_incidents}");

    if !route_snapshots.is_empty() {
        let _ = writeln!(
            body,
            "# HELP slabs_route_requests_total Total HTTP requests per route."
        );
        let _ = writeln!(body, "# TYPE slabs_route_requests_total counter");
        for r in &route_snapshots {
            let _ = writeln!(
                body,
                "slabs_route_requests_total{{method=\"{}\",route=\"{}\",source_file=\"{}\"}} {}",
                escape_prom_label(&r.method),
                escape_prom_label(&r.route),
                escape_prom_label(&r.source_file),
                r.requests
            );
        }
        let _ = writeln!(
            body,
            "# HELP slabs_route_slow_total Slow HTTP requests per route."
        );
        let _ = writeln!(body, "# TYPE slabs_route_slow_total counter");
        for r in &route_snapshots {
            let _ = writeln!(
                body,
                "slabs_route_slow_total{{method=\"{}\",route=\"{}\",source_file=\"{}\"}} {}",
                escape_prom_label(&r.method),
                escape_prom_label(&r.route),
                escape_prom_label(&r.source_file),
                r.slow_requests
            );
        }
        let _ = writeln!(
            body,
            "# HELP slabs_route_p95_ms Estimated p95 latency in milliseconds per route."
        );
        let _ = writeln!(body, "# TYPE slabs_route_p95_ms gauge");
        for r in &route_snapshots {
            let _ = writeln!(
                body,
                "slabs_route_p95_ms{{method=\"{}\",route=\"{}\",source_file=\"{}\"}} {}",
                escape_prom_label(&r.method),
                escape_prom_label(&r.route),
                escape_prom_label(&r.source_file),
                r.p95_ms
            );
        }
    }

    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
        )],
        body,
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
struct ListIncidentsQuery {
    status: Option<String>,
    limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct ResolveIncidentBody {
    resolved_in_sha: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct IncidentAttachmentRef {
    blob_id: String,
}

fn parse_incident_attachments(context_json: &str) -> Vec<IncidentAttachmentRef> {
    serde_json::from_str::<Value>(context_json)
        .ok()
        .and_then(|v| v.get("attachments").cloned())
        .and_then(|arr| serde_json::from_value::<Vec<IncidentAttachmentRef>>(arr).ok())
        .unwrap_or_default()
}

fn repro_hint_for(inc: &IncidentRecord) -> String {
    if inc.source_file.starts_with("slabs/") || inc.source_file.starts_with("jobs/") {
        let test_filter = inc.source_file.trim_end_matches(".rs").replace('/', "::");
        format!(
            "Inspect `{}` and verify with `slabs check` (or `cargo test {}`)",
            inc.source_file, test_filter
        )
    } else {
        format!(
            "Inspect `{}` ({}) and verify with `slabs check`",
            inc.source_file,
            inc.route_pattern.as_deref().unwrap_or("unknown route")
        )
    }
}

fn repro_test_for(inc: &IncidentRecord) -> String {
    let fn_suffix: String = inc
        .id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    let fn_name = if fn_suffix.is_empty() {
        "repro_incident".to_owned()
    } else {
        format!("repro_{fn_suffix}")
    };

    if matches!(inc.kind.as_str(), "job_dead" | "slow_job") || inc.source_file.starts_with("jobs/")
    {
        let job_name = inc.route_pattern.as_deref().unwrap_or("job_name");
        return format!(
            "// Paste into `#[cfg(test)] mod tests` in `{}`\n\
             #[tokio::test]\n\
             async fn {fn_name}() {{\n\
                 let app = crate::test_app().await;\n\
                 app.run_job_now({job_name:?}, serde_json::json!({{}})).await;\n\
             }}",
            inc.source_file
        );
    }

    let route = inc.route_pattern.as_deref().unwrap_or("/");
    let method = serde_json::from_str::<Value>(&inc.context_json)
        .ok()
        .and_then(|v| {
            v.get("method")
                .and_then(Value::as_str)
                .map(str::to_ascii_uppercase)
        })
        .unwrap_or_else(|| "GET".to_owned());

    let request_lines = match method.as_str() {
        "GET" => format!("    let resp = app.get({route:?}).await;"),
        "POST" => {
            format!("    let resp = app.post_json({route:?}, &serde_json::json!({{}})).await;")
        }
        other => format!(
            "    let req = axum::http::Request::builder()\n\
                 .method({other:?})\n\
                 .uri({route:?})\n\
                 .body(axum::body::Body::empty())\n\
                 .unwrap();\n\
             let resp = app.request(req).await;"
        ),
    };

    format!(
        "// Paste into `#[cfg(test)] mod tests` in `{}`\n\
         #[tokio::test]\n\
         async fn {fn_name}() {{\n\
             let app = crate::test_app().await;\n\
         {request_lines}\n\
             assert!(resp.status.is_success(), \"unexpected status: {{}}\", resp.status);\n\
         }}",
        inc.source_file
    )
}

fn enrich_incident_json(inc: &IncidentRecord) -> Value {
    let mut value = serde_json::to_value(inc).unwrap_or_else(|_| json!({}));
    if let Some(obj) = value.as_object_mut() {
        obj.insert("repro_hint".into(), Value::String(repro_hint_for(inc)));
    }
    value
}

fn enrich_incident_detail_json(inc: &IncidentRecord) -> Value {
    let mut value = enrich_incident_json(inc);
    if let Some(obj) = value.as_object_mut() {
        obj.insert("repro_test".into(), Value::String(repro_test_for(inc)));
    }
    value
}

fn parse_resolve_sha(body: &Bytes) -> SlabResult<Option<String>> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    match serde_json::from_slice::<ResolveIncidentBody>(body) {
        Ok(parsed) => Ok(parsed
            .resolved_in_sha
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())),
        Err(err) => Err(SlabError::bad_request(format!("invalid JSON body: {err}"))),
    }
}

async fn list_incidents_handler(
    State(ctx): State<AppCtx>,
    headers: HeaderMap,
    Query(query): Query<ListIncidentsQuery>,
) -> Response {
    if let Err(status) = is_metrics_authorized(&ctx, &headers) {
        return status.into_response();
    }

    let status = query.status.as_deref().unwrap_or("active");
    let limit = query.limit.unwrap_or(50);
    match ctx.incidents.list(Some(status), limit).await {
        Ok(rows) => {
            let enriched: Vec<Value> = rows.iter().map(enrich_incident_json).collect();
            (StatusCode::OK, Json(json!({ "incidents": enriched }))).into_response()
        }
        Err(err) => err.into_response(),
    }
}

async fn get_incident_handler(
    State(ctx): State<AppCtx>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(status) = is_metrics_authorized(&ctx, &headers) {
        return status.into_response();
    }

    match ctx.incidents.get(&id).await {
        Ok(Some(inc)) => (StatusCode::OK, Json(enrich_incident_detail_json(&inc))).into_response(),
        Ok(None) => SlabError::not_found("incident not found").into_response(),
        Err(err) => err.into_response(),
    }
}

async fn resolve_incident_handler(
    State(ctx): State<AppCtx>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    if let Err(status) = is_metrics_authorized(&ctx, &headers) {
        return status.into_response();
    }

    let resolved_in_sha = match parse_resolve_sha(&body) {
        Ok(sha) => sha,
        Err(err) => return err.into_response(),
    };

    match ctx.incidents.resolve(&id, resolved_in_sha.as_deref()).await {
        Ok(true) => {
            if let Ok(Some(record)) = ctx.incidents.get(&id).await {
                spawn_incident_webhook(&ctx, "incident.resolved", &record);
            }
            (
                StatusCode::OK,
                Json(json!({
                    "id": id,
                    "status": "resolved",
                    "resolved_in_sha": resolved_in_sha,
                })),
            )
                .into_response()
        }
        Ok(false) => SlabError::not_found("incident not found").into_response(),
        Err(err) => err.into_response(),
    }
}

async fn incident_attachment_handler(
    State(ctx): State<AppCtx>,
    headers: HeaderMap,
    Path((id, blob_id)): Path<(String, String)>,
) -> Response {
    if let Err(status) = is_metrics_authorized(&ctx, &headers) {
        return status.into_response();
    }

    let incident = match ctx.incidents.get(&id).await {
        Ok(Some(inc)) => inc,
        Ok(None) => return SlabError::not_found("incident not found").into_response(),
        Err(err) => return err.into_response(),
    };

    let attachments = parse_incident_attachments(&incident.context_json);
    if !attachments.iter().any(|att| att.blob_id == blob_id) {
        return SlabError::not_found("attachment not found for incident").into_response();
    }

    match ctx.storage.get_scoped(&blob_id, Some("bug_report")).await {
        Ok(Some((meta, bytes))) => meta.into_safe_response(bytes, true),
        Ok(None) => SlabError::not_found("attachment not found for incident").into_response(),
        Err(err) => err.into_response(),
    }
}

async fn dev_mail_outbox_handler(State(ctx): State<AppCtx>) -> SlabResult<Json<Value>> {
    let sent = ctx.mail.list_sent(50).await?;
    Ok(Json(json!({ "emails": sent })))
}

fn compute_etag(body: &str) -> HeaderValue {
    let digest = Sha256::digest(body.as_bytes());
    let tag = format!("\"{}\"", &hex::encode(digest)[..16]);
    HeaderValue::from_str(&tag).unwrap_or_else(|_| HeaderValue::from_static("\"0\""))
}

fn vendor_response(
    req_headers: &HeaderMap,
    content_type: &'static str,
    body: &'static str,
    etag_cell: &'static OnceLock<HeaderValue>,
) -> Response {
    let etag = etag_cell.get_or_init(|| compute_etag(body)).clone();
    if req_headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim() == etag.to_str().unwrap_or_default())
    {
        return (
            StatusCode::NOT_MODIFIED,
            [
                (
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("public, max-age=86400"),
                ),
                (header::ETAG, etag),
            ],
        )
            .into_response();
    }

    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=86400"),
            ),
            (header::ETAG, etag),
        ],
        body,
    )
        .into_response()
}

async fn vendor_basecoat_css(headers: HeaderMap) -> Response {
    static ETAG: OnceLock<HeaderValue> = OnceLock::new();
    vendor_response(&headers, "text/css; charset=utf-8", BASECOAT_CSS, &ETAG)
}

async fn vendor_basecoat_js(headers: HeaderMap) -> Response {
    static ETAG: OnceLock<HeaderValue> = OnceLock::new();
    vendor_response(
        &headers,
        "text/javascript; charset=utf-8",
        include_str!("../assets/vendor/basecoat.min.js"),
        &ETAG,
    )
}

async fn vendor_htmx_js(headers: HeaderMap) -> Response {
    static ETAG: OnceLock<HeaderValue> = OnceLock::new();
    vendor_response(
        &headers,
        "text/javascript; charset=utf-8",
        include_str!("../assets/vendor/htmx.min.js"),
        &ETAG,
    )
}

async fn vendor_htmx_sse_js(headers: HeaderMap) -> Response {
    static ETAG: OnceLock<HeaderValue> = OnceLock::new();
    vendor_response(
        &headers,
        "text/javascript; charset=utf-8",
        include_str!("../assets/vendor/htmx-ext-sse.js"),
        &ETAG,
    )
}

async fn vendor_idiomorph_js(headers: HeaderMap) -> Response {
    static ETAG: OnceLock<HeaderValue> = OnceLock::new();
    vendor_response(
        &headers,
        "text/javascript; charset=utf-8",
        include_str!("../assets/vendor/idiomorph-ext.min.js"),
        &ETAG,
    )
}

async fn vendor_alpine_js(headers: HeaderMap) -> Response {
    static ETAG: OnceLock<HeaderValue> = OnceLock::new();
    vendor_response(
        &headers,
        "text/javascript; charset=utf-8",
        include_str!("../assets/vendor/alpine.min.js"),
        &ETAG,
    )
}

async fn vendor_sw_register_js(headers: HeaderMap) -> Response {
    static ETAG: OnceLock<HeaderValue> = OnceLock::new();
    vendor_response(
        &headers,
        "text/javascript; charset=utf-8",
        slabs_html::SW_REGISTER_JS,
        &ETAG,
    )
}

fn is_active_document_content_type(content_type: &str) -> bool {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    matches!(
        mime.as_str(),
        "image/svg+xml" | "text/html" | "application/xhtml+xml"
    )
}

async fn serve_asset_handler(
    State(ctx): State<AppCtx>,
    Path((hash, path)): Path<(String, String)>,
) -> SlabResult<Response> {
    let Some(entry) = ctx.assets.get(&hash, &path) else {
        return Err(SlabError::not_found("asset not found"));
    };
    let ct = HeaderValue::from_str(&entry.content_type)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, ct);
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    if is_active_document_content_type(&entry.content_type) {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"),
        );
    }
    Ok((StatusCode::OK, headers, entry.bytes.clone()).into_response())
}

/// Generic read-only HTTP mode configuration for public previews, read-only demos, and
/// maintenance/failover windows.
///
/// Safe HTTP methods (`GET`, `HEAD`, `OPTIONS`) are always permitted. State-changing methods
/// (`POST`, `PUT`, `PATCH`, `DELETE`, etc.) are rejected with `403 Forbidden`
/// (`{"error":"read_only","message":...}`) unless explicitly allowlisted via [`ReadOnlyMode::allow`].
#[derive(Debug, Clone)]
pub struct ReadOnlyMode {
    allowed: Arc<Vec<(Method, String)>>,
    message: Arc<str>,
}

impl Default for ReadOnlyMode {
    fn default() -> Self {
        Self::new()
    }
}

impl ReadOnlyMode {
    /// Create a read-only mode policy that allows safe methods (`GET`, `HEAD`, `OPTIONS`) and
    /// blocks all mutations with a default message.
    #[must_use]
    pub fn new() -> Self {
        Self {
            allowed: Arc::new(Vec::new()),
            message: Arc::from("This instance is running in read-only mode."),
        }
    }

    /// Allow a specific state-changing `(method, path)` pair (for example a demo sign-in or
    /// sign-out route).
    #[must_use]
    pub fn allow(mut self, method: Method, path: impl Into<String>) -> Self {
        let mut allowed = (*self.allowed).clone();
        allowed.push((method, normalize_read_only_path(&path.into()).to_string()));
        self.allowed = Arc::new(allowed);
        self
    }

    /// Customize the human-readable message returned in `403 Forbidden` JSON responses.
    #[must_use]
    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.message = Arc::from(message.into());
        self
    }

    /// Return `true` if a request with `method` and `path` is permitted under this policy.
    #[must_use]
    pub fn allows(&self, method: &Method, path: &str) -> bool {
        if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
            return true;
        }
        let normalized = normalize_read_only_path(path);
        self.allowed
            .iter()
            .any(|(m, p)| m == method && p == normalized)
    }

    /// Human-readable message returned when a mutation is rejected.
    #[must_use]
    pub fn rejection_message(&self) -> &str {
        &self.message
    }
}

fn normalize_read_only_path(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        "/"
    } else {
        trimmed
    }
}

async fn app_read_only_middleware(State(ctx): State<AppCtx>, req: Request, next: Next) -> Response {
    if let Some(message) = ctx.check_read_only(req.method(), req.uri().path()) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": "read_only",
                "message": message,
            })),
        )
            .into_response();
    }
    next.run(req).await
}

/// Axum middleware enforcing a [`ReadOnlyMode`] policy across a router.
///
/// Prefer attaching via `SlabsApp::with_read_only_mode(mode)` or
/// `router.layer(axum::middleware::from_fn_with_state(mode, slabs::http::read_only_middleware))`.
pub async fn read_only_middleware(
    State(mode): State<ReadOnlyMode>,
    req: Request,
    next: Next,
) -> Response {
    if mode.allows(req.method(), req.uri().path()) {
        return next.run(req).await;
    }

    (
        StatusCode::FORBIDDEN,
        Json(json!({
            "error": "read_only",
            "message": mode.rejection_message(),
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use http_body_util::BodyExt;
    use slabs_core::AppEnv;
    use std::path::PathBuf;
    use tower::ServiceExt;

    async fn test_ctx(mut config: AppConfig) -> AppCtx {
        config.database_url = "sqlite::memory:".into();
        let ctx = AppCtx::connect(config).await.unwrap();
        ctx.db.init_system_tables().await.unwrap();
        ctx
    }

    async fn send(router: &Router, req: http::Request<Body>) -> (StatusCode, HeaderMap, String) {
        let resp = router.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (status, headers, String::from_utf8_lossy(&bytes).to_string())
    }

    #[tokio::test]
    async fn dev_routes_are_disabled_in_production_and_enabled_in_test() {
        let mut prod_cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_prod"));
        prod_cfg.env = AppEnv::Production;
        let prod_ctx = test_ctx(prod_cfg).await;
        let prod_router = build_router(prod_ctx, vec![], &[]);

        for path in [
            "/_slabs/mail",
            "/_slabs/manifest",
            "/_slabs/openapi.json",
            "/_slabs/metrics",
        ] {
            let req = http::Request::builder()
                .uri(path)
                .body(Body::empty())
                .unwrap();
            let (status, _, _) = send(&prod_router, req).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path} must be 404 in prod");
        }

        let dev_cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_dev"));
        let dev_ctx = test_ctx(dev_cfg).await;
        let dev_router = build_router(dev_ctx, vec![], &[]);

        for path in [
            "/_slabs/mail",
            "/_slabs/manifest",
            "/_slabs/openapi.json",
            "/_slabs/metrics",
        ] {
            let req = http::Request::builder()
                .uri(path)
                .body(Body::empty())
                .unwrap();
            let (status, _, _) = send(&dev_router, req).await;
            assert_eq!(status, StatusCode::OK, "{path} must be 200 in test");
        }
    }

    #[tokio::test]
    async fn browser_errors_use_static_pages_and_json_clients_keep_json() {
        async fn boom() -> &'static str {
            panic!("boom in room handler")
        }

        async fn html_validation() -> Response {
            let mut response = (
                StatusCode::UNPROCESSABLE_ENTITY,
                "<p id=\"field-error\">Name is required</p>",
            )
                .into_response();
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            response
        }

        async fn limited() -> SlabResult<&'static str> {
            Err(SlabError::too_many_requests(12, "slow down"))
        }

        let cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_error_pages"));
        let ctx = test_ctx(cfg).await;
        let router = build_router(
            ctx,
            vec![
                SlabDef::get("/rooms/{room_id}", boom).name("rooms::boom"),
                SlabDef::post("/rooms", html_validation).name("rooms::validate"),
                SlabDef::get("/limited", limited).name("rooms::limited"),
            ],
            &[],
        );

        let (status, headers, body) = send(
            &router,
            http::Request::builder()
                .uri("/missing")
                .header(header::ACCEPT, "text/html")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(
            headers
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("text/html; charset=utf-8")
        );
        assert!(body.contains("Page not found"));
        assert!(body.contains("<p class=\"code\">404</p>"));
        assert_eq!(
            headers
                .get(header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok()),
            Some("no-store")
        );

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/missing")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(!body.contains("Page not found"));

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/missing")
                .header(header::ACCEPT, "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(!body.contains("<html"));

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/rooms/room_1")
                .header(
                    header::ACCEPT,
                    "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(body.contains("Something went wrong on our side"));
        assert!(!body.contains("boom in room handler"));

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/rooms/room_1")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        let panic_body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(panic_body["error"], "internal_error");

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .method("POST")
                .uri("/rooms")
                .header(header::ACCEPT, "text/html")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(body.contains("Name is required"));
        assert!(!body.contains("This couldn't be processed"));

        let (status, headers, body) = send(
            &router,
            http::Request::builder()
                .uri("/limited")
                .header(header::ACCEPT, "text/html")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            headers
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()),
            Some("12")
        );
        assert!(body.contains("Too many requests"));
        assert!(!body.contains("slow down"));

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .method("POST")
                .uri("/rooms/room_1")
                .header(header::ACCEPT, "text/html")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        assert!(body.contains("That action isn't available"));

        let (status, headers, body) = send(
            &router,
            http::Request::builder()
                .method("HEAD")
                .uri("/missing")
                .header(header::ACCEPT, "text/html")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(
            headers
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("text/html; charset=utf-8")
        );
        assert_eq!(body, "");

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/limited")
                .header(header::ACCEPT, "text/html")
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(!body.contains("<!DOCTYPE html>"));
        assert!(body.contains("slow down"));

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/limited")
                .header(header::ACCEPT, "text/html")
                .header("hx-request", "true")
                .header("hx-boosted", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(body.contains("Too many requests"));
    }

    #[tokio::test]
    async fn read_only_mode_serves_html_error_page_for_browsers_and_json_for_apis() {
        async fn create() -> SlabResult<&'static str> {
            Ok("created")
        }

        let cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_ro_error_pages"));
        let ctx = test_ctx(cfg).await;
        let router = build_router(
            ctx.clone(),
            vec![SlabDef::post("/items", create).name("items::create")],
            &[],
        );
        ctx.set_read_only_mode(Some(ReadOnlyMode::new().message("Demo mode is read-only")));

        let (status, headers, body) = send(
            &router,
            http::Request::builder()
                .method("POST")
                .uri("/items")
                .header(header::ACCEPT, "text/html")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(
            headers
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("text/html; charset=utf-8")
        );
        assert!(body.contains("You don't have access"));

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .method("POST")
                .uri("/items")
                .header(header::ACCEPT, "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let json: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(json["error"], "read_only");
    }

    #[tokio::test]
    async fn public_dir_replaces_a_single_static_error_page() {
        let dir =
            std::env::temp_dir().join(format!("slabs-http-public-{}", slabs_core::id::new("pub")));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("404.html"), "<p>Custom missing page</p>").unwrap();

        let mut cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_public_pages"));
        cfg.public_dir = dir.clone();
        let ctx = test_ctx(cfg).await;
        let router = build_router(ctx, vec![], &[]);

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/missing")
                .header(header::ACCEPT, "text/html")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body, "<p>Custom missing page</p>");

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/missing")
                .header(header::ACCEPT, "application/json, text/html;q=0.1")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(!body.contains("Custom missing page"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn health_probes_and_draining_behavior() {
        let cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_health"));
        let ctx = test_ctx(cfg).await;
        let router = build_router(ctx.clone(), vec![], &[]);

        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .uri("/health/live")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .uri("/health/ready")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        ctx.set_draining();
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .uri("/health/ready")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn metrics_token_enforces_bearer_auth_and_supports_json_and_prometheus() {
        let mut cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_metrics"));
        cfg.env = AppEnv::Production;
        cfg.metrics_token = Some("super-secret-metrics-token".into());
        let ctx = test_ctx(cfg).await;
        let router = build_router(ctx, vec![], &[]);

        // Missing token -> 401
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/metrics")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        // Wrong token -> 401
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/metrics")
                .header(header::AUTHORIZATION, "Bearer wrong-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        // Valid token -> Prometheus text
        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/metrics")
                .header(header::AUTHORIZATION, "Bearer super-secret-metrics-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("slabs_http_requests_total"));
        assert!(body.contains("slabs_jobs_pending"));
        assert!(body.contains("slabs_realtime_active_topics"));

        // Valid token + Accept: application/json -> JSON
        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/metrics")
                .header(header::AUTHORIZATION, "Bearer super-secret-metrics-token")
                .header(header::ACCEPT, "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let parsed: Value = serde_json::from_str(&body).unwrap();
        assert!(parsed["http"]["requests_total"].as_u64().unwrap() >= 3);
    }

    #[tokio::test]
    async fn csrf_middleware_blocks_cross_site_cookie_mutations_and_exempts_bearer_and_skip_csrf() {
        async fn ok_handler() -> &'static str {
            "ok"
        }

        let cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_csrf"));
        let ctx = test_ctx(cfg).await;
        let router = build_router(
            ctx,
            vec![
                SlabDef::post("/api/items", ok_handler),
                // Webhook management endpoint without .skip_csrf() MUST remain CSRF-protected.
                SlabDef::post("/api/webhooks", ok_handler),
                // Inbound webhook receiver explicitly opts out via .skip_csrf().
                SlabDef::post("/webhooks/{provider}", ok_handler).skip_csrf(),
            ],
            &[],
        );

        // Cross-site Fetch Metadata with Cookie -> 403
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .method(Method::POST)
                .uri("/api/items")
                .header(header::COOKIE, "slabs_session=abc")
                .header("sec-fetch-site", "cross-site")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        // Webhook management route without skip_csrf() -> 403 on cross-site cookie POST
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .method(Method::POST)
                .uri("/api/webhooks")
                .header(header::COOKIE, "slabs_session=abc")
                .header("sec-fetch-site", "cross-site")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        // Cross-origin Origin header with Cookie -> 403
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .method(Method::POST)
                .uri("/api/items")
                .header(header::COOKIE, "slabs_session=abc")
                .header(header::HOST, "app.example.com")
                .header(header::ORIGIN, "https://evil.test")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        // Same-origin Origin header with Cookie -> 200
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .method(Method::POST)
                .uri("/api/items")
                .header(header::COOKIE, "slabs_session=abc")
                .header(header::HOST, "app.example.com")
                .header(header::ORIGIN, "https://app.example.com")
                .header("sec-fetch-site", "same-origin")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Bearer auth exempt -> 200
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .method(Method::POST)
                .uri("/api/items")
                .header(header::COOKIE, "slabs_session=abc")
                .header(header::AUTHORIZATION, "Bearer slb_123")
                .header("sec-fetch-site", "cross-site")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Explicit .skip_csrf() parameterized webhook receiver exempt -> 200
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .method(Method::POST)
                .uri("/webhooks/stripe")
                .header(header::COOKIE, "slabs_session=abc")
                .header("sec-fetch-site", "cross-site")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn csrf_middleware_fails_closed_when_cookie_mutation_has_no_fetch_metadata_or_origin() {
        async fn ok_handler() -> &'static str {
            "ok"
        }

        let cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_csrf_closed"));
        let ctx = test_ctx(cfg).await;
        let router = build_router(
            ctx,
            vec![
                SlabDef::post("/api/items", ok_handler),
                SlabDef::delete("/api/items/{id}", ok_handler),
                SlabDef::get("/api/items", ok_handler),
                SlabDef::post("/webhooks/{provider}", ok_handler).skip_csrf(),
            ],
            &[],
        );
        let bare = |method: Method, uri: &str| {
            http::Request::builder()
                .method(method)
                .uri(uri)
                .header(header::COOKIE, "slabs_session=abc")
                .header(header::HOST, "app.example.com")
        };

        // Cookie mutation with neither Sec-Fetch-Site nor Origin -> 403
        for (method, uri) in [
            (Method::POST, "/api/items"),
            (Method::DELETE, "/api/items/1"),
        ] {
            let (status, _, body) =
                send(&router, bare(method, uri).body(Body::empty()).unwrap()).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
            assert!(body.contains("without Sec-Fetch-Site or Origin"), "{body}");
        }

        // Sec-Fetch-Site alone (same-origin or same-site) -> 200
        for site in ["same-origin", "same-site", "none"] {
            let (status, _, _) = send(
                &router,
                bare(Method::POST, "/api/items")
                    .header("sec-fetch-site", site)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "sec-fetch-site: {site}");
        }

        // Matching Origin alone, as sent by browsers without Fetch Metadata -> 200
        let (status, _, _) = send(
            &router,
            bare(Method::POST, "/api/items")
                .header(header::ORIGIN, "https://app.example.com")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Safe methods, cookie-less requests, Bearer requests, and skip_csrf routes stay exempt
        let (status, _, _) = send(
            &router,
            bare(Method::GET, "/api/items").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .method(Method::POST)
                .uri("/api/items")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _, _) = send(
            &router,
            bare(Method::POST, "/api/items")
                .header(header::AUTHORIZATION, "Bearer slb_123")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _, _) = send(
            &router,
            bare(Method::POST, "/webhooks/stripe")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // SLABS_CSRF_ENFORCE=false disables the check
        let cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_csrf_off"))
            .with_csrf_enforce(false);
        let ctx = test_ctx(cfg).await;
        let router = build_router(ctx, vec![SlabDef::post("/api/items", ok_handler)], &[]);
        let (status, _, _) = send(
            &router,
            bare(Method::POST, "/api/items")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn security_headers_cors_request_id_and_vendor_assets() {
        let mut cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_headers"));
        cfg.cookie_secure = true;
        let ctx = test_ctx(cfg).await;
        let router = build_router(ctx, vec![], &[]);

        // Invalid X-Request-Id is replaced with a fresh req_ ULID
        let (status, headers, body) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/vendor/sw-register.js")
                .header("x-request-id", "bad id with spaces!")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("navigator.serviceWorker.register(\"/sw.js\")"));
        assert!(headers.contains_key(header::ETAG));
        assert_eq!(
            headers
                .get(header::REFERRER_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some("strict-origin-when-cross-origin")
        );
        assert_eq!(
            headers
                .get("permissions-policy")
                .and_then(|v| v.to_str().ok()),
            Some("camera=(), microphone=(), geolocation=()")
        );
        assert_eq!(
            headers
                .get(header::STRICT_TRANSPORT_SECURITY)
                .and_then(|v| v.to_str().ok()),
            Some("max-age=31536000; includeSubDomains")
        );
        // No permissive wildcard CORS when cors_origins is empty
        assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
        let req_id = headers
            .get("x-request-id")
            .and_then(|v| v.to_str().ok())
            .unwrap();
        assert!(req_id.starts_with("req_"));

        // basecoat.min.css includes @view-transition rule and ETag
        let (status, headers, css) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/vendor/basecoat.min.css")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(css.starts_with("@view-transition { navigation: auto; }"));
        assert!(headers.contains_key(header::ETAG));
    }

    #[tokio::test]
    async fn asset_handler_sandboxes_svg_and_html_with_csp() {
        let dir = std::env::temp_dir().join(format!("slabs_http_svg_{}", slabs_core::id::new("d")));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("icon.svg"), "<svg></svg>").unwrap();

        let mut cfg = AppConfig::for_test("demo", dir.clone());
        cfg.assets_dir = dir.clone();
        let ctx = test_ctx(cfg).await;
        let url = ctx.assets.url("icon.svg");
        let router = build_router(ctx, vec![], &[]);

        let (status, headers, _) = send(
            &router,
            http::Request::builder()
                .uri(&url)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            headers
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some("default-src 'none'; style-src 'unsafe-inline'; sandbox")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn client_ip_respects_trust_proxy_pinned_header_and_ignores_unpinned_edge_headers() {
        let peer: SocketAddr = "10.0.0.5:12345".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("1.2.3.4, 203.0.113.9"),
        );

        assert_eq!(client_ip(&headers, Some(peer), false), "10.0.0.5");
        assert_eq!(client_ip(&headers, Some(peer), true), "203.0.113.9");

        // Spoofed CF-Connecting-IP must be ignored unless explicitly pinned.
        headers.insert("cf-connecting-ip", HeaderValue::from_static("198.51.100.7"));
        assert_eq!(client_ip(&headers, Some(peer), true), "203.0.113.9");
        assert_eq!(
            client_ip_with_header(&headers, Some(peer), true, Some("cf-connecting-ip")),
            "198.51.100.7"
        );

        // Spoofed Fly-Client-IP must also be ignored unless pinned, and a pinned header ignores
        // the others.
        headers.insert("fly-client-ip", HeaderValue::from_static("192.0.2.44"));
        assert_eq!(client_ip(&headers, Some(peer), true), "203.0.113.9");
        assert_eq!(
            client_ip_with_header(&headers, Some(peer), true, Some("fly-client-ip")),
            "192.0.2.44"
        );
        assert_eq!(
            client_ip_with_header(&headers, Some(peer), true, Some("x-forwarded-for")),
            "203.0.113.9"
        );
    }

    #[tokio::test]
    async fn client_ip_extractor_falls_back_in_tests_and_respects_trust_proxy() {
        async fn echo_ip(ClientIp(ip): ClientIp) -> String {
            ip
        }

        // Without trust_proxy and without ConnectInfo -> falls back to 127.0.0.1
        let cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_client_ip"));
        let ctx = test_ctx(cfg).await;
        let router = build_router(ctx, vec![SlabDef::get("/ip", echo_ip)], &[]);

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/ip")
                .header("cf-connecting-ip", "198.51.100.7")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "127.0.0.1");

        // With ConnectInfo and trust_proxy = false -> uses socket peer address
        let mut req_with_peer = http::Request::builder()
            .uri("/ip")
            .header("x-forwarded-for", "203.0.113.9")
            .body(Body::empty())
            .unwrap();
        req_with_peer
            .extensions_mut()
            .insert(ConnectInfo::<SocketAddr>("10.0.0.5:4321".parse().unwrap()));
        let (status, _, body) = send(&router, req_with_peer).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "10.0.0.5");

        // With trust_proxy = true -> honors CF-Connecting-IP / X-Forwarded-For
        let mut proxy_cfg =
            AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_client_ip_proxy"));
        proxy_cfg.trust_proxy = true;
        let proxy_ctx = test_ctx(proxy_cfg).await;
        let proxy_router = build_router(proxy_ctx, vec![SlabDef::get("/ip", echo_ip)], &[]);

        let (status, _, body) = send(
            &proxy_router,
            http::Request::builder()
                .uri("/ip")
                .header("x-forwarded-for", "1.2.3.4, 203.0.113.9")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "203.0.113.9");
    }

    #[test]
    fn rate_limiter_check_pair_enforces_both_ip_and_account_limits() {
        let rl = RateLimiter::new();

        // Exhaust IP limit (2) across different accounts; third attempt fails on IP.
        rl.check_pair("ip:1.1.1.1", 2, "acct:a@example.com", 5, 60)
            .unwrap();
        rl.check_pair("ip:1.1.1.1", 2, "acct:b@example.com", 5, 60)
            .unwrap();
        let ip_err = rl
            .check_pair("ip:1.1.1.1", 2, "acct:c@example.com", 5, 60)
            .unwrap_err();
        assert_eq!(ip_err.status_code(), StatusCode::TOO_MANY_REQUESTS);

        // Exhaust account limit (2) across different IPs; third attempt fails on account.
        rl.check_pair("ip:2.2.2.2", 5, "acct:victim@example.com", 2, 60)
            .unwrap();
        rl.check_pair("ip:3.3.3.3", 5, "acct:victim@example.com", 2, 60)
            .unwrap();
        let acct_err = rl
            .check_pair("ip:4.4.4.4", 5, "acct:victim@example.com", 2, 60)
            .unwrap_err();
        assert_eq!(acct_err.status_code(), StatusCode::TOO_MANY_REQUESTS);

        // Blocked IP did not burn acct:c@example.com quota.
        rl.check_pair("ip:5.5.5.5", 5, "acct:c@example.com", 1, 60)
            .unwrap();
    }

    #[tokio::test]
    async fn job_registry_dispatch_dead_letters_poison_pill_json_and_records_incident() {
        let received: Arc<Mutex<Vec<ReceivedWebhook>>> = Arc::new(Mutex::new(Vec::new()));
        let recv_clone = received.clone();
        let hook_app = Router::new().route(
            "/hook",
            post(move |headers: HeaderMap, body: Bytes| {
                let store = recv_clone.clone();
                async move {
                    let event = headers
                        .get("x-slabs-event")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_owned();
                    let sig = headers
                        .get("x-slabs-signature")
                        .and_then(|v| v.to_str().ok())
                        .map(ToOwned::to_owned);
                    store.lock().unwrap().push((event, sig, body));
                    StatusCode::OK
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, hook_app).await.unwrap() });

        let secret = "whsec_poison_pill_secret";
        let mut cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_poison"));
        cfg.webhooks_allow_local = true;
        cfg.incident_webhook_url = Some(format!("http://{addr}/hook"));
        cfg.incident_webhook_secret = Some(secret.into());
        let ctx = test_ctx(cfg).await;
        let job_id = ctx
            .jobs
            .enqueue("demo.job", json!({ "ok": true }))
            .await
            .unwrap();
        // Corrupt payload_json directly in SQLite to simulate a poison pill
        let mut tx = ctx.db.begin().await.unwrap();
        sqlx::query("UPDATE slabs_jobs SET payload_json = '{not-json' WHERE id = ?")
            .bind(&job_id)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let registry = JobRegistry::new(vec![JobDef::new("demo.job", |_ctx, _v| async { Ok(()) })]);
        let claimed = ctx.jobs.claim_next().await.unwrap().unwrap();
        assert!(registry.dispatch(&ctx, &claimed).await.is_err());

        let stats = ctx.jobs.stats().await.unwrap();
        assert_eq!(stats.dead, 1);
        assert_eq!(stats.running, 0);

        let incidents = ctx.incidents.list(Some("active"), 10).await.unwrap();
        assert_eq!(incidents.len(), 1);
        assert_eq!(incidents[0].kind, "job_dead");
        assert_eq!(incidents[0].source_file, "jobs/demo.job.rs");
        assert_eq!(incidents[0].route_pattern.as_deref(), Some("demo.job"));

        // Signed incident.opened webhook fires for the dead-lettered poison pill
        for _ in 0..40 {
            if !received.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let events = received.lock().unwrap().clone();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, "incident.opened");
        let expected_sig = sign_incident_webhook(secret, &events[0].2);
        assert_eq!(events[0].1.as_deref(), Some(expected_sig.as_str()));
    }

    #[test]
    fn worker_pools_split_dedicated_queues_from_the_shared_pool() {
        let registry = JobRegistry::new(vec![
            JobDef::new("alert.send", |_ctx, _v| async { Ok(()) }).queue("alerts"),
            JobDef::new("report.build", |_ctx, _v| async { Ok(()) }),
        ]);

        let shared_only = registry.worker_pools(4, &BTreeMap::new());
        assert_eq!(shared_only.len(), 1);
        assert_eq!(shared_only[0].concurrency, 4);
        assert_eq!(shared_only[0].filter, ClaimFilter::Any);

        let lanes = BTreeMap::from([
            ("alerts".to_string(), 1),
            ("webhooks".to_string(), 1),
            ("ghost".to_string(), 2),
        ]);
        let pools = registry.worker_pools(4, &lanes);
        let summary: Vec<(&str, usize, &ClaimFilter)> = pools
            .iter()
            .map(|p| (p.name.as_str(), p.concurrency, &p.filter))
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    "general",
                    2,
                    &ClaimFilter::Except(vec![
                        "alert.send".to_string(),
                        "slabs.deliver_webhook".to_string(),
                    ])
                ),
                (
                    "alerts",
                    1,
                    &ClaimFilter::Only(vec!["alert.send".to_string()])
                ),
                (
                    "webhooks",
                    1,
                    &ClaimFilter::Only(vec!["slabs.deliver_webhook".to_string()])
                ),
            ]
        );

        // The shared pool always keeps a worker, even when lanes take the whole budget.
        assert_eq!(registry.worker_pools(1, &lanes)[0].concurrency, 1);
    }

    #[tokio::test]
    async fn deliver_webhook_job_finishes_without_retry_for_inactive_webhooks() {
        let storage_dir =
            std::env::temp_dir().join(format!("slabs-hook-{}", slabs_core::id::new("t")));
        let ctx =
            test_ctx(AppConfig::for_test("hooks", storage_dir).with_webhooks_live(true)).await;
        let hook = ctx
            .webhooks
            .register(
                "org_1",
                "Receiver",
                "https://hooks.example.com/cb",
                &["*".to_string()],
            )
            .await
            .unwrap();
        let mut tx = ctx.db.begin().await.unwrap();
        let ids = ctx
            .webhooks
            .dispatch_in_tx(&mut tx, "org_1", "card.closed", &serde_json::json!({}))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        sqlx::query("UPDATE slabs_webhooks SET active = 0 WHERE id = ?")
            .bind(&hook.id)
            .execute(ctx.db.pool())
            .await
            .unwrap();

        let registry = JobRegistry::new(Vec::new());
        assert!(registry.run_next(&ctx).await.unwrap());
        let stats = ctx.jobs.stats().await.unwrap();
        assert_eq!(stats.completed, 1);
        assert_eq!(stats.pending, 0);
        let delivery = ctx.webhooks.list_deliveries(&hook.id, 1).await.unwrap();
        assert_eq!(delivery[0].id, ids[0]);
        assert_eq!(delivery[0].status, "failed");
        assert_eq!(
            delivery[0].last_error.as_deref(),
            Some("webhook subscription is inactive")
        );
    }

    #[tokio::test]
    async fn schedules_use_the_job_queue_and_skip_while_a_run_is_pending() {
        let storage_dir =
            std::env::temp_dir().join(format!("slabs-sched-{}", slabs_core::id::new("t")));
        let ctx = test_ctx(AppConfig::for_test("schedules", storage_dir)).await;
        let registry = JobRegistry::new(vec![
            JobDef::new("sweep", |_ctx, _v| async { Ok(()) })
                .queue("checks")
                .max_attempts(2),
            JobDef::new("tick", |_ctx, _v| async { Ok(()) }),
        ]);
        let (tx, rx) = watch::channel(false);
        let handles = registry.spawn_schedules_with_shutdown(
            &ctx,
            vec![
                ScheduleDef::every(Duration::from_millis(20), "sweep", serde_json::json!({}))
                    .skip_if_running(),
                ScheduleDef::every(Duration::from_millis(20), "tick", serde_json::json!({})),
            ],
            &rx,
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
        let _ = tx.send(true);
        for handle in handles {
            handle.await.unwrap();
        }

        let rows: Vec<(String, String, i64)> = sqlx::query_as(
            "SELECT job_name, queue, max_attempts FROM slabs_jobs ORDER BY created_at",
        )
        .fetch_all(ctx.db.reader())
        .await
        .unwrap();
        let sweeps: Vec<_> = rows.iter().filter(|r| r.0 == "sweep").collect();
        assert_eq!(
            sweeps.len(),
            1,
            "skip_if_running enqueued more than once: {rows:?}"
        );
        assert_eq!(sweeps[0].1, "checks");
        assert_eq!(sweeps[0].2, 2);
        assert!(
            rows.iter().filter(|r| r.0 == "tick").count() > 1,
            "schedules without skip_if_running enqueue every tick: {rows:?}"
        );
    }

    #[tokio::test]
    async fn middleware_captures_panics_5xx_slow_requests_and_route_histograms() {
        async fn panic_handler() -> &'static str {
            panic!("boom in room handler")
        }

        async fn err_5xx_handler() -> SlabResult<&'static str> {
            Err(SlabError::internal("db connection lost"))
        }

        async fn slow_handler() -> &'static str {
            tokio::time::sleep(Duration::from_millis(25)).await;
            "slow ok"
        }

        async fn fast_handler() -> &'static str {
            "fast ok"
        }

        let mut cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_incidents"));
        cfg.slow_request_ms = 15;
        cfg.git_sha = Some("sha_abc123".into());
        let ctx = test_ctx(cfg).await;

        let router = build_router(
            ctx.clone(),
            vec![
                SlabDef::get("/api/rooms/{room_id}/boom", panic_handler).name("rooms::boom"),
                SlabDef::get("/api/rooms/{room_id}/fail", err_5xx_handler).name("rooms::fail"),
                SlabDef::get("/api/rooms/{room_id}/slow", slow_handler).name("rooms::slow"),
                SlabDef::get("/api/rooms/{room_id}/fast", fast_handler).name("rooms::fast"),
            ],
            &[],
        );

        // 1. Panic is caught and returns clean 500 JSON
        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/api/rooms/room_42/boom")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        let panic_body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(panic_body["error"], "internal_error");
        assert_eq!(panic_body["message"], "internal server error");

        // 2. 5xx error is recorded
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .uri("/api/rooms/room_42/fail")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);

        // 3. Slow request is recorded
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .uri("/api/rooms/room_42/slow")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // 4. Fast request does not create an incident
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .uri("/api/rooms/room_42/fast")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Inspect via GET /_slabs/incidents
        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/incidents?status=open&limit=20")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let parsed: Value = serde_json::from_str(&body).unwrap();
        let incidents = parsed["incidents"].as_array().unwrap();
        assert_eq!(incidents.len(), 3, "got incidents: {incidents:?}");

        let panic_inc = incidents.iter().find(|i| i["kind"] == "panic").unwrap();
        assert_eq!(panic_inc["source_file"], "slabs/rooms/boom.rs");
        assert_eq!(panic_inc["route_pattern"], "/api/rooms/{room_id}/boom");
        assert_eq!(panic_inc["status_code"], 500);
        assert_eq!(panic_inc["git_sha"], "sha_abc123");
        assert!(panic_inc["repro_hint"]
            .as_str()
            .unwrap()
            .contains("slabs/rooms/boom.rs"));

        let http_5xx_inc = incidents.iter().find(|i| i["kind"] == "http_5xx").unwrap();
        assert_eq!(http_5xx_inc["source_file"], "slabs/rooms/fail.rs");
        assert_eq!(http_5xx_inc["route_pattern"], "/api/rooms/{room_id}/fail");

        let slow_inc = incidents
            .iter()
            .find(|i| i["kind"] == "slow_request")
            .unwrap();
        assert_eq!(slow_inc["source_file"], "slabs/rooms/slow.rs");
        assert_eq!(slow_inc["route_pattern"], "/api/rooms/{room_id}/slow");

        // Fetch single incident by ID and check repro_hint + repro_test, then resolve it
        let panic_id = panic_inc["id"].as_str().unwrap();
        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri(format!("/_slabs/incidents/{panic_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let single: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(single["id"], panic_id);
        assert!(single["repro_hint"].as_str().is_some());
        let repro_test = single["repro_test"].as_str().expect("repro_test string");
        assert!(repro_test.contains("#[tokio::test]"));
        assert!(repro_test.contains("crate::test_app().await"));
        assert!(repro_test.contains("/api/rooms/{room_id}/boom"));
        assert!(repro_test.contains("slabs/rooms/boom.rs"));

        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .method(Method::POST)
                .uri(format!("/_slabs/incidents/{panic_id}/resolve"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"resolved_in_sha":"sha_fix_999"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Metrics JSON returns routes sorted by p95_ms DESC and open_incidents = 2
        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/metrics")
                .header(header::ACCEPT, "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let metrics_json: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(metrics_json["open_incidents"], 2);
        let route_metrics = metrics_json["routes"].as_array().unwrap();
        let slow_route = route_metrics
            .iter()
            .find(|r| r["route"] == "/api/rooms/{room_id}/slow")
            .unwrap();
        assert_eq!(slow_route["source_file"], "slabs/rooms/slow.rs");
        assert_eq!(slow_route["slow_requests"], 1);
        assert!(slow_route["p95_ms"].as_u64().unwrap() >= 15);
        assert!(slow_route["max_latency_ms"].as_u64().unwrap() >= 15);

        // Metrics Prometheus text exposes per-route and incident gauges
        let (status, _, prom) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/metrics")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(prom.contains("slabs_incidents_open 2"));
        assert!(prom.contains("slabs_route_requests_total"));
        assert!(prom.contains("slabs_route_slow_total"));
        assert!(prom.contains("slabs_route_p95_ms"));
    }

    type ReceivedWebhook = (String, Option<String>, Bytes);

    #[tokio::test]
    async fn incidents_api_enforces_observability_auth_gate_without_cookie_bypass() {
        let mut cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_inc_auth"));
        cfg.env = AppEnv::Production;
        let ctx_no_tok = test_ctx(cfg.clone()).await;
        let router_no_tok = build_router(ctx_no_tok.clone(), vec![], &[]);

        // Even an admin session cookie does NOT bypass Bearer token auth in production
        let (_, admin_c) = ctx_no_tok
            .auth
            .create_session("usr_admin", "admin", 7)
            .await
            .unwrap();
        let admin_cookie = format!("{}={}", admin_c.name(), admin_c.value());

        for path in [
            "/_slabs/incidents",
            "/_slabs/incidents/inc_1",
            "/_slabs/incidents/inc_1/attachments/blob_1",
        ] {
            let (status, _, _) = send(
                &router_no_tok,
                http::Request::builder()
                    .uri(path)
                    .header(header::COOKIE, &admin_cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::NOT_FOUND,
                "{path} must be 404 in prod without token"
            );
        }

        cfg.metrics_token = Some("incident-secret-token".into());
        let ctx_tok = test_ctx(cfg).await;
        let router_tok = build_router(ctx_tok, vec![], &[]);

        let (status, _, _) = send(
            &router_tok,
            http::Request::builder()
                .uri("/_slabs/incidents")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let (status, _, _) = send(
            &router_tok,
            http::Request::builder()
                .uri("/_slabs/incidents")
                .header(header::AUTHORIZATION, "Bearer incident-secret-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn removed_v04_endpoints_and_vendor_scripts_return_not_found() {
        let cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_removed"));
        let ctx = test_ctx(cfg).await;
        let router = build_router(ctx, vec![], &[]);

        for (method, path) in [
            (Method::GET, "/_slabs/incidents/ui"),
            (Method::POST, "/_slabs/incidents/inc_1/claim"),
            (Method::POST, "/_slabs/incidents/inc_1/link"),
            (Method::POST, "/_slabs/incidents/inc_1/ignore"),
            (Method::POST, "/_slabs/bug-reports"),
            (Method::POST, "/_slabs/client-errors"),
            (Method::GET, "/_slabs/vendor/slabs-telemetry.js"),
            (Method::GET, "/_slabs/vendor/slabs-bug-report.js"),
        ] {
            let (status, _, _) = send(
                &router,
                http::Request::builder()
                    .method(method.clone())
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::NOT_FOUND,
                "{method} {path} should be removed in v0.4.0"
            );
        }
    }

    #[tokio::test]
    async fn incident_inbox_supports_open_resolved_reopened_lifecycle_and_repro_test() {
        let cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/slabs_http_lifecycle"));
        let ctx = test_ctx(cfg).await;
        let router = build_router(ctx.clone(), vec![], &[]);

        let input = IncidentInput {
            kind: "http_5xx".into(),
            source_file: "slabs/orders/pay.rs".into(),
            route_pattern: Some("/api/orders/{order_id}/pay".into()),
            status_code: Some(500),
            error_message: "card declined upstream".into(),
            detail: Some("provider 502".into()),
            context_json: json!({ "method": "POST", "request_id": "req_a" }),
            git_sha: Some("sha_1111".into()),
            custom_fingerprint: None,
        };
        let rec = record_and_notify_incident(&ctx, input.clone())
            .await
            .unwrap();
        assert_eq!(rec.status, "open");

        // Default GET /_slabs/incidents lists active (open + reopened)
        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/incidents")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let active: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(active["incidents"].as_array().unwrap().len(), 1);
        assert_eq!(active["incidents"][0]["status"], "open");

        // Detail endpoint includes ready-to-paste repro_test targeting method, route_pattern, and source_file
        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri(format!("/_slabs/incidents/{}", rec.id))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let detail: Value = serde_json::from_str(&body).unwrap();
        let repro_test = detail["repro_test"].as_str().unwrap();
        assert!(repro_test.contains("#[tokio::test]"));
        assert!(repro_test.contains("crate::test_app().await"));
        assert!(repro_test.contains("post_json"));
        assert!(repro_test.contains("/api/orders/{order_id}/pay"));
        assert!(repro_test.contains("slabs/orders/pay.rs"));

        // Resolve via JSON
        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .method(Method::POST)
                .uri(format!("/_slabs/incidents/{}/resolve", rec.id))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"resolved_in_sha":"sha_fix_1"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let resolved: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(resolved["status"], "resolved");
        assert_eq!(resolved["resolved_in_sha"], "sha_fix_1");

        // Active inbox is now empty; status=resolved contains it
        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/incidents")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["incidents"],
            json!([])
        );

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/incidents?status=resolved")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["incidents"]
                .as_array()
                .unwrap()
                .len(),
            1
        );

        // Recurrence after resolve transitions status -> reopened and shows in active & reopened
        let reopened_rec = record_and_notify_incident(&ctx, input).await.unwrap();
        assert_eq!(reopened_rec.status, "reopened");

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/incidents")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let active_after: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(active_after["incidents"].as_array().unwrap().len(), 1);
        assert_eq!(active_after["incidents"][0]["status"], "reopened");

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .uri("/_slabs/incidents?status=reopened")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["incidents"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn incident_attachment_download_serves_scoped_blobs_and_blocks_idor() {
        let storage_dir = std::env::temp_dir().join(format!(
            "slabs_http_inc_attach_{}",
            slabs_core::id::new("d")
        ));
        let cfg = AppConfig::for_test("demo", storage_dir.clone());
        let ctx = test_ctx(cfg).await;
        let router = build_router(ctx.clone(), vec![], &[]);

        let png_meta = ctx
            .storage
            .put_scoped(
                "bug_report",
                "screenshot.png",
                Some("image/png"),
                b"\x89PNG\r\n\x1a\nfake-png-payload",
            )
            .await
            .unwrap();
        let html_meta = ctx
            .storage
            .put_scoped(
                "bug_report",
                "repro.html",
                Some("text/html"),
                b"<html><script>alert(1)</script></html>",
            )
            .await
            .unwrap();
        let unrelated = ctx
            .storage
            .put(
                "secret.txt",
                Some("text/plain"),
                Bytes::from_static(b"top-secret"),
            )
            .await
            .unwrap();

        let (inc, _) = ctx
            .incidents
            .record(IncidentInput {
                kind: "user_bug_report".into(),
                source_file: "slabs/rooms/show.rs".into(),
                route_pattern: Some("/rooms/123".into()),
                status_code: None,
                error_message: "Button freezes".into(),
                detail: None,
                context_json: json!({
                    "attachments": [
                        { "blob_id": png_meta.id, "filename": "screenshot.png" },
                        { "blob_id": html_meta.id, "filename": "repro.html" },
                    ]
                }),
                git_sha: None,
                custom_fingerprint: Some(slabs_core::id::new("bug")),
            })
            .await
            .unwrap();

        // PNG served inline with sandbox CSP
        let (status, headers, raw_png) = send(
            &router,
            http::Request::builder()
                .uri(format!(
                    "/_slabs/incidents/{}/attachments/{}",
                    inc.id, png_meta.id
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            headers
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("image/png")
        );
        assert!(headers
            .get(header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .starts_with("inline;"));
        assert_eq!(
            headers
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some("default-src 'none'; sandbox")
        );
        assert!(raw_png.contains("fake-png-payload"));

        // Active HTML forced to attachment disposition with sandbox CSP
        let (status, headers, _) = send(
            &router,
            http::Request::builder()
                .uri(format!(
                    "/_slabs/incidents/{}/attachments/{}",
                    inc.id, html_meta.id
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(headers
            .get(header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .starts_with("attachment;"));
        assert_eq!(
            headers
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some("default-src 'none'; sandbox")
        );

        // Unrelated blob cannot be downloaded via incident attachment URL (IDOR blocked)
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .uri(format!(
                    "/_slabs/incidents/{}/attachments/{}",
                    inc.id, unrelated.id
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[tokio::test]
    async fn signed_incident_protocol_webhooks_fire_on_opened_resolved_and_reopened() {
        let received: Arc<Mutex<Vec<ReceivedWebhook>>> = Arc::new(Mutex::new(Vec::new()));
        let recv_clone = received.clone();

        let hook_app = Router::new().route(
            "/hook",
            post(move |headers: HeaderMap, body: Bytes| {
                let store = recv_clone.clone();
                async move {
                    let event = headers
                        .get("x-slabs-event")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_owned();
                    let sig = headers
                        .get("x-slabs-signature")
                        .and_then(|v| v.to_str().ok())
                        .map(ToOwned::to_owned);
                    store.lock().unwrap().push((event, sig, body));
                    StatusCode::OK
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, hook_app).await.unwrap() });

        let secret = "whsec_incident_signing_secret";
        let storage_dir =
            std::env::temp_dir().join(format!("slabs_http_webhooks_{}", slabs_core::id::new("d")));
        let mut cfg = AppConfig::for_test("demo", storage_dir.clone());
        cfg.webhooks_allow_local = true;
        cfg.incident_webhook_url = Some(format!("http://{addr}/hook"));
        cfg.incident_webhook_secret = Some(secret.into());
        let ctx = test_ctx(cfg).await;
        let router = build_router(ctx.clone(), vec![], &[]);

        let input = IncidentInput {
            kind: "http_5xx".into(),
            source_file: "slabs/orders/create.rs".into(),
            route_pattern: Some("/api/orders".into()),
            status_code: Some(500),
            error_message: "payment timeout".into(),
            detail: None,
            context_json: json!({ "request_id": "req_1" }),
            git_sha: Some("sha_v1".into()),
            custom_fingerprint: None,
        };

        // 1. Opened -> fires incident.opened
        let rec = record_and_notify_incident(&ctx, input.clone())
            .await
            .unwrap();
        // 2. Duplicate while open -> Incremented, must NOT fire another webhook
        let _ = record_and_notify_incident(&ctx, input.clone())
            .await
            .unwrap();

        // 3. Resolve via HTTP -> fires incident.resolved
        let (status, _, _) = send(
            &router,
            http::Request::builder()
                .method(Method::POST)
                .uri(format!("/_slabs/incidents/{}/resolve", rec.id))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"resolved_in_sha":"sha_v2"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // 4. Recurrence after resolve -> fires incident.reopened
        let reopened = record_and_notify_incident(&ctx, input).await.unwrap();
        assert_eq!(reopened.status, "reopened");

        // Wait briefly for spawned webhook tasks to complete
        for _ in 0..40 {
            if received.lock().unwrap().len() >= 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }

        let events = received.lock().unwrap().clone();
        assert_eq!(
            events.len(),
            3,
            "expected 3 webhook deliveries, got {events:?}"
        );

        let event_names: Vec<&str> = events.iter().map(|(e, _, _)| e.as_str()).collect();
        assert!(event_names.contains(&"incident.opened"));
        assert!(event_names.contains(&"incident.resolved"));
        assert!(event_names.contains(&"incident.reopened"));

        for (event_hdr, sig_hdr, raw_body) in &events {
            let expected_sig = sign_incident_webhook(secret, raw_body);
            assert_eq!(sig_hdr.as_deref(), Some(expected_sig.as_str()));
            let payload: Value = serde_json::from_slice(raw_body).unwrap();
            assert_eq!(payload["protocol"], "slabs.incident.v1");
            assert_eq!(payload["event"], event_hdr.as_str());
            assert!(payload["sent_at"].as_str().is_some());
            assert_eq!(payload["incident"]["id"], rec.id);
        }

        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn resolve_mail_from_honors_env_or_falls_back_to_app_local() {
        assert_eq!(
            resolve_mail_from(Some("Fizzy <noreply@example.com>"), "fizzy"),
            "Fizzy <noreply@example.com>"
        );
        assert_eq!(
            resolve_mail_from(Some("   "), "fizzy"),
            "noreply@fizzy.local"
        );
        assert_eq!(
            resolve_mail_from(None, "campfire"),
            "noreply@campfire.local"
        );
    }

    #[tokio::test]
    async fn per_slab_max_body_bytes_can_raise_and_lower_limit_independently() {
        async fn echo_len(body: Bytes) -> String {
            body.len().to_string()
        }

        let storage_dir = std::env::temp_dir().join(format!(
            "slabs_http_body_limit_{}",
            slabs_core::id::new("test")
        ));
        let mut config = AppConfig::for_test("bodylimit", storage_dir.clone());
        config.max_body_bytes = 64;

        let ctx = AppCtx::connect(config).await.unwrap();
        ctx.db.init_system_tables().await.unwrap();

        let app = build_router(
            ctx,
            vec![
                SlabDef::post("/default", echo_len).skip_csrf(),
                SlabDef::post("/upload", echo_len)
                    .skip_csrf()
                    .max_body_bytes(256),
                SlabDef::post("/tiny", echo_len)
                    .skip_csrf()
                    .max_body_bytes(16),
            ],
            &[],
        );

        let send = |uri: &'static str, len: usize| {
            let app = app.clone();
            async move {
                let req = Request::builder()
                    .method(Method::POST)
                    .uri(uri)
                    .body(Body::from(vec![b'a'; len]))
                    .unwrap();
                let resp = app.oneshot(req).await.unwrap();
                resp.status()
            }
        };

        assert_eq!(send("/default", 40).await, StatusCode::OK);
        assert_eq!(send("/default", 100).await, StatusCode::PAYLOAD_TOO_LARGE);

        assert_eq!(send("/upload", 100).await, StatusCode::OK);
        assert_eq!(send("/upload", 300).await, StatusCode::PAYLOAD_TOO_LARGE);

        assert_eq!(send("/tiny", 12).await, StatusCode::OK);
        assert_eq!(send("/tiny", 32).await, StatusCode::PAYLOAD_TOO_LARGE);

        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[tokio::test]
    async fn housekeeping_sweeps_all_expired_system_tables() {
        let storage_dir = std::env::temp_dir().join(format!(
            "slabs_http_housekeeping_{}",
            slabs_core::id::new("test")
        ));
        let config = AppConfig::for_test("housekeep", storage_dir.clone());
        let ctx = AppCtx::connect(config).await.unwrap();
        ctx.db.init_system_tables().await.unwrap();

        let past = "2020-01-01T00:00:00.000000Z";
        let future = "2099-01-01T00:00:00.000000Z";

        sqlx::query(
            "INSERT INTO slabs_sessions (id, user_id, role, token_hash, expires_at, created_at)
             VALUES ('ses_old', 'u1', 'member', 'h_old', ?, ?),
                    ('ses_new', 'u1', 'member', 'h_new', ?, ?)",
        )
        .bind(past)
        .bind(past)
        .bind(future)
        .bind(past)
        .execute(ctx.db.pool())
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO slabs_magic_links (id, email, purpose, code_hash, expires_at, created_at)
             VALUES ('ml_old', 'a@b.com', 'sign_in', 'c_old', ?, ?),
                    ('ml_new', 'a@b.com', 'sign_in', 'c_new', ?, ?)",
        )
        .bind(past)
        .bind(past)
        .bind(future)
        .bind(past)
        .execute(ctx.db.pool())
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO slabs_cache (cache_key, value_text, expires_at, updated_at)
             VALUES ('k_old', '1', ?, ?),
                    ('k_new', '2', ?, ?)",
        )
        .bind(past)
        .bind(past)
        .bind(future)
        .bind(past)
        .execute(ctx.db.pool())
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO slabs_idempotency_keys (scope, key, response_json, expires_at, created_at)
             VALUES ('s', 'idem_old', '{}', ?, ?),
                    ('s', 'idem_new', '{}', ?, ?)",
        )
        .bind(past)
        .bind(past)
        .bind(future)
        .bind(past)
        .execute(ctx.db.pool())
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO slabs_jobs (id, job_name, queue, payload_json, status, attempts, max_attempts, run_at, created_at, updated_at)
             VALUES ('job_old', 'j', 'default', '{}', 'done', 1, 5, ?, ?, ?),
                    ('job_pending', 'j', 'default', '{}', 'pending', 0, 5, ?, ?, ?)",
        )
        .bind(past)
        .bind(past)
        .bind(past)
        .bind(future)
        .bind(future)
        .bind(future)
        .execute(ctx.db.pool())
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO slabs_incidents (id, fingerprint, kind, source_file, error_message, context_json, occurrences, status, first_seen_at, last_seen_at, recent_occurrences_json)
             VALUES ('inc_old', 'fp_old', 'http_5xx', 'slabs/a/b.rs', 'boom', '{}', 1, 'open', ?, ?, '[]')",
        )
        .bind(past)
        .bind(past)
        .execute(ctx.db.pool())
        .await
        .unwrap();

        let report = ctx.run_housekeeping_once().await;
        assert_eq!(report.expired_sessions, 1);
        assert_eq!(report.expired_magic_links, 1);
        assert_eq!(report.expired_cache, 1);
        assert_eq!(report.expired_idempotency_keys, 1);
        assert_eq!(report.purged_jobs, 1);
        assert_eq!(report.closed_stale_incidents, 1);
        assert_eq!(report.total(), 6);

        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn slab_def_public_flag_propagates_to_route_meta() {
        async fn ok() -> &'static str {
            "ok"
        }

        let private_slab = SlabDef::get("/api/private", ok).name("demo.private");
        assert!(!private_slab.public);
        assert!(!private_slab.meta().public);

        let public_slab = SlabDef::get("/public", ok).name("demo.public").public();
        assert!(public_slab.public);
        assert!(public_slab.meta().public);
    }

    #[tokio::test]
    async fn structured_extractors_return_slab_error_json_envelopes() {
        #[derive(Deserialize)]
        struct ItemInput {
            name: String,
            count: u32,
        }

        async fn json_handler(SlabJson(input): SlabJson<ItemInput>) -> SlabResult<String> {
            Ok(format!("{}:{}", input.name, input.count))
        }

        async fn form_handler(SlabForm(input): SlabForm<ItemInput>) -> SlabResult<String> {
            Ok(format!("{}:{}", input.name, input.count))
        }

        async fn query_handler(SlabQuery(input): SlabQuery<ItemInput>) -> SlabResult<String> {
            Ok(format!("{}:{}", input.name, input.count))
        }

        let storage_dir = std::env::temp_dir().join(format!(
            "slabs_http_extractors_{}",
            slabs_core::id::new("dir")
        ));
        let ctx = test_ctx(AppConfig::for_test("extractors", storage_dir.clone())).await;
        let router = build_router(
            ctx,
            vec![
                SlabDef::post("/t/json", json_handler).public().skip_csrf(),
                SlabDef::post("/t/form", form_handler).public().skip_csrf(),
                SlabDef::get("/t/query", query_handler).public(),
            ],
            &[],
        );

        // 1. JSON missing field -> 422 structured JSON validation_error
        let req = Request::builder()
            .method(Method::POST)
            .uri("/t/json")
            .header(header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(r#"{"name":"card"}"#))
            .unwrap();
        let res = router.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let body: Value =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(body["error"], "validation_error");

        // 2. JSON syntax error -> 400 structured JSON bad_request
        let req = Request::builder()
            .method(Method::POST)
            .uri("/t/json")
            .header(header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from("{not json"))
            .unwrap();
        let res = router.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let body: Value =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(body["error"], "bad_request");

        // 3. Form deserialization failure -> 422 structured JSON validation_error
        let req = Request::builder()
            .method(Method::POST)
            .uri("/t/form")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(axum::body::Body::from("name=card&count=not_a_number"))
            .unwrap();
        let res = router.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let body: Value =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(body["error"], "validation_error");

        // 4. Query deserialization failure -> 400 structured JSON bad_request
        let req = Request::builder()
            .method(Method::GET)
            .uri("/t/query?name=card&count=bad")
            .body(axum::body::Body::empty())
            .unwrap();
        let res = router.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let body: Value =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(body["error"], "bad_request");

        // 5. Valid JSON succeeds
        let req = Request::builder()
            .method(Method::POST)
            .uri("/t/json")
            .header(header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(r#"{"name":"card","count":3}"#))
            .unwrap();
        let res = router.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let text = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec())
            .unwrap();
        assert_eq!(text, "card:3");

        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn wants_json_and_html_or_json_negotiate_cleanly() {
        let mut h = HeaderMap::new();
        assert!(!wants_json(&h));

        h.insert(header::ACCEPT, HeaderValue::from_static("application/json"));
        assert!(wants_json(&h));

        // HTMX requests always get HTML even if Accept lists JSON
        h.insert("hx-request", HeaderValue::from_static("true"));
        assert!(!wants_json(&h));

        let mut browser = HeaderMap::new();
        browser.insert(
            header::ACCEPT,
            HeaderValue::from_static("text/html, application/json;q=0.9"),
        );
        assert!(!wants_json(&browser));

        let mut api = HeaderMap::new();
        api.insert(
            header::ACCEPT,
            HeaderValue::from_static("application/json, text/html;q=0.5"),
        );
        assert!(wants_json(&api));

        let resp = HtmlOrJson::negotiate(
            &api,
            || unreachable!("html branch must not run for JSON request"),
            || json!({ "ok": true }),
        )
        .into_response();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/json")
        );
    }

    #[tokio::test]
    async fn read_only_mode_allows_safe_and_allowlisted_routes_and_blocks_mutations() {
        let mode = ReadOnlyMode::new()
            .allow(Method::POST, "/web/demo-sign-in")
            .allow(Method::DELETE, "/api/session")
            .message("Preview is read-only.");

        assert!(mode.allows(&Method::GET, "/boards/1"));
        assert!(mode.allows(&Method::HEAD, "/"));
        assert!(mode.allows(&Method::OPTIONS, "/api/items"));
        assert!(mode.allows(&Method::POST, "/web/demo-sign-in"));
        assert!(mode.allows(&Method::POST, "/web/demo-sign-in/"));
        assert!(mode.allows(&Method::DELETE, "/api/session"));
        assert!(!mode.allows(&Method::POST, "/api/items"));
        assert!(!mode.allows(&Method::DELETE, "/api/items/1"));

        let router = Router::new()
            .route("/", get(|| async { "ok" }))
            .route("/web/demo-sign-in", post(|| async { "signed-in" }))
            .route("/api/items", post(|| async { "created" }))
            .layer(middleware::from_fn_with_state(mode, read_only_middleware));

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .method(Method::GET)
                .uri("/")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "ok");

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .method(Method::POST)
                .uri("/web/demo-sign-in")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "signed-in");

        let (status, _, body) = send(
            &router,
            http::Request::builder()
                .method(Method::POST)
                .uri("/api/items")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.contains("read_only"));
        assert!(body.contains("Preview is read-only."));
    }

    #[tokio::test]
    async fn app_ctx_public_url_resolves_config_headers_and_bind_fallback() {
        let dir = std::env::temp_dir().join(format!("slabs_pub_url_{}", slabs_core::id::new("t")));
        std::fs::create_dir_all(&dir).unwrap();

        let base_cfg = AppConfig::for_test("demo", dir.clone());
        let ctx = AppCtx::connect(base_cfg).await.unwrap();
        assert_eq!(ctx.public_base_url(None), "http://127.0.0.1:3000");
        assert_eq!(
            ctx.public_url(None, "/incidents/inc_1"),
            "http://127.0.0.1:3000/incidents/inc_1"
        );
        assert_eq!(
            ctx.public_url(None, "https://other.example/path"),
            "https://other.example/path"
        );

        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static("app.example.com"));
        headers.insert(
            "x-forwarded-host",
            HeaderValue::from_static("proxy.example.com"),
        );
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        // Without trust_proxy, x-forwarded-host is ignored in favor of Host.
        assert_eq!(
            ctx.public_url(Some(&headers), "/confirm?id=1"),
            "https://app.example.com/confirm?id=1"
        );

        // With trust_proxy enabled, x-forwarded-host is respected.
        let proxy_cfg = AppConfig::for_test("demo", dir.clone()).with_trust_proxy(true);
        let proxy_ctx = AppCtx::connect(proxy_cfg).await.unwrap();
        assert_eq!(
            proxy_ctx.public_url(Some(&headers), "/confirm?id=1"),
            "https://proxy.example.com/confirm?id=1"
        );

        // Configured SLABS_PUBLIC_URL takes highest precedence.
        let configured_cfg =
            AppConfig::for_test("demo", dir.clone()).with_public_url("https://beaconprobes.com/");
        let configured_ctx = AppCtx::connect(configured_cfg).await.unwrap();
        assert_eq!(
            configured_ctx.public_url(Some(&headers), "/invitations/tok"),
            "https://beaconprobes.com/invitations/tok"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn discovery_files_cache_publicly_only_with_a_pinned_public_url() {
        async fn body_text(response: Response) -> String {
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            String::from_utf8(bytes.to_vec()).unwrap()
        }

        let dir =
            std::env::temp_dir().join(format!("slabs_discovery_{}", slabs_core::id::new("t")));
        std::fs::create_dir_all(&dir).unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static("attacker.example"));

        let unpinned = AppCtx::connect(AppConfig::for_test("demo", dir.clone()))
            .await
            .unwrap();
        assert!(!unpinned.has_pinned_public_url());
        assert_eq!(
            unpinned.cache_control_for_public_urls(Duration::from_secs(60)),
            "no-store"
        );
        let sitemap = Sitemap::new().url("/").url("/incidents/inc_1");
        let response = sitemap.respond(&unpinned, &headers).unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/xml; charset=utf-8"
        );
        assert!(body_text(response)
            .await
            .contains("<loc>http://attacker.example/incidents/inc_1</loc>"));

        let pinned = AppCtx::connect(
            AppConfig::for_test("demo", dir.clone()).with_public_url("https://status.example.com"),
        )
        .await
        .unwrap();
        assert!(pinned.has_pinned_public_url());
        let response = sitemap.respond(&pinned, &headers).unwrap();
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "public, max-age=300"
        );
        assert!(body_text(response)
            .await
            .contains("<loc>https://status.example.com/incidents/inc_1</loc>"));

        let robots = RobotsTxt::new()
            .group(RobotsGroup::new("*").allow("/"))
            .sitemap("/sitemap.xml")
            .max_age(Duration::from_secs(120));
        let response = robots.respond(&pinned, &headers).unwrap();
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "public, max-age=120"
        );
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/plain; charset=utf-8"
        );
        assert_eq!(
            body_text(response).await,
            "User-agent: *\nAllow: /\n\nSitemap: https://status.example.com/sitemap.xml\n"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn scoped_ctx_isolates_cache_realtime_webhooks_and_storage() {
        let dir =
            std::env::temp_dir().join(format!("slabs_scoped_ctx_{}", slabs_core::id::new("t")));
        let cfg = AppConfig::for_test("demo", dir.clone());
        let ctx = AppCtx::connect(cfg).await.unwrap();
        ctx.db.init_system_tables().await.unwrap();

        let alpha = ctx.scoped("tenant_alpha");
        let beta = ctx.scoped("tenant_beta");
        assert_eq!(alpha.scope(), "tenant_alpha");

        alpha.cache.set("k", "from-alpha", 60).await.unwrap();
        assert_eq!(beta.cache.get("k").await.unwrap(), None);
        assert_eq!(
            alpha.cache.get("k").await.unwrap().as_deref(),
            Some("from-alpha")
        );

        let mut rx_alpha = alpha.realtime.subscribe("feed");
        let mut rx_beta = beta.realtime.subscribe("feed");
        assert_eq!(alpha.realtime.publish_text("feed", "ping", "hello"), 1);
        assert_eq!(rx_alpha.recv().await.unwrap().data, "hello");
        assert!(rx_beta.try_recv().is_err());

        let blob = alpha
            .storage
            .put("a.txt", Some("text/plain"), Bytes::from_static(b"secret"))
            .await
            .unwrap();
        assert!(beta.storage.get(&blob.id).await.unwrap().is_none());
        assert!(alpha.storage.get(&blob.id).await.unwrap().is_some());

        let hook = alpha
            .webhooks
            .register("A", "https://alpha.example.com/hook", &["*".to_string()])
            .await
            .unwrap();
        assert_eq!(alpha.webhooks.list().await.unwrap().len(), 1);
        assert!(beta.webhooks.list().await.unwrap().is_empty());
        assert!(beta.webhooks.list_deliveries(&hook.id, 10).await.is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn incident_notify_email_dispatches_on_open_reopen_and_user_bug_report() {
        let storage_dir = std::env::temp_dir().join(format!(
            "slabs_http_incident_email_{}",
            slabs_core::id::new("d")
        ));
        let mut cfg = AppConfig::for_test("campfire", storage_dir.clone())
            .with_incident_notify_email(
                "Ops@Example.com, invalid-addr; oncall@example.com; ops@example.com",
            );
        cfg.git_sha = Some("deadbeef42".into());
        let ctx = test_ctx(cfg).await;

        let input = IncidentInput {
            kind: "http_5xx".into(),
            source_file: "slabs/orders/create.rs".into(),
            route_pattern: Some("/api/orders".into()),
            status_code: Some(500),
            error_message: "payment <gateway>\ntimeout".into(),
            detail: Some("POST /api/orders returned 500 in 120ms".into()),
            context_json: json!({ "request_id": "req_1" }),
            git_sha: Some("deadbeef42".into()),
            custom_fingerprint: None,
        };

        // 1. Opened -> notifies both valid deduplicated recipients
        let rec = record_and_notify_incident(&ctx, input.clone())
            .await
            .unwrap();
        for _ in 0..40 {
            if ctx.mail.list_sent(20).await.unwrap().len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let sent_after_open = ctx.mail.list_sent(20).await.unwrap();
        assert_eq!(sent_after_open.len(), 2);

        let mut open_recipients: Vec<&str> =
            sent_after_open.iter().map(|m| m.to_addr.as_str()).collect();
        open_recipients.sort_unstable();
        assert_eq!(
            open_recipients,
            vec!["oncall@example.com", "ops@example.com"]
        );

        let first = &sent_after_open[0];
        assert!(first.subject.contains("incident.opened"));
        assert!(first.subject.contains("http_5xx"));
        assert!(!first.subject.contains('\n'));
        assert!(first.text_body.contains(&rec.id));
        assert!(first.text_body.contains("http_5xx"));
        assert!(first.text_body.contains("slabs/orders/create.rs"));
        assert!(first.text_body.contains("/api/orders"));
        assert!(first.text_body.contains("deadbeef42"));
        assert!(first.text_body.contains("test"));
        assert!(first
            .text_body
            .contains("POST /api/orders returned 500 in 120ms"));
        assert!(first
            .text_body
            .contains(&format!("slabs incidents show {}", rec.id)));
        let html = first.html_body.as_deref().unwrap();
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains(&rec.id));
        assert!(html.contains("payment &lt;gateway&gt;\ntimeout"));
        assert!(html.contains(&format!("slabs incidents show {}", rec.id)));

        // 2. Duplicate hit while open -> must NOT send repeat emails
        let _ = record_and_notify_incident(&ctx, input.clone())
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(75)).await;
        assert_eq!(ctx.mail.list_sent(20).await.unwrap().len(), 2);

        // 3. Resolve -> must NOT send an email
        assert!(ctx
            .incidents
            .resolve(&rec.id, Some("sha_fix"))
            .await
            .unwrap());
        tokio::time::sleep(Duration::from_millis(75)).await;
        assert_eq!(ctx.mail.list_sent(20).await.unwrap().len(), 2);

        // 4. Recurrence after resolve -> incident.reopened sends email to both recipients
        let reopened = record_and_notify_incident(&ctx, input).await.unwrap();
        assert_eq!(reopened.status, "reopened");
        for _ in 0..40 {
            if ctx.mail.list_sent(20).await.unwrap().len() >= 4 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let sent_after_reopen = ctx.mail.list_sent(20).await.unwrap();
        assert_eq!(sent_after_reopen.len(), 4);
        assert!(sent_after_reopen
            .iter()
            .any(|m| m.subject.contains("incident.reopened") && m.text_body.contains("reopened")));

        // 5. Direct ctx.incidents.record(...) for user_bug_report triggers notification
        let (bug, is_new) = ctx
            .incidents
            .record(IncidentInput {
                kind: "user_bug_report".into(),
                source_file: "slabs/support/report_bug.rs".into(),
                route_pattern: Some("/settings".into()),
                status_code: None,
                error_message: "Save button frozen".into(),
                detail: Some("Clicking Save does nothing on iOS Safari.".into()),
                context_json: json!({ "reporter_user_id": "usr_1" }),
                git_sha: Some("deadbeef42".into()),
                custom_fingerprint: None,
            })
            .await
            .unwrap();
        assert!(is_new);
        for _ in 0..40 {
            if ctx.mail.list_sent(20).await.unwrap().len() >= 6 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let sent_after_bug = ctx.mail.list_sent(20).await.unwrap();
        assert_eq!(sent_after_bug.len(), 6);
        assert!(sent_after_bug.iter().any(|m| {
            m.subject.contains("user_bug_report")
                && m.text_body.contains(&bug.id)
                && m.text_body
                    .contains(&format!("slabs incidents show {}", bug.id))
        }));

        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[tokio::test]
    async fn incident_notify_email_unset_or_only_invalid_sends_no_email() {
        let storage_dir = std::env::temp_dir().join(format!(
            "slabs_http_incident_email_none_{}",
            slabs_core::id::new("d")
        ));

        let ctx_unset = test_ctx(AppConfig::for_test("demo", storage_dir.clone())).await;
        let _ = ctx_unset
            .incidents
            .record(IncidentInput {
                kind: "user_bug_report".into(),
                source_file: "slabs/support/report_bug.rs".into(),
                route_pattern: None,
                status_code: None,
                error_message: "Unset config test".into(),
                detail: None,
                context_json: json!({}),
                git_sha: None,
                custom_fingerprint: None,
            })
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(75)).await;
        assert!(ctx_unset.mail.list_sent(10).await.unwrap().is_empty());

        let ctx_invalid = test_ctx(
            AppConfig::for_test("demo", storage_dir.clone())
                .with_incident_notify_email("not-an-email, @missing, bad@localhost"),
        )
        .await;
        let _ = ctx_invalid
            .incidents
            .record(IncidentInput {
                kind: "http_5xx".into(),
                source_file: "slabs/a/b.rs".into(),
                route_pattern: Some("/a".into()),
                status_code: Some(500),
                error_message: "Invalid recipients only".into(),
                detail: None,
                context_json: json!({}),
                git_sha: None,
                custom_fingerprint: None,
            })
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(75)).await;
        assert!(ctx_invalid.mail.list_sent(10).await.unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[tokio::test]
    async fn housekeeping_cleans_stale_and_orphaned_bug_report_blobs_safely() {
        let storage_dir = std::env::temp_dir().join(format!(
            "slabs_http_bug_blob_cleanup_{}",
            slabs_core::id::new("test")
        ));
        let config = AppConfig::for_test("housekeep_blobs", storage_dir.clone())
            .with_incident_stale_days(30);
        let ctx = AppCtx::connect(config).await.unwrap();
        ctx.db.init_system_tables().await.unwrap();

        let old_incident_ts =
            (Utc::now() - chrono::Duration::days(60)).to_rfc3339_opts(SecondsFormat::Micros, true);
        let recent_incident_ts =
            (Utc::now() - chrono::Duration::days(5)).to_rfc3339_opts(SecondsFormat::Micros, true);
        let old_orphan_ts =
            (Utc::now() - chrono::Duration::hours(2)).to_rfc3339_opts(SecondsFormat::Micros, true);

        let open_blob = ctx
            .storage
            .put_scoped("bug_report", "open.png", Some("image/png"), b"open")
            .await
            .unwrap();
        let reopened_blob = ctx
            .storage
            .put_scoped("bug_report", "reopened.png", Some("image/png"), b"reopened")
            .await
            .unwrap();
        let recent_resolved_blob = ctx
            .storage
            .put_scoped(
                "bug_report",
                "recent.png",
                Some("image/png"),
                b"recent-resolved",
            )
            .await
            .unwrap();
        let stale_resolved_blob = ctx
            .storage
            .put_scoped(
                "bug_report",
                "stale.png",
                Some("image/png"),
                b"stale-resolved",
            )
            .await
            .unwrap();
        let shared_blob = ctx
            .storage
            .put_scoped("bug_report", "shared.png", Some("image/png"), b"shared")
            .await
            .unwrap();
        let old_orphan_blob = ctx
            .storage
            .put_scoped(
                "bug_report",
                "orphan_old.txt",
                Some("text/plain"),
                b"orphan",
            )
            .await
            .unwrap();
        let fresh_orphan_blob = ctx
            .storage
            .put_scoped(
                "bug_report",
                "orphan_fresh.txt",
                Some("text/plain"),
                b"in-flight",
            )
            .await
            .unwrap();
        let app_blob = ctx
            .storage
            .put(
                "logo.png",
                Some("image/png"),
                Bytes::from_static(b"app-upload"),
            )
            .await
            .unwrap();

        // Backdate old orphan and app blob timestamps
        sqlx::query("UPDATE slabs_blobs SET created_at = ? WHERE id IN (?, ?)")
            .bind(&old_orphan_ts)
            .bind(&old_orphan_blob.id)
            .bind(&app_blob.id)
            .execute(ctx.db.pool())
            .await
            .unwrap();

        // Active open incident referencing open_blob and shared_blob
        let (open_inc, _) = ctx
            .incidents
            .record(IncidentInput {
                kind: "user_bug_report".into(),
                source_file: "slabs/support/report_bug.rs".into(),
                route_pattern: Some("/dashboard".into()),
                status_code: None,
                error_message: "Active open bug".into(),
                detail: None,
                context_json: json!({
                    "attachments": [
                        { "blob_id": open_blob.id },
                        { "blob_id": shared_blob.id }
                    ]
                }),
                git_sha: None,
                custom_fingerprint: None,
            })
            .await
            .unwrap();

        // Active reopened incident referencing reopened_blob
        let (reopened_inc, _) = ctx
            .incidents
            .record(IncidentInput {
                kind: "user_bug_report".into(),
                source_file: "slabs/support/report_bug.rs".into(),
                route_pattern: Some("/billing".into()),
                status_code: None,
                error_message: "Reopened bug".into(),
                detail: None,
                context_json: json!({
                    "attachments": [{ "blob_id": reopened_blob.id }]
                }),
                git_sha: None,
                custom_fingerprint: Some("reopened-fp".into()),
            })
            .await
            .unwrap();
        assert!(ctx.incidents.resolve(&reopened_inc.id, None).await.unwrap());
        let (reopened_again, _) = ctx
            .incidents
            .record(IncidentInput {
                kind: "user_bug_report".into(),
                source_file: "slabs/support/report_bug.rs".into(),
                route_pattern: Some("/billing".into()),
                status_code: None,
                error_message: "Reopened bug".into(),
                detail: None,
                context_json: json!({
                    "attachments": [{ "blob_id": reopened_blob.id }]
                }),
                git_sha: None,
                custom_fingerprint: Some("reopened-fp".into()),
            })
            .await
            .unwrap();
        assert_eq!(reopened_again.status, "reopened");

        // Recently resolved incident (5 days ago, inside 30-day window)
        let (recent_inc, _) = ctx
            .incidents
            .record(IncidentInput {
                kind: "user_bug_report".into(),
                source_file: "slabs/support/report_bug.rs".into(),
                route_pattern: None,
                status_code: None,
                error_message: "Recent resolved bug".into(),
                detail: None,
                context_json: json!({
                    "attachments": [{ "blob_id": recent_resolved_blob.id }]
                }),
                git_sha: None,
                custom_fingerprint: None,
            })
            .await
            .unwrap();
        assert!(ctx.incidents.resolve(&recent_inc.id, None).await.unwrap());
        sqlx::query("UPDATE slabs_incidents SET last_seen_at = ? WHERE id = ?")
            .bind(&recent_incident_ts)
            .bind(&recent_inc.id)
            .execute(ctx.db.pool())
            .await
            .unwrap();

        // Stale resolved incident (60 days ago, past 30-day window) referencing stale_resolved_blob + shared_blob
        let (stale_inc, _) = ctx
            .incidents
            .record(IncidentInput {
                kind: "user_bug_report".into(),
                source_file: "slabs/support/report_bug.rs".into(),
                route_pattern: None,
                status_code: None,
                error_message: "Stale resolved bug".into(),
                detail: None,
                context_json: json!({
                    "attachments": [
                        { "blob_id": stale_resolved_blob.id },
                        { "blob_id": shared_blob.id }
                    ]
                }),
                git_sha: None,
                custom_fingerprint: None,
            })
            .await
            .unwrap();
        assert!(ctx.incidents.resolve(&stale_inc.id, None).await.unwrap());
        sqlx::query("UPDATE slabs_incidents SET last_seen_at = ? WHERE id = ?")
            .bind(&old_incident_ts)
            .bind(&stale_inc.id)
            .execute(ctx.db.pool())
            .await
            .unwrap();

        let _ = open_inc;

        let report = ctx.run_housekeeping_once().await;
        assert_eq!(report.purged_bug_report_blobs, 2);
        assert_eq!(report.closed_stale_incidents, 0);

        // Deleted blobs: both DB row and stored file on disk are removed
        for deleted in [&stale_resolved_blob, &old_orphan_blob] {
            assert!(ctx
                .storage
                .get_scoped(&deleted.id, Some("bug_report"))
                .await
                .unwrap()
                .is_none());
            assert!(
                !storage_dir.join(&deleted.storage_key).exists(),
                "expected deleted blob file {} to be removed",
                deleted.storage_key
            );
        }

        // Preserved bug_report blobs: both DB row and stored file remain intact
        for preserved in [
            &open_blob,
            &reopened_blob,
            &recent_resolved_blob,
            &shared_blob,
            &fresh_orphan_blob,
        ] {
            assert!(ctx
                .storage
                .get_scoped(&preserved.id, Some("bug_report"))
                .await
                .unwrap()
                .is_some());
            assert!(storage_dir.join(&preserved.storage_key).exists());
        }

        // Unscoped app blob is untouched
        assert!(ctx
            .storage
            .get_scoped(&app_blob.id, None)
            .await
            .unwrap()
            .is_some());
        assert!(storage_dir.join(&app_blob.storage_key).exists());

        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[tokio::test]
    async fn housekeeping_skips_bug_report_blob_cleanup_when_stale_days_is_zero() {
        let storage_dir = std::env::temp_dir().join(format!(
            "slabs_http_bug_blob_disabled_{}",
            slabs_core::id::new("test")
        ));
        let config = AppConfig::for_test("housekeep_blobs_off", storage_dir.clone())
            .with_incident_stale_days(0);
        let ctx = AppCtx::connect(config).await.unwrap();
        ctx.db.init_system_tables().await.unwrap();

        let old_ts = "2020-01-01T00:00:00.000000Z";
        let stale_blob = ctx
            .storage
            .put_scoped("bug_report", "stale.png", Some("image/png"), b"stale")
            .await
            .unwrap();
        let orphan_blob = ctx
            .storage
            .put_scoped("bug_report", "orphan.txt", Some("text/plain"), b"orphan")
            .await
            .unwrap();
        sqlx::query("UPDATE slabs_blobs SET created_at = ? WHERE id IN (?, ?)")
            .bind(old_ts)
            .bind(&stale_blob.id)
            .bind(&orphan_blob.id)
            .execute(ctx.db.pool())
            .await
            .unwrap();

        let (inc, _) = ctx
            .incidents
            .record(IncidentInput {
                kind: "user_bug_report".into(),
                source_file: "slabs/support/report_bug.rs".into(),
                route_pattern: None,
                status_code: None,
                error_message: "Old resolved report".into(),
                detail: None,
                context_json: json!({
                    "attachments": [{ "blob_id": stale_blob.id }]
                }),
                git_sha: None,
                custom_fingerprint: None,
            })
            .await
            .unwrap();
        assert!(ctx.incidents.resolve(&inc.id, None).await.unwrap());
        sqlx::query("UPDATE slabs_incidents SET last_seen_at = ? WHERE id = ?")
            .bind(old_ts)
            .bind(&inc.id)
            .execute(ctx.db.pool())
            .await
            .unwrap();

        let report = ctx.run_housekeeping_once().await;
        assert_eq!(report.closed_stale_incidents, 0);
        assert_eq!(report.purged_bug_report_blobs, 0);
        assert!(ctx
            .storage
            .get_scoped(&stale_blob.id, Some("bug_report"))
            .await
            .unwrap()
            .is_some());
        assert!(ctx
            .storage
            .get_scoped(&orphan_blob.id, Some("bug_report"))
            .await
            .unwrap()
            .is_some());
        assert!(storage_dir.join(&stale_blob.storage_key).exists());
        assert!(storage_dir.join(&orphan_blob.storage_key).exists());

        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[test]
    fn rate_limiter_namespaces_cost_and_clock_expiration_work() {
        let clock = Clock::fixed(Utc::now());
        let rl = RateLimiter::with_clock(clock.clone());

        // Namespaces are isolated even for identical keys.
        assert_eq!(rl.check_in("auth", "1.2.3.4", 2, 60).unwrap(), 1);
        assert_eq!(rl.check_in("auth", "1.2.3.4", 2, 60).unwrap(), 0);
        assert_eq!(
            rl.check_in("auth", "1.2.3.4", 2, 60)
                .unwrap_err()
                .status_code(),
            StatusCode::TOO_MANY_REQUESTS
        );
        // Same key in a different namespace still has full quota.
        assert_eq!(rl.check_in("public", "1.2.3.4", 2, 60).unwrap(), 1);

        // Weighted cost charging works cleanly.
        assert_eq!(rl.check_cost_in("probe", "1.2.3.4", 3, 5, 60).unwrap(), 2);
        assert_eq!(
            rl.check_cost_in("probe", "1.2.3.4", 3, 5, 60)
                .unwrap_err()
                .status_code(),
            StatusCode::TOO_MANY_REQUESTS
        );
        assert_eq!(rl.check_cost_in("probe", "1.2.3.4", 2, 5, 60).unwrap(), 0);

        // Advancing the injected clock resets the window deterministically.
        clock.advance(Duration::from_secs(61));
        assert_eq!(rl.check_in("auth", "1.2.3.4", 2, 60).unwrap(), 1);
        assert_eq!(rl.check_cost_in("probe", "1.2.3.4", 3, 5, 60).unwrap(), 2);
    }

    #[test]
    fn rate_limiter_flood_never_evicts_throttled_buckets() {
        let clock = Clock::fixed(Utc::now());
        let rl = RateLimiter::with_clock(clock);

        rl.check_in("login", "victim", 1, 60).unwrap();
        assert!(rl.check_in("login", "victim", 1, 60).is_err());

        // Fill the namespace past its cap with fresh keys that stay under their limit.
        for i in 0..(MAX_RATE_LIMIT_KEYS_PER_NAMESPACE + 2 * RATE_LIMIT_EVICTION_BATCH) {
            rl.check_in("login", &format!("flood-{i}"), 5, 60).unwrap();
        }

        // The throttled bucket survives, and other namespaces are untouched.
        assert!(rl.check_in("login", "victim", 1, 60).is_err());
        assert!(rl.check_in("signup", "victim", 1, 60).is_ok());
    }

    #[test]
    fn rate_limiter_flood_with_matching_usage_cannot_evict_older_nearly_exhausted_bucket() {
        let clock = Clock::fixed(Utc::now());
        let rl = RateLimiter::with_clock(clock.clone());

        // The victim has used 4 of 5 attempts.
        for _ in 0..4 {
            rl.check_in("login", "victim", 5, 900).unwrap();
        }
        clock.advance(Duration::from_secs(1));

        // The attacker fills the namespace with newer keys that also used 4 of 5.
        for i in 0..(MAX_RATE_LIMIT_KEYS_PER_NAMESPACE + 2 * RATE_LIMIT_EVICTION_BATCH) {
            let key = format!("flood-{i}");
            for _ in 0..4 {
                rl.check_in("login", &key, 5, 900).unwrap();
            }
        }

        // The victim's bucket survived with one attempt left.
        assert_eq!(rl.check_in("login", "victim", 5, 900).unwrap(), 0);
        assert!(rl.check_in("login", "victim", 5, 900).is_err());
    }

    #[test]
    fn rate_limiter_rejects_new_keys_when_namespace_is_full_of_throttled_buckets() {
        let clock = Clock::fixed(Utc::now());
        let rl = RateLimiter::with_clock(clock.clone());

        for i in 0..MAX_RATE_LIMIT_KEYS_PER_NAMESPACE {
            rl.check_in("login", &format!("k{i}"), 1, 60).unwrap();
        }
        let err = rl.check_in("login", "newcomer", 1, 60).unwrap_err();
        assert_eq!(err.status_code(), StatusCode::TOO_MANY_REQUESTS);
        assert!(rl.check_in("public", "newcomer", 1, 60).is_ok());

        clock.advance(Duration::from_secs(61));
        assert!(rl.check_in("login", "newcomer", 1, 60).is_ok());
    }

    #[test]
    fn rate_limiter_keeps_the_last_unthrottled_bucket_when_namespace_is_full() {
        let rl = RateLimiter::new();

        rl.check_in("login", "victim", 5, 60).unwrap();
        for i in 1..MAX_RATE_LIMIT_KEYS_PER_NAMESPACE {
            rl.check_in("login", &format!("k{i}"), 1, 60).unwrap();
        }
        let err = rl.check_in("login", "newcomer", 1, 60).unwrap_err();
        assert_eq!(err.status_code(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(rl.check_in("login", "victim", 5, 60).unwrap(), 3);
    }

    #[test]
    fn rate_limiter_clamps_huge_windows_instead_of_panicking() {
        let rl = RateLimiter::new();
        assert_eq!(rl.check("k", 2, u64::MAX).unwrap(), 1);
        let err = rl.check("k", 1, u64::MAX).unwrap_err();
        assert_eq!(err.status_code(), StatusCode::TOO_MANY_REQUESTS);
    }

    #[tokio::test]
    async fn housekeeping_prunes_audit_mail_and_webhook_deliveries_by_retention() {
        let storage_dir = std::env::temp_dir().join(format!(
            "slabs_http_retention_{}",
            slabs_core::id::new("test")
        ));
        let config = AppConfig::for_test("retention", storage_dir.clone())
            .with_audit_retention_days(90)
            .with_mail_outbox_retention_days(30)
            .with_webhook_delivery_retention_days(14);
        let ctx = AppCtx::connect(config).await.unwrap();
        ctx.db.init_system_tables().await.unwrap();

        let old_ts = "2020-01-01T00:00:00.000000Z";
        let mut tx = ctx.db.begin().await.unwrap();
        let audit_id = ctx
            .audit
            .record_in_tx(
                &mut tx,
                Some("usr_1"),
                "test.old",
                "item",
                "itm_1",
                &json!({}),
            )
            .await
            .unwrap();
        let _fresh_audit = ctx
            .audit
            .record_in_tx(
                &mut tx,
                Some("usr_1"),
                "test.new",
                "item",
                "itm_2",
                &json!({}),
            )
            .await
            .unwrap();
        tx.commit().await.unwrap();
        sqlx::query("UPDATE slabs_audit_log SET created_at = ? WHERE id = ?")
            .bind(old_ts)
            .bind(&audit_id)
            .execute(ctx.db.pool())
            .await
            .unwrap();

        let old_mail = ctx
            .mail
            .send(Email {
                from: String::new(),
                to: "old@example.com".into(),
                subject: "Old".into(),
                text_body: "old".into(),
                html_body: None,
            })
            .await
            .unwrap();
        let _fresh_mail = ctx
            .mail
            .send(Email {
                from: String::new(),
                to: "new@example.com".into(),
                subject: "New".into(),
                text_body: "new".into(),
                html_body: None,
            })
            .await
            .unwrap();
        sqlx::query("UPDATE slabs_mail_outbox SET sent_at = ? WHERE id = ?")
            .bind(old_ts)
            .bind(&old_mail.id)
            .execute(ctx.db.pool())
            .await
            .unwrap();

        let hook = ctx
            .webhooks
            .register("org_1", "Hook", "https://example.com/hook", &["ev".into()])
            .await
            .unwrap();
        let mut tx = ctx.db.begin().await.unwrap();
        let old_deliv = ctx
            .webhooks
            .dispatch_in_tx(&mut tx, "org_1", "ev", &json!({ "old": true }))
            .await
            .unwrap();
        let _fresh_deliv = ctx
            .webhooks
            .dispatch_in_tx(&mut tx, "org_1", "ev", &json!({ "new": true }))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        sqlx::query("UPDATE slabs_webhook_deliveries SET created_at = ? WHERE id = ?")
            .bind(old_ts)
            .bind(&old_deliv[0])
            .execute(ctx.db.pool())
            .await
            .unwrap();

        let report = ctx.run_housekeeping_once().await;
        assert_eq!(report.purged_audit_logs, 1);
        assert_eq!(report.purged_mail_outbox, 1);
        assert_eq!(report.purged_webhook_deliveries, 1);
        assert_eq!(ctx.audit.list_recent(10).await.unwrap().len(), 1);
        assert_eq!(ctx.mail.list_sent(10).await.unwrap().len(), 1);
        assert_eq!(
            ctx.webhooks
                .list_deliveries(&hook.id, 10)
                .await
                .unwrap()
                .len(),
            1
        );

        let _ = std::fs::remove_dir_all(&storage_dir);
    }

    #[tokio::test]
    async fn app_ctx_connect_propagates_max_password_chars_to_auth() {
        let storage_dir =
            std::env::temp_dir().join(format!("slabs_http_pw_{}", slabs_core::id::new("tmp")));
        let config =
            AppConfig::for_test("pw_cap_app", storage_dir.clone()).with_max_password_chars(64);
        let ctx = AppCtx::connect(config).await.unwrap();
        assert_eq!(ctx.auth.max_password_chars(), 64);
        assert!(ctx.auth.hash_password(&"a".repeat(64)).await.is_ok());
        assert_eq!(
            ctx.auth
                .hash_password(&"a".repeat(65))
                .await
                .unwrap_err()
                .status_code(),
            StatusCode::BAD_REQUEST
        );
        let _ = std::fs::remove_dir_all(&storage_dir);
    }
}
