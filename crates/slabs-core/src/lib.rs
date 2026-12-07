//! Core types for the Slabs web framework.
//!
//! This crate owns prefixed ULID generation, the unified HTTP error type,
//! environment configuration, and JSON route/job manifests.
//!
//! # Owned types
//!
//! - [`id::new`]: generates lowercase, time-sortable prefixed ULIDs such as `msg_01j...`.
//! - [`SlabError`] and [`SlabResult`]: explicit error enum returned by every transaction script and background job.
//! - [`Validate`]: multi-field procedural validation builder returning [`SlabError::ValidationErrors`].
//! - [`DEFAULT_MAX_PASSWORD_CHARS`] and [`MAX_PASSWORD_BYTES`]: the default 128-character hashing cap (`SLABS_MAX_PASSWORD_CHARS`) and hard 1024-byte ceiling that `slabs-auth` enforces and [`Validate::password_len`] shares.
//! - [`Clock`] and [`format_rfc3339`]: an injectable UTC clock returning [`time::OffsetDateTime`] values, and the fixed-width RFC 3339 microsecond format Slabs stores timestamps in.
//! - [`AppEnv`] and [`AppConfig`]: deployment environment and runtime configuration loaded from `DATABASE_URL` and `SLABS_*` environment variables, plus [`AppConfig::for_test`] for isolated tests and [`AppConfig::validate`] for fail-closed staging/production startup checks.
//! - [`AppManifest`], [`RouteMeta`], and [`JobMeta`]: JSON metadata returned by `/_slabs/manifest` and `slabs manifest`, plus `OpenAPI` 3.1.0 export via [`AppManifest::to_openapi_3_1`].
//!
//! # HTTP status mapping
//!
//! [`SlabError`] implements [`axum::response::IntoResponse`] and returns a JSON body with `error` and `message` fields:
//!
//! | Variant | HTTP status | JSON `error` field | Notes |
//! | --- | --- | --- | --- |
//! | [`SlabError::BadRequest`] | `400` | `"bad_request"` | Includes the error message. |
//! | [`SlabError::Unauthorized`] | `401` | `"unauthorized"` | Missing or invalid credentials. |
//! | [`SlabError::Forbidden`] | `403` | `"forbidden"` | Authenticated caller lacks permission. |
//! | [`SlabError::NotFound`] | `404` | `"not_found"` | Resource does not exist. |
//! | [`SlabError::Database`] (`RowNotFound`) | `404` | `"not_found"` | Message is fixed to `"record not found"`. |
//! | [`SlabError::Conflict`] | `409` | `"conflict"` | Unique key or state conflict. |
//! | [`SlabError::Validation`] | `422` | `"validation_error"` | Also includes a `field` string. |
//! | [`SlabError::ValidationErrors`] | `422` | `"validation_error"` | Includes a `fields` map of field names to error message lists. |
//! | [`SlabError::TooManyRequests`] | `429` | `"too_many_requests"` | Sets `Retry-After` header and `retry_after_secs`. |
//! | [`SlabError::Database`] (other) | `500` | `"database_error"` | Logs via `tracing::error!` and hides raw SQL details. |
//! | [`SlabError::Internal`] | `500` | `"internal_error"` | Logs via `tracing::error!` and returns `"internal server error"`. |
//!
//! # Environment variables
//!
//! [`AppConfig::from_env`] reads these variables and falls back to local development defaults derived from `app_name`:
//!
//! - `SLABS_ENV`: deployment environment (`development`, `test`, `staging`, `production`). Defaults to `development`.
//! - `SLABS_BIND`: bind address. Defaults to `"127.0.0.1:3000"`.
//! - `DATABASE_URL`: database connection string. Defaults to `"sqlite://{app_name}.db?mode=rwc"`.
//! - `SLABS_SECRET_KEY`: signing key for cookies, tokens, and HMAC digests. Generates an ephemeral 32-byte key in dev/test; required (>= 32 bytes) in staging/production.
//! - `SLABS_PREVIOUS_SECRET_KEYS`: optional comma-separated previous signing keys accepted during verification for zero-downtime key rotation (each >= 32 bytes in staging/production).
//! - `SLABS_STORAGE_DIR`: local blob directory. Defaults to `"./storage/{app_name}"`.
//! - `SLABS_ASSETS_DIR`: static assets directory. Defaults to `"./assets"` when present, otherwise `"./examples/{app_name}/assets"`.
//! - `SLABS_PUBLIC_DIR`: directory of replacement static error pages (`404.html`, `422.html`, `500.html`, or any other `{status}.html`). Defaults to `"./public"`. Missing files use the built-in pages.
//! - `SLABS_JOB_POLL_MS`: background worker poll interval in milliseconds. Defaults to `500`.
//! - `SLABS_JOB_CONCURRENCY`: maximum concurrent background jobs. Defaults to `4`.
//! - `SLABS_JOB_QUEUE_WORKERS`: optional comma-separated `queue=count` pairs (for example `"alerts=1,webhooks=1"`) that give each named queue its own workers. Jobs on those queues run only on their dedicated workers, and the remaining `SLABS_JOB_CONCURRENCY` workers (at least 1) run everything else. Unset runs every job on one shared pool.
//! - `SLABS_JOB_RETENTION_DAYS`: number of days completed background jobs are kept before automatic housekeeping purges them (`0` disables pruning). Defaults to `7`.
//! - `SLABS_AUDIT_RETENTION_DAYS`: number of days audit log rows are kept before automatic housekeeping purges them (`0` disables pruning). Defaults to `90`.
//! - `SLABS_MAIL_OUTBOX_RETENTION_DAYS`: number of days `slabs_mail_outbox` rows are kept before automatic housekeeping purges them (`0` disables pruning). Defaults to `30`.
//! - `SLABS_WEBHOOK_DELIVERY_RETENTION_DAYS`: number of days `slabs_webhook_deliveries` rows are kept before automatic housekeeping purges them (`0` disables pruning). Defaults to `14`.
//! - `SLABS_MAIL_MAX_PER_HOUR`: optional global hourly cap on outbound emails enforced by `Mailer`. Unset disables the cap.
//! - `SLABS_MAIL_MAX_PER_DAY`: optional global daily (24h) cap on outbound emails enforced by `Mailer`. Unset disables the cap.
//! - `SLABS_MAIL_MAX_PER_SCOPE_DAY`: optional per-scope daily (24h) cap on non-auth emails enforced by `Mailer::send_with_quota` and counted from `slabs_mail_outbox.scope`. Unset disables the cap.
//! - `SLABS_COOKIE_SECURE`: enables the `Secure` cookie attribute when `"1"` or `"true"`. Defaults to `true` in staging/production and `false` in dev/test.
//! - `SLABS_WEBHOOKS_LIVE`: enables live outbound webhook HTTP requests when `"1"` or `"true"`. Defaults to `false`.
//! - `SLABS_WEBHOOKS_ALLOW_LOCAL`: permits webhooks to target loopback addresses when `"1"` or `"true"`. Defaults to `false`.
//! - `SLABS_WEBHOOK_DISABLE_AFTER_FAILURES`: consecutive failed delivery attempts after which an outbound webhook is set inactive (`0` never disables). Defaults to `50`.
//! - `SLABS_CORS_ORIGINS`: comma-separated list of allowed CORS origins. Defaults to empty.
//! - `SLABS_TRUST_PROXY`: trusts reverse-proxy forwarding headers when `"1"` or `"true"`. Defaults to `false`.
//! - `SLABS_TRUSTED_PROXY_HEADER`: optional single edge header name to trust for client IP extraction when `SLABS_TRUST_PROXY=true` (for example `"fly-client-ip"` or `"cf-connecting-ip"`). Defaults to `fly-client-ip` when Fly.io's `FLY_APP_NAME` is set, otherwise to the rightmost valid `X-Forwarded-For` entry. Edge headers such as `Fly-Client-IP` and `CF-Connecting-IP` are ignored unless pinned.
//! - `SLABS_METRICS_TOKEN`: optional bearer token guarding `/_slabs/metrics` and `/_slabs/incidents*`.
//! - `SLABS_MAX_BODY_BYTES`: maximum HTTP request body size in bytes. Defaults to `4 MiB`.
//! - `SLABS_MAX_BLOB_BYTES`: maximum blob upload size in bytes. Defaults to `10 MiB`.
//! - `SLABS_MAX_PASSWORD_CHARS`: maximum password length in Unicode scalar characters accepted by `Auth::hash_password` (`1..=1024`). Defaults to `128`. Verification keeps the fixed `1024`-byte ceiling so lowering this setting never locks out existing accounts.
//! - `SLABS_CSRF_ENFORCE`: enforces CSRF origin checks on cookie-authenticated mutations. Defaults to `true`.
//! - `SLABS_SLOW_REQUEST_MS`: HTTP latency threshold in milliseconds for recording `slow_request` incidents. Defaults to `500`.
//! - `SLABS_SLOW_JOB_MS`: background job latency threshold in milliseconds for recording `slow_job` incidents. Defaults to `5000`.
//! - `SLABS_GIT_SHA`: optional deployment commit SHA attached to recorded runtime incidents.
//! - `SLABS_INCIDENT_WEBHOOK_URL`: optional outbound webhook URL notified when a new or re-opened runtime incident is recorded or resolved.
//! - `SLABS_INCIDENT_WEBHOOK_SECRET`: optional HMAC-SHA256 signing secret for Incident Protocol v1 webhooks (`X-Slabs-Signature: sha256=<hex>`).
//! - `SLABS_INCIDENT_NOTIFY_EMAIL`: optional email address or comma/semicolon-separated list of addresses notified via `ctx.mail` on `incident.opened` and `incident.reopened`.
//! - `SLABS_INCIDENT_STALE_DAYS`: number of days after which inactive `"open"` or `"reopened"` runtime incidents are auto-resolved and stale resolved `bug_report` blobs are cleaned up (`0` disables both). Defaults to `30`.
//!
//! # Invariants
//!
//! - [`id::new`] produces lowercase ULIDs prefixed with `<prefix>_` so `SQLite` B-tree primary keys stay append-friendly.
//! - Returning `?` on a [`sqlx::Error::RowNotFound`] produces HTTP 404 without manual mapping.
//! - Unexpected database and internal errors never leak internal messages or SQL strings in the HTTP response body.
//! - [`AppConfig::for_test`] pins `database_url` to `"sqlite::memory:"`, `bind_addr` to `"127.0.0.1:0"`, and disables live webhooks.
//!
//! # Usage
//!
//! ```rust
//! use slabs_core::{id, AppConfig, SlabError, SlabResult};
//!
//! fn validate_title(title: &str) -> SlabResult<String> {
//!     if title.trim().is_empty() {
//!         return Err(SlabError::validation("title", "cannot be blank"));
//!     }
//!     Ok(id::new("room"))
//! }
//!
//! let config = AppConfig::from_env("campfire");
//! assert_eq!(config.app_name, "campfire");
//! assert!(validate_title("Lobby").unwrap().starts_with("room_"));
//! assert_eq!(validate_title("  ").unwrap_err().status_code().as_u16(), 422);
//! ```

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use thiserror::Error;
use time::{Duration as TimeDuration, OffsetDateTime, UtcOffset};

/// The [`time`](https://docs.rs/time/0.3) crate, re-exported because [`Clock`] and
/// [`format_rfc3339`] take and return its types.
///
/// Use it for date arithmetic on [`Clock::now`] without adding a separate dependency, for
/// example `time::Duration::days(30)`. The `formatting` and `parsing` features are on. Its
/// macros (`datetime!`, `format_description!`) expand to paths that start with `::time`, so
/// using them needs `time` with the `macros` feature as a direct dependency.
pub use time;

/// Format `at` as the fixed-width UTC RFC 3339 microsecond string that Slabs stores in
/// `SQLite` text columns: `YYYY-MM-DDTHH:MM:SS.ffffffZ`.
///
/// Every timestamp the framework writes (session, magic-link, cache, and idempotency expiry, job
/// `run_at`, audit, incident, mail, blob, and webhook times) uses this format, and so does
/// [`Clock::now_rfc3339`]. Because every value has the same width and ends in `Z`, comparing or
/// sorting the text in SQL gives the same order as comparing the instants. Bind a string from
/// this function, not an [`OffsetDateTime`], when a query compares it with those columns: sqlx
/// encodes an `OffsetDateTime` with a variable number of fractional digits, and such a value
/// does not sort correctly against these strings within the same second.
///
/// The output is in UTC whatever the offset of `at`, and sub-microsecond digits are truncated,
/// matching what Slabs wrote with chrono's `to_rfc3339_opts(SecondsFormat::Micros, true)`.
///
/// ```
/// use slabs_core::format_rfc3339;
/// use time::macros::datetime;
///
/// assert_eq!(
///     format_rfc3339(datetime!(2030-01-02 05:04:05.123456789 +02:00)),
///     "2030-01-02T03:04:05.123456Z"
/// );
/// ```
#[must_use]
pub fn format_rfc3339(at: OffsetDateTime) -> String {
    let utc = in_utc(at);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:06}Z",
        utc.year(),
        u8::from(utc.month()),
        utc.day(),
        utc.hour(),
        utc.minute(),
        utc.second(),
        utc.microsecond()
    )
}

/// Injectable UTC clock for production wall-clock reads and deterministic time-travel tests.
///
/// Production code reads real system time via [`Clock::system`] (the default on `AppCtx`).
/// In co-located tests, call `app.advance_time(Duration)` (or [`Clock::advance`] / [`Clock::fixed`])
/// to test session expiration, magic links, cache TTLs, and delayed background jobs without sleeps.
///
/// Times are [`time::OffsetDateTime`] values, always in UTC: [`Clock::fixed`] and [`Clock::set`]
/// convert any other offset to UTC, so [`Clock::now`] never returns a local offset.
#[derive(Debug, Clone)]
pub struct Clock {
    state: Arc<RwLock<ClockState>>,
}

#[derive(Debug, Clone, Copy)]
enum ClockState {
    System { offset_ms: i64 },
    Fixed(OffsetDateTime),
}

impl Default for Clock {
    fn default() -> Self {
        Self::system()
    }
}

fn in_utc(at: OffsetDateTime) -> OffsetDateTime {
    at.checked_to_offset(UtcOffset::UTC).unwrap_or(at)
}

impl Clock {
    /// Create a clock backed by live UTC system time with zero offset.
    #[must_use]
    pub fn system() -> Self {
        Self {
            state: Arc::new(RwLock::new(ClockState::System { offset_ms: 0 })),
        }
    }

    /// Create a frozen clock pinned at `at` (converted to UTC) until [`Clock::advance`] or
    /// [`Clock::set`] is called.
    #[must_use]
    pub fn fixed(at: OffsetDateTime) -> Self {
        Self {
            state: Arc::new(RwLock::new(ClockState::Fixed(in_utc(at)))),
        }
    }

    /// Return the current time according to this clock, with a UTC offset.
    #[must_use]
    pub fn now(&self) -> OffsetDateTime {
        let state = *self
            .state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match state {
            ClockState::System { offset_ms } => {
                let now = OffsetDateTime::now_utc();
                now.checked_add(TimeDuration::milliseconds(offset_ms))
                    .unwrap_or(now)
            }
            ClockState::Fixed(at) => at,
        }
    }

    /// Return [`Clock::now`] formatted as a fixed-width UTC RFC 3339 microsecond string
    /// (`YYYY-MM-DDTHH:MM:SS.ffffffZ`) suitable for lexicographic `SQLite` ordering.
    ///
    /// Use [`format_rfc3339`] to format any other instant, such as a cutoff computed from
    /// [`Clock::now`], the same way.
    #[must_use]
    pub fn now_rfc3339(&self) -> String {
        format_rfc3339(self.now())
    }

    /// Advance this clock forward by `delta` (visible to all clones sharing this handle).
    pub fn advance(&self, delta: std::time::Duration) {
        const MAX_OFFSET_MS: i64 = 100_000_000_000_000;
        let delta_ms = i64::try_from(delta.as_millis())
            .unwrap_or(MAX_OFFSET_MS)
            .min(MAX_OFFSET_MS);
        let mut guard = self
            .state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match *guard {
            ClockState::System { ref mut offset_ms } => {
                *offset_ms = offset_ms.saturating_add(delta_ms).min(MAX_OFFSET_MS);
            }
            ClockState::Fixed(ref mut at) => {
                if let Some(next) = at.checked_add(TimeDuration::milliseconds(delta_ms)) {
                    *at = next;
                }
            }
        }
    }

    /// Pin this clock to an explicit fixed timestamp `at`, converted to UTC.
    pub fn set(&self, at: OffsetDateTime) {
        let mut guard = self
            .state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = ClockState::Fixed(in_utc(at));
    }

    /// Reset this clock back to live system UTC time with zero offset.
    pub fn reset(&self) {
        let mut guard = self
            .state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = ClockState::System { offset_ms: 0 };
    }
}

/// Prefix-tagged, time-sortable ULID generator (for example `msg_01j...` or `usr_01j...`).
///
/// Time-sorted IDs keep `SQLite` B-tree indexes compact and append-friendly.
pub mod id {
    use ulid::Ulid;

    /// Generates a lowercase prefixed ULID string in the form `<prefix>_<ulid>`.
    ///
    /// The ULID suffix is 26 Crockford Base32 characters encoded in lowercase.
    #[must_use]
    pub fn new(prefix: &str) -> String {
        format!("{prefix}_{}", Ulid::new().to_string().to_lowercase())
    }
}

/// Unified HTTP error type returned by every transaction script and background job.
///
/// Implements [`IntoResponse`] with JSON error bodies and explicit HTTP status codes.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum SlabError {
    /// Input validation failure targeting a specific field (HTTP 422, `error: "validation_error"`).
    #[error("validation failed on `{field}`: {message}")]
    Validation {
        /// Name of the field that failed validation.
        field: String,
        /// Human-readable description of the validation failure.
        message: String,
    },

    /// Multi-field input validation failure (HTTP 422, `error: "validation_error"`).
    #[error("validation failed on {} field(s)", .0.len())]
    ValidationErrors(BTreeMap<String, Vec<String>>),

    /// Malformed or invalid client request (HTTP 400, `error: "bad_request"`).
    #[error("bad request: {0}")]
    BadRequest(String),

    /// Missing or invalid authentication credentials (HTTP 401, `error: "unauthorized"`).
    #[error("unauthorized: {0}")]
    Unauthorized(String),

    /// Authenticated caller lacks permission for the requested action (HTTP 403, `error: "forbidden"`).
    #[error("forbidden: {0}")]
    Forbidden(String),

    /// Requested resource does not exist (HTTP 404, `error: "not_found"`).
    #[error("not found: {0}")]
    NotFound(String),

    /// Resource state conflict, such as a duplicate unique key (HTTP 409, `error: "conflict"`).
    #[error("conflict: {0}")]
    Conflict(String),

    /// Request body exceeds the configured size limit (HTTP 413, `error: "payload_too_large"`).
    #[error("payload too large: {0}")]
    PayloadTooLarge(String),

    /// Request `Content-Type` is missing or unsupported (HTTP 415, `error: "unsupported_media_type"`).
    #[error("unsupported media type: {0}")]
    UnsupportedMediaType(String),

    /// Rate limit exceeded (HTTP 429, `error: "too_many_requests"`).
    ///
    /// Sets the `Retry-After` response header to `retry_after_secs`.
    #[error("too many requests: {message} (retry after {retry_after_secs}s)")]
    TooManyRequests {
        /// Seconds the client should wait before retrying.
        retry_after_secs: u64,
        /// Human-readable rate-limit explanation.
        message: String,
    },

    /// Underlying `sqlx` database error.
    ///
    /// Maps [`sqlx::Error::RowNotFound`] to HTTP 404 (`"record not found"`).
    /// Maps all other database errors to HTTP 500 and logs the raw error with `tracing::error!`.
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),

    /// Unexpected server-side failure (HTTP 500, `error: "internal_error"`).
    ///
    /// Logs the message with `tracing::error!` and returns `"internal server error"` to clients.
    #[error("internal error: {0}")]
    Internal(String),
}

impl SlabError {
    /// Creates a [`SlabError::Validation`] error (HTTP 422) for `field` with `message`.
    #[must_use]
    pub fn validation(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Validation {
            field: field.into(),
            message: message.into(),
        }
    }

    /// Creates a [`SlabError::BadRequest`] error (HTTP 400).
    #[must_use]
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::BadRequest(msg.into())
    }

    /// Creates a [`SlabError::Unauthorized`] error (HTTP 401).
    #[must_use]
    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self::Unauthorized(msg.into())
    }

    /// Creates a [`SlabError::Forbidden`] error (HTTP 403).
    #[must_use]
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self::Forbidden(msg.into())
    }

    /// Creates a [`SlabError::NotFound`] error (HTTP 404).
    #[must_use]
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::NotFound(msg.into())
    }

    /// Creates a [`SlabError::Conflict`] error (HTTP 409).
    #[must_use]
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self::Conflict(msg.into())
    }

    /// Creates a [`SlabError::PayloadTooLarge`] error (HTTP 413).
    #[must_use]
    pub fn payload_too_large(msg: impl Into<String>) -> Self {
        Self::PayloadTooLarge(msg.into())
    }

    /// Creates a [`SlabError::UnsupportedMediaType`] error (HTTP 415).
    #[must_use]
    pub fn unsupported_media_type(msg: impl Into<String>) -> Self {
        Self::UnsupportedMediaType(msg.into())
    }

    /// Creates a [`SlabError::TooManyRequests`] error (HTTP 429) with a `Retry-After` value in seconds.
    #[must_use]
    pub fn too_many_requests(retry_after_secs: u64, msg: impl Into<String>) -> Self {
        Self::TooManyRequests {
            retry_after_secs,
            message: msg.into(),
        }
    }

    /// Creates a [`SlabError::Internal`] error (HTTP 500).
    #[must_use]
    pub fn internal(msg: impl Into<String>) -> Self {
        Self::Internal(msg.into())
    }

    /// Returns the HTTP [`StatusCode`] mapped to this error variant.
    #[must_use]
    pub fn status_code(&self) -> StatusCode {
        match self {
            Self::Validation { .. } | Self::ValidationErrors(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::NotFound(_) | Self::Database(sqlx::Error::RowNotFound) => StatusCode::NOT_FOUND,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType(_) => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::TooManyRequests { .. } => StatusCode::TOO_MANY_REQUESTS,
            Self::Database(_) | Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl IntoResponse for SlabError {
    fn into_response(self) -> Response {
        let status = self.status_code();
        if let Self::TooManyRequests {
            retry_after_secs,
            message,
        } = self
        {
            let mut resp = (
                status,
                Json(json!({
                    "error": "too_many_requests",
                    "retry_after_secs": retry_after_secs,
                    "message": message,
                })),
            )
                .into_response();
            if let Ok(val) = http::HeaderValue::from_str(&retry_after_secs.to_string()) {
                resp.headers_mut().insert(http::header::RETRY_AFTER, val);
            }
            return resp;
        }
        let body = match &self {
            Self::Validation { field, message } => json!({
                "error": "validation_error",
                "field": field,
                "message": message,
            }),
            Self::ValidationErrors(fields) => json!({
                "error": "validation_error",
                "message": format!("validation failed on {} field(s)", fields.len()),
                "fields": fields,
            }),
            Self::Database(sqlx::Error::RowNotFound) => json!({
                "error": "not_found",
                "message": "record not found",
            }),
            Self::Database(err) => {
                tracing::error!(error = %err, "database error in slab");
                json!({
                    "error": "database_error",
                    "message": "internal database error",
                })
            }
            Self::Internal(msg) => {
                tracing::error!(error = %msg, "internal error in slab");
                json!({
                    "error": "internal_error",
                    "message": "internal server error",
                })
            }
            other => json!({
                "error": status.canonical_reason().unwrap_or("error").to_lowercase().replace(' ', "_"),
                "message": other.to_string(),
            }),
        };

        (status, Json(body)).into_response()
    }
}

/// Result alias using [`SlabError`] as the error type.
pub type SlabResult<T> = Result<T, SlabError>;

/// Default maximum password length, in Unicode scalar characters, accepted when hashing a new
/// password (`SLABS_MAX_PASSWORD_CHARS`, default `128`).
///
/// Apps can override this with [`AppConfig::with_max_password_chars`] or the
/// `SLABS_MAX_PASSWORD_CHARS` environment variable (within `1..=MAX_PASSWORD_BYTES`). Pass
/// `ctx.auth.max_password_chars()` to [`Validate::password_len`] so form validation stays in sync
/// with `Auth::hash_password`. Verification (`Auth::verify_password` and
/// `Auth::verify_password_constant_time`) stays on the fixed [`MAX_PASSWORD_BYTES`] ceiling so
/// lowering this cap never locks out existing accounts.
pub const DEFAULT_MAX_PASSWORD_CHARS: usize = 128;

/// Longest password, in UTF-8 bytes, that `slabs-auth` will hash or verify.
///
/// `Auth::hash_password` enforces both the configurable character cap (`SLABS_MAX_PASSWORD_CHARS`,
/// default [`DEFAULT_MAX_PASSWORD_CHARS`] = 128) and this byte ceiling. `Auth::verify_password`
/// and `Auth::verify_password_constant_time` enforce only this byte ceiling so lowering the
/// character cap does not lock out existing users. [`Validate::password_len`] rejects input over
/// this cap with HTTP 422, so a password that passes validation can always be hashed. The cap
/// bounds the work one request can ask Argon2id to do.
pub const MAX_PASSWORD_BYTES: usize = 1024;

/// Multi-field procedural validation builder for transaction scripts.
///
/// Accumulates field errors in deterministic key order and returns
/// [`SlabError::ValidationErrors`] (HTTP 422) from [`Validate::finish`].
#[derive(Debug, Clone, Default)]
pub struct Validate {
    errors: BTreeMap<String, Vec<String>>,
}

impl Validate {
    /// Creates an empty [`Validate`] builder with no recorded errors.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requires `value` to be non-empty after trimming whitespace.
    ///
    /// Records `"is required"` under `field` when empty.
    pub fn required(&mut self, field: impl Into<String>, value: &str) -> &mut Self {
        if value.trim().is_empty() {
            self.push(field, "is required");
        }
        self
    }

    /// Requires the trimmed `value` to have at least `min` Unicode scalar characters.
    pub fn min_len(&mut self, field: impl Into<String>, value: &str, min: usize) -> &mut Self {
        if value.trim().chars().count() < min {
            self.push(field, format!("must be at least {min} characters"));
        }
        self
    }

    /// Requires the trimmed `value` to have at most `max` Unicode scalar characters.
    pub fn max_len(&mut self, field: impl Into<String>, value: &str, max: usize) -> &mut Self {
        if value.trim().chars().count() > max {
            self.push(field, format!("must be at most {max} characters"));
        }
        self
    }

    /// Requires a password `value` to have between `min` and `max` Unicode scalar characters,
    /// counted without trimming, and at most [`MAX_PASSWORD_BYTES`] bytes.
    ///
    /// Use this for passwords instead of [`Validate::min_len`] and [`Validate::max_len`], which
    /// trim first. Leading and trailing spaces belong to a password, so `"       a"` counts as 8
    /// characters here and as 1 there. Pass `ctx.auth.max_password_chars()` (default
    /// [`DEFAULT_MAX_PASSWORD_CHARS`] = `128`, configurable via `SLABS_MAX_PASSWORD_CHARS`) as
    /// `max` so validation matches `Auth::hash_password`. Records `"must be at least {min} characters"`,
    /// `"must be at most {max} characters"`, or, when a multibyte value fits `max` but not the
    /// byte cap that `slabs-auth` enforces when hashing, `"must be at most 1024 bytes"`.
    ///
    /// The rule checks length only. A value of `min` spaces passes; add [`Validate::required`],
    /// which trims, to reject whitespace-only passwords.
    pub fn password_len(
        &mut self,
        field: impl Into<String>,
        value: &str,
        min: usize,
        max: usize,
    ) -> &mut Self {
        let chars = value.chars().count();
        if chars < min {
            self.push(field, format!("must be at least {min} characters"));
        } else if chars > max {
            self.push(field, format!("must be at most {max} characters"));
        } else if value.len() > MAX_PASSWORD_BYTES {
            self.push(field, format!("must be at most {MAX_PASSWORD_BYTES} bytes"));
        }
        self
    }

    /// Requires the trimmed `value` to look like an email address.
    ///
    /// Rejects ASCII control characters, whitespace, values longer than 254 bytes, and
    /// requires a non-empty local part before `@` and a domain containing `.` after `@`.
    pub fn email(&mut self, field: impl Into<String>, value: &str) -> &mut Self {
        if !is_valid_email_address(value) {
            self.push(field, "must be a valid email address");
        }
        self
    }

    /// Requires the trimmed `value` to parse as an `http://` or `https://` URL with a host.
    ///
    /// Rejects ASCII control characters, whitespace, and values longer than 2048 bytes.
    pub fn url(&mut self, field: impl Into<String>, value: &str) -> &mut Self {
        let trimmed = value.trim();
        let valid = !trimmed.is_empty()
            && trimmed.len() <= 2048
            && !has_ascii_control(value)
            && !trimmed.chars().any(char::is_whitespace)
            && url::Url::parse(trimmed).is_ok_and(|parsed| {
                matches!(parsed.scheme(), "http" | "https") && parsed.host().is_some()
            });
        if !valid {
            self.push(field, "must start with http:// or https://");
        }
        self
    }

    /// Requires `value` to match one of the entries in `allowed`.
    pub fn one_of(&mut self, field: impl Into<String>, value: &str, allowed: &[&str]) -> &mut Self {
        if !allowed.contains(&value) {
            self.push(field, format!("must be one of: {}", allowed.join(", ")));
        }
        self
    }

    /// Records `message` under `field` when `condition` is `false`.
    pub fn check(
        &mut self,
        field: impl Into<String>,
        condition: bool,
        message: impl Into<String>,
    ) -> &mut Self {
        if !condition {
            self.push(field, message);
        }
        self
    }

    /// Unconditionally appends `message` to the error list for `field`.
    pub fn push(&mut self, field: impl Into<String>, message: impl Into<String>) -> &mut Self {
        self.errors
            .entry(field.into())
            .or_default()
            .push(message.into());
        self
    }

    /// Returns `true` when no validation errors have been recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }

    /// Returns the map of field names to accumulated validation messages.
    #[must_use]
    pub fn errors(&self) -> &BTreeMap<String, Vec<String>> {
        &self.errors
    }

    /// Finalizes validation, returning `Ok(())` when empty or [`SlabError::ValidationErrors`].
    pub fn finish(self) -> SlabResult<()> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(SlabError::ValidationErrors(self.errors))
        }
    }
}

fn has_ascii_control(s: &str) -> bool {
    s.bytes().any(|b| b < 0x20 || b == 0x7f)
}

fn is_valid_email_address(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 254
        && !has_ascii_control(value)
        && !trimmed.chars().any(char::is_whitespace)
        && trimmed.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && !domain.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !domain.contains("..")
        })
}

/// Default trusted proxy header when `SLABS_TRUSTED_PROXY_HEADER` is unset: `fly-client-ip` on
/// Fly.io (detected through the platform-set `FLY_APP_NAME`), where the rightmost
/// `X-Forwarded-For` entry is the app's own address rather than the client's.
fn default_trusted_proxy_header(fly_app_name: Option<String>) -> Option<String> {
    fly_app_name
        .filter(|name| !name.trim().is_empty())
        .map(|_| "fly-client-ip".to_string())
}

fn parse_bool_env(key: &str) -> Option<bool> {
    let raw = std::env::var(key).ok()?;
    let trimmed = raw.trim();
    if trimmed == "1" || trimmed.eq_ignore_ascii_case("true") {
        Some(true)
    } else if trimmed == "0" || trimmed.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

fn resolve_bind_addr(slabs_bind: Option<&str>, port: Option<&str>, env: AppEnv) -> String {
    if let Some(bind) = slabs_bind.map(str::trim).filter(|s| !s.is_empty()) {
        return bind.to_owned();
    }
    if let Some(port) = port.map(str::trim).filter(|s| !s.is_empty()) {
        let host = if env.is_prod_like() {
            "0.0.0.0"
        } else {
            "127.0.0.1"
        };
        return format!("{host}:{port}");
    }
    "127.0.0.1:3000".to_owned()
}

fn resolve_git_sha(
    slabs_git_sha: Option<&str>,
    render_commit: Option<&str>,
    railway_commit: Option<&str>,
    fly_image_ref: Option<&str>,
) -> Option<String> {
    [slabs_git_sha, render_commit, railway_commit, fly_image_ref]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn redact_database_url(raw: &str) -> String {
    if let Ok(mut parsed) = url::Url::parse(raw) {
        if parsed.password().is_some() {
            const SENTINEL: &str = "__SLABS_REDACTED_PW__";
            if parsed.set_password(Some(SENTINEL)).is_ok() {
                return parsed.as_str().replace(SENTINEL, "[REDACTED]");
            }
        }
        return raw.to_owned();
    }
    if let Some(scheme_end) = raw.find("://") {
        let rest = &raw[scheme_end + 3..];
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        if let Some(at_pos) = authority.rfind('@') {
            let userinfo = &authority[..at_pos];
            if let Some(colon_pos) = userinfo.find(':') {
                let prefix_end = scheme_end + 3 + colon_pos + 1;
                let suffix_start = scheme_end + 3 + at_pos;
                return format!("{}[REDACTED]{}", &raw[..prefix_end], &raw[suffix_start..]);
            }
        }
    }
    raw.to_owned()
}

/// Deployment environment controlling security defaults and fail-closed startup checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppEnv {
    /// Local development environment (`"dev"` / `"development"`).
    Development,
    /// Automated test environment (`"test"`).
    Test,
    /// Staging or review environment (`"staging"` / `"review"`).
    Staging,
    /// Production environment (`"prod"` / `"production"`).
    Production,
}

impl AppEnv {
    /// Parses a deployment environment string (case-insensitive, trimmed).
    ///
    /// Maps `"dev"` / `"development"` to [`AppEnv::Development`], `"test"` to [`AppEnv::Test`],
    /// `"staging"` / `"review"` to [`AppEnv::Staging`], and `"prod"` / `"production"` to
    /// [`AppEnv::Production`]. Use [`AppEnv::parse_env_strict`] for fail-closed parsing.
    #[must_use]
    pub fn parse_env(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "test" => Self::Test,
            "staging" | "review" => Self::Staging,
            "prod" | "production" => Self::Production,
            _ => Self::Development,
        }
    }

    /// Parses a deployment environment string strictly, rejecting unrecognized values (such as
    /// `"produciton"` or `"stage"`) so callers fail closed instead of downgrading to development.
    pub fn parse_env_strict(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "dev" | "development" => Ok(Self::Development),
            "test" => Ok(Self::Test),
            "staging" | "review" => Ok(Self::Staging),
            "prod" | "production" => Ok(Self::Production),
            other => Err(format!(
                "unrecognized SLABS_ENV value `{other}`: expected one of development, test, staging, production"
            )),
        }
    }

    /// Reads the deployment environment from `SLABS_ENV`, defaulting to [`AppEnv::Development`].
    #[must_use]
    pub fn from_env() -> Self {
        std::env::var("SLABS_ENV").map_or(Self::Development, |v| Self::parse_env(&v))
    }

    /// Returns `true` for [`AppEnv::Staging`] and [`AppEnv::Production`].
    #[must_use]
    pub fn is_prod_like(self) -> bool {
        matches!(self, Self::Staging | Self::Production)
    }

    /// Returns `true` for [`AppEnv::Development`] and [`AppEnv::Test`].
    #[must_use]
    pub fn is_dev_or_test(self) -> bool {
        matches!(self, Self::Development | Self::Test)
    }

    /// Returns the canonical lowercase string name of this environment.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Development => "development",
            Self::Test => "test",
            Self::Staging => "staging",
            Self::Production => "production",
        }
    }
}

/// Color scheme mode applied to generated HTML pages.
///
/// Defaults to [`Theme::System`], which follows the user's operating-system light/dark preference
/// via pure CSS `@media (prefers-color-scheme: dark)` with zero JavaScript and zero UI toggle.
/// Set [`Theme::Light`] or [`Theme::Dark`] at the app level (`AppConfig::with_theme` or
/// `SLABS_THEME=light|dark`) to render a single fixed theme without dark-mode rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Follow OS `prefers-color-scheme` automatically (`data-theme="system"` on `<html>`).
    #[default]
    System,
    /// Render strictly in light mode (no `dark` class and no `data-theme="system"` on `<html>`).
    Light,
    /// Render strictly in dark mode (`class="dark"` on `<html>`).
    Dark,
}

impl Theme {
    /// Parses a theme string (`"system"`, `"light"`, `"dark"`), defaulting to [`Theme::System`].
    #[must_use]
    pub fn parse_theme(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }

    /// Returns the canonical lowercase string name of this theme.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

const fn default_audit_retention_days() -> u64 {
    90
}

const fn default_mail_outbox_retention_days() -> u64 {
    30
}

const fn default_webhook_delivery_retention_days() -> u64 {
    14
}

const fn default_webhook_disable_after_failures() -> u32 {
    50
}

const fn default_max_password_chars() -> usize {
    DEFAULT_MAX_PASSWORD_CHARS
}

/// Parse `SLABS_JOB_QUEUE_WORKERS`-style `queue=count` pairs, skipping blank names, zero counts,
/// and malformed entries. A queue listed twice keeps its last count.
#[must_use]
pub fn parse_job_queue_workers(raw: &str) -> BTreeMap<String, usize> {
    let mut lanes = BTreeMap::new();
    for entry in raw.split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let parsed = entry.split_once('=').and_then(|(queue, count)| {
            let queue = queue.trim();
            let count = count.trim().parse::<usize>().ok()?;
            (!queue.is_empty() && count > 0).then(|| (queue.to_string(), count))
        });
        if let Some((queue, count)) = parsed {
            lanes.insert(queue, count);
        } else {
            tracing::warn!(
                entry,
                "ignoring SLABS_JOB_QUEUE_WORKERS entry; expected queue=count with count > 0"
            );
        }
    }
    lanes
}

/// Runtime configuration loaded from `SLABS_*` and `DATABASE_URL` environment variables.
#[derive(Clone, Serialize, Deserialize)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "AppConfig mirrors flat SLABS_* boolean environment flags directly"
)]
pub struct AppConfig {
    /// Deployment environment (`SLABS_ENV`, default [`AppEnv::Development`]).
    pub env: AppEnv,
    /// Application name used for default database filenames, storage directories, and manifests.
    pub app_name: String,
    /// Socket address to bind the HTTP server to (`SLABS_BIND`, default `"127.0.0.1:3000"`).
    pub bind_addr: String,
    /// Optional public HTTP(S) origin used to construct absolute links in emails and callbacks (`SLABS_PUBLIC_URL`, for example `"https://status.example.com"`).
    #[serde(default)]
    pub public_url: Option<String>,
    /// Connection string for the primary database (`DATABASE_URL`, default `"sqlite://{app_name}.db?mode=rwc"`).
    pub database_url: String,
    /// Secret key for signing cookies, tokens, and HMAC digests (`SLABS_SECRET_KEY`).
    #[serde(default, skip_serializing)]
    pub secret_key: String,
    /// Optional previous secret keys accepted during verification for zero-downtime key rotation (`SLABS_PREVIOUS_SECRET_KEYS`, comma-separated).
    #[serde(default, skip_serializing)]
    pub previous_secret_keys: Vec<String>,
    /// Directory where uploaded blobs and local storage files are written (`SLABS_STORAGE_DIR`).
    pub storage_dir: PathBuf,
    /// Directory containing static assets such as CSS and JS files (`SLABS_ASSETS_DIR`).
    pub assets_dir: PathBuf,
    /// Directory of replacement static HTML error pages (`SLABS_PUBLIC_DIR`, default `./public`).
    ///
    /// A file named `{status}.html`, such as `404.html` or `500.html`, replaces the built-in page
    /// for that status. `500.html` also covers other 5xx responses that do not have their own file.
    pub public_dir: PathBuf,
    /// Polling interval in milliseconds for the background job worker (`SLABS_JOB_POLL_MS`, default `500`).
    pub job_poll_interval_ms: u64,
    /// Maximum number of background jobs executed concurrently (`SLABS_JOB_CONCURRENCY`, default `4`).
    pub job_concurrency: usize,
    /// Dedicated worker counts per job queue (`SLABS_JOB_QUEUE_WORKERS`, default empty).
    ///
    /// Jobs whose registered queue appears here run only on that queue's workers. These workers
    /// count toward `job_concurrency`; the shared pool keeps at least one worker.
    #[serde(default)]
    pub job_queue_workers: BTreeMap<String, usize>,
    /// Completed jobs older than this many days are purged by automatic housekeeping (`SLABS_JOB_RETENTION_DAYS`, default `7`; `0` disables pruning).
    pub job_retention_days: u64,
    /// Audit log rows older than this many days are purged by automatic housekeeping (`SLABS_AUDIT_RETENTION_DAYS`, default `90`; `0` disables pruning).
    #[serde(default = "default_audit_retention_days")]
    pub audit_retention_days: u64,
    /// Mail outbox rows older than this many days are purged by automatic housekeeping (`SLABS_MAIL_OUTBOX_RETENTION_DAYS`, default `30`; `0` disables pruning).
    #[serde(default = "default_mail_outbox_retention_days")]
    pub mail_outbox_retention_days: u64,
    /// Webhook delivery rows older than this many days are purged by automatic housekeeping (`SLABS_WEBHOOK_DELIVERY_RETENTION_DAYS`, default `14`; `0` disables pruning).
    #[serde(default = "default_webhook_delivery_retention_days")]
    pub webhook_delivery_retention_days: u64,
    /// Optional global hourly cap on outbound emails (`SLABS_MAIL_MAX_PER_HOUR`, default `None`).
    #[serde(default)]
    pub mail_max_per_hour: Option<i64>,
    /// Optional global daily (24-hour) cap on outbound emails (`SLABS_MAIL_MAX_PER_DAY`, default `None`).
    #[serde(default)]
    pub mail_max_per_day: Option<i64>,
    /// Optional per-scope daily (24-hour) cap on non-auth outbound emails (`SLABS_MAIL_MAX_PER_SCOPE_DAY`, default `None`).
    #[serde(default)]
    pub mail_max_per_scope_day: Option<u64>,
    /// Sets the `Secure` attribute on session cookies when `true` (`SLABS_COOKIE_SECURE`, default `env.is_prod_like()`).
    pub cookie_secure: bool,
    /// Enables live HTTP delivery for outbound webhooks when `true` (`SLABS_WEBHOOKS_LIVE`, default `false`).
    pub webhooks_live: bool,
    /// Allows outbound webhooks to target loopback addresses when `true` (`SLABS_WEBHOOKS_ALLOW_LOCAL`, default `false`).
    pub webhooks_allow_local: bool,
    /// Consecutive failed delivery attempts after which an outbound webhook is set inactive
    /// (`SLABS_WEBHOOK_DISABLE_AFTER_FAILURES`, default `50`; `0` never disables).
    #[serde(default = "default_webhook_disable_after_failures")]
    pub webhook_disable_after_failures: u32,
    /// Allowed CORS origins loaded from comma-separated `SLABS_CORS_ORIGINS`.
    pub cors_origins: Vec<String>,
    /// Whether to trust reverse-proxy forwarding headers (`SLABS_TRUST_PROXY`, default `false`).
    pub trust_proxy: bool,
    /// Optional single trusted edge IP header name honored when `trust_proxy` is `true` (`SLABS_TRUSTED_PROXY_HEADER`, e.g. `"fly-client-ip"` or `"cf-connecting-ip"`).
    #[serde(default)]
    pub trusted_proxy_header: Option<String>,
    /// Optional bearer token protecting the metrics endpoint (`SLABS_METRICS_TOKEN`).
    #[serde(default, skip_serializing)]
    pub metrics_token: Option<String>,
    /// Maximum HTTP request body size in bytes (`SLABS_MAX_BODY_BYTES`, default `4 MiB`).
    pub max_body_bytes: usize,
    /// Maximum blob upload size in bytes (`SLABS_MAX_BLOB_BYTES`, default `10 MiB`).
    pub max_blob_bytes: usize,
    /// Maximum password length in Unicode scalar characters accepted when hashing a new password
    /// (`SLABS_MAX_PASSWORD_CHARS`, default `128`; valid range `1..=MAX_PASSWORD_BYTES`).
    ///
    /// Enforced by `Auth::hash_password` and exposed as `ctx.auth.max_password_chars()`.
    /// Verification stays on [`MAX_PASSWORD_BYTES`] so lowering this cap does not lock out
    /// existing accounts.
    #[serde(default = "default_max_password_chars")]
    pub max_password_chars: usize,
    /// Enforces CSRF checks on cookie-authenticated mutations (`SLABS_CSRF_ENFORCE`, default `true`).
    pub csrf_enforce: bool,
    /// HTTP request latency threshold in milliseconds for slow-request incident capture (`SLABS_SLOW_REQUEST_MS`, default `500`).
    pub slow_request_ms: u64,
    /// Background job execution latency threshold in milliseconds for slow-job incident capture (`SLABS_SLOW_JOB_MS`, default `5_000`).
    pub slow_job_ms: u64,
    /// Optional Git commit SHA of the running build attached to runtime incidents (`SLABS_GIT_SHA`).
    pub git_sha: Option<String>,
    /// Optional webhook URL notified when a runtime incident is opened, re-opened, or resolved (`SLABS_INCIDENT_WEBHOOK_URL`).
    #[serde(default, skip_serializing)]
    pub incident_webhook_url: Option<String>,
    /// Optional HMAC-SHA256 signing secret for Incident Protocol v1 webhooks (`SLABS_INCIDENT_WEBHOOK_SECRET`).
    #[serde(default, skip_serializing)]
    pub incident_webhook_secret: Option<String>,
    /// Optional recipient email addresses notified on `incident.opened` and `incident.reopened` (`SLABS_INCIDENT_NOTIFY_EMAIL`).
    #[serde(default, skip_serializing)]
    pub incident_notify_emails: Vec<String>,
    /// Days of inactivity before active runtime incidents are auto-resolved and stale resolved `bug_report` blobs are cleaned up (`SLABS_INCIDENT_STALE_DAYS`, default `30`; `0` disables both).
    pub incident_stale_days: u64,
    /// Graceful shutdown connection drain timeout in seconds before forcing exit (`SLABS_SHUTDOWN_TIMEOUT_SECS`, default `15`).
    pub shutdown_timeout_secs: u64,
    /// Default color scheme for server-rendered HTML pages (`SLABS_THEME`, default [`Theme::System`]).
    pub default_theme: Theme,
    /// Invalid `SLABS_ENV` value captured during [`AppConfig::from_env`] so [`AppConfig::validate`] fails closed.
    #[serde(default, skip_serializing)]
    pub invalid_env_value: Option<String>,
    /// Unrecognized `SLABS_*` environment variable names detected when loading [`AppConfig::from_env`].
    #[serde(default, skip_serializing)]
    pub unknown_env_vars: Vec<String>,
}

impl fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redacted_db_url = redact_database_url(&self.database_url);
        let redacted_metrics_token = self.metrics_token.as_ref().map(|_| "[REDACTED]");
        let redacted_incident_webhook_url =
            self.incident_webhook_url.as_ref().map(|_| "[CONFIGURED]");
        let redacted_incident_webhook_secret =
            self.incident_webhook_secret.as_ref().map(|_| "[REDACTED]");
        let redacted_incident_notify_emails = if self.incident_notify_emails.is_empty() {
            "[]".to_string()
        } else {
            format!("[CONFIGURED ({})]", self.incident_notify_emails.len())
        };
        let redacted_previous_keys = if self.previous_secret_keys.is_empty() {
            "[]".to_string()
        } else {
            format!("[REDACTED ({})]", self.previous_secret_keys.len())
        };
        f.debug_struct("AppConfig")
            .field("env", &self.env)
            .field("app_name", &self.app_name)
            .field("bind_addr", &self.bind_addr)
            .field("public_url", &self.public_url)
            .field("database_url", &redacted_db_url)
            .field("secret_key", &"[REDACTED]")
            .field("previous_secret_keys", &redacted_previous_keys)
            .field("storage_dir", &self.storage_dir)
            .field("assets_dir", &self.assets_dir)
            .field("public_dir", &self.public_dir)
            .field("job_poll_interval_ms", &self.job_poll_interval_ms)
            .field("job_concurrency", &self.job_concurrency)
            .field("job_queue_workers", &self.job_queue_workers)
            .field("job_retention_days", &self.job_retention_days)
            .field("audit_retention_days", &self.audit_retention_days)
            .field(
                "mail_outbox_retention_days",
                &self.mail_outbox_retention_days,
            )
            .field(
                "webhook_delivery_retention_days",
                &self.webhook_delivery_retention_days,
            )
            .field("mail_max_per_hour", &self.mail_max_per_hour)
            .field("mail_max_per_day", &self.mail_max_per_day)
            .field("mail_max_per_scope_day", &self.mail_max_per_scope_day)
            .field("cookie_secure", &self.cookie_secure)
            .field("webhooks_live", &self.webhooks_live)
            .field("webhooks_allow_local", &self.webhooks_allow_local)
            .field(
                "webhook_disable_after_failures",
                &self.webhook_disable_after_failures,
            )
            .field("cors_origins", &self.cors_origins)
            .field("trust_proxy", &self.trust_proxy)
            .field("trusted_proxy_header", &self.trusted_proxy_header)
            .field("metrics_token", &redacted_metrics_token)
            .field("max_body_bytes", &self.max_body_bytes)
            .field("max_blob_bytes", &self.max_blob_bytes)
            .field("max_password_chars", &self.max_password_chars)
            .field("csrf_enforce", &self.csrf_enforce)
            .field("slow_request_ms", &self.slow_request_ms)
            .field("slow_job_ms", &self.slow_job_ms)
            .field("git_sha", &self.git_sha)
            .field("incident_webhook_url", &redacted_incident_webhook_url)
            .field("incident_webhook_secret", &redacted_incident_webhook_secret)
            .field("incident_notify_emails", &redacted_incident_notify_emails)
            .field("incident_stale_days", &self.incident_stale_days)
            .field("shutdown_timeout_secs", &self.shutdown_timeout_secs)
            .field("default_theme", &self.default_theme)
            .field("invalid_env_value", &self.invalid_env_value)
            .field("unknown_env_vars", &self.unknown_env_vars)
            .finish()
    }
}

impl AppConfig {
    /// Legacy development fallback secret rejected by [`AppConfig::validate`] in staging and production.
    pub const DEV_SECRET_FALLBACK_SENTINEL: &str =
        "dev-only-change-me-in-production-slabs-secret-key";

    /// Every recognized `SLABS_*` environment variable read across Slabs crates and CLI.
    pub const KNOWN_SLABS_ENV_VARS: &'static [&'static str] = &[
        "SLABS_ASSETS_DIR",
        "SLABS_AUDIT_RETENTION_DAYS",
        "SLABS_BIND",
        "SLABS_COOKIE_SECURE",
        "SLABS_CORS_ORIGINS",
        "SLABS_CSRF_ENFORCE",
        "SLABS_ENV",
        "SLABS_EPHEMERAL_DB",
        "SLABS_EPHEMERAL_SEEDED",
        "SLABS_EPHEMERAL_URL",
        "SLABS_GIT_SHA",
        "SLABS_INCIDENT_NOTIFY_EMAIL",
        "SLABS_INCIDENT_STALE_DAYS",
        "SLABS_INCIDENT_WEBHOOK_SECRET",
        "SLABS_INCIDENT_WEBHOOK_URL",
        "SLABS_JOB_CONCURRENCY",
        "SLABS_JOB_POLL_MS",
        "SLABS_JOB_QUEUE_WORKERS",
        "SLABS_JOB_RETENTION_DAYS",
        "SLABS_LOG_FORMAT",
        "SLABS_MAIL_FROM",
        "SLABS_MAIL_MAX_PER_DAY",
        "SLABS_MAIL_MAX_PER_HOUR",
        "SLABS_MAIL_MAX_PER_SCOPE_DAY",
        "SLABS_MAIL_OUTBOX_RETENTION_DAYS",
        "SLABS_MAX_BLOB_BYTES",
        "SLABS_MAX_BODY_BYTES",
        "SLABS_MAX_PASSWORD_CHARS",
        "SLABS_METRICS_TOKEN",
        "SLABS_PREVIOUS_SECRET_KEYS",
        "SLABS_PUBLIC_DIR",
        "SLABS_PUBLIC_URL",
        "SLABS_RESEND_API_KEY",
        "SLABS_RESEND_URL",
        "SLABS_RUN_JOB",
        "SLABS_RUN_JOB_PAYLOAD",
        "SLABS_S3_ACCESS_KEY_ID",
        "SLABS_S3_BUCKET",
        "SLABS_S3_ENDPOINT",
        "SLABS_S3_REGION",
        "SLABS_S3_SECRET_ACCESS_KEY",
        "SLABS_SECRET_KEY",
        "SLABS_SHUTDOWN_TIMEOUT_SECS",
        "SLABS_SLOW_JOB_MS",
        "SLABS_SLOW_REQUEST_MS",
        "SLABS_SMTP_URL",
        "SLABS_STORAGE_DIR",
        "SLABS_THEME",
        "SLABS_TRUSTED_PROXY_HEADER",
        "SLABS_TRUST_PROXY",
        "SLABS_URL",
        "SLABS_WEBHOOKS_ALLOW_LOCAL",
        "SLABS_WEBHOOKS_LIVE",
        "SLABS_WEBHOOK_DELIVERY_RETENTION_DAYS",
        "SLABS_WEBHOOK_DISABLE_AFTER_FAILURES",
    ];

    /// Return sorted unrecognized `SLABS_*` variable names from an arbitrary key iterator.
    #[must_use]
    pub fn unknown_slabs_env_vars_from<I, S>(keys: I) -> Vec<String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut unknown: Vec<String> = keys
            .into_iter()
            .filter_map(|k| {
                let name = k.as_ref();
                if name.starts_with("SLABS_") && !Self::KNOWN_SLABS_ENV_VARS.contains(&name) {
                    Some(name.to_owned())
                } else {
                    None
                }
            })
            .collect();
        unknown.sort();
        unknown.dedup();
        unknown
    }

    /// Return sorted unrecognized `SLABS_*` variable names currently present in the process environment.
    #[must_use]
    pub fn unknown_slabs_env_vars() -> Vec<String> {
        Self::unknown_slabs_env_vars_from(std::env::vars().map(|(k, _)| k))
    }

    /// Loads configuration from `SLABS_*`, `PORT`, and `DATABASE_URL` environment variables.
    ///
    /// Falls back to local development defaults derived from `app_name` when variables are unset.
    /// When `SLABS_BIND` is unset and `PORT` is set, binds to `0.0.0.0:<PORT>` in staging/production
    /// or `127.0.0.1:<PORT>` in development/test. When `SLABS_GIT_SHA` is unset, falls back to
    /// platform commit variables (`RENDER_GIT_COMMIT`, `RAILWAY_GIT_COMMIT_SHA`, `FLY_IMAGE_REF`).
    /// When `SLABS_SECRET_KEY` is unset in development or test, generates a random ephemeral
    /// 32-byte hex key and logs a warning; in staging or production it leaves `secret_key` empty
    /// so [`AppConfig::validate`] fails closed.
    #[must_use]
    pub fn from_env(app_name: impl Into<String>) -> Self {
        let app_name = app_name.into();
        let (env, invalid_env_value) = match std::env::var("SLABS_ENV") {
            Ok(raw) => match AppEnv::parse_env_strict(&raw) {
                Ok(parsed) => (parsed, None),
                Err(_) => (AppEnv::Production, Some(raw)),
            },
            Err(_) => (AppEnv::Development, None),
        };
        let secret_key = match std::env::var("SLABS_SECRET_KEY") {
            Ok(val) if !val.trim().is_empty() => val.trim().to_owned(),
            _ if env.is_dev_or_test() => {
                use rand_core::RngCore as _;
                let mut bytes = [0u8; 32];
                rand_core::OsRng.fill_bytes(&mut bytes);
                tracing::warn!(
                    env = env.as_str(),
                    "SLABS_SECRET_KEY is not set; generated an ephemeral random secret key for this process"
                );
                hex::encode(bytes)
            }
            _ => String::new(),
        };

        let previous_secret_keys = std::env::var("SLABS_PREVIOUS_SECRET_KEYS").map_or_else(
            |_| Vec::new(),
            |raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .collect()
            },
        );

        let cors_origins = std::env::var("SLABS_CORS_ORIGINS").map_or_else(
            |_| Vec::new(),
            |raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .collect()
            },
        );

        let metrics_token = std::env::var("SLABS_METRICS_TOKEN")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());

        let git_sha = resolve_git_sha(
            std::env::var("SLABS_GIT_SHA").ok().as_deref(),
            std::env::var("RENDER_GIT_COMMIT").ok().as_deref(),
            std::env::var("RAILWAY_GIT_COMMIT_SHA").ok().as_deref(),
            std::env::var("FLY_IMAGE_REF").ok().as_deref(),
        );

        let bind_addr = resolve_bind_addr(
            std::env::var("SLABS_BIND").ok().as_deref(),
            std::env::var("PORT").ok().as_deref(),
            env,
        );

        let public_url = std::env::var("SLABS_PUBLIC_URL")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_owned())
            .filter(|s| !s.is_empty());

        let incident_webhook_url = std::env::var("SLABS_INCIDENT_WEBHOOK_URL")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());

        let incident_webhook_secret = std::env::var("SLABS_INCIDENT_WEBHOOK_SECRET")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());

        let incident_notify_emails = std::env::var("SLABS_INCIDENT_NOTIFY_EMAIL")
            .ok()
            .map_or_else(Vec::new, |raw| Self::parse_incident_notify_emails(&raw));

        let unknown_env_vars = Self::unknown_slabs_env_vars();
        if !unknown_env_vars.is_empty() {
            tracing::warn!(
                unknown = ?unknown_env_vars,
                "unrecognized SLABS_* environment variable(s) set; check for typos"
            );
        }

        Self {
            env,
            app_name: app_name.clone(),
            bind_addr,
            public_url,
            database_url: std::env::var("DATABASE_URL")
                .unwrap_or_else(|_| format!("sqlite://{app_name}.db?mode=rwc")),
            secret_key,
            previous_secret_keys,
            storage_dir: std::env::var("SLABS_STORAGE_DIR").map_or_else(
                |_| PathBuf::from(format!("./storage/{app_name}")),
                PathBuf::from,
            ),
            assets_dir: std::env::var("SLABS_ASSETS_DIR").map_or_else(
                |_| {
                    let local = PathBuf::from("./assets");
                    if local.is_dir() {
                        local
                    } else {
                        PathBuf::from(format!("./examples/{app_name}/assets"))
                    }
                },
                PathBuf::from,
            ),
            public_dir: std::env::var("SLABS_PUBLIC_DIR")
                .map_or_else(|_| PathBuf::from("./public"), PathBuf::from),
            job_poll_interval_ms: std::env::var("SLABS_JOB_POLL_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(500),
            job_concurrency: std::env::var("SLABS_JOB_CONCURRENCY")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(4),
            job_queue_workers: std::env::var("SLABS_JOB_QUEUE_WORKERS")
                .map(|raw| parse_job_queue_workers(&raw))
                .unwrap_or_default(),
            job_retention_days: std::env::var("SLABS_JOB_RETENTION_DAYS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(7),
            audit_retention_days: std::env::var("SLABS_AUDIT_RETENTION_DAYS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or_else(default_audit_retention_days),
            mail_outbox_retention_days: std::env::var("SLABS_MAIL_OUTBOX_RETENTION_DAYS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or_else(default_mail_outbox_retention_days),
            webhook_delivery_retention_days: std::env::var("SLABS_WEBHOOK_DELIVERY_RETENTION_DAYS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or_else(default_webhook_delivery_retention_days),
            mail_max_per_hour: std::env::var("SLABS_MAIL_MAX_PER_HOUR")
                .ok()
                .and_then(|v| v.trim().parse::<i64>().ok())
                .filter(|&v| v > 0),
            mail_max_per_day: std::env::var("SLABS_MAIL_MAX_PER_DAY")
                .ok()
                .and_then(|v| v.trim().parse::<i64>().ok())
                .filter(|&v| v > 0),
            mail_max_per_scope_day: std::env::var("SLABS_MAIL_MAX_PER_SCOPE_DAY")
                .ok()
                .and_then(|v| v.trim().parse::<u64>().ok())
                .filter(|&v| v > 0),
            cookie_secure: parse_bool_env("SLABS_COOKIE_SECURE")
                .unwrap_or_else(|| env.is_prod_like()),
            webhooks_live: parse_bool_env("SLABS_WEBHOOKS_LIVE").unwrap_or(false),
            webhooks_allow_local: parse_bool_env("SLABS_WEBHOOKS_ALLOW_LOCAL").unwrap_or(false),
            webhook_disable_after_failures: std::env::var("SLABS_WEBHOOK_DISABLE_AFTER_FAILURES")
                .ok()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or_else(default_webhook_disable_after_failures),
            cors_origins,
            trust_proxy: parse_bool_env("SLABS_TRUST_PROXY").unwrap_or(false),
            trusted_proxy_header: std::env::var("SLABS_TRUSTED_PROXY_HEADER")
                .ok()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .or_else(|| default_trusted_proxy_header(std::env::var("FLY_APP_NAME").ok())),
            metrics_token,
            max_body_bytes: std::env::var("SLABS_MAX_BODY_BYTES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(4 * 1024 * 1024),
            max_blob_bytes: std::env::var("SLABS_MAX_BLOB_BYTES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(10 * 1024 * 1024),
            max_password_chars: std::env::var("SLABS_MAX_PASSWORD_CHARS")
                .ok()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or_else(default_max_password_chars),
            csrf_enforce: parse_bool_env("SLABS_CSRF_ENFORCE").unwrap_or(true),
            slow_request_ms: std::env::var("SLABS_SLOW_REQUEST_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(500),
            slow_job_ms: std::env::var("SLABS_SLOW_JOB_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(5_000),
            git_sha,
            incident_webhook_url,
            incident_webhook_secret,
            incident_notify_emails,
            incident_stale_days: std::env::var("SLABS_INCIDENT_STALE_DAYS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(30),
            shutdown_timeout_secs: std::env::var("SLABS_SHUTDOWN_TIMEOUT_SECS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(15),
            default_theme: std::env::var("SLABS_THEME")
                .map_or(Theme::System, |v| Theme::parse_theme(&v)),
            invalid_env_value,
            unknown_env_vars,
        }
    }

    /// Builds an isolated configuration for parallel tests.
    ///
    /// Uses `env = AppEnv::Test`, `database_url = "sqlite::memory:"`, `bind_addr = "127.0.0.1:0"`,
    /// a 50ms job poll interval, and disables `cookie_secure`, `webhooks_live`, and `webhooks_allow_local`.
    #[must_use]
    pub fn for_test(app_name: impl Into<String>, storage_dir: PathBuf) -> Self {
        let app_name = app_name.into();
        let assets_dir = if PathBuf::from("./assets").is_dir() {
            PathBuf::from("./assets")
        } else {
            PathBuf::from(format!("./examples/{app_name}/assets"))
        };
        Self {
            env: AppEnv::Test,
            app_name,
            bind_addr: "127.0.0.1:0".into(),
            public_url: None,
            database_url: "sqlite::memory:".into(),
            secret_key: "test-only-slabs-secret-key-at-least-32-bytes-long!".into(),
            previous_secret_keys: Vec::new(),
            public_dir: storage_dir.join("public"),
            storage_dir,
            assets_dir,
            job_poll_interval_ms: 50,
            job_concurrency: 2,
            job_queue_workers: BTreeMap::new(),
            job_retention_days: 7,
            audit_retention_days: default_audit_retention_days(),
            mail_outbox_retention_days: default_mail_outbox_retention_days(),
            webhook_delivery_retention_days: default_webhook_delivery_retention_days(),
            mail_max_per_hour: None,
            mail_max_per_day: None,
            mail_max_per_scope_day: None,
            cookie_secure: false,
            webhooks_live: false,
            webhooks_allow_local: false,
            webhook_disable_after_failures: default_webhook_disable_after_failures(),
            cors_origins: Vec::new(),
            trust_proxy: false,
            trusted_proxy_header: None,
            metrics_token: None,
            max_body_bytes: 4 * 1024 * 1024,
            max_blob_bytes: 10 * 1024 * 1024,
            max_password_chars: default_max_password_chars(),
            csrf_enforce: true,
            slow_request_ms: 500,
            slow_job_ms: 5_000,
            git_sha: None,
            incident_webhook_url: None,
            incident_webhook_secret: None,
            incident_notify_emails: Vec::new(),
            incident_stale_days: 30,
            shutdown_timeout_secs: 15,
            default_theme: Theme::System,
            invalid_env_value: None,
            unknown_env_vars: Vec::new(),
        }
    }

    /// Override the HTTP listen address (`bind_addr`) in typed Rust code.
    #[must_use]
    pub fn with_bind_addr(mut self, bind_addr: impl Into<String>) -> Self {
        self.bind_addr = bind_addr.into();
        self
    }

    /// Set the public HTTP(S) origin (`public_url`) used to build absolute links in emails and callbacks.
    ///
    /// Trailing slashes are stripped; passing an empty or whitespace-only string clears `public_url`.
    #[must_use]
    pub fn with_public_url(mut self, public_url: impl Into<String>) -> Self {
        let trimmed = public_url.into().trim().trim_end_matches('/').to_owned();
        self.public_url = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
        self
    }

    /// Override whether cookies carry the `Secure` attribute and `__Host-` prefix.
    #[must_use]
    pub fn with_cookie_secure(mut self, cookie_secure: bool) -> Self {
        self.cookie_secure = cookie_secure;
        self
    }

    /// Override Fetch Metadata and `Origin` CSRF enforcement on cookie mutations.
    #[must_use]
    pub fn with_csrf_enforce(mut self, csrf_enforce: bool) -> Self {
        self.csrf_enforce = csrf_enforce;
        self
    }

    /// Override whether reverse-proxy IP forwarding headers are trusted.
    #[must_use]
    pub fn with_trust_proxy(mut self, trust_proxy: bool) -> Self {
        self.trust_proxy = trust_proxy;
        self
    }

    /// Pin a single reverse-proxy header name (e.g. `"fly-client-ip"` or `"cf-connecting-ip"`)
    /// used for client IP extraction when `trust_proxy` is enabled.
    ///
    /// Passing an empty or whitespace-only string clears the pinned header.
    #[must_use]
    pub fn with_trusted_proxy_header(mut self, header: impl Into<String>) -> Self {
        let normalized = header.into().trim().to_ascii_lowercase();
        self.trusted_proxy_header = if normalized.is_empty() {
            None
        } else {
            Some(normalized)
        };
        self
    }

    /// Override the optional global hourly cap on outbound emails (`SLABS_MAIL_MAX_PER_HOUR`).
    #[must_use]
    pub fn with_mail_max_per_hour(mut self, limit: Option<i64>) -> Self {
        self.mail_max_per_hour = limit.filter(|&v| v > 0);
        self
    }

    /// Override the optional global daily (24-hour) cap on outbound emails (`SLABS_MAIL_MAX_PER_DAY`).
    #[must_use]
    pub fn with_mail_max_per_day(mut self, limit: Option<i64>) -> Self {
        self.mail_max_per_day = limit.filter(|&v| v > 0);
        self
    }

    /// Override the optional per-scope daily (24-hour) cap on non-auth emails (`SLABS_MAIL_MAX_PER_SCOPE_DAY`).
    #[must_use]
    pub fn with_mail_max_per_scope_day(mut self, limit: Option<u64>) -> Self {
        self.mail_max_per_scope_day = limit.filter(|&v| v > 0);
        self
    }

    /// Set the explicit cross-origin CORS allowlist in typed Rust code.
    #[must_use]
    pub fn with_cors_origins(mut self, cors_origins: Vec<String>) -> Self {
        self.cors_origins = cors_origins;
        self
    }

    /// Override the default HTTP request body size limit in bytes.
    #[must_use]
    pub fn with_max_body_bytes(mut self, max_body_bytes: usize) -> Self {
        self.max_body_bytes = max_body_bytes;
        self
    }

    /// Override the maximum blob upload size in bytes.
    #[must_use]
    pub fn with_max_blob_bytes(mut self, max_blob_bytes: usize) -> Self {
        self.max_blob_bytes = max_blob_bytes;
        self
    }

    /// Override the maximum password length in Unicode scalar characters accepted when hashing a
    /// new password (`SLABS_MAX_PASSWORD_CHARS`, default [`DEFAULT_MAX_PASSWORD_CHARS`] = `128`;
    /// valid range `1..=MAX_PASSWORD_BYTES`).
    #[must_use]
    pub const fn with_max_password_chars(mut self, max_password_chars: usize) -> Self {
        self.max_password_chars = max_password_chars;
        self
    }

    /// Override the maximum number of concurrent background job tasks (clamped to `>= 1`).
    #[must_use]
    pub fn with_job_concurrency(mut self, job_concurrency: usize) -> Self {
        self.job_concurrency = job_concurrency.max(1);
        self
    }

    /// Give `queue` its own `workers` background workers (`0` removes the dedicated pool).
    #[must_use]
    pub fn with_job_queue_workers(mut self, queue: impl Into<String>, workers: usize) -> Self {
        let queue = queue.into();
        if workers == 0 {
            self.job_queue_workers.remove(&queue);
        } else {
            self.job_queue_workers.insert(queue, workers);
        }
        self
    }

    /// Override the background job polling interval in milliseconds (clamped to `>= 50`).
    #[must_use]
    pub fn with_job_poll_interval_ms(mut self, job_poll_interval_ms: u64) -> Self {
        self.job_poll_interval_ms = job_poll_interval_ms.max(50);
        self
    }

    /// Override how many days completed jobs are retained before automatic housekeeping prunes them (`0` disables pruning).
    #[must_use]
    pub fn with_job_retention_days(mut self, job_retention_days: u64) -> Self {
        self.job_retention_days = job_retention_days;
        self
    }

    /// Override how many days audit log rows are retained before automatic housekeeping prunes them (`0` disables pruning).
    #[must_use]
    pub fn with_audit_retention_days(mut self, audit_retention_days: u64) -> Self {
        self.audit_retention_days = audit_retention_days;
        self
    }

    /// Override how many days `slabs_mail_outbox` rows are retained before automatic housekeeping prunes them (`0` disables pruning).
    #[must_use]
    pub fn with_mail_outbox_retention_days(mut self, mail_outbox_retention_days: u64) -> Self {
        self.mail_outbox_retention_days = mail_outbox_retention_days;
        self
    }

    /// Override how many days `slabs_webhook_deliveries` rows are retained before automatic housekeeping prunes them (`0` disables pruning).
    #[must_use]
    pub fn with_webhook_delivery_retention_days(
        mut self,
        webhook_delivery_retention_days: u64,
    ) -> Self {
        self.webhook_delivery_retention_days = webhook_delivery_retention_days;
        self
    }

    /// Override the HTTP slow-request incident latency threshold in milliseconds.
    #[must_use]
    pub fn with_slow_request_ms(mut self, slow_request_ms: u64) -> Self {
        self.slow_request_ms = slow_request_ms;
        self
    }

    /// Override the background job slow-job incident latency threshold in milliseconds.
    #[must_use]
    pub fn with_slow_job_ms(mut self, slow_job_ms: u64) -> Self {
        self.slow_job_ms = slow_job_ms;
        self
    }

    /// Parse, validate, lowercase, and deduplicate a comma- or semicolon-separated list of
    /// incident notification email addresses (`SLABS_INCIDENT_NOTIFY_EMAIL`).
    ///
    /// Invalid entries are logged via `tracing::warn!` and skipped.
    #[must_use]
    pub fn parse_incident_notify_emails(raw: &str) -> Vec<String> {
        let mut recipients = Vec::new();
        for part in raw.split([',', ';']) {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !is_valid_email_address(trimmed) {
                tracing::warn!(
                    entry = ?trimmed,
                    "skipping invalid email address in SLABS_INCIDENT_NOTIFY_EMAIL"
                );
                continue;
            }
            let normalized = trimmed.to_ascii_lowercase();
            if !recipients.contains(&normalized) {
                recipients.push(normalized);
            }
        }
        recipients
    }

    /// Set incident notification recipient email address(es) from a single address or a comma-/semicolon-separated list.
    ///
    /// Addresses are validated, lowercased, and deduplicated; invalid entries are logged and skipped.
    #[must_use]
    pub fn with_incident_notify_email(mut self, raw: impl AsRef<str>) -> Self {
        self.incident_notify_emails = Self::parse_incident_notify_emails(raw.as_ref());
        self
    }

    /// Set incident notification recipient email addresses from an iterator.
    ///
    /// Each entry is validated, lowercased, and deduplicated; invalid entries are logged and skipped.
    #[must_use]
    pub fn with_incident_notify_emails<I, S>(mut self, emails: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut recipients = Vec::new();
        for entry in emails {
            for parsed in Self::parse_incident_notify_emails(entry.as_ref()) {
                if !recipients.contains(&parsed) {
                    recipients.push(parsed);
                }
            }
        }
        self.incident_notify_emails = recipients;
        self
    }

    /// Override how many days inactive incidents stay open before automatic housekeeping closes them (`0` disables auto-closing and stale `bug_report` blob cleanup).
    #[must_use]
    pub fn with_incident_stale_days(mut self, incident_stale_days: u64) -> Self {
        self.incident_stale_days = incident_stale_days;
        self
    }

    /// Override the graceful shutdown connection drain timeout in seconds (`SLABS_SHUTDOWN_TIMEOUT_SECS`).
    #[must_use]
    pub fn with_shutdown_timeout_secs(mut self, shutdown_timeout_secs: u64) -> Self {
        self.shutdown_timeout_secs = shutdown_timeout_secs;
        self
    }

    /// Override the default HTML [`Theme`] (`Theme::System`, `Theme::Light`, or `Theme::Dark`).
    #[must_use]
    pub const fn with_theme(mut self, default_theme: Theme) -> Self {
        self.default_theme = default_theme;
        self
    }

    /// Enable or disable live HTTP delivery for outbound webhooks.
    #[must_use]
    pub fn with_webhooks_live(mut self, webhooks_live: bool) -> Self {
        self.webhooks_live = webhooks_live;
        self
    }

    /// Allow or disallow outbound webhooks targeting loopback and private addresses.
    #[must_use]
    pub fn with_webhooks_allow_local(mut self, webhooks_allow_local: bool) -> Self {
        self.webhooks_allow_local = webhooks_allow_local;
        self
    }

    /// Set how many consecutive failed delivery attempts disable an outbound webhook (`0` never
    /// disables).
    #[must_use]
    pub const fn with_webhook_disable_after_failures(mut self, attempts: u32) -> Self {
        self.webhook_disable_after_failures = attempts;
        self
    }

    /// Override the directory of replacement static error pages (`public/{status}.html`).
    #[must_use]
    pub fn with_public_dir(mut self, public_dir: impl Into<PathBuf>) -> Self {
        self.public_dir = public_dir.into();
        self
    }

    /// Validates configuration invariants, failing closed in staging and production environments.
    ///
    /// Rejects missing, short (`< 32` bytes), or sentinel `SLABS_SECRET_KEY` values (as well as
    /// short or sentinel entries in `SLABS_PREVIOUS_SECRET_KEYS`) when `self.env.is_prod_like()` is `true`.
    pub fn validate(&self) -> SlabResult<()> {
        if let Some(ref invalid) = self.invalid_env_value {
            return Err(SlabError::internal(format!(
                "invalid SLABS_ENV value `{invalid}`: expected one of development, test, staging, production"
            )));
        }
        if let Some(ref raw_public_url) = self.public_url {
            let trimmed = raw_public_url.trim().trim_end_matches('/');
            let rest = trimmed
                .strip_prefix("https://")
                .or_else(|| trimmed.strip_prefix("http://"));
            let valid = rest.is_some_and(|after_scheme| {
                !after_scheme.is_empty()
                    && !after_scheme
                        .chars()
                        .any(|c| c.is_whitespace() || c.is_control())
            });
            if !valid {
                return Err(SlabError::internal(format!(
                    "invalid SLABS_PUBLIC_URL value `{raw_public_url}`: must start with http:// or https:// with a non-empty host"
                )));
            }
        }
        for addr in &self.incident_notify_emails {
            if !is_valid_email_address(addr) {
                return Err(SlabError::internal(format!(
                    "invalid SLABS_INCIDENT_NOTIFY_EMAIL address `{addr}`"
                )));
            }
        }
        if self.max_password_chars == 0 || self.max_password_chars > MAX_PASSWORD_BYTES {
            return Err(SlabError::internal(format!(
                "invalid SLABS_MAX_PASSWORD_CHARS value `{}`: must be between 1 and {MAX_PASSWORD_BYTES}",
                self.max_password_chars
            )));
        }
        if self.env.is_prod_like() {
            let trimmed = self.secret_key.trim();
            if trimmed.len() < 32 || trimmed == Self::DEV_SECRET_FALLBACK_SENTINEL {
                return Err(SlabError::internal(format!(
                    "invalid SLABS_SECRET_KEY for {} environment: set SLABS_SECRET_KEY to a unique secret of at least 32 bytes",
                    self.env.as_str()
                )));
            }
            for prev in &self.previous_secret_keys {
                let prev_trimmed = prev.trim();
                if prev_trimmed.len() < 32 || prev_trimmed == Self::DEV_SECRET_FALLBACK_SENTINEL {
                    return Err(SlabError::internal(format!(
                        "invalid SLABS_PREVIOUS_SECRET_KEYS entry for {} environment: each previous key must be a unique secret of at least 32 bytes",
                        self.env.as_str()
                    )));
                }
            }
            if !self.unknown_env_vars.is_empty() {
                return Err(SlabError::internal(format!(
                    "unknown SLABS_* environment variable(s) in {} environment: {} (check for typos)",
                    self.env.as_str(),
                    self.unknown_env_vars.join(", ")
                )));
            }
        }
        Ok(())
    }
}

/// Machine-readable HTTP route metadata emitted by `/_slabs/manifest` and `slabs manifest`.
///
/// Agents read this list to inspect every registered endpoint in a single call.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteMeta {
    /// Unique identifier for the slab route (for example `rooms::create_room`).
    pub name: String,
    /// HTTP verb accepted by the route (for example `GET` or `POST`).
    pub method: String,
    /// URL path pattern registered with the router (for example `/api/rooms/{room_id}`).
    pub path: String,
    /// Short description of what the slab does.
    pub summary: String,
    /// Feature group owning this slab, derived from `slabs/<feature>/`.
    pub feature: String,
    /// Optional JSON Schema describing the expected request body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_schema: Option<serde_json::Value>,
    /// Optional JSON Schema describing the JSON response body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<serde_json::Value>,
    /// When `true`, the slab explicitly declares itself public (unauthenticated) via `SlabDef::public()`.
    #[serde(default)]
    pub public: bool,
}

/// Machine-readable metadata describing a registered background job.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobMeta {
    /// Unique job identifier used when enqueueing work.
    pub name: String,
    /// Queue name this job is routed to.
    pub queue: String,
    /// Maximum number of execution attempts before the worker marks the job failed.
    pub max_attempts: i64,
    /// Short description of what the job performs.
    pub summary: String,
}

/// Complete JSON manifest of an application's discovered HTTP routes and background jobs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppManifest {
    /// Name of the application producing this manifest.
    pub app_name: String,
    /// All HTTP slab routes registered in the application.
    pub routes: Vec<RouteMeta>,
    /// All background jobs registered in the application.
    pub jobs: Vec<JobMeta>,
}

impl AppManifest {
    /// Exports this application manifest as an `OpenAPI` `3.1.0` JSON document.
    ///
    /// Extracts `{param}` and `{*wildcard}` path segments into `OpenAPI` path parameters,
    /// attaches `requestBody` (`application/json`) when `input_schema` is present, and
    /// attaches `responses["200"]` (`application/json`) when `output_schema` is present.
    #[must_use]
    pub fn to_openapi_3_1(&self) -> serde_json::Value {
        let mut paths = serde_json::Map::new();

        for route in &self.routes {
            let mut parameters = Vec::new();
            let mut normalized_segments = Vec::new();

            for segment in route.path.split('/') {
                if let Some(inner) = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                    let param_name = inner.strip_prefix('*').unwrap_or(inner);
                    if !param_name.is_empty() {
                        parameters.push(json!({
                            "name": param_name,
                            "in": "path",
                            "required": true,
                            "schema": { "type": "string" },
                        }));
                        normalized_segments.push(format!("{{{param_name}}}"));
                        continue;
                    }
                }
                normalized_segments.push(segment.to_string());
            }

            let openapi_path = normalized_segments.join("/");
            let method_key = route.method.to_ascii_lowercase();

            let mut operation = serde_json::Map::new();
            operation.insert("operationId".into(), json!(route.name));
            operation.insert("summary".into(), json!(route.summary));
            if !route.feature.is_empty() {
                operation.insert("tags".into(), json!([route.feature]));
            }
            if !parameters.is_empty() {
                operation.insert("parameters".into(), serde_json::Value::Array(parameters));
            }
            if let Some(input_schema) = &route.input_schema {
                operation.insert(
                    "requestBody".into(),
                    json!({
                        "required": true,
                        "content": {
                            "application/json": {
                                "schema": input_schema,
                            }
                        }
                    }),
                );
            }

            let ok_response = if let Some(output_schema) = &route.output_schema {
                json!({
                    "description": "Success",
                    "content": {
                        "application/json": {
                            "schema": output_schema,
                        }
                    }
                })
            } else {
                json!({
                    "description": "Success",
                })
            };
            operation.insert("responses".into(), json!({ "200": ok_response }));

            let path_item = paths
                .entry(openapi_path)
                .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
            if let Some(path_obj) = path_item.as_object_mut() {
                path_obj.insert(method_key, serde_json::Value::Object(operation));
            }
        }

        json!({
            "openapi": "3.1.0",
            "info": {
                "title": self.app_name,
                "version": "0.1.0",
            },
            "paths": serde_json::Value::Object(paths),
        })
    }
}

/// URL slug generation helpers.
pub mod slug {
    /// Convert arbitrary text into a lowercase, hyphen-separated URL slug.
    ///
    /// Keeps ASCII alphanumeric characters, collapses separator runs into a single `-`,
    /// trims leading and trailing hyphens, and returns `"-"` if no alphanumeric characters remain.
    #[must_use]
    pub fn slugify(input: &str) -> String {
        let mut out = String::with_capacity(input.len());
        let mut prev_hyphen = true;
        for ch in input.chars() {
            if ch.is_ascii_alphanumeric() {
                out.push(ch.to_ascii_lowercase());
                prev_hyphen = false;
            } else if !prev_hyphen {
                out.push('-');
                prev_hyphen = true;
            }
        }
        while out.ends_with('-') {
            out.pop();
        }
        if out.is_empty() {
            "-".to_string()
        } else {
            out
        }
    }
}

/// Fractional list positioning helpers for O(1) single-row reordering.
pub mod position {
    /// Compute a fractional `f64` sort score between two optional neighbor positions.
    ///
    /// - `(None, None)` returns `1.0` (first item in an empty list).
    /// - `(Some(prev), None)` returns `prev + 1.0` (append after `prev`).
    /// - `(None, Some(next))` returns `next / 2.0` (prepend before `next`, or `next - 1.0` when `next <= 0.0`).
    /// - `(Some(prev), Some(next))` returns `(prev + next) / 2.0` (insert between `prev` and `next`).
    #[must_use]
    pub fn between(prev: Option<f64>, next: Option<f64>) -> f64 {
        match (prev, next) {
            (None, None) => 1.0,
            (Some(p), None) => p + 1.0,
            (None, Some(n)) => {
                if n > 0.0 {
                    n / 2.0
                } else {
                    n - 1.0
                }
            }
            (Some(p), Some(n)) => f64::midpoint(p, n),
        }
    }
}

/// Compute a lowercase SHA-256 hex digest over length-prefixed string parts.
///
/// Each part is hashed with its 64-bit little-endian byte length prefix followed by its UTF-8
/// bytes, preventing delimiter-collision attacks even when parts contain NUL bytes.
/// Use this for content fingerprints, optimistic concurrency checks (`If-Match`), and cache keys.
#[must_use]
pub fn fingerprint(parts: &[&str]) -> String {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    hex::encode(hasher.finalize())
}

/// Segment-aware secret redaction for URIs, JSON payloads, and log/error strings across all environments.
///
/// Scrubs credentials and tokens (`password`, `secret`, `token`, `api_key`, `authorization`,
/// `cookie`, `Bearer ...`, `slb_...`, sensitive query parameters) while avoiding false positives
/// on non-secret debugging fields such as `status_code`, `error_code`, `author_id`, `cache_key`,
/// `country_code`, and `token_count`.
pub mod redact {
    use serde_json::{Map, Value};
    use std::borrow::Cow;

    /// Placeholder inserted in place of redacted secret values.
    pub const FILTERED: &str = "[FILTERED]";

    const EXACT_SENSITIVE_KEYS: &[&str] = &[
        "auth", "code", "cvc", "cvv", "jwt", "key", "otp", "pass", "pin", "pwd", "sig", "ssn",
    ];

    const SAFE_TOKEN_KEYS: &[&str] = &[
        "token_count",
        "tokens_count",
        "tokens_used",
        "max_tokens",
        "input_tokens",
        "output_tokens",
        "prompt_tokens",
        "completion_tokens",
        "total_tokens",
    ];

    const SENSITIVE_SEGMENTS: &[&str] = &[
        "password",
        "passwd",
        "passphrase",
        "secret",
        "authorization",
        "cookie",
        "cookies",
        "credential",
        "credentials",
        "signature",
        "apikey",
        "privatekey",
        "accesskey",
        "signingkey",
        "clientsecret",
    ];

    const SENSITIVE_KEY_PAIRS: &[(&str, &str)] = &[
        ("api", "key"),
        ("access", "key"),
        ("private", "key"),
        ("signing", "key"),
        ("secret", "key"),
        ("encryption", "key"),
        ("master", "key"),
        ("client", "secret"),
        ("session", "id"),
        ("session", "token"),
        ("session", "cookie"),
        ("session", "key"),
        ("slabs", "session"),
        ("set", "cookie"),
        ("reset", "code"),
        ("verify", "code"),
        ("verification", "code"),
        ("magic", "code"),
        ("auth", "code"),
        ("otp", "code"),
    ];

    /// Returns `true` when `key` identifies a credential or secret parameter.
    ///
    /// Uses segment-aware matching so debugging fields such as `status_code`, `error_code`,
    /// `author_id`, `cache_key`, `country_code`, and `token_count` return `false`.
    #[must_use]
    pub fn is_sensitive_key(key: &str) -> bool {
        let lower = key.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return false;
        }
        let normalized = lower.replace('-', "_");
        if SAFE_TOKEN_KEYS.contains(&normalized.as_str()) {
            return false;
        }
        if EXACT_SENSITIVE_KEYS.contains(&normalized.as_str()) {
            return true;
        }

        let segments: Vec<&str> = lower
            .split(['_', '-', '.', '[', ']'])
            .filter(|s| !s.is_empty())
            .collect();
        if segments.is_empty() {
            return false;
        }
        if segments.len() == 1 && EXACT_SENSITIVE_KEYS.contains(&segments[0]) {
            return true;
        }

        for &seg in &segments {
            if SENSITIVE_SEGMENTS.contains(&seg) {
                return true;
            }
            if seg == "token" {
                return true;
            }
        }

        for pair in segments.windows(2) {
            if SENSITIVE_KEY_PAIRS.contains(&(pair[0], pair[1])) {
                return true;
            }
        }

        false
    }

    /// Redacts sensitive query parameter values in a URI string while preserving the path and
    /// non-sensitive query parameters.
    ///
    /// Zero-allocation fast path when `uri` has no query string or contains no sensitive keys.
    #[must_use]
    pub fn redact_uri_str(uri: &str) -> Cow<'_, str> {
        let Some((path, rest)) = uri.split_once('?') else {
            return Cow::Borrowed(uri);
        };
        let (query, fragment) = match rest.split_once('#') {
            Some((q, f)) => (q, Some(f)),
            None => (rest, None),
        };
        if query.is_empty() {
            return Cow::Borrowed(uri);
        }

        let has_sensitive = query.split('&').any(|pair| {
            let key = pair.split_once('=').map_or(pair, |(k, _)| k);
            is_sensitive_key(key)
        });
        if !has_sensitive {
            return Cow::Borrowed(uri);
        }

        let mut out = String::with_capacity(uri.len());
        out.push_str(path);
        out.push('?');
        for (idx, pair) in query.split('&').enumerate() {
            if idx > 0 {
                out.push('&');
            }
            match pair.split_once('=') {
                Some((k, _)) if is_sensitive_key(k) => {
                    out.push_str(k);
                    out.push('=');
                    out.push_str(FILTERED);
                }
                _ => out.push_str(pair),
            }
        }
        if let Some(f) = fragment {
            out.push('#');
            out.push_str(f);
        }
        Cow::Owned(out)
    }

    /// Recursively redacts sensitive keys and inline credentials inside a JSON value.
    #[must_use]
    pub fn redact_json(value: &Value) -> Value {
        match value {
            Value::Object(map) => {
                let mut out = Map::with_capacity(map.len());
                for (k, v) in map {
                    if is_sensitive_key(k) {
                        out.insert(k.clone(), Value::String(FILTERED.to_owned()));
                    } else {
                        out.insert(k.clone(), redact_json(v));
                    }
                }
                Value::Object(out)
            }
            Value::Array(items) => Value::Array(items.iter().map(redact_json).collect()),
            Value::String(s) => Value::String(redact_text(s)),
            other => other.clone(),
        }
    }

    /// Redacts inline credentials (`Bearer ...`, `Basic ...`, `slb_...`, `sk_live_...`, `sk_test_...`,
    /// `ghp_...`, `github_pat_...`) and sensitive URL query parameters inside free-form text.
    #[must_use]
    pub fn redact_text(input: &str) -> String {
        let mut out = String::with_capacity(input.len());
        let bytes = input.as_bytes();
        let len = bytes.len();
        let mut i = 0usize;

        while i < len {
            // 1. `Bearer <token>` or `Basic <token>` (case-insensitive)
            if let Some((prefix_len, next_i)) = match_auth_scheme(input, i) {
                out.push_str(&input[i..i + prefix_len]);
                out.push_str(FILTERED);
                i = next_i;
                continue;
            }

            // 2. High-entropy secret prefixes (`slb_`, `sk_live_`, `sk_test_`, `ghp_`, `github_pat_`)
            if let Some((prefix_len, next_i)) = match_prefixed_secret(input, i) {
                out.push_str(&input[i..i + prefix_len]);
                out.push_str(FILTERED);
                i = next_i;
                continue;
            }

            // 3. Inline URL with credentials (`scheme://user:pass@host`) or query string
            if let Some((redacted, next_i)) = match_url_with_secrets(input, i) {
                out.push_str(&redacted);
                i = next_i;
                continue;
            }

            if let Some(ch) = input[i..].chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            } else {
                break;
            }
        }

        out
    }

    fn is_word_boundary_before(bytes: &[u8], i: usize) -> bool {
        i == 0 || !bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_'
    }

    fn is_token_char(b: u8) -> bool {
        b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'=' | b'~')
    }

    fn match_auth_scheme(input: &str, i: usize) -> Option<(usize, usize)> {
        let bytes = input.as_bytes();
        if !is_word_boundary_before(bytes, i) {
            return None;
        }
        let scheme_len = if bytes
            .get(i..i + 7)
            .is_some_and(|s| s.eq_ignore_ascii_case(b"bearer "))
        {
            7
        } else if bytes
            .get(i..i + 6)
            .is_some_and(|s| s.eq_ignore_ascii_case(b"basic "))
        {
            6
        } else {
            return None;
        };
        let mut j = i + scheme_len;
        while j < bytes.len() && bytes[j] == b' ' {
            j += 1;
        }
        let tok_start = j;
        while j < bytes.len() && is_token_char(bytes[j]) {
            j += 1;
        }
        if j - tok_start >= 6 {
            Some((tok_start - i, j))
        } else {
            None
        }
    }

    fn match_prefixed_secret(input: &str, i: usize) -> Option<(usize, usize)> {
        const PREFIXES: &[&str] = &[
            "slb_",
            "whsec_",
            "sk_live_", // slabs:allow-secret: redaction prefix only, not a credential
            "sk_test_",
            "ghp_",
            "github_pat_",
        ];
        let bytes = input.as_bytes();
        if !is_word_boundary_before(bytes, i) {
            return None;
        }
        let rest = &input[i..];
        for &prefix in PREFIXES {
            if rest.starts_with(prefix) {
                let tok_start = i + prefix.len();
                let mut j = tok_start;
                while j < bytes.len()
                    && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'_' | b'-'))
                {
                    j += 1;
                }
                if j - tok_start >= 12 {
                    return Some((prefix.len(), j));
                }
            }
        }
        None
    }

    fn redact_url_userinfo(url: &str) -> Cow<'_, str> {
        let Some(scheme_pos) = url.find("://") else {
            return Cow::Borrowed(url);
        };
        let authority_start = scheme_pos + 3;
        let rest = &url[authority_start..];
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        let Some(at_pos) = authority.rfind('@') else {
            return Cow::Borrowed(url);
        };
        let userinfo = &authority[..at_pos];
        let prefix = &url[..authority_start];
        let host_and_after = &rest[at_pos..];
        if let Some((user, _)) = userinfo.split_once(':') {
            Cow::Owned(format!("{prefix}{user}:{FILTERED}{host_and_after}"))
        } else {
            Cow::Owned(format!("{prefix}{FILTERED}{host_and_after}"))
        }
    }

    fn redact_prefixed_secrets_in_str(input: &str) -> String {
        let mut out = String::with_capacity(input.len());
        let len = input.len();
        let mut i = 0usize;
        while i < len {
            if let Some((prefix_len, next_i)) = match_prefixed_secret(input, i) {
                out.push_str(&input[i..i + prefix_len]);
                out.push_str(FILTERED);
                i = next_i;
                continue;
            }
            if let Some(ch) = input[i..].chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            } else {
                break;
            }
        }
        out
    }

    fn match_url_with_secrets(input: &str, i: usize) -> Option<(String, usize)> {
        let bytes = input.as_bytes();
        let rest = &input[i..];
        let is_scheme = rest.starts_with("http://")
            || rest.starts_with("https://")
            || rest.starts_with("postgres://")
            || rest.starts_with("postgresql://")
            || rest.starts_with("smtp://")
            || rest.starts_with("smtps://")
            || rest.starts_with("mysql://");
        let is_path = bytes[i] == b'/'
            && (i == 0
                || bytes[i - 1].is_ascii_whitespace()
                || matches!(bytes[i - 1], b'"' | b'\'' | b'`' | b'('));
        if !is_scheme && !is_path {
            return None;
        }
        let mut j = i;
        while j < bytes.len()
            && !bytes[j].is_ascii_whitespace()
            && !matches!(bytes[j], b'"' | b'\'' | b'`' | b')' | b'>' | b']' | b',')
        {
            j += 1;
        }
        let candidate = &input[i..j];
        let after_userinfo = redact_url_userinfo(candidate);
        let after_query = redact_uri_str(&after_userinfo);
        let after_tokens = redact_prefixed_secrets_in_str(&after_query);
        if after_tokens == candidate {
            None
        } else {
            Some((after_tokens, j))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_job_queue_workers_keeps_valid_pairs_only() {
        let lanes =
            parse_job_queue_workers(" alerts=1, webhooks = 2 ,bad, =3, zero=0, x=y,alerts=3,");
        assert_eq!(
            lanes.into_iter().collect::<Vec<_>>(),
            vec![("alerts".to_string(), 3), ("webhooks".to_string(), 2)]
        );
        assert!(parse_job_queue_workers("").is_empty());

        let config = AppConfig::for_test("demo", PathBuf::from("/tmp/demo"))
            .with_job_queue_workers("alerts", 2)
            .with_job_queue_workers("webhooks", 1)
            .with_job_queue_workers("webhooks", 0);
        assert_eq!(config.job_queue_workers.get("alerts"), Some(&2));
        assert!(!config.job_queue_workers.contains_key("webhooks"));
    }

    #[test]
    fn webhook_disable_after_failures_defaults_to_fifty() {
        let config = AppConfig::for_test("demo", PathBuf::from("/tmp/demo"));
        assert_eq!(config.webhook_disable_after_failures, 50);
        let config = config.with_webhook_disable_after_failures(0);
        assert_eq!(config.webhook_disable_after_failures, 0);
    }

    #[test]
    fn max_password_chars_defaults_to_128_and_validates_bounds() {
        let config = AppConfig::for_test("demo", PathBuf::from("/tmp/demo"));
        assert_eq!(config.max_password_chars, DEFAULT_MAX_PASSWORD_CHARS);
        assert_eq!(config.max_password_chars, 128);
        assert!(config.validate().is_ok());

        let raised = config.clone().with_max_password_chars(256);
        assert_eq!(raised.max_password_chars, 256);
        assert!(raised.validate().is_ok());

        let at_ceiling = config.clone().with_max_password_chars(MAX_PASSWORD_BYTES);
        assert!(at_ceiling.validate().is_ok());

        let zero = config.clone().with_max_password_chars(0);
        assert!(zero.validate().is_err());

        let over_ceiling = config
            .clone()
            .with_max_password_chars(MAX_PASSWORD_BYTES + 1);
        assert!(over_ceiling.validate().is_err());

        assert_eq!(
            AppConfig::unknown_slabs_env_vars_from(["SLABS_MAX_PASSWORD_CHARS"]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn trusted_proxy_header_defaults_to_fly_client_ip_only_on_fly() {
        assert_eq!(
            default_trusted_proxy_header(Some("beacon".to_string())).as_deref(),
            Some("fly-client-ip")
        );
        assert_eq!(default_trusted_proxy_header(Some("  ".to_string())), None);
        assert_eq!(default_trusted_proxy_header(None), None);
    }

    #[test]
    fn slugify_normalizes_titles_and_fallbacks() {
        assert_eq!(slug::slugify("Hello, World! 2026"), "hello-world-2026");
        assert_eq!(
            slug::slugify("  Rust & SQLite --- WAL  "),
            "rust-sqlite-wal"
        );
        assert_eq!(slug::slugify("!!!"), "-");
    }

    #[test]
    fn position_between_orders_items() {
        assert!((position::between(None, None) - 1.0).abs() < f64::EPSILON);
        assert!((position::between(Some(2.0), None) - 3.0).abs() < f64::EPSILON);
        assert!((position::between(None, Some(1.0)) - 0.5).abs() < f64::EPSILON);
        assert!((position::between(Some(1.0), Some(2.0)) - 1.5).abs() < f64::EPSILON);
    }

    #[test]
    fn fingerprint_distinguishes_part_boundaries_and_embedded_nuls() {
        assert_ne!(fingerprint(&["ab", "c"]), fingerprint(&["a", "bc"]));
        assert_ne!(fingerprint(&["a\0b", "c"]), fingerprint(&["a", "b\0c"]));
        assert_ne!(fingerprint(&["a", ""]), fingerprint(&["a"]));
        assert_eq!(fingerprint(&["a", "b"]).len(), 64);
    }

    #[test]
    fn app_env_parses_and_classifies_modes() {
        assert_eq!(AppEnv::parse_env("dev"), AppEnv::Development);
        assert_eq!(AppEnv::parse_env("Development"), AppEnv::Development);
        assert_eq!(AppEnv::parse_env("test"), AppEnv::Test);
        assert_eq!(AppEnv::parse_env("staging"), AppEnv::Staging);
        assert_eq!(AppEnv::parse_env("REVIEW"), AppEnv::Staging);
        assert_eq!(AppEnv::parse_env("prod"), AppEnv::Production);
        assert_eq!(AppEnv::parse_env("  Production "), AppEnv::Production);
        assert_eq!(AppEnv::parse_env("unknown"), AppEnv::Development);

        assert!(AppEnv::Development.is_dev_or_test());
        assert!(!AppEnv::Development.is_prod_like());
        assert_eq!(AppEnv::Development.as_str(), "development");

        assert!(AppEnv::Test.is_dev_or_test());
        assert!(!AppEnv::Test.is_prod_like());
        assert_eq!(AppEnv::Test.as_str(), "test");

        assert!(AppEnv::Staging.is_prod_like());
        assert!(!AppEnv::Staging.is_dev_or_test());
        assert_eq!(AppEnv::Staging.as_str(), "staging");

        assert!(AppEnv::Production.is_prod_like());
        assert!(!AppEnv::Production.is_dev_or_test());
        assert_eq!(AppEnv::Production.as_str(), "production");
    }

    #[test]
    fn app_config_validate_fails_closed_in_prod_like_envs() {
        let mut cfg = AppConfig::for_test("demo", PathBuf::from("./tmp"));
        assert!(cfg.validate().is_ok());

        // Short or empty secret allowed in dev/test
        cfg.env = AppEnv::Development;
        cfg.secret_key = String::new();
        assert!(cfg.validate().is_ok());

        // Staging/Production reject empty, short, and sentinel secrets
        for prod_env in [AppEnv::Staging, AppEnv::Production] {
            cfg.env = prod_env;
            cfg.secret_key = String::new();
            assert!(cfg.validate().is_err());

            cfg.secret_key = "too-short-secret-key".into();
            assert!(cfg.validate().is_err());

            cfg.secret_key = AppConfig::DEV_SECRET_FALLBACK_SENTINEL.into();
            assert!(cfg.validate().is_err());

            cfg.secret_key = "a".repeat(32);
            assert!(cfg.validate().is_ok());
        }
    }

    #[test]
    fn app_config_debug_and_serde_redact_secrets_and_db_passwords() {
        let mut config = AppConfig::for_test("demo", PathBuf::from("./tmp"));
        assert_eq!(config.slow_request_ms, 500);
        assert_eq!(config.slow_job_ms, 5_000);
        assert_eq!(config.job_retention_days, 7);
        assert!(config.git_sha.is_none());
        assert!(config.incident_webhook_url.is_none());
        assert!(config.incident_webhook_secret.is_none());
        assert_eq!(config.incident_stale_days, 30);

        config.secret_key = "super-secret-signing-key-value-32-bytes!".into();
        config.previous_secret_keys = vec!["old-super-secret-signing-key-value-32-bytes!".into()];
        config.metrics_token = Some("metrics-bearer-secret".into());
        config.database_url = "postgres://app_user:db_super_secret@db.internal:5432/slabs".into();
        config.incident_webhook_url =
            Some("https://hooks.example.com/incidents?token=topsecret123".into());
        config.incident_webhook_secret = Some("whsec_super_secret_hmac_key".into());

        let rendered = format!("{config:?}");
        assert!(!rendered.contains("super-secret-signing-key-value-32-bytes!"));
        assert!(!rendered.contains("old-super-secret-signing-key-value-32-bytes!"));
        assert!(!rendered.contains("metrics-bearer-secret"));
        assert!(!rendered.contains("db_super_secret"));
        assert!(!rendered.contains("topsecret123"));
        assert!(!rendered.contains("whsec_super_secret_hmac_key"));
        assert!(rendered.contains("postgres://app_user:[REDACTED]@db.internal:5432/slabs"));
        assert!(rendered.contains("metrics_token: Some(\"[REDACTED]\")"));
        assert!(rendered.contains("incident_webhook_url: Some(\"[CONFIGURED]\")"));
        assert!(rendered.contains("incident_webhook_secret: Some(\"[REDACTED]\")"));
        assert!(rendered.contains("incident_stale_days: 30"));
        assert!(rendered.contains("job_retention_days: 7"));
        assert!(rendered.contains("secret_key: \"[REDACTED]\""));
        assert!(rendered.contains("previous_secret_keys: \"[REDACTED (1)]\""));

        let serialized = serde_json::to_value(&config).unwrap();
        assert!(serialized.get("secret_key").is_none());
        assert!(serialized.get("previous_secret_keys").is_none());
        assert!(serialized.get("metrics_token").is_none());
        assert!(serialized.get("incident_webhook_url").is_none());
        assert!(serialized.get("incident_webhook_secret").is_none());
    }

    #[test]
    fn app_config_validates_previous_secret_keys_in_prod() {
        let mut cfg = AppConfig::for_test("demo", PathBuf::from("./tmp"));
        cfg.env = AppEnv::Production;
        cfg.secret_key = "a".repeat(32);
        cfg.previous_secret_keys = vec!["too-short".into()];
        assert!(cfg.validate().is_err());

        cfg.previous_secret_keys = vec![AppConfig::DEV_SECRET_FALLBACK_SENTINEL.into()];
        assert!(cfg.validate().is_err());

        cfg.previous_secret_keys = vec!["b".repeat(32), "c".repeat(48)];
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn app_config_builders_and_unknown_env_vars_work() {
        let cfg = AppConfig::for_test("demo", PathBuf::from("./tmp"))
            .with_bind_addr("0.0.0.0:4000")
            .with_cookie_secure(true)
            .with_csrf_enforce(false)
            .with_trust_proxy(true)
            .with_cors_origins(vec!["https://app.example.com".into()])
            .with_max_body_bytes(8 * 1024 * 1024)
            .with_max_blob_bytes(20 * 1024 * 1024)
            .with_job_concurrency(0)
            .with_job_poll_interval_ms(10)
            .with_job_retention_days(14)
            .with_slow_request_ms(250)
            .with_slow_job_ms(2_000)
            .with_incident_stale_days(15)
            .with_webhooks_live(true)
            .with_webhooks_allow_local(false);

        assert_eq!(cfg.bind_addr, "0.0.0.0:4000");
        assert!(cfg.cookie_secure);
        assert!(!cfg.csrf_enforce);
        assert!(cfg.trust_proxy);
        assert_eq!(cfg.cors_origins, vec!["https://app.example.com"]);
        assert_eq!(cfg.max_body_bytes, 8 * 1024 * 1024);
        assert_eq!(cfg.max_blob_bytes, 20 * 1024 * 1024);
        assert_eq!(cfg.job_concurrency, 1);
        assert_eq!(cfg.job_poll_interval_ms, 50);
        assert_eq!(cfg.job_retention_days, 14);
        assert_eq!(cfg.slow_request_ms, 250);
        assert_eq!(cfg.slow_job_ms, 2_000);
        assert_eq!(cfg.incident_stale_days, 15);
        assert!(cfg.webhooks_live);
        assert!(!cfg.webhooks_allow_local);

        let unknown = AppConfig::unknown_slabs_env_vars_from([
            "PATH",
            "SLABS_ENV",
            "SLABS_SECRET_KEY",
            "SLABS_METRICS_TOKENS",
            "SLABS_SLOW_REQ_MS",
        ]);
        assert_eq!(unknown, vec!["SLABS_METRICS_TOKENS", "SLABS_SLOW_REQ_MS"]);

        let mut prod = AppConfig::for_test("demo", PathBuf::from("./tmp"));
        prod.env = AppEnv::Production;
        prod.secret_key = "a".repeat(32);
        prod.unknown_env_vars = unknown;
        let err = prod.validate().unwrap_err().to_string();
        assert!(err.contains("SLABS_METRICS_TOKENS"));
        assert!(err.contains("SLABS_SLOW_REQ_MS"));
    }

    #[test]
    fn validate_rejects_control_chars_oversized_inputs_and_invalid_urls() {
        let mut v = Validate::new();
        let long_email = format!("{}@example.com", "a".repeat(250));
        let long_url = format!("https://example.com/{}", "a".repeat(2040));

        v.email("email_crlf", "alice@example.com\r\nBcc: evil@example.com")
            .email("email_nul", "alice\0@example.com")
            .email("email_del", "alice\x7f@example.com")
            .email("email_long", &long_email)
            .url("url_ctrl", "https://example.com/\x07path")
            .url("url_crlf", "https://example.com/\r\n")
            .url("url_no_host", "https://:8080/path")
            .url("url_query_only", "https://?query=1")
            .url("url_javascript", "javascript:alert(1)")
            .url("url_long", &long_url)
            .url("url_valid", "https://example.com:8443/path?a=1#frag");

        assert!(v.errors().contains_key("email_crlf"));
        assert!(v.errors().contains_key("email_nul"));
        assert!(v.errors().contains_key("email_del"));
        assert!(v.errors().contains_key("email_long"));
        assert!(v.errors().contains_key("url_ctrl"));
        assert!(v.errors().contains_key("url_crlf"));
        assert!(v.errors().contains_key("url_no_host"));
        assert!(v.errors().contains_key("url_query_only"));
        assert!(v.errors().contains_key("url_javascript"));
        assert!(v.errors().contains_key("url_long"));
        assert!(!v.errors().contains_key("url_valid"));
    }

    #[test]
    fn validate_builder_succeeds_for_valid_inputs() {
        let mut v = Validate::new();
        v.required("name", "  Alice  ")
            .min_len("name", "  Alice  ", 3)
            .max_len("name", "  Alice  ", 10)
            .email("email", " alice@example.com ")
            .url("website", "https://example.com/docs")
            .one_of("role", "admin", &["member", "admin"])
            .check("age", true, "must be adult");

        assert!(v.is_empty());
        assert!(v.errors().is_empty());
        assert!(v.finish().is_ok());
    }

    #[test]
    fn validate_builder_collects_all_field_errors_and_maps_to_422() {
        let mut v = Validate::new();
        v.required("title", "   ")
            .min_len("title", "hi", 3)
            .max_len("bio", "123456", 5)
            .email("email", "not-an-email")
            .url("website", "ftp://example.com")
            .one_of("role", "owner", &["member", "admin"])
            .check("terms", false, "must accept terms")
            .push("custom", "extra problem");

        assert!(!v.is_empty());
        assert_eq!(v.errors()["title"].len(), 2);
        assert_eq!(v.errors()["title"][0], "is required");
        assert!(v.errors().contains_key("bio"));
        assert!(v.errors().contains_key("email"));
        assert!(v.errors().contains_key("website"));
        assert!(v.errors().contains_key("role"));
        assert_eq!(v.errors()["terms"], vec!["must accept terms"]);
        assert_eq!(v.errors()["custom"], vec!["extra problem"]);

        let err = v.finish().unwrap_err();
        assert_eq!(err.status_code(), StatusCode::UNPROCESSABLE_ENTITY);

        let response = err.into_response();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn validate_checks_unicode_char_lengths_and_email_url_edge_cases() {
        let mut v = Validate::new();
        // 5 chars ("café!"), even though UTF-8 byte length is 6
        v.min_len("label", "café!", 5)
            .max_len("label", "café!", 5)
            .email("bad_at", "@example.com")
            .email("bad_dot", "alice@localhost")
            .email("bad_trail", "alice@example.")
            .url("bare_scheme", "https://")
            .url("http_ok", "http://localhost:3000");

        assert!(!v.errors().contains_key("label"));
        assert!(v.errors().contains_key("bad_at"));
        assert!(v.errors().contains_key("bad_dot"));
        assert!(v.errors().contains_key("bad_trail"));
        assert!(v.errors().contains_key("bare_scheme"));
        assert!(!v.errors().contains_key("http_ok"));
    }

    fn password_errors(value: &str, min: usize, max: usize) -> Vec<String> {
        let mut v = Validate::new();
        v.password_len("password", value, min, max);
        v.errors().get("password").cloned().unwrap_or_default()
    }

    #[test]
    fn password_len_counts_surrounding_whitespace() {
        // Seven spaces and a letter: 8 characters raw, 1 after trimming.
        assert_eq!(password_errors("       a", 8, 128), Vec::<String>::new());
        let mut trimmed = Validate::new();
        trimmed.min_len("password", "       a", 8);
        assert!(!trimmed.is_empty());

        // 128 letters plus surrounding spaces: 130 characters raw, 128 after trimming.
        let padded = format!(" {} ", "a".repeat(128));
        assert_eq!(
            password_errors(&padded, 8, 128),
            vec!["must be at most 128 characters"]
        );
        let mut trimmed = Validate::new();
        trimmed.max_len("password", &padded, 128);
        assert!(trimmed.is_empty());

        assert_eq!(
            password_errors("short", 8, 128),
            vec!["must be at least 8 characters"]
        );
        assert_eq!(password_errors("exactly8", 8, 8), Vec::<String>::new());
    }

    #[test]
    fn password_len_counts_whitespace_only_values_and_required_rejects_them() {
        assert_eq!(password_errors("        ", 8, 128), Vec::<String>::new());
        assert_eq!(
            password_errors("   ", 8, 128),
            vec!["must be at least 8 characters"]
        );
        assert_eq!(
            password_errors(" \t\n", 4, 128),
            vec!["must be at least 4 characters"]
        );

        let mut v = Validate::new();
        v.required("password", "        ")
            .password_len("password", "        ", 8, 128);
        assert_eq!(v.errors()["password"], vec!["is required"]);
    }

    #[test]
    fn password_len_counts_multibyte_characters_and_enforces_the_byte_cap() {
        // 8 characters, 10 bytes.
        assert_eq!(password_errors("pässwörd", 8, 8), Vec::<String>::new());
        // 4 characters, 16 bytes.
        assert_eq!(
            password_errors("🔑🔑🔑🔑", 8, 128),
            vec!["must be at least 8 characters"]
        );

        // 256 four-byte characters fill the byte cap exactly.
        let at_cap = "🔑".repeat(MAX_PASSWORD_BYTES / 4);
        assert_eq!(at_cap.len(), MAX_PASSWORD_BYTES);
        assert_eq!(password_errors(&at_cap, 8, 2048), Vec::<String>::new());

        // 257 characters fit a 2048-character limit but not the byte cap.
        let over_cap = format!("{at_cap}🔑");
        assert_eq!(
            password_errors(&over_cap, 8, 2048),
            vec!["must be at most 1024 bytes"]
        );

        // The character limit wins when both are exceeded, so only one message is recorded.
        assert_eq!(
            password_errors(&over_cap, 8, 128),
            vec!["must be at most 128 characters"]
        );
        assert_eq!(
            password_errors(&"a".repeat(MAX_PASSWORD_BYTES + 1), 8, 4096),
            vec!["must be at most 1024 bytes"]
        );
    }

    #[test]
    fn app_manifest_to_openapi_3_1_builds_paths_params_and_schemas() {
        let manifest = AppManifest {
            app_name: "campfire".into(),
            routes: vec![
                RouteMeta {
                    name: "rooms::list_rooms".into(),
                    method: "GET".into(),
                    path: "/api/rooms".into(),
                    summary: "List all rooms".into(),
                    feature: "rooms".into(),
                    public: false,
                    input_schema: None,
                    output_schema: Some(json!({
                        "type": "array",
                        "items": { "type": "object" }
                    })),
                },
                RouteMeta {
                    name: "rooms::create_room".into(),
                    method: "POST".into(),
                    path: "/api/rooms".into(),
                    summary: "Create a room".into(),
                    feature: "rooms".into(),
                    public: false,
                    input_schema: Some(json!({
                        "type": "object",
                        "required": ["name"],
                        "properties": { "name": { "type": "string" } }
                    })),
                    output_schema: Some(json!({
                        "type": "object",
                        "properties": { "id": { "type": "string" } }
                    })),
                },
                RouteMeta {
                    name: "messages::get_message".into(),
                    method: "GET".into(),
                    path: "/api/rooms/{room_id}/messages/{msg_id}".into(),
                    summary: "Get one message".into(),
                    feature: "messages".into(),
                    public: false,
                    input_schema: None,
                    output_schema: None,
                },
                RouteMeta {
                    name: "files::serve_asset".into(),
                    method: "GET".into(),
                    path: "/assets/{*filepath}".into(),
                    summary: "Serve a static asset".into(),
                    feature: "files".into(),
                    public: true,
                    input_schema: None,
                    output_schema: None,
                },
            ],
            jobs: vec![],
        };

        let doc = manifest.to_openapi_3_1();
        assert_eq!(doc["openapi"], "3.1.0");
        assert_eq!(doc["info"]["title"], "campfire");
        assert_eq!(doc["info"]["version"], "0.1.0");

        // Same path with GET and POST should merge into one Path Item object
        assert_eq!(
            doc["paths"]["/api/rooms"]["get"]["operationId"],
            "rooms::list_rooms"
        );
        assert!(doc["paths"]["/api/rooms"]["get"]["requestBody"].is_null());
        assert_eq!(
            doc["paths"]["/api/rooms"]["get"]["responses"]["200"]["content"]["application/json"]
                ["schema"]["type"],
            "array"
        );

        assert_eq!(
            doc["paths"]["/api/rooms"]["post"]["operationId"],
            "rooms::create_room"
        );
        assert_eq!(
            doc["paths"]["/api/rooms"]["post"]["requestBody"]["content"]["application/json"]
                ["schema"]["required"][0],
            "name"
        );
        assert_eq!(
            doc["paths"]["/api/rooms"]["post"]["responses"]["200"]["content"]["application/json"]
                ["schema"]["properties"]["id"]["type"],
            "string"
        );

        // Multi-parameter path extraction
        let params = doc["paths"]["/api/rooms/{room_id}/messages/{msg_id}"]["get"]["parameters"]
            .as_array()
            .unwrap();
        assert_eq!(params.len(), 2);
        assert_eq!(params[0]["name"], "room_id");
        assert_eq!(params[0]["in"], "path");
        assert_eq!(params[0]["required"], true);
        assert_eq!(params[0]["schema"]["type"], "string");
        assert_eq!(params[1]["name"], "msg_id");

        // Wildcard parameter extraction
        let wildcard_params = doc["paths"]["/assets/{filepath}"]["get"]["parameters"]
            .as_array()
            .unwrap();
        assert_eq!(wildcard_params.len(), 1);
        assert_eq!(wildcard_params[0]["name"], "filepath");
        assert_eq!(wildcard_params[0]["in"], "path");
        assert_eq!(wildcard_params[0]["required"], true);
    }

    #[test]
    fn route_meta_omits_none_schemas_when_serialized() {
        let meta = RouteMeta {
            name: "health::check".into(),
            method: "GET".into(),
            path: "/health".into(),
            summary: "Health check".into(),
            feature: "health".into(),
            public: true,
            input_schema: None,
            output_schema: None,
        };
        let value = serde_json::to_value(&meta).unwrap();
        assert!(value.get("input_schema").is_none());
        assert!(value.get("output_schema").is_none());
        assert_eq!(value["public"], true);

        let parsed: RouteMeta = serde_json::from_value(value).unwrap();
        assert!(parsed.input_schema.is_none());
        assert!(parsed.output_schema.is_none());
        assert!(parsed.public);
    }

    #[test]
    fn resolve_bind_addr_honors_slabs_bind_then_port_by_env() {
        assert_eq!(
            resolve_bind_addr(Some("0.0.0.0:9000"), Some("8080"), AppEnv::Development),
            "0.0.0.0:9000"
        );
        assert_eq!(
            resolve_bind_addr(None, Some("10000"), AppEnv::Production),
            "0.0.0.0:10000"
        );
        assert_eq!(
            resolve_bind_addr(Some("  "), Some("4000"), AppEnv::Staging),
            "0.0.0.0:4000"
        );
        assert_eq!(
            resolve_bind_addr(None, Some("4000"), AppEnv::Development),
            "127.0.0.1:4000"
        );
        assert_eq!(
            resolve_bind_addr(None, None, AppEnv::Production),
            "127.0.0.1:3000"
        );
    }

    #[test]
    fn resolve_git_sha_falls_back_to_paas_commit_vars() {
        assert_eq!(
            resolve_git_sha(
                Some("explicit123"),
                Some("render456"),
                Some("rail789"),
                Some("fly000")
            )
            .as_deref(),
            Some("explicit123")
        );
        assert_eq!(
            resolve_git_sha(None, Some("render456"), Some("rail789"), None).as_deref(),
            Some("render456")
        );
        assert_eq!(
            resolve_git_sha(Some(""), Some(" "), Some("rail789"), Some("fly000")).as_deref(),
            Some("rail789")
        );
        assert_eq!(
            resolve_git_sha(None, None, None, Some("registry.fly.io/app:sha")).as_deref(),
            Some("registry.fly.io/app:sha")
        );
        assert_eq!(resolve_git_sha(None, None, None, None), None);
    }

    #[test]
    fn clock_system_advance_fixed_and_reset_work() {
        let clock = Clock::system();
        let cloned = clock.clone();
        let t0 = clock.now();
        clock.advance(std::time::Duration::from_secs(120));
        let t1 = cloned.now();
        assert!((t1 - t0).whole_seconds() >= 119);
        assert_eq!(t1.offset(), UtcOffset::UTC);

        let fixed_at = time::macros::datetime!(2030-01-02 03:04:05 UTC);
        clock.set(fixed_at);
        assert_eq!(cloned.now(), fixed_at);
        assert_eq!(cloned.now_rfc3339(), "2030-01-02T03:04:05.000000Z");

        clock.advance(std::time::Duration::from_secs(30));
        assert_eq!(cloned.now_rfc3339(), "2030-01-02T03:04:35.000000Z");

        clock.reset();
        assert!(
            (cloned.now() - OffsetDateTime::now_utc())
                .whole_seconds()
                .abs()
                <= 2
        );
    }

    #[test]
    fn clock_converts_fixed_and_set_times_to_utc() {
        let local = time::macros::datetime!(2030-01-02 05:04:05.5 +02:00);
        let clock = Clock::fixed(local);
        assert_eq!(clock.now(), local);
        assert_eq!(clock.now().offset(), UtcOffset::UTC);
        assert_eq!(clock.now().hour(), 3);
        assert_eq!(clock.now_rfc3339(), "2030-01-02T03:04:05.500000Z");

        clock.set(time::macros::datetime!(2030-01-01 20:00 -07:00));
        assert_eq!(clock.now().offset(), UtcOffset::UTC);
        assert_eq!(clock.now_rfc3339(), "2030-01-02T03:00:00.000000Z");
    }

    /// Strings chrono's `to_rfc3339_opts(SecondsFormat::Micros, true)` produced for the same
    /// instants, which is what Slabs stored before it moved to `time`. New values must match them
    /// byte for byte so rows written before and after the upgrade compare and sort together.
    #[test]
    fn format_rfc3339_matches_the_strings_chrono_stored() {
        let cases: [(i128, &str); 9] = [
            (0, "1970-01-01T00:00:00.000000Z"),
            (1_893_553_445_000_000_000, "2030-01-02T03:04:05.000000Z"),
            (1_893_553_445_123_456_789, "2030-01-02T03:04:05.123456Z"),
            (1_893_553_445_999_999_999, "2030-01-02T03:04:05.999999Z"),
            (1_893_553_445_000_001_000, "2030-01-02T03:04:05.000001Z"),
            (1_893_553_445_000_000_999, "2030-01-02T03:04:05.000000Z"),
            (1_765_000_000_500_000_000, "2025-12-06T05:46:40.500000Z"),
            (-62_135_596_800_000_000_000, "0001-01-01T00:00:00.000000Z"),
            (253_402_300_799_999_999_999, "9999-12-31T23:59:59.999999Z"),
        ];
        for (nanos, stored_by_chrono) in cases {
            let at = OffsetDateTime::from_unix_timestamp_nanos(nanos).unwrap();
            assert_eq!(format_rfc3339(at), stored_by_chrono);
        }

        let offset = time::macros::datetime!(2026-01-31 14:30:15.123 +02:00);
        assert_eq!(format_rfc3339(offset), "2026-01-31T12:30:15.123000Z");
    }

    #[test]
    fn format_rfc3339_sorts_like_the_instants_it_formats() {
        let base = time::macros::datetime!(2030-01-02 03:04:05 UTC);
        let mut instants: Vec<OffsetDateTime> = [
            0_i64, 1, 999, 1_000, 500_000, 999_999, 1_000_000, 59_000_000,
        ]
        .iter()
        .map(|micros| base + TimeDuration::microseconds(*micros))
        .collect();
        instants.push(base - TimeDuration::microseconds(1));
        instants.push(base + TimeDuration::days(400));
        let mut by_text: Vec<String> = instants.iter().copied().map(format_rfc3339).collect();
        by_text.sort();
        instants.sort();
        let by_instant: Vec<String> = instants.into_iter().map(format_rfc3339).collect();
        assert_eq!(by_text, by_instant);
    }

    #[test]
    fn redact_scrubs_credentials_without_false_positives_on_debug_fields() {
        // Safe fields must NEVER be redacted
        for safe in [
            "status_code",
            "error_code",
            "country_code",
            "postal_code",
            "author",
            "author_id",
            "cache_key",
            "primary_key",
            "idempotency_key",
            "token_count",
            "max_tokens",
            "bypass",
            "signal",
        ] {
            assert!(
                !redact::is_sensitive_key(safe),
                "safe field `{safe}` was falsely marked sensitive"
            );
        }

        // Sensitive keys MUST be redacted
        for secret in [
            "password",
            "user_password",
            "token",
            "access_token",
            "refresh_token",
            "csrf_token",
            "secret",
            "client_secret",
            "api_key",
            "x-api-key",
            "authorization",
            "cookie",
            "set-cookie",
            "slabs_session",
            "session_id",
            "code",
            "reset_code",
            "sig",
            "signature",
        ] {
            assert!(
                redact::is_sensitive_key(secret),
                "secret field `{secret}` should be marked sensitive"
            );
        }

        // Zero-alloc fast path on clean URIs
        assert!(matches!(
            redact::redact_uri_str("/cards/crd_123"),
            std::borrow::Cow::Borrowed("/cards/crd_123")
        ));
        assert!(matches!(
            redact::redact_uri_str("/cards?status_code=200&author_id=usr_1"),
            std::borrow::Cow::Borrowed("/cards?status_code=200&author_id=usr_1")
        ));

        // Redacts sensitive query params while preserving safe ones
        assert_eq!(
            redact::redact_uri_str("/auth/magic?token=abc123&next=/home&code=999999#top"),
            "/auth/magic?token=[FILTERED]&next=/home&code=[FILTERED]#top"
        );

        // Redacts inline credentials in free-form error messages
        let text = "upstream failed with Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig and slb_0123456789abcdef012345 at https://api.example.com/cb?code=secret123&status_code=500";
        let scrubbed = redact::redact_text(text);
        assert!(scrubbed.contains("Bearer [FILTERED]"), "{scrubbed}");
        assert!(scrubbed.contains("slb_[FILTERED]"), "{scrubbed}");
        assert!(
            scrubbed.contains("?code=[FILTERED]&status_code=500"),
            "{scrubbed}"
        );
        assert!(!scrubbed.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(!scrubbed.contains("0123456789abcdef"));
        assert!(!scrubbed.contains("secret123"));

        // Redacts JSON recursively without touching status_code or author_id
        let input = serde_json::json!({
            "status_code": 500,
            "author_id": "usr_alice",
            "password": "hunter2",
            "headers": {
                "authorization": "Bearer abcdef123456",
                "x-request-id": "req_1"
            },
            "message": "failed calling /oauth?token=topsecret"
        });
        let out = redact::redact_json(&input);
        assert_eq!(out["status_code"], 500);
        assert_eq!(out["author_id"], "usr_alice");
        assert_eq!(out["password"], "[FILTERED]");
        assert_eq!(out["headers"]["authorization"], "[FILTERED]");
        assert_eq!(out["headers"]["x-request-id"], "req_1");
        assert_eq!(out["message"], "failed calling /oauth?token=[FILTERED]");

        // Multi-byte UTF-8 text never panics on slice boundaries
        assert_eq!(
            redact::redact_text("café résumé 日本語 Bearer tok123456"),
            "café résumé 日本語 Bearer [FILTERED]"
        );
    }

    #[test]
    fn public_url_builder_and_validation() {
        assert!(AppConfig::KNOWN_SLABS_ENV_VARS.contains(&"SLABS_PUBLIC_URL"));

        let cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/demo"))
            .with_public_url("https://status.example.com/");
        assert_eq!(
            cfg.public_url.as_deref(),
            Some("https://status.example.com")
        );
        cfg.validate().unwrap();

        let bad_scheme = AppConfig::for_test("demo", PathBuf::from("/tmp/demo"))
            .with_public_url("javascript:alert(1)");
        assert!(bad_scheme.validate().is_err());

        let empty_host =
            AppConfig::for_test("demo", PathBuf::from("/tmp/demo")).with_public_url("https://");
        assert!(empty_host.validate().is_err());

        let cleared = AppConfig::for_test("demo", PathBuf::from("/tmp/demo"))
            .with_public_url("https://status.example.com")
            .with_public_url("   ");
        assert!(cleared.public_url.is_none());
        cleared.validate().unwrap();
    }

    #[test]
    fn incident_notify_email_parsing_builders_validation_and_debug() {
        assert!(AppConfig::KNOWN_SLABS_ENV_VARS.contains(&"SLABS_INCIDENT_NOTIFY_EMAIL"));

        let parsed = AppConfig::parse_incident_notify_emails(
            " Ops@Example.com, invalid-addr; oncall@example.com ; OPS@example.com , bad@host, a@b..com, , sec@example.org ",
        );
        assert_eq!(
            parsed,
            vec![
                "ops@example.com".to_string(),
                "oncall@example.com".to_string(),
                "sec@example.org".to_string(),
            ]
        );

        let cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/demo"))
            .with_incident_notify_email("Alerts@Example.com; ops@example.com, bad-entry");
        assert_eq!(
            cfg.incident_notify_emails,
            vec!["alerts@example.com", "ops@example.com"]
        );
        cfg.validate().unwrap();

        let debug_repr = format!("{cfg:?}");
        assert!(debug_repr.contains("incident_notify_emails: \"[CONFIGURED (2)]\""));
        assert!(!debug_repr.contains("alerts@example.com"));
        assert!(!debug_repr.contains("ops@example.com"));

        let cfg_iter = AppConfig::for_test("demo", PathBuf::from("/tmp/demo"))
            .with_incident_notify_emails([
                "A@Example.com",
                "b@example.com",
                "a@example.com",
                "nope",
            ]);
        assert_eq!(
            cfg_iter.incident_notify_emails,
            vec!["a@example.com", "b@example.com"]
        );
        cfg_iter.validate().unwrap();

        let mut invalid_direct = AppConfig::for_test("demo", PathBuf::from("/tmp/demo"));
        invalid_direct.incident_notify_emails = vec!["bad\r\nheader@example.com".into()];
        assert!(invalid_direct.validate().is_err());

        let empty_cfg = AppConfig::for_test("demo", PathBuf::from("/tmp/demo"));
        assert!(format!("{empty_cfg:?}").contains("incident_notify_emails: \"[]\""));
    }
}
