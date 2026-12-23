//! Raw-SQL database library for Slabs.
//!
//! This crate owns the database facade ([`Db`]), engine adapter boundary ([`DbAdapter`], [`SqliteAdapter`]),
//! URL engine detection ([`DbEngine`]), framework system schema ([`SYSTEM_SCHEMA_SQL`]),
//! and FTS5 query escaping ([`fts5_query`]). It also re-exports [`QueryBuilder`] for dynamic parameterized SQL.
//!
//! # Owned types and system tables
//!
//! Calling [`Db::init_system_tables`], [`Db::migrate`], or [`Db::migrate_dir`]
//! creates these 12 framework tables if they do not exist:
//!
//! - `slabs_sessions`
//! - `slabs_magic_links`
//! - `slabs_access_tokens`
//! - `slabs_jobs`
//! - `slabs_cache`
//! - `slabs_mail_outbox`
//! - `slabs_blobs`
//! - `slabs_webhooks`
//! - `slabs_webhook_deliveries`
//! - `slabs_idempotency_keys`
//! - `slabs_audit_log`
//! - `slabs_incidents`
//!
//! # Invariants
//!
//! - **Split WAL pools on file-backed `SQLite`**: [`Db::reader`] returns a read-only pool with up to 16 connections for concurrent `SELECT` queries. [`Db::writer`] and [`Db::pool`] return a dedicated single-connection writer pool (`max_connections(1)`).
//! - **Explicit `BEGIN IMMEDIATE` transactions**: [`Db::begin`] opens a `BEGIN IMMEDIATE` transaction on the single writer pool. Use it for multi-step mutations so `SQLite` acquires the write lock up front and avoids `SQLITE_BUSY_SNAPSHOT` lock-upgrade failures.
//! - **In-memory test databases share one connection**: when `database_url` is `"sqlite::memory:"` or contains `"mode=memory"`, [`Db::connect`] clones the single writer pool for [`Db::reader`] because `SQLite` isolates in-memory databases per connection.
//! - **Tuned `SQLite` pragmas**: [`Db::connect`] sets `foreign_keys = ON`, `synchronous = NORMAL`, `cache_size = -64000`, `temp_store = MEMORY`, `trusted_schema = OFF`, `secure_delete = ON`, and `busy_timeout` (10s writer, 5s reader). File-backed databases also enable `journal_mode = WAL` and `mmap_size = 268435456` (256 MiB).
//! - **Parameterized SQL only**: always bind untrusted input with `sqlx::query`, `sqlx::query_as`, or [`QueryBuilder`]. Never interpolate user strings into SQL text.
//! - **FTS5 search escaping**: pass untrusted search strings through [`fts5_query`] before binding to an FTS5 `MATCH ?` clause. It strips double quotes and wraps each whitespace token as `"token"*` joined with `AND`.
//!
//! # Usage
//!
//! ```rust,no_run
//! use slabs_core::SlabResult;
//! use slabs_db::{fts5_query, Db};
//!
//! async fn example() -> SlabResult<()> {
//!     let db = Db::connect("sqlite://app.db?mode=rwc").await?;
//!     db.init_system_tables().await?;
//!
//!     // Concurrent SELECT on the read-only WAL pool.
//!     let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM slabs_jobs")
//!         .fetch_one(db.reader())
//!         .await?;
//!
//!     // Multi-step write inside an explicit BEGIN IMMEDIATE transaction.
//!     let mut tx = db.begin().await?;
//!     sqlx::query("DELETE FROM slabs_cache WHERE cache_key = ?")
//!         .bind("stale_key")
//!         .execute(&mut *tx)
//!         .await?;
//!     tx.commit().await?;
//!
//!     // Safe FTS5 query construction for user input.
//!     if let Some(match_expr) = fts5_query("deploy \"prod\"") {
//!         assert_eq!(match_expr, "\"deploy\"* AND \"prod\"*");
//!     }
//!     let _ = count;
//!     Ok(())
//! }
//! ```

use slabs_core::{format_rfc3339, SlabError, SlabResult};
use sqlx::{
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
    AssertSqlSafe, SqlSafeStr, Sqlite, SqlitePool, Transaction,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

pub use sqlx::QueryBuilder;

/// Database engine detected from a `DATABASE_URL` string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbEngine {
    /// Embedded `SQLite` database.
    Sqlite,
    /// Networked `PostgreSQL` database.
    Postgres,
}

impl DbEngine {
    /// Detects the [`DbEngine`] from a database connection URL.
    ///
    /// Returns [`DbEngine::Postgres`] when the trimmed, lowercased URL starts with
    /// `"postgres://"` or `"postgresql://"`, and [`DbEngine::Sqlite`] otherwise.
    #[must_use]
    pub fn detect(database_url: &str) -> Self {
        let lower = database_url.trim().to_ascii_lowercase();
        if lower.starts_with("postgres://") || lower.starts_with("postgresql://") {
            Self::Postgres
        } else {
            Self::Sqlite
        }
    }
}

/// Framework-owned `SQLite` DDL for the 12 system tables and their indexes.
///
/// Applied idempotently by [`Db::init_system_tables`], [`Db::migrate`], and [`Db::migrate_dir`].
pub const SYSTEM_SCHEMA_SQL: &str = r"
CREATE TABLE IF NOT EXISTS slabs_sessions (
    id TEXT PRIMARY KEY NOT NULL,
    user_id TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT 'member',
    token_hash TEXT NOT NULL UNIQUE,
    expires_at TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_slabs_sessions_user_id ON slabs_sessions(user_id);
CREATE INDEX IF NOT EXISTS idx_slabs_sessions_expires_at ON slabs_sessions(expires_at);

CREATE TABLE IF NOT EXISTS slabs_magic_links (
    id TEXT PRIMARY KEY NOT NULL,
    email TEXT NOT NULL,
    purpose TEXT NOT NULL DEFAULT 'sign_in',
    code_hash TEXT NOT NULL UNIQUE,
    expires_at TEXT NOT NULL,
    created_at TEXT NOT NULL,
    failed_attempts INTEGER NOT NULL DEFAULT 0,
    max_attempts INTEGER NOT NULL DEFAULT 5,
    lockout_secs INTEGER NOT NULL DEFAULT 900,
    failures_reset_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_slabs_magic_links_expires_at ON slabs_magic_links(expires_at);
CREATE INDEX IF NOT EXISTS idx_slabs_magic_links_email_purpose ON slabs_magic_links(email, purpose);

CREATE TABLE IF NOT EXISTS slabs_access_tokens (
    id TEXT PRIMARY KEY NOT NULL,
    user_id TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT 'member',
    description TEXT NOT NULL DEFAULT '',
    permission TEXT NOT NULL DEFAULT 'write',
    scope TEXT,
    token_hash TEXT NOT NULL UNIQUE,
    last_used_at TEXT,
    expires_at TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_slabs_access_tokens_user_id ON slabs_access_tokens(user_id);
CREATE INDEX IF NOT EXISTS idx_slabs_access_tokens_scope ON slabs_access_tokens(scope, user_id);

CREATE TABLE IF NOT EXISTS slabs_jobs (
    id TEXT PRIMARY KEY NOT NULL,
    job_name TEXT NOT NULL,
    queue TEXT NOT NULL DEFAULT 'default',
    payload_json TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending',
    attempts INTEGER NOT NULL DEFAULT 0,
    max_attempts INTEGER NOT NULL DEFAULT 5,
    run_at TEXT NOT NULL,
    locked_until TEXT,
    last_error TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_slabs_jobs_poll ON slabs_jobs(status, run_at, created_at);
CREATE INDEX IF NOT EXISTS idx_slabs_jobs_locked_until ON slabs_jobs(status, locked_until);
CREATE INDEX IF NOT EXISTS idx_slabs_jobs_status_updated ON slabs_jobs(status, updated_at);
CREATE INDEX IF NOT EXISTS idx_slabs_jobs_created_at ON slabs_jobs(created_at DESC);

CREATE TABLE IF NOT EXISTS slabs_cache (
    cache_key TEXT PRIMARY KEY NOT NULL,
    value_text TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_slabs_cache_expires_at ON slabs_cache(expires_at);

CREATE TABLE IF NOT EXISTS slabs_mail_outbox (
    id TEXT PRIMARY KEY NOT NULL,
    from_addr TEXT NOT NULL,
    to_addr TEXT NOT NULL,
    subject TEXT NOT NULL,
    text_body TEXT NOT NULL,
    html_body TEXT,
    sent_at TEXT NOT NULL,
    scope TEXT
);
CREATE INDEX IF NOT EXISTS idx_slabs_mail_outbox_sent_at ON slabs_mail_outbox(sent_at DESC);
CREATE INDEX IF NOT EXISTS idx_slabs_mail_outbox_scope_sent ON slabs_mail_outbox(scope, sent_at) WHERE scope IS NOT NULL;

CREATE TABLE IF NOT EXISTS slabs_blobs (
    id TEXT PRIMARY KEY NOT NULL,
    filename TEXT NOT NULL,
    content_type TEXT NOT NULL,
    byte_size INTEGER NOT NULL,
    checksum_sha256 TEXT NOT NULL,
    storage_key TEXT NOT NULL UNIQUE,
    scope TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_slabs_blobs_scope_created ON slabs_blobs(scope, created_at);

CREATE TABLE IF NOT EXISTS slabs_webhooks (
    id TEXT PRIMARY KEY NOT NULL,
    scope_id TEXT NOT NULL,
    name TEXT NOT NULL,
    url TEXT NOT NULL,
    signing_secret TEXT NOT NULL,
    subscribed_actions_json TEXT NOT NULL,
    active INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    consecutive_failures INTEGER NOT NULL DEFAULT 0,
    disabled_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_slabs_webhooks_scope ON slabs_webhooks(scope_id, active);

CREATE TABLE IF NOT EXISTS slabs_webhook_deliveries (
    id TEXT PRIMARY KEY NOT NULL,
    webhook_id TEXT NOT NULL REFERENCES slabs_webhooks(id) ON DELETE CASCADE,
    action TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    signature TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending',
    response_status INTEGER,
    last_error TEXT,
    created_at TEXT NOT NULL,
    delivered_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_slabs_webhook_deliveries_webhook ON slabs_webhook_deliveries(webhook_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_slabs_webhook_deliveries_created_at ON slabs_webhook_deliveries(created_at);

CREATE TABLE IF NOT EXISTS slabs_idempotency_keys (
    scope TEXT NOT NULL,
    key TEXT NOT NULL,
    response_json TEXT,
    expires_at TEXT,
    created_at TEXT NOT NULL,
    PRIMARY KEY (scope, key)
);
CREATE INDEX IF NOT EXISTS idx_slabs_idempotency_keys_expires_at ON slabs_idempotency_keys(expires_at);

CREATE TABLE IF NOT EXISTS slabs_audit_log (
    id TEXT PRIMARY KEY NOT NULL,
    actor_id TEXT,
    action TEXT NOT NULL,
    target_type TEXT NOT NULL,
    target_id TEXT NOT NULL,
    metadata_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_slabs_audit_log_target ON slabs_audit_log (target_type, target_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_slabs_audit_log_created_at ON slabs_audit_log (created_at DESC);

CREATE TABLE IF NOT EXISTS slabs_incidents (
    id TEXT PRIMARY KEY,
    fingerprint TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    source_file TEXT NOT NULL,
    route_pattern TEXT,
    status_code INTEGER,
    error_message TEXT NOT NULL,
    detail TEXT,
    context_json TEXT NOT NULL,
    git_sha TEXT,
    occurrences INTEGER NOT NULL DEFAULT 1,
    status TEXT NOT NULL DEFAULT 'open',
    resolved_in_sha TEXT,
    recent_occurrences_json TEXT NOT NULL DEFAULT '[]',
    first_seen_at TEXT NOT NULL,
    last_seen_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_slabs_incidents_status_seen
    ON slabs_incidents (status, last_seen_at DESC);
CREATE INDEX IF NOT EXISTS idx_slabs_incidents_last_seen
    ON slabs_incidents (last_seen_at DESC);
";

/// Converts untrusted user search text into an FTS5 prefix-AND `MATCH` expression.
///
/// Splits on whitespace, strips `"` and ASCII control characters (including `\0`), caps
/// each token to 64 characters, keeps at most 16 tokens, wraps each remaining token as
/// `"token"*`, and joins them with `AND`.
/// Returns `None` when the input contains no non-empty tokens after sanitization (for example
/// blank strings or quote-only strings like `"""`). Callers should branch on `!raw.trim().is_empty()`
/// first so non-empty inputs that yield `None` return zero matches instead of falling back to an
/// unfiltered query.
#[must_use]
pub fn fts5_query(raw: &str) -> Option<String> {
    let terms: Vec<String> = raw
        .split_whitespace()
        .map(|tok| {
            tok.chars()
                .filter(|&ch| ch != '"' && !ch.is_ascii_control())
                .take(64)
                .collect::<String>()
        })
        .filter(|tok| !tok.is_empty())
        .take(16)
        .map(|tok| format!("\"{tok}\"*"))
        .collect();
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" AND "))
    }
}

/// Query parameters for cursor-based (keyset) pagination.
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct Pagination {
    /// Requested maximum number of items per page.
    pub limit: Option<u32>,
    /// Opaque cursor returned as `next_cursor` by the previous page.
    pub cursor: Option<String>,
}

impl Pagination {
    /// Resolves the page size, clamping it between `1` and `max_limit.max(1)`.
    ///
    /// Falls back to `default_limit` when [`Pagination::limit`] is `None`.
    #[must_use]
    pub fn clamped_limit(&self, default_limit: u32, max_limit: u32) -> i64 {
        let upper = max_limit.max(1);
        let raw = self.limit.unwrap_or(default_limit);
        i64::from(raw.clamp(1, upper))
    }

    /// Returns `clamped_limit + 1` so callers can detect whether more rows exist without a `COUNT(*)`.
    #[must_use]
    pub fn fetch_limit(&self, default_limit: u32, max_limit: u32) -> i64 {
        self.clamped_limit(default_limit, max_limit) + 1
    }
}

/// One page of cursor-paginated results.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CursorPage<T> {
    /// Items returned for the current page.
    pub items: Vec<T>,
    /// Cursor of the last item when more rows exist, or `None` on the final page.
    pub next_cursor: Option<String>,
    /// Whether additional rows exist beyond this page.
    pub has_more: bool,
}

impl<T> CursorPage<T> {
    /// Builds a [`CursorPage`] from rows fetched with `LIMIT (limit + 1)`.
    ///
    /// Truncates `rows` to `limit`, sets `has_more` when an extra row was present,
    /// and computes `next_cursor` from the last retained row via `cursor_fn`.
    #[must_use]
    pub fn from_rows(mut rows: Vec<T>, limit: usize, cursor_fn: impl Fn(&T) -> String) -> Self {
        let has_more = rows.len() > limit;
        if has_more {
            rows.truncate(limit);
        }
        let next_cursor = if has_more {
            rows.last().map(cursor_fn)
        } else {
            None
        };
        Self {
            items: rows,
            next_cursor,
            has_more,
        }
    }
}

/// Persisted audit event row stored in `slabs_audit_log`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct AuditEntry {
    /// Prefixed audit entry identifier (`aud_<ulid>`).
    pub id: String,
    /// Optional identifier of the user or service that performed the action.
    pub actor_id: Option<String>,
    /// Action name describing what happened (for example `"room.archived"`).
    pub action: String,
    /// Logical type of the affected resource (for example `"room"`).
    pub target_type: String,
    /// Identifier of the affected resource.
    pub target_id: String,
    /// JSON-serialized metadata payload attached to the audit event.
    pub metadata_json: String,
    /// RFC 3339 UTC timestamp when the audit entry was created.
    pub created_at: String,
}

/// Transactional audit log backed by the `slabs_audit_log` system table.
#[derive(Debug, Clone)]
pub struct AuditLog {
    db: Db,
    clock: slabs_core::Clock,
}

impl AuditLog {
    /// Creates an [`AuditLog`] handle backed by `db`.
    #[must_use]
    pub fn new(db: Db) -> Self {
        Self {
            db,
            clock: slabs_core::Clock::system(),
        }
    }

    /// Attaches an injectable [`slabs_core::Clock`] for deterministic timestamps in tests.
    #[must_use]
    pub fn with_clock(mut self, clock: slabs_core::Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Inserts an audit entry inside an open `SQLite` transaction so it commits or rolls back atomically.
    ///
    /// Returns the generated `aud_<ulid>` identifier.
    pub async fn record_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        actor_id: Option<&str>,
        action: &str,
        target_type: &str,
        target_id: &str,
        metadata: &serde_json::Value,
    ) -> SlabResult<String> {
        let id = slabs_core::id::new("aud");
        let created_at = self.clock.now_rfc3339();
        let metadata_json = serde_json::to_string(metadata)
            .map_err(|e| SlabError::internal(format!("failed to serialize audit metadata: {e}")))?;

        sqlx::query(
            "INSERT INTO slabs_audit_log (id, actor_id, action, target_type, target_id, metadata_json, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(actor_id)
        .bind(action)
        .bind(target_type)
        .bind(target_id)
        .bind(&metadata_json)
        .bind(&created_at)
        .execute(&mut **tx)
        .await?;

        Ok(id)
    }

    /// Lists up to `limit` (clamped to `1..=500`) most recent audit entries for a specific
    /// `(target_type, target_id)` on the read pool.
    pub async fn list_for_target(
        &self,
        target_type: &str,
        target_id: &str,
        limit: i64,
    ) -> SlabResult<Vec<AuditEntry>> {
        let limit = limit.clamp(1, 500);
        let rows: Vec<AuditEntry> = sqlx::query_as(
            "SELECT id, actor_id, action, target_type, target_id, metadata_json, created_at
             FROM slabs_audit_log
             WHERE target_type = ? AND target_id = ?
             ORDER BY created_at DESC, id DESC
             LIMIT ?",
        )
        .bind(target_type)
        .bind(target_id)
        .bind(limit)
        .fetch_all(self.db.reader())
        .await?;
        Ok(rows)
    }

    /// Lists up to `limit` (clamped to `1..=500`) most recent audit entries across all targets
    /// on the read pool.
    pub async fn list_recent(&self, limit: i64) -> SlabResult<Vec<AuditEntry>> {
        let limit = limit.clamp(1, 500);
        let rows: Vec<AuditEntry> = sqlx::query_as(
            "SELECT id, actor_id, action, target_type, target_id, metadata_json, created_at
             FROM slabs_audit_log
             ORDER BY created_at DESC, id DESC
             LIMIT ?",
        )
        .bind(limit)
        .fetch_all(self.db.reader())
        .await?;
        Ok(rows)
    }

    /// Delete `slabs_audit_log` rows older than `retention_days` days using `self.clock`.
    ///
    /// Passing `0` disables pruning and returns `Ok(0)`.
    pub async fn purge_older_than(&self, retention_days: u64) -> SlabResult<u64> {
        if retention_days == 0 {
            return Ok(0);
        }
        let days = i64::try_from(retention_days)
            .map_err(|_| SlabError::bad_request("audit retention_days overflow"))?;
        let cutoff = days
            .checked_mul(86_400)
            .and_then(|secs| self.clock.now().checked_sub(time::Duration::seconds(secs)))
            .ok_or_else(|| SlabError::bad_request("audit retention_days overflow"))?;
        let cutoff_str = format_rfc3339(cutoff);
        let res = sqlx::query("DELETE FROM slabs_audit_log WHERE created_at < ?")
            .bind(&cutoff_str)
            .execute(self.db.pool())
            .await?;
        Ok(res.rows_affected())
    }
}

const MAX_INCIDENT_ERROR_BYTES: usize = 1024;
const MAX_INCIDENT_DETAIL_BYTES: usize = 4096;
const MAX_RECENT_OCCURRENCES: usize = 10;

fn append_recent_occurrence(existing_json: &str, snapshot: serde_json::Value) -> String {
    let mut items =
        serde_json::from_str::<Vec<serde_json::Value>>(existing_json).unwrap_or_default();
    items.push(snapshot);
    if items.len() > MAX_RECENT_OCCURRENCES {
        let drain_count = items.len() - MAX_RECENT_OCCURRENCES;
        items.drain(..drain_count);
    }
    serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_owned())
}

fn truncate_utf8(input: &str, max_bytes: usize) -> &str {
    if input.len() <= max_bytes {
        return input;
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    &input[..end]
}

fn sanitize_incident_line(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = true;
    for ch in input.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Persisted runtime incident row stored in `slabs_incidents`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct IncidentRecord {
    /// Prefixed incident identifier (`inc_<ulid>`).
    pub id: String,
    /// Deterministic SHA-256 deduplication fingerprint.
    pub fingerprint: String,
    /// Incident category (for example `"panic"`, `"http_5xx"`, `"slow_request"`, `"job_dead"`, `"slow_job"`, or `"client_error"`).
    pub kind: String,
    /// Source file associated with the incident (for example `"slabs/rooms/send_message.rs"`, `"jobs/send_email.rs"`, or `"browser"`).
    pub source_file: String,
    /// Optional matched HTTP route pattern or job/browser path.
    pub route_pattern: Option<String>,
    /// Optional HTTP status code associated with the incident.
    pub status_code: Option<i64>,
    /// Truncated error summary (at most 1024 UTF-8 bytes).
    pub error_message: String,
    /// Optional extended diagnostic detail (at most 4096 UTF-8 bytes).
    pub detail: Option<String>,
    /// JSON-serialized redacted diagnostic context.
    pub context_json: String,
    /// Optional Git commit SHA active when the incident was last observed.
    pub git_sha: Option<String>,
    /// Number of times this fingerprinted incident has occurred.
    pub occurrences: i64,
    /// Lifecycle state (`"open"`, `"resolved"`, or `"reopened"`).
    pub status: String,
    /// Optional Git commit SHA recorded when the incident was resolved.
    pub resolved_in_sha: Option<String>,
    /// JSON array of the last 10 occurrence snapshots (`seen_at`, `git_sha`, `request_id`, `latency_ms`).
    pub recent_occurrences_json: String,
    /// Fixed-width UTC RFC 3339 timestamp when the incident was first recorded.
    pub first_seen_at: String,
    /// Fixed-width UTC RFC 3339 timestamp when the incident was most recently updated.
    pub last_seen_at: String,
}

/// Lifecycle outcome returned when recording an incident via [`Incidents::record_with_outcome`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IncidentOutcome {
    /// A brand-new incident row was inserted.
    Opened,
    /// A previously resolved incident recurred and was transitioned to `"reopened"`.
    Reopened,
    /// An already-active (`"open"` or `"reopened"`) incident matched the fingerprint and had its occurrence count incremented.
    Incremented,
}

/// Input payload for recording a deduplicated runtime incident in `slabs_incidents`.
#[derive(Debug, Clone)]
pub struct IncidentInput {
    /// Incident category (for example `"panic"`, `"http_5xx"`, `"slow_request"`, `"job_dead"`, `"slow_job"`, `"client_error"`, or `"user_bug_report"`).
    pub kind: String,
    /// Source file owning the failing or slow code path.
    pub source_file: String,
    /// Optional matched HTTP route pattern or path.
    pub route_pattern: Option<String>,
    /// Optional HTTP status code.
    pub status_code: Option<i64>,
    /// Error or bottleneck summary (truncated to 1024 UTF-8 bytes on persistence).
    pub error_message: String,
    /// Optional extended diagnostic detail (truncated to 4096 UTF-8 bytes on persistence).
    pub detail: Option<String>,
    /// Redacted structured JSON context attached to the incident.
    pub context_json: serde_json::Value,
    /// Optional Git commit SHA active when the incident occurred.
    pub git_sha: Option<String>,
    /// Optional explicit deduplication fingerprint override.
    ///
    /// When `None`, the fingerprint is derived deterministically from `(kind, source_file,
    /// route_pattern, error_message)` — except for `"user_bug_report"`, which includes a unique
    /// nonce so each user bug report creates a distinct open record unless explicitly fingerprinted.
    pub custom_fingerprint: Option<String>,
}

/// Deduplicated runtime incident store backed by the `slabs_incidents` system table.
#[derive(Debug, Clone)]
pub struct Incidents {
    db: Db,
    clock: slabs_core::Clock,
}

impl Incidents {
    /// Creates an [`Incidents`] handle backed by `db`.
    #[must_use]
    pub fn new(db: Db) -> Self {
        Self {
            db,
            clock: slabs_core::Clock::system(),
        }
    }

    /// Attaches an injectable [`slabs_core::Clock`] for deterministic timestamps and stale-incident expiry tests.
    #[must_use]
    pub fn with_clock(mut self, clock: slabs_core::Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Atomically records or deduplicates an incident and returns its exact [`IncidentOutcome`].
    ///
    /// Uses `input.custom_fingerprint` when provided (hashed under a domain prefix so fingerprints
    /// remain fixed-width SHA-256 hex). Otherwise derives the fingerprint deterministically from
    /// `(kind, source_file, route_pattern, error_message)`, appending a unique nonce when
    /// `kind == "user_bug_report"` so individual user bug reports remain distinct.
    ///
    /// Strips control characters and collapses `error_message` onto a single line, truncates
    /// `error_message` to 1024 bytes and `detail` to 4096 bytes on UTF-8 character boundaries, and
    /// upserts inside a `BEGIN IMMEDIATE` transaction.
    pub async fn record_with_outcome(
        &self,
        input: IncidentInput,
    ) -> SlabResult<(IncidentRecord, IncidentOutcome)> {
        let sanitized_error_message = sanitize_incident_line(&input.error_message);
        let redacted_error_message = slabs_core::redact::redact_text(&sanitized_error_message);
        let redacted_detail = input.detail.as_deref().map(slabs_core::redact::redact_text);
        let redacted_context = slabs_core::redact::redact_json(&input.context_json);

        let fingerprint = if let Some(custom) = input
            .custom_fingerprint
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            slabs_core::fingerprint(&["custom", custom])
        } else if input.kind == "user_bug_report" {
            let nonce = slabs_core::id::new("bug");
            slabs_core::fingerprint(&[
                &input.kind,
                &input.source_file,
                input.route_pattern.as_deref().unwrap_or(""),
                &redacted_error_message,
                &nonce,
            ])
        } else {
            slabs_core::fingerprint(&[
                &input.kind,
                &input.source_file,
                input.route_pattern.as_deref().unwrap_or(""),
                &redacted_error_message,
            ])
        };
        let error_message =
            truncate_utf8(&redacted_error_message, MAX_INCIDENT_ERROR_BYTES).to_owned();
        let detail = redacted_detail
            .as_deref()
            .map(|d| truncate_utf8(d, MAX_INCIDENT_DETAIL_BYTES).to_owned());
        let context_json = serde_json::to_string(&redacted_context).map_err(|e| {
            SlabError::internal(format!("failed to serialize incident context: {e}"))
        })?;
        let now = self.clock.now_rfc3339();
        let occurrence_snapshot = serde_json::json!({
            "seen_at": now,
            "git_sha": input.git_sha,
            "request_id": redacted_context.get("request_id"),
            "latency_ms": redacted_context.get("latency_ms"),
        });

        let mut tx = self.db.begin().await?;
        let existing: Option<IncidentRecord> = sqlx::query_as(
            "SELECT id, fingerprint, kind, source_file, route_pattern, status_code, error_message,
                    detail, context_json, git_sha, occurrences, status, resolved_in_sha,
                    recent_occurrences_json, first_seen_at, last_seen_at
             FROM slabs_incidents
             WHERE fingerprint = ?",
        )
        .bind(&fingerprint)
        .fetch_optional(&mut *tx)
        .await?;

        let (record, outcome) = if let Some(prev) = existing {
            let reopened = prev.status == "resolved";
            let next_status = if reopened {
                "reopened".to_owned()
            } else {
                prev.status.clone()
            };
            let next_resolved_in_sha = if reopened {
                None
            } else {
                prev.resolved_in_sha.clone()
            };
            let next_occurrences = prev.occurrences + 1;
            let next_recent_occurrences_json =
                append_recent_occurrence(&prev.recent_occurrences_json, occurrence_snapshot);

            sqlx::query(
                "UPDATE slabs_incidents
                 SET occurrences = ?,
                     last_seen_at = ?,
                     detail = ?,
                     context_json = ?,
                     git_sha = ?,
                     status = ?,
                     resolved_in_sha = ?,
                     recent_occurrences_json = ?
                 WHERE id = ?",
            )
            .bind(next_occurrences)
            .bind(&now)
            .bind(&detail)
            .bind(&context_json)
            .bind(&input.git_sha)
            .bind(&next_status)
            .bind(&next_resolved_in_sha)
            .bind(&next_recent_occurrences_json)
            .bind(&prev.id)
            .execute(&mut *tx)
            .await?;

            let updated = IncidentRecord {
                id: prev.id,
                fingerprint: prev.fingerprint,
                kind: prev.kind,
                source_file: prev.source_file,
                route_pattern: prev.route_pattern,
                status_code: prev.status_code,
                error_message: prev.error_message,
                detail,
                context_json,
                git_sha: input.git_sha,
                occurrences: next_occurrences,
                status: next_status,
                resolved_in_sha: next_resolved_in_sha,
                recent_occurrences_json: next_recent_occurrences_json,
                first_seen_at: prev.first_seen_at,
                last_seen_at: now,
            };
            let outcome = if reopened {
                IncidentOutcome::Reopened
            } else {
                IncidentOutcome::Incremented
            };
            (updated, outcome)
        } else {
            let id = slabs_core::id::new("inc");
            let recent_occurrences_json = append_recent_occurrence("[]", occurrence_snapshot);
            sqlx::query(
                "INSERT INTO slabs_incidents (
                     id, fingerprint, kind, source_file, route_pattern, status_code,
                     error_message, detail, context_json, git_sha, occurrences,
                     status, resolved_in_sha, recent_occurrences_json, first_seen_at, last_seen_at
                 )
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, 'open', NULL, ?, ?, ?)",
            )
            .bind(&id)
            .bind(&fingerprint)
            .bind(&input.kind)
            .bind(&input.source_file)
            .bind(&input.route_pattern)
            .bind(input.status_code)
            .bind(&error_message)
            .bind(&detail)
            .bind(&context_json)
            .bind(&input.git_sha)
            .bind(&recent_occurrences_json)
            .bind(&now)
            .bind(&now)
            .execute(&mut *tx)
            .await?;

            let inserted = IncidentRecord {
                id,
                fingerprint,
                kind: input.kind,
                source_file: input.source_file,
                route_pattern: input.route_pattern,
                status_code: input.status_code,
                error_message,
                detail,
                context_json,
                git_sha: input.git_sha,
                occurrences: 1,
                status: "open".to_owned(),
                resolved_in_sha: None,
                recent_occurrences_json,
                first_seen_at: now.clone(),
                last_seen_at: now,
            };
            (inserted, IncidentOutcome::Opened)
        };

        tx.commit().await?;
        Ok((record, outcome))
    }

    /// Atomically records or deduplicates an incident by deterministic fingerprint.
    ///
    /// Delegates to [`Incidents::record_with_outcome`], returning `(record, is_new_or_reopened)`,
    /// where the boolean is `true` for [`IncidentOutcome::Opened`] or [`IncidentOutcome::Reopened`].
    pub async fn record(&self, input: IncidentInput) -> SlabResult<(IncidentRecord, bool)> {
        let (record, outcome) = self.record_with_outcome(input).await?;
        Ok((
            record,
            matches!(outcome, IncidentOutcome::Opened | IncidentOutcome::Reopened),
        ))
    }

    /// Lists up to `limit` (clamped to `1..=500`) incidents ordered by `last_seen_at DESC` on the read pool.
    ///
    /// - `None` or `Some("active")`: returns active incidents (`status IN ('open', 'reopened')`).
    /// - `Some("open")`, `Some("reopened")`, or `Some("resolved")`: returns exact status matches.
    /// - `Some("all")`: returns incidents across all lifecycle states.
    pub async fn list(&self, status: Option<&str>, limit: i64) -> SlabResult<Vec<IncidentRecord>> {
        let limit = limit.clamp(1, 500);
        let filter = status.map(str::trim).filter(|s| !s.is_empty());

        let rows: Vec<IncidentRecord> = match filter {
            None => {
                sqlx::query_as(
                    "SELECT id, fingerprint, kind, source_file, route_pattern, status_code, error_message,
                            detail, context_json, git_sha, occurrences, status, resolved_in_sha,
                            recent_occurrences_json, first_seen_at, last_seen_at
                     FROM slabs_incidents
                     WHERE status IN ('open', 'reopened')
                     ORDER BY last_seen_at DESC, id DESC
                     LIMIT ?",
                )
                .bind(limit)
                .fetch_all(self.db.reader())
                .await?
            }
            Some(st) if st.eq_ignore_ascii_case("active") => {
                sqlx::query_as(
                    "SELECT id, fingerprint, kind, source_file, route_pattern, status_code, error_message,
                            detail, context_json, git_sha, occurrences, status, resolved_in_sha,
                            recent_occurrences_json, first_seen_at, last_seen_at
                     FROM slabs_incidents
                     WHERE status IN ('open', 'reopened')
                     ORDER BY last_seen_at DESC, id DESC
                     LIMIT ?",
                )
                .bind(limit)
                .fetch_all(self.db.reader())
                .await?
            }
            Some(st) if st.eq_ignore_ascii_case("all") => {
                sqlx::query_as(
                    "SELECT id, fingerprint, kind, source_file, route_pattern, status_code, error_message,
                            detail, context_json, git_sha, occurrences, status, resolved_in_sha,
                            recent_occurrences_json, first_seen_at, last_seen_at
                     FROM slabs_incidents
                     ORDER BY last_seen_at DESC, id DESC
                     LIMIT ?",
                )
                .bind(limit)
                .fetch_all(self.db.reader())
                .await?
            }
            Some(st) => {
                sqlx::query_as(
                    "SELECT id, fingerprint, kind, source_file, route_pattern, status_code, error_message,
                            detail, context_json, git_sha, occurrences, status, resolved_in_sha,
                            recent_occurrences_json, first_seen_at, last_seen_at
                     FROM slabs_incidents
                     WHERE status = ?
                     ORDER BY last_seen_at DESC, id DESC
                     LIMIT ?",
                )
                .bind(st)
                .bind(limit)
                .fetch_all(self.db.reader())
                .await?
            }
        };
        Ok(rows)
    }

    /// Fetches a single incident by its `inc_<ulid>` identifier on the read pool.
    pub async fn get(&self, id: &str) -> SlabResult<Option<IncidentRecord>> {
        let row: Option<IncidentRecord> = sqlx::query_as(
            "SELECT id, fingerprint, kind, source_file, route_pattern, status_code, error_message,
                    detail, context_json, git_sha, occurrences, status, resolved_in_sha,
                    recent_occurrences_json, first_seen_at, last_seen_at
             FROM slabs_incidents
             WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(self.db.reader())
        .await?;
        Ok(row)
    }

    /// Marks an incident as `"resolved"` with an optional `resolved_in_sha`, updating `last_seen_at`.
    ///
    /// Returns `true` if a matching row was updated, or `false` if `id` does not exist.
    pub async fn resolve(&self, id: &str, resolved_in_sha: Option<&str>) -> SlabResult<bool> {
        let res = sqlx::query(
            "UPDATE slabs_incidents
             SET status = 'resolved',
                 resolved_in_sha = ?
             WHERE id = ?",
        )
        .bind(resolved_in_sha)
        .bind(id)
        .execute(self.db.writer())
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Auto-resolves active (`"open"` or `"reopened"`) incidents whose `last_seen_at` is older
    /// than `stale_days` days, recording `resolved_in_sha = 'auto:stale'` when unset.
    ///
    /// Passing `0` disables auto-closing and returns `Ok(0)`. Returns the number of rows closed.
    pub async fn close_stale(&self, stale_days: u64) -> SlabResult<u64> {
        if stale_days == 0 {
            return Ok(0);
        }
        let days = i64::try_from(stale_days.min(3650)).unwrap_or(3650);
        let now_dt = self.clock.now();
        let cutoff_dt = now_dt
            .checked_sub(time::Duration::days(days))
            .ok_or_else(|| SlabError::internal("stale incident cutoff timestamp overflow"))?;
        let cutoff = format_rfc3339(cutoff_dt);
        let res = sqlx::query(
            "UPDATE slabs_incidents
             SET status = 'resolved',
                 resolved_in_sha = COALESCE(resolved_in_sha, 'auto:stale')
             WHERE status IN ('open', 'reopened')
               AND last_seen_at < ?",
        )
        .bind(&cutoff)
        .execute(self.db.writer())
        .await?;
        Ok(res.rows_affected())
    }

    /// Returns the number of currently active (`"open"` or `"reopened"`) incidents on the read pool.
    pub async fn count_open(&self) -> SlabResult<i64> {
        let (count,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM slabs_incidents WHERE status IN ('open', 'reopened')",
        )
        .fetch_one(self.db.reader())
        .await?;
        Ok(count)
    }

    /// Partitions attachment `blob_id`s referenced in `slabs_incidents.context_json` into
    /// `(preserved_blob_ids, stale_resolved_blob_ids)` using `retention_days`.
    ///
    /// - `preserved_blob_ids` holds every `blob_id` referenced by an active (`status != 'resolved'`)
    ///   incident, or by a `resolved` incident whose `last_seen_at` is within `retention_days`.
    /// - `stale_resolved_blob_ids` holds every `blob_id` referenced by a `resolved` incident older
    ///   than `retention_days` that is not also in `preserved_blob_ids`.
    ///
    /// Passing `0` disables retention pruning and returns empty sets.
    pub async fn partition_attachment_blobs(
        &self,
        retention_days: u64,
    ) -> SlabResult<(HashSet<String>, HashSet<String>)> {
        if retention_days == 0 {
            return Ok((HashSet::new(), HashSet::new()));
        }
        let days = i64::try_from(retention_days.min(3650)).unwrap_or(3650);
        let cutoff_dt = self
            .clock
            .now()
            .checked_sub(time::Duration::days(days))
            .ok_or_else(|| SlabError::internal("incident retention cutoff timestamp overflow"))?;
        let cutoff = format_rfc3339(cutoff_dt);

        let rows: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT status, last_seen_at, context_json
             FROM slabs_incidents
             WHERE context_json LIKE '%blob_id%'",
        )
        .fetch_all(self.db.reader())
        .await?;

        let mut preserved = HashSet::new();
        let mut stale_resolved = HashSet::new();

        for (status, last_seen_at, context_json) in rows {
            let blob_ids = extract_attachment_blob_ids(&context_json);
            if blob_ids.is_empty() {
                continue;
            }
            let is_stale_resolved = status == "resolved" && last_seen_at.as_str() < cutoff.as_str();
            if is_stale_resolved {
                stale_resolved.extend(blob_ids);
            } else {
                preserved.extend(blob_ids);
            }
        }

        stale_resolved.retain(|id| !preserved.contains(id));
        Ok((preserved, stale_resolved))
    }
}

fn extract_attachment_blob_ids(context_json: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(context_json) else {
        return Vec::new();
    };
    let Some(items) = val.get("attachments").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| item.get("blob_id").and_then(serde_json::Value::as_str))
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

/// Target WAL size (~1,000 4 KiB pages) at which the background checkpointer runs `PASSIVE`.
pub const WAL_PASSIVE_BYTES: u64 = 4 * 1024 * 1024;

/// Ceiling WAL size (~10,000 4 KiB pages) at which the background checkpointer runs `RESTART`
/// to prevent unbounded WAL growth under sustained writes.
pub const WAL_RESTART_BYTES: u64 = 40 * 1024 * 1024;

/// Result returned by `PRAGMA wal_checkpoint(PASSIVE | RESTART | TRUNCATE)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalCheckpointStats {
    /// Non-zero if the checkpoint was blocked by a busy reader/writer.
    pub busy: i64,
    /// Total number of frames currently in the WAL file.
    pub log_frames: i64,
    /// Number of WAL frames copied back into the main database file.
    pub checkpointed_frames: i64,
}

fn is_memory_sqlite_url(database_url: &str) -> bool {
    let trimmed = database_url.trim();
    trimmed.eq_ignore_ascii_case("sqlite::memory:")
        || trimmed.eq_ignore_ascii_case("sqlite://:memory:")
        || trimmed.contains("mode=memory")
}

fn sqlite_wal_path(database_url: &str) -> Option<PathBuf> {
    if is_memory_sqlite_url(database_url) {
        return None;
    }
    let trimmed = database_url.trim();
    let without_scheme = trimmed
        .strip_prefix("sqlite://")
        .or_else(|| trimmed.strip_prefix("sqlite:"))
        .unwrap_or(trimmed);
    let without_file = without_scheme
        .strip_prefix("file://")
        .or_else(|| without_scheme.strip_prefix("file:"))
        .unwrap_or(without_scheme);
    let path_part = without_file.split('?').next().unwrap_or(without_file);
    if path_part.is_empty() || path_part == ":memory:" {
        return None;
    }
    let mut wal = path_part.to_string();
    wal.push_str("-wal");
    Some(PathBuf::from(wal))
}

/// `SQLite` database adapter tuned for concurrent WAL workloads.
///
/// Holds three pools on file-backed databases:
/// - A single-connection writer pool (`max_connections(1)`) used by [`SqliteAdapter::writer`], [`SqliteAdapter::pool`], and [`SqliteAdapter::begin`] (`BEGIN IMMEDIATE`), with `wal_autocheckpoint = 0` so HTTP write requests never stall on synchronous checkpoints.
/// - A 16-connection read-only pool used by [`SqliteAdapter::reader`] for parallel `SELECT` queries.
/// - A dedicated 1-connection checkpointer pool used by [`SqliteAdapter::spawn_wal_checkpointer_with_shutdown`] to run non-blocking `PASSIVE` checkpoints (and a `RESTART` safety ceiling at [`WAL_RESTART_BYTES`]).
///
/// In-memory databases (`sqlite::memory:` or `mode=memory`) share the single writer pool for both reads and writes.
#[derive(Debug, Clone)]
pub struct SqliteAdapter {
    read_pool: SqlitePool,
    write_pool: SqlitePool,
    checkpoint_pool: Option<SqlitePool>,
    wal_path: Option<PathBuf>,
}

impl SqliteAdapter {
    /// Connects to a `SQLite` database with tuned WAL pragmas and split read/write pools.
    ///
    /// Creates the database file when missing and enables `foreign_keys = ON`, `synchronous = NORMAL`,
    /// `cache_size = -64000`, `temp_store = MEMORY`, `trusted_schema = OFF`, and `secure_delete = ON`.
    /// File-backed databases also enable `journal_mode = WAL`, `wal_autocheckpoint = 0`,
    /// `mmap_size = 268435456`, a separate 16-connection read-only pool, and a dedicated 1-connection
    /// WAL checkpointer pool. Returns [`SlabError::Internal`] if `database_url` cannot be parsed.
    pub async fn connect(database_url: &str) -> SlabResult<Self> {
        let is_memory = is_memory_sqlite_url(database_url);

        let mut write_opts = SqliteConnectOptions::from_str(database_url)
            .map_err(|e| SlabError::internal(format!("invalid DATABASE_URL: {e}")))?
            .create_if_missing(true)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(10))
            .synchronous(SqliteSynchronous::Normal)
            .pragma("cache_size", "-64000")
            .pragma("temp_store", "MEMORY")
            .pragma("trusted_schema", "OFF")
            .pragma("secure_delete", "ON");

        if !is_memory {
            write_opts = write_opts
                .journal_mode(SqliteJournalMode::Wal)
                .pragma("wal_autocheckpoint", "0")
                .pragma("mmap_size", "268435456");
        }

        // Single dedicated writer guarantees serialized writes without SQLITE_BUSY thrashing.
        let write_pool = SqlitePoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_secs(10))
            .connect_with(write_opts)
            .await?;

        let (read_pool, checkpoint_pool, wal_path) = if is_memory {
            // In-memory SQLite databases are per-connection, so share the single pool in tests.
            (write_pool.clone(), None, None)
        } else {
            let read_opts = SqliteConnectOptions::from_str(database_url)
                .map_err(|e| SlabError::internal(format!("invalid DATABASE_URL: {e}")))?
                .read_only(true)
                .foreign_keys(true)
                .busy_timeout(Duration::from_secs(5))
                .pragma("cache_size", "-8000")
                .pragma("temp_store", "MEMORY")
                .pragma("trusted_schema", "OFF")
                .pragma("mmap_size", "268435456");

            let read_pool = SqlitePoolOptions::new()
                .max_connections(16)
                .acquire_timeout(Duration::from_secs(5))
                .connect_with(read_opts)
                .await?;

            let ckpt_opts = SqliteConnectOptions::from_str(database_url)
                .map_err(|e| SlabError::internal(format!("invalid DATABASE_URL: {e}")))?
                .foreign_keys(true)
                .busy_timeout(Duration::from_secs(5))
                .pragma("wal_autocheckpoint", "0");

            let checkpoint_pool = SqlitePoolOptions::new()
                .max_connections(1)
                .acquire_timeout(Duration::from_secs(5))
                .connect_with(ckpt_opts)
                .await?;

            (
                read_pool,
                Some(checkpoint_pool),
                sqlite_wal_path(database_url),
            )
        };

        Ok(Self {
            read_pool,
            write_pool,
            checkpoint_pool,
            wal_path,
        })
    }

    /// Returns the default pool, which aliases the single-connection writer pool.
    #[must_use]
    pub fn pool(&self) -> &SqlitePool {
        &self.write_pool
    }

    /// Returns the concurrent read-only WAL pool (up to 16 connections on file-backed databases).
    #[must_use]
    pub fn reader(&self) -> &SqlitePool {
        &self.read_pool
    }

    /// Returns the dedicated single-connection writer pool (`max_connections(1)`).
    #[must_use]
    pub fn writer(&self) -> &SqlitePool {
        &self.write_pool
    }

    /// Opens an explicit `BEGIN IMMEDIATE` transaction on the single writer connection.
    pub async fn begin(&self) -> SlabResult<Transaction<'_, Sqlite>> {
        Ok(self.write_pool.begin_with("BEGIN IMMEDIATE").await?)
    }

    /// Ensures an existing `SQLite` system table has `column` (adding it if absent).
    async fn ensure_sqlite_column(
        &self,
        table: &'static str,
        column: &'static str,
        column_def: &'static str,
    ) -> SlabResult<()> {
        let query = format!("SELECT name FROM pragma_table_info('{table}')");
        // slabs:allow-dynamic-sql: `table` is a framework literal, never request data.
        let cols: Vec<(String,)> = sqlx::query_as(AssertSqlSafe(query))
            .fetch_all(&self.write_pool)
            .await?;
        if !cols.is_empty() && !cols.iter().any(|(name,)| name == column) {
            let alter = format!("ALTER TABLE {table} ADD COLUMN {column} {column_def}");
            // slabs:allow-dynamic-sql: `table`, `column`, and `column_def` are framework literals.
            sqlx::raw_sql(AssertSqlSafe(alter))
                .execute(&self.write_pool)
                .await?;
        }
        Ok(())
    }

    /// Executes [`SYSTEM_SCHEMA_SQL`] against the writer pool to create all 12 system tables idempotently,
    /// upgrading legacy `slabs_access_tokens`, `slabs_jobs`, `slabs_idempotency_keys`, `slabs_blobs`,
    /// `slabs_mail_outbox`, `slabs_incidents`, `slabs_webhooks`, and `slabs_magic_links` tables in place when needed.
    pub async fn init_system_tables(&self) -> SlabResult<()> {
        self.ensure_sqlite_column("slabs_access_tokens", "scope", "TEXT")
            .await?;
        self.ensure_sqlite_column("slabs_jobs", "locked_until", "TEXT")
            .await?;
        self.ensure_sqlite_column("slabs_idempotency_keys", "expires_at", "TEXT")
            .await?;
        self.ensure_sqlite_column("slabs_blobs", "scope", "TEXT")
            .await?;
        self.ensure_sqlite_column("slabs_mail_outbox", "scope", "TEXT")
            .await?;
        self.ensure_sqlite_column(
            "slabs_incidents",
            "recent_occurrences_json",
            "TEXT NOT NULL DEFAULT '[]'",
        )
        .await?;
        self.ensure_sqlite_column(
            "slabs_webhooks",
            "consecutive_failures",
            "INTEGER NOT NULL DEFAULT 0",
        )
        .await?;
        self.ensure_sqlite_column("slabs_webhooks", "disabled_at", "TEXT")
            .await?;
        self.ensure_sqlite_column(
            "slabs_magic_links",
            "failed_attempts",
            "INTEGER NOT NULL DEFAULT 0",
        )
        .await?;
        self.ensure_sqlite_column(
            "slabs_magic_links",
            "max_attempts",
            "INTEGER NOT NULL DEFAULT 5",
        )
        .await?;
        self.ensure_sqlite_column(
            "slabs_magic_links",
            "lockout_secs",
            "INTEGER NOT NULL DEFAULT 900",
        )
        .await?;
        self.ensure_sqlite_column("slabs_magic_links", "failures_reset_at", "TEXT")
            .await?;
        sqlx::raw_sql(SYSTEM_SCHEMA_SQL)
            .execute(&self.write_pool)
            .await?;
        Ok(())
    }

    /// Creates system tables if missing and runs all pending migrations from `migrator` on the writer pool.
    pub async fn migrate(&self, migrator: &Migrator) -> SlabResult<()> {
        self.init_system_tables().await?;
        migrator
            .run(&self.write_pool)
            .await
            .map_err(|e| SlabError::internal(format!("migration failed: {e}")))?;
        Ok(())
    }

    /// Creates system tables if missing and runs all SQL migrations located in `dir` on the writer pool.
    pub async fn migrate_dir(&self, dir: &Path) -> SlabResult<()> {
        self.init_system_tables().await?;
        let migrator = Migrator::new(dir)
            .await
            .map_err(|e| SlabError::internal(format!("failed to load migrations: {e}")))?;
        self.migrate(&migrator).await
    }

    /// Exports the domain `SQLite` schema DDL from `sqlite_master` on the read pool.
    ///
    /// Excludes internal `sqlite_%` and `_sqlx_%` objects, FTS5 shadow tables (`*_config`,
    /// `*_content`, `*_data`, `*_docsize`, `*_idx`), and framework-managed `slabs_*` system tables
    /// and `idx_slabs_*` indexes. When system tables are present, appends a concise 2-line footer
    /// comment listing them.
    pub async fn dump_schema_sql(&self) -> SlabResult<String> {
        self.dump_schema_sql_inner(false).await
    }

    /// Exports the full `SQLite` schema DDL from `sqlite_master` on the read pool, including
    /// framework-managed `slabs_*` system tables and `idx_slabs_*` indexes.
    ///
    /// Still excludes internal `sqlite_%` and `_sqlx_%` objects as well as FTS5 shadow tables
    /// (`*_config`, `*_content`, `*_data`, `*_docsize`, `*_idx`).
    pub async fn dump_full_schema_sql(&self) -> SlabResult<String> {
        self.dump_schema_sql_inner(true).await
    }

    async fn dump_schema_sql_inner(&self, include_system: bool) -> SlabResult<String> {
        const FTS5_SHADOW_SUFFIXES: [&str; 5] =
            ["_config", "_content", "_data", "_docsize", "_idx"];

        let fts5_tables: Vec<(String,)> = sqlx::query_as(
            "SELECT name
             FROM sqlite_master
             WHERE type = 'table'
               AND sql IS NOT NULL
               AND lower(sql) LIKE 'create virtual table%using fts5%'",
        )
        .fetch_all(&self.read_pool)
        .await?;

        let mut fts5_shadow_tables = HashSet::with_capacity(fts5_tables.len() * 5);
        for (table_name,) in fts5_tables {
            for suffix in FTS5_SHADOW_SUFFIXES {
                fts5_shadow_tables.insert(format!("{table_name}{suffix}"));
            }
        }

        let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT type, name, sql
             FROM sqlite_master
             WHERE sql IS NOT NULL
               AND name NOT LIKE 'sqlite_%'
               AND name NOT LIKE '_sqlx_%'
             ORDER BY
               CASE type
                 WHEN 'table' THEN 1
                 WHEN 'index' THEN 2
                 WHEN 'trigger' THEN 3
                 WHEN 'view' THEN 4
                 ELSE 5
               END,
               name ASC",
        )
        .fetch_all(&self.read_pool)
        .await?;

        let mut out = String::from(
            "-- Auto-generated by slabs-db (SQLite). Single-file schema truth for humans and agents.\n\n",
        );
        let mut skipped_system_tables = Vec::new();

        for (kind, name, sql) in rows {
            if kind == "table" && fts5_shadow_tables.contains(&name) {
                continue;
            }
            if !include_system {
                if kind == "table" && name.starts_with("slabs_") {
                    skipped_system_tables.push(name);
                    continue;
                }
                if kind == "index" && name.starts_with("idx_slabs_") {
                    continue;
                }
            }
            if let Some(stmt) = sql {
                out.push_str(stmt.trim());
                if !stmt.trim_end().ends_with(';') {
                    out.push(';');
                }
                out.push_str("\n\n");
            }
        }

        if !include_system && !skipped_system_tables.is_empty() {
            out.push_str(
                "-- Managed framework system tables (created automatically by slabs-db):\n-- ",
            );
            out.push_str(&skipped_system_tables.join(", "));
            out.push('\n');
        }

        Ok(out)
    }

    /// Reads a `.sql` file from disk asynchronously and executes its statements atomically inside a `SQLite` transaction.
    pub async fn execute_sql_file(&self, path: &Path) -> SlabResult<()> {
        let sql = tokio::fs::read_to_string(path).await.map_err(|e| {
            SlabError::internal(format!("failed to read SQL file {}: {e}", path.display()))
        })?;
        if sql.trim().is_empty() {
            return Ok(());
        }
        let mut tx = self.begin().await?;
        // slabs:allow-dynamic-sql: the app's own migration or schema file, not request data.
        sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Executes `SELECT 1` against the read pool to verify database connectivity.
    pub async fn ping(&self) -> SlabResult<()> {
        let _: (i64,) = sqlx::query_as("SELECT 1")
            .fetch_one(&self.read_pool)
            .await?;
        Ok(())
    }

    /// Runs `PRAGMA wal_checkpoint(PASSIVE)` on the dedicated checkpointer connection (without
    /// stalling active writers or readers).
    pub async fn checkpoint_passive(&self) -> SlabResult<WalCheckpointStats> {
        let pool = self.checkpoint_pool.as_ref().unwrap_or(&self.write_pool);
        let (busy, log_frames, checkpointed_frames): (i64, i64, i64) =
            sqlx::query_as("PRAGMA wal_checkpoint(PASSIVE)")
                .fetch_one(pool)
                .await?;
        Ok(WalCheckpointStats {
            busy,
            log_frames,
            checkpointed_frames,
        })
    }

    /// Runs `PRAGMA wal_checkpoint(RESTART)` on the dedicated checkpointer connection to bound WAL
    /// growth once the file crosses [`WAL_RESTART_BYTES`].
    pub async fn checkpoint_restart(&self) -> SlabResult<WalCheckpointStats> {
        let pool = self.checkpoint_pool.as_ref().unwrap_or(&self.write_pool);
        let (busy, log_frames, checkpointed_frames): (i64, i64, i64) =
            sqlx::query_as("PRAGMA wal_checkpoint(RESTART)")
                .fetch_one(pool)
                .await?;
        Ok(WalCheckpointStats {
            busy,
            log_frames,
            checkpointed_frames,
        })
    }

    /// Spawns a background WAL checkpointer task for file-backed `SQLite` databases that watches
    /// the `-wal` file size and runs `PASSIVE` checkpoints at [`WAL_PASSIVE_BYTES`] (and `RESTART`
    /// at [`WAL_RESTART_BYTES`]) off the HTTP write hot path.
    ///
    /// Returns `None` for in-memory databases. Exits cleanly when `shutdown` becomes `true`.
    #[must_use]
    pub fn spawn_wal_checkpointer_with_shutdown(
        &self,
        shutdown: &tokio::sync::watch::Receiver<bool>,
    ) -> Option<tokio::task::JoinHandle<()>> {
        let wal_path = self.wal_path.clone()?;
        let adapter = self.clone();
        let mut shutdown_rx = shutdown.clone();

        Some(tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(1));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            interval.tick().await;

            loop {
                tokio::select! {
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() {
                            break;
                        }
                    }
                    _ = interval.tick() => {
                        if *shutdown_rx.borrow() {
                            break;
                        }
                        let wal_bytes = tokio::fs::metadata(&wal_path)
                            .await
                            .map_or(0, |m| m.len());
                        if wal_bytes >= WAL_RESTART_BYTES {
                            if let Err(err) = adapter.checkpoint_restart().await {
                                tracing::warn!(error = %err, wal_bytes, "background WAL RESTART checkpoint failed");
                            }
                        } else if wal_bytes >= WAL_PASSIVE_BYTES {
                            if let Err(err) = adapter.checkpoint_passive().await {
                                tracing::warn!(error = %err, wal_bytes, "background WAL PASSIVE checkpoint failed");
                            }
                        }
                    }
                }
            }
        }))
    }

    /// Cleanly closes reader and checkpointer pools, runs `PRAGMA wal_checkpoint(TRUNCATE)` on the
    /// writer pool, logs if any frames remained busy, and closes the writer pool.
    pub async fn checkpoint_and_close(&self) {
        if let Some(ref ckpt_pool) = self.checkpoint_pool {
            ckpt_pool.close().await;
            self.read_pool.close().await;
        }
        match sqlx::query_as::<_, (i64, i64, i64)>("PRAGMA wal_checkpoint(TRUNCATE)")
            .fetch_one(&self.write_pool)
            .await
        {
            Ok((busy, log_frames, checkpointed_frames)) if busy != 0 => {
                tracing::warn!(
                    busy,
                    log_frames,
                    checkpointed_frames,
                    "SQLite WAL TRUNCATE checkpoint could not truncate all frames during shutdown"
                );
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(error = %err, "SQLite WAL checkpoint failed during shutdown");
            }
        }
        self.write_pool.close().await;
    }

    /// Runs `SQLite` `EXPLAIN QUERY PLAN` for a single read-only `SELECT` or `WITH` statement
    /// against the read pool and returns each plan `detail` line.
    pub async fn explain_query_plan(&self, sql: &str) -> SlabResult<Vec<String>> {
        let trimmed = strip_optional_trailing_semicolon(sql)?;
        if has_unquoted_semicolon(trimmed) {
            return Err(SlabError::bad_request(
                "SQL query must be a single statement without semicolons",
            ));
        }

        let starts_select = trimmed.len() > 6
            && trimmed
                .get(..6)
                .is_some_and(|p| p.eq_ignore_ascii_case("SELECT"))
            && trimmed
                .as_bytes()
                .get(6)
                .is_some_and(u8::is_ascii_whitespace);
        let starts_with = trimmed.len() > 4
            && trimmed
                .get(..4)
                .is_some_and(|p| p.eq_ignore_ascii_case("WITH"))
            && trimmed
                .as_bytes()
                .get(4)
                .is_some_and(u8::is_ascii_whitespace);

        if !starts_select && !starts_with {
            return Err(SlabError::bad_request(
                "only read-only SELECT or WITH queries can be explained",
            ));
        }

        let explain_sql = format!("EXPLAIN QUERY PLAN {trimmed}");
        // slabs:allow-dynamic-sql: callers pass static queries from their own source.
        let rows: Vec<(i64, i64, i64, String)> = sqlx::query_as(AssertSqlSafe(explain_sql))
            .fetch_all(self.reader())
            .await?;
        Ok(rows.into_iter().map(|(_, _, _, detail)| detail).collect())
    }

    /// Validates a single SQL statement offline against the loaded `SQLite` schema without executing it.
    ///
    /// Rejects empty SQL or multi-statement SQL containing `;` outside quoted literals with
    /// [`SlabError::BadRequest`], then prepares the statement on the read pool to verify syntax,
    /// table names, and column names for `SELECT`, `INSERT`, `UPDATE`, `DELETE`, and `WITH`.
    pub async fn validate_sql(&self, sql: &str) -> SlabResult<()> {
        let trimmed = strip_optional_trailing_semicolon(sql)?;
        if has_unquoted_semicolon(trimmed) {
            return Err(SlabError::bad_request(
                "SQL query must be a single statement without semicolons",
            ));
        }

        // slabs:allow-dynamic-sql: prepared, never executed; callers pass static queries.
        let sql = AssertSqlSafe(trimmed).into_sql_str();
        let _stmt = sqlx::Executor::prepare(self.reader(), sql).await?;
        Ok(())
    }
}

fn strip_optional_trailing_semicolon(sql: &str) -> SlabResult<&str> {
    let trimmed = sql.trim();
    if trimmed.is_empty() {
        return Err(SlabError::bad_request("SQL query cannot be empty"));
    }
    let stripped = trimmed.strip_suffix(';').unwrap_or(trimmed).trim();
    if stripped.is_empty() {
        return Err(SlabError::bad_request("SQL query cannot be empty"));
    }
    Ok(stripped)
}

fn has_unquoted_semicolon(sql: &str) -> bool {
    let bytes = sql.as_bytes();
    let mut i = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_single {
            if b == b'\'' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                in_single = false;
            }
        } else if in_double {
            if b == b'"' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                    i += 2;
                    continue;
                }
                in_double = false;
            }
        } else if b == b'\'' {
            in_single = true;
        } else if b == b'"' {
            in_double = true;
        } else if b == b';' {
            return true;
        }
        i += 1;
    }
    false
}

/// Engine-specific database adapter backing [`Db`].
///
/// Marked `#[non_exhaustive]` so additional database engines can plug into [`Db`]
/// without breaking downstream callers.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum DbAdapter {
    /// Embedded `SQLite` WAL adapter.
    Sqlite(SqliteAdapter),
}

impl DbAdapter {
    /// Returns the [`DbEngine`] implemented by this adapter.
    #[must_use]
    pub fn engine(&self) -> DbEngine {
        match self {
            Self::Sqlite(_) => DbEngine::Sqlite,
        }
    }
}

/// Raw-SQL database facade backed by an explicit [`DbAdapter`] boundary.
///
/// Delegates `SQLite` WAL tuning, pool management, migrations, schema introspection,
/// and query validation to [`SqliteAdapter`].
#[derive(Debug, Clone)]
pub struct Db {
    adapter: DbAdapter,
}

impl Db {
    /// Connects to the database specified by `database_url`.
    ///
    /// Detects the target engine via [`DbEngine::detect`]. For [`DbEngine::Sqlite`], connects via
    /// [`SqliteAdapter::connect`]. For [`DbEngine::Postgres`], fails closed immediately with
    /// [`SlabError::BadRequest`] so `SQLite` never creates a stray file named `postgres:`.
    pub async fn connect(database_url: &str) -> SlabResult<Self> {
        match DbEngine::detect(database_url) {
            DbEngine::Sqlite => Ok(Self {
                adapter: DbAdapter::Sqlite(SqliteAdapter::connect(database_url).await?),
            }),
            DbEngine::Postgres => Err(SlabError::bad_request(
                "PostgreSQL adapter is not enabled in this Slabs release; configure a sqlite:// DATABASE_URL",
            )),
        }
    }

    /// Returns a reference to the underlying [`DbAdapter`].
    #[must_use]
    pub fn adapter(&self) -> &DbAdapter {
        &self.adapter
    }

    /// Returns the active [`DbEngine`] for this connection.
    #[must_use]
    pub fn engine(&self) -> DbEngine {
        self.adapter.engine()
    }

    fn sqlite(&self) -> &SqliteAdapter {
        match &self.adapter {
            DbAdapter::Sqlite(sqlite) => sqlite,
        }
    }

    /// Returns the default pool, which aliases the single-connection writer pool.
    ///
    /// Prefer [`Db::reader`] for read-only `SELECT` queries so reads run concurrently on file-backed databases.
    #[must_use]
    pub fn pool(&self) -> &SqlitePool {
        self.sqlite().pool()
    }

    /// Returns the concurrent read-only WAL pool (up to 16 connections on file-backed databases).
    ///
    /// Use this pool for `SELECT` queries. Executing write statements on a file-backed reader pool fails.
    #[must_use]
    pub fn reader(&self) -> &SqlitePool {
        self.sqlite().reader()
    }

    /// Returns the dedicated single-connection writer pool (`max_connections(1)`).
    ///
    /// Serializes writes in-process with a 10-second `busy_timeout` to prevent `SQLITE_BUSY` thrashing.
    #[must_use]
    pub fn writer(&self) -> &SqlitePool {
        self.sqlite().writer()
    }

    /// Opens an explicit `BEGIN IMMEDIATE` transaction on the single writer connection.
    ///
    /// Acquires the write lock at transaction start, avoiding deferred lock-upgrade `SQLITE_BUSY_SNAPSHOT` errors.
    pub async fn begin(&self) -> SlabResult<Transaction<'_, Sqlite>> {
        self.sqlite().begin().await
    }

    /// Executes [`SYSTEM_SCHEMA_SQL`] against the writer pool to create all 12 system tables idempotently,
    /// upgrading legacy `slabs_jobs`, `slabs_idempotency_keys`, `slabs_blobs`, `slabs_mail_outbox`,
    /// `slabs_incidents`, and `slabs_webhooks` tables in place when needed.
    pub async fn init_system_tables(&self) -> SlabResult<()> {
        self.sqlite().init_system_tables().await
    }

    /// Creates system tables if missing and runs all pending migrations from `migrator` on the writer pool.
    ///
    /// Wraps migration failures in [`SlabError::Internal`].
    pub async fn migrate(&self, migrator: &Migrator) -> SlabResult<()> {
        self.sqlite().migrate(migrator).await
    }

    /// Creates system tables if missing and runs all SQL migrations located in `dir` on the writer pool.
    ///
    /// Wraps directory load and migration failures in [`SlabError::Internal`].
    pub async fn migrate_dir(&self, dir: &Path) -> SlabResult<()> {
        self.sqlite().migrate_dir(dir).await
    }

    /// Exports the domain `SQLite` schema DDL from `sqlite_master` on the read pool.
    ///
    /// Excludes internal `sqlite_%` and `_sqlx_%` objects, FTS5 internal shadow tables, and
    /// framework-managed `slabs_*` system tables / `idx_slabs_*` indexes, ordering statements by
    /// table, index, trigger, then view and appending a concise footer listing excluded system tables.
    pub async fn dump_schema_sql(&self) -> SlabResult<String> {
        self.sqlite().dump_schema_sql().await
    }

    /// Exports the full `SQLite` schema DDL from `sqlite_master` on the read pool, including
    /// framework-managed `slabs_*` system tables and `idx_slabs_*` indexes.
    ///
    /// Still excludes internal `sqlite_%` and `_sqlx_%` objects and FTS5 internal shadow tables.
    pub async fn dump_full_schema_sql(&self) -> SlabResult<String> {
        self.sqlite().dump_full_schema_sql().await
    }

    /// Reads a `.sql` file from disk and executes its statements atomically inside a `SQLite` transaction.
    ///
    /// Intended for seed scripts such as `slabs db seed`. Empty or whitespace-only files are a no-op.
    pub async fn execute_sql_file(&self, path: &Path) -> SlabResult<()> {
        self.sqlite().execute_sql_file(path).await
    }

    /// Executes `SELECT 1` against the read pool to verify database connectivity.
    pub async fn ping(&self) -> SlabResult<()> {
        self.sqlite().ping().await
    }

    /// Runs `PRAGMA wal_checkpoint(PASSIVE)` on the dedicated checkpointer connection.
    pub async fn checkpoint_passive(&self) -> SlabResult<WalCheckpointStats> {
        self.sqlite().checkpoint_passive().await
    }

    /// Runs `PRAGMA wal_checkpoint(RESTART)` on the dedicated checkpointer connection.
    pub async fn checkpoint_restart(&self) -> SlabResult<WalCheckpointStats> {
        self.sqlite().checkpoint_restart().await
    }

    /// Spawns the background WAL checkpointer task for file-backed `SQLite` databases.
    ///
    /// Returns `None` for in-memory databases. `SlabsApp::serve` starts and drains this task
    /// automatically alongside background job workers and housekeeping.
    #[must_use]
    pub fn spawn_wal_checkpointer_with_shutdown(
        &self,
        shutdown: &tokio::sync::watch::Receiver<bool>,
    ) -> Option<tokio::task::JoinHandle<()>> {
        self.sqlite().spawn_wal_checkpointer_with_shutdown(shutdown)
    }

    /// Runs `PRAGMA wal_checkpoint(TRUNCATE)` on the writer pool and cleanly closes
    /// all connection pools.
    ///
    /// Logs a warning if the checkpoint fails rather than panicking so graceful
    /// shutdown always completes cleanly.
    pub async fn checkpoint_and_close(&self) {
        self.sqlite().checkpoint_and_close().await;
    }

    /// Runs `SQLite` `EXPLAIN QUERY PLAN` for a single read-only `SELECT` or `WITH` statement
    /// against the read pool and returns each plan `detail` line.
    ///
    /// Rejects empty SQL, queries containing `;`, and statements not starting with `SELECT` or
    /// `WITH` (case-insensitive) with [`SlabError::BadRequest`].
    pub async fn explain_query_plan(&self, sql: &str) -> SlabResult<Vec<String>> {
        self.sqlite().explain_query_plan(sql).await
    }

    /// Validates a single SQL statement offline against the loaded schema without executing it.
    ///
    /// Rejects empty SQL or multi-statement SQL containing `;` with [`SlabError::BadRequest`], then
    /// prepares the statement to verify syntax, table names, and column names for `SELECT`,
    /// `INSERT`, `UPDATE`, `DELETE`, and `WITH` statements.
    pub async fn validate_sql(&self, sql: &str) -> SlabResult<()> {
        self.sqlite().validate_sql(sql).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows that Slabs and sqlx wrote while they used chrono, and rows that `SQLite` date
    /// functions wrote, must still decode now that apps read timestamps as `OffsetDateTime`.
    #[tokio::test]
    async fn sqlx_decodes_timestamps_stored_before_the_move_to_time() {
        use time::macros::datetime;
        use time::OffsetDateTime;

        let db = Db::connect("sqlite::memory:").await.unwrap();
        // No declared type, so each value keeps the storage class it was written with.
        sqlx::query("CREATE TABLE stamps (label TEXT NOT NULL, at)")
            .execute(db.writer())
            .await
            .unwrap();

        let text_cases = [
            // `to_rfc3339_opts(SecondsFormat::Micros, true)`: every timestamp Slabs wrote.
            ("slabs", "2030-01-02T03:04:05.123456Z"),
            // sqlx's chrono encoder for `DateTime<Utc>`: `to_rfc3339_opts(AutoSi, false)`.
            (
                "sqlx_chrono_datetime",
                "2030-01-02T03:04:05.123456789+00:00",
            ),
            (
                "sqlx_chrono_datetime_whole_second",
                "2030-01-02T03:04:05+00:00",
            ),
            // chrono's `to_rfc3339()` on a `DateTime<FixedOffset>`.
            ("chrono_fixed_offset", "2030-01-02T05:04:05.123+02:00"),
            // sqlx's chrono encoder for `NaiveDateTime`: `%F %T%.f`, read as UTC.
            ("sqlx_chrono_naive", "2030-01-02 03:04:05.123456789"),
        ];
        for (label, at) in text_cases {
            sqlx::query("INSERT INTO stamps (label, at) VALUES (?, ?)")
                .bind(label)
                .bind(at)
                .execute(db.writer())
                .await
                .unwrap();
        }
        sqlx::query(
            "INSERT INTO stamps (label, at) VALUES
                 ('sqlite_datetime', datetime('2030-01-02 03:04:05')),
                 ('sqlite_strftime_ms', strftime('%Y-%m-%dT%H:%M:%fZ', '2030-01-02 03:04:05.123')),
                 ('unix_seconds', 1893553445)",
        )
        .execute(db.writer())
        .await
        .unwrap();

        let rows: Vec<(String, OffsetDateTime)> =
            sqlx::query_as("SELECT label, at FROM stamps ORDER BY rowid")
                .fetch_all(db.reader())
                .await
                .unwrap();
        let expected = [
            ("slabs", datetime!(2030-01-02 03:04:05.123456 UTC)),
            (
                "sqlx_chrono_datetime",
                datetime!(2030-01-02 03:04:05.123456789 UTC),
            ),
            (
                "sqlx_chrono_datetime_whole_second",
                datetime!(2030-01-02 03:04:05 UTC),
            ),
            (
                "chrono_fixed_offset",
                datetime!(2030-01-02 03:04:05.123 UTC),
            ),
            (
                "sqlx_chrono_naive",
                datetime!(2030-01-02 03:04:05.123456789 UTC),
            ),
            ("sqlite_datetime", datetime!(2030-01-02 03:04:05 UTC)),
            ("sqlite_strftime_ms", datetime!(2030-01-02 03:04:05.123 UTC)),
            ("unix_seconds", datetime!(2030-01-02 03:04:05 UTC)),
        ];
        assert_eq!(rows.len(), expected.len());
        for ((label, decoded), (expected_label, expected_at)) in rows.iter().zip(expected) {
            assert_eq!(label, expected_label);
            assert_eq!(
                *decoded, expected_at,
                "{label} decoded to the wrong instant"
            );
        }
    }

    /// Text comparisons in SQL must order rows written before the move to `time` and rows
    /// written after it the same way as the instants they hold.
    #[tokio::test]
    async fn stored_timestamps_compare_across_the_move_to_time() {
        use time::macros::datetime;
        use time::Duration;

        let db = Db::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE stamps (label TEXT NOT NULL, at TEXT NOT NULL)")
            .execute(db.writer())
            .await
            .unwrap();

        let now = datetime!(2030-01-02 03:04:05.5 UTC);
        let rows = [
            // Strings chrono's `to_rfc3339_opts(SecondsFormat::Micros, true)` wrote.
            ("old_earlier", "2030-01-02T03:04:05.499999Z".to_owned()),
            ("old_same_instant", "2030-01-02T03:04:05.500000Z".to_owned()),
            ("old_later", "2030-01-02T03:04:05.500001Z".to_owned()),
            ("old_previous_day", "2030-01-01T23:59:59.999999Z".to_owned()),
            // Strings `format_rfc3339` writes now.
            (
                "new_earlier",
                format_rfc3339(now - Duration::microseconds(2)),
            ),
            ("new_later", format_rfc3339(now + Duration::seconds(1))),
        ];
        for (label, at) in &rows {
            sqlx::query("INSERT INTO stamps (label, at) VALUES (?, ?)")
                .bind(label)
                .bind(at)
                .execute(db.writer())
                .await
                .unwrap();
        }

        let ordered: Vec<(String,)> = sqlx::query_as("SELECT label FROM stamps ORDER BY at")
            .fetch_all(db.reader())
            .await
            .unwrap();
        let ordered: Vec<&str> = ordered.iter().map(|(label,)| label.as_str()).collect();
        assert_eq!(
            ordered,
            [
                "old_previous_day",
                "new_earlier",
                "old_earlier",
                "old_same_instant",
                "old_later",
                "new_later",
            ]
        );

        let now_str = format_rfc3339(now);
        assert_eq!(now_str, "2030-01-02T03:04:05.500000Z");
        let unexpired: Vec<(String,)> =
            sqlx::query_as("SELECT label FROM stamps WHERE at > ? ORDER BY at")
                .bind(&now_str)
                .fetch_all(db.reader())
                .await
                .unwrap();
        let unexpired: Vec<&str> = unexpired.iter().map(|(label,)| label.as_str()).collect();
        assert_eq!(unexpired, ["old_later", "new_later"]);
    }

    #[test]
    fn detects_sqlite_and_postgres_urls() {
        assert_eq!(DbEngine::detect("sqlite::memory:"), DbEngine::Sqlite);
        assert_eq!(
            DbEngine::detect("sqlite://app.db?mode=rwc"),
            DbEngine::Sqlite
        );
        assert_eq!(
            DbEngine::detect("postgres://user:pass@localhost:5432/slabs"),
            DbEngine::Postgres
        );
        assert_eq!(
            DbEngine::detect("postgresql://localhost/slabs"),
            DbEngine::Postgres
        );
    }

    #[test]
    fn fts5_query_safely_quotes_user_input() {
        assert_eq!(
            fts5_query(r#"hello "world" fts5"#),
            Some(r#""hello"* AND "world"* AND "fts5"*"#.to_string())
        );
        assert_eq!(fts5_query("   "), None);
    }

    #[tokio::test]
    async fn split_wal_pools_handle_concurrent_writers_and_readers_without_sqlite_busy() {
        let path =
            std::env::temp_dir().join(format!("slabs_wal_stress_{}.db", slabs_core::id::new("db")));
        let url = format!("sqlite://{}", path.display());
        let db = Db::connect(&url).await.unwrap();
        sqlx::query("CREATE TABLE items (id INTEGER PRIMARY KEY AUTOINCREMENT, val TEXT NOT NULL)")
            .execute(db.writer())
            .await
            .unwrap();

        let mut handles = Vec::new();
        // 24 concurrent writers using BEGIN IMMEDIATE + 24 concurrent readers on WAL read_pool
        for i in 0..24 {
            let db_w = db.clone();
            handles.push(tokio::spawn(async move {
                let mut tx = db_w.begin().await.unwrap();
                sqlx::query("INSERT INTO items (val) VALUES (?)")
                    .bind(format!("item-{i}"))
                    .execute(&mut *tx)
                    .await
                    .unwrap();
                tx.commit().await.unwrap();
            }));

            let db_r = db.clone();
            handles.push(tokio::spawn(async move {
                let _count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM items")
                    .fetch_one(db_r.reader())
                    .await
                    .unwrap();
            }));
        }

        for h in handles {
            h.await.unwrap();
        }

        let (total,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM items")
            .fetch_one(db.reader())
            .await
            .unwrap();
        assert_eq!(total, 24);

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn pagination_clamps_limits_and_computes_fetch_limit() {
        let default_page = Pagination::default();
        assert_eq!(default_page.clamped_limit(20, 100), 20);
        assert_eq!(default_page.fetch_limit(20, 100), 21);

        let zero_page = Pagination {
            limit: Some(0),
            cursor: None,
        };
        assert_eq!(zero_page.clamped_limit(20, 100), 1);
        assert_eq!(zero_page.fetch_limit(20, 100), 2);

        let huge_page = Pagination {
            limit: Some(500),
            cursor: Some("cur_1".into()),
        };
        assert_eq!(huge_page.clamped_limit(20, 100), 100);
        assert_eq!(huge_page.fetch_limit(20, 100), 101);
        assert_eq!(huge_page.cursor.as_deref(), Some("cur_1"));
    }

    #[test]
    fn cursor_page_from_rows_truncates_and_sets_next_cursor() {
        let page = CursorPage::from_rows(vec![10, 20, 30], 2, ToString::to_string);
        assert_eq!(page.items, vec![10, 20]);
        assert!(page.has_more);
        assert_eq!(page.next_cursor.as_deref(), Some("20"));

        let exact = CursorPage::from_rows(vec![10, 20], 2, ToString::to_string);
        assert_eq!(exact.items, vec![10, 20]);
        assert!(!exact.has_more);
        assert!(exact.next_cursor.is_none());

        let empty = CursorPage::from_rows(Vec::<i32>::new(), 2, ToString::to_string);
        assert_eq!(empty.items, Vec::<i32>::new());
        assert!(!empty.has_more);
        assert!(empty.next_cursor.is_none());
    }

    #[tokio::test]
    async fn audit_log_commits_and_rolls_back_atomically_with_tx() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let audit = AuditLog::new(db.clone());

        // Committed transaction persists audit entry
        let mut tx = db.begin().await.unwrap();
        let entry_id = audit
            .record_in_tx(
                &mut tx,
                Some("usr_1"),
                "room.created",
                "room",
                "room_1",
                &serde_json::json!({ "name": "Lobby" }),
            )
            .await
            .unwrap();
        assert!(entry_id.starts_with("aud_"));
        tx.commit().await.unwrap();

        // Rolled back transaction does not persist audit entry
        let mut rollback_tx = db.begin().await.unwrap();
        let _rolled_back_id = audit
            .record_in_tx(
                &mut rollback_tx,
                Some("usr_2"),
                "room.deleted",
                "room",
                "room_1",
                &serde_json::json!({ "reason": "rolled back" }),
            )
            .await
            .unwrap();
        rollback_tx.rollback().await.unwrap();

        // Second committed entry on another target to verify filtering
        let mut tx2 = db.begin().await.unwrap();
        let _other_id = audit
            .record_in_tx(
                &mut tx2,
                None,
                "user.invited",
                "user",
                "usr_9",
                &serde_json::json!({}),
            )
            .await
            .unwrap();
        tx2.commit().await.unwrap();

        let room_entries = audit.list_for_target("room", "room_1", 10).await.unwrap();
        assert_eq!(room_entries.len(), 1);
        assert_eq!(room_entries[0].id, entry_id);
        assert_eq!(room_entries[0].actor_id.as_deref(), Some("usr_1"));
        assert_eq!(room_entries[0].action, "room.created");
        assert_eq!(room_entries[0].target_type, "room");
        assert_eq!(room_entries[0].target_id, "room_1");
        assert_eq!(room_entries[0].metadata_json, r#"{"name":"Lobby"}"#);

        let recent = audit.list_recent(10).await.unwrap();
        assert_eq!(recent.len(), 2);

        let recent_limited = audit.list_recent(1).await.unwrap();
        assert_eq!(recent_limited.len(), 1);
    }

    #[tokio::test]
    async fn execute_sql_file_runs_seed_statements_and_handles_empty_or_missing() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();

        let seed_path = std::env::temp_dir().join(format!(
            "slabs_seed_test_{}.sql",
            slabs_core::id::new("sql")
        ));
        std::fs::write(
            &seed_path,
            "CREATE TABLE widgets (id TEXT PRIMARY KEY, name TEXT NOT NULL);\n\
             INSERT INTO widgets (id, name) VALUES ('w_1', 'Alpha');\n\
             INSERT INTO widgets (id, name) VALUES ('w_2', 'Beta');\n",
        )
        .unwrap();

        db.execute_sql_file(&seed_path).await.unwrap();
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM widgets")
            .fetch_one(db.reader())
            .await
            .unwrap();
        assert_eq!(count, 2);

        // Blank seed file is a no-op
        std::fs::write(&seed_path, "   \n\t  ").unwrap();
        db.execute_sql_file(&seed_path).await.unwrap();
        let _ = std::fs::remove_file(&seed_path);

        // Missing file returns an internal error
        let missing = std::env::temp_dir().join("slabs_definitely_missing_seed.sql");
        assert!(db.execute_sql_file(&missing).await.is_err());

        // System schema declares the system tables
        assert!(SYSTEM_SCHEMA_SQL.contains("slabs_idempotency_keys"));
        assert!(SYSTEM_SCHEMA_SQL.contains("slabs_audit_log"));
    }

    #[test]
    fn fts5_query_strips_control_chars_and_caps_tokens_and_lengths() {
        assert_eq!(
            fts5_query("hello\x00world \x07foo\x7fbar"),
            Some("\"helloworld\"* AND \"foobar\"*".to_string())
        );
        assert_eq!(fts5_query("\0\x01\x1f\x7f"), None);

        // Cap at 16 tokens
        let many_tokens = (1..=25)
            .map(|i| format!("tok{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        let rendered = fts5_query(&many_tokens).unwrap();
        assert_eq!(rendered.split(" AND ").count(), 16);
        assert!(rendered.contains("\"tok16\"*"));
        assert!(!rendered.contains("\"tok17\"*"));

        // Cap each token to 64 chars
        let huge_token = "a".repeat(100);
        let rendered_long = fts5_query(&huge_token).unwrap();
        assert_eq!(rendered_long, format!("\"{}\"*", "a".repeat(64)));
    }

    #[tokio::test]
    async fn init_system_tables_adds_locked_until_and_expires_at_and_upgrades_legacy_tables() {
        let db = Db::connect("sqlite::memory:").await.unwrap();

        // Simulate legacy v0.2.0 tables without locked_until / expires_at
        sqlx::raw_sql(
            "CREATE TABLE slabs_jobs (
                id TEXT PRIMARY KEY NOT NULL,
                job_name TEXT NOT NULL,
                queue TEXT NOT NULL DEFAULT 'default',
                payload_json TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'pending',
                attempts INTEGER NOT NULL DEFAULT 0,
                max_attempts INTEGER NOT NULL DEFAULT 5,
                run_at TEXT NOT NULL,
                last_error TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE slabs_idempotency_keys (
                scope TEXT NOT NULL,
                key TEXT NOT NULL,
                response_json TEXT,
                created_at TEXT NOT NULL,
                PRIMARY KEY (scope, key)
            );
            CREATE TABLE slabs_blobs (
                id TEXT PRIMARY KEY NOT NULL,
                filename TEXT NOT NULL,
                content_type TEXT NOT NULL,
                byte_size INTEGER NOT NULL,
                checksum_sha256 TEXT NOT NULL,
                storage_key TEXT NOT NULL UNIQUE,
                created_at TEXT NOT NULL
            );
            CREATE TABLE slabs_incidents (
                id TEXT PRIMARY KEY,
                fingerprint TEXT NOT NULL UNIQUE,
                kind TEXT NOT NULL,
                source_file TEXT NOT NULL,
                route_pattern TEXT,
                status_code INTEGER,
                error_message TEXT NOT NULL,
                detail TEXT,
                context_json TEXT NOT NULL,
                git_sha TEXT,
                occurrences INTEGER NOT NULL DEFAULT 1,
                status TEXT NOT NULL DEFAULT 'open',
                resolved_in_sha TEXT,
                first_seen_at TEXT NOT NULL,
                last_seen_at TEXT NOT NULL
            );
            CREATE TABLE slabs_webhooks (
                id TEXT PRIMARY KEY NOT NULL,
                scope_id TEXT NOT NULL,
                name TEXT NOT NULL,
                url TEXT NOT NULL,
                signing_secret TEXT NOT NULL,
                subscribed_actions_json TEXT NOT NULL,
                active INTEGER NOT NULL DEFAULT 1,
                created_at TEXT NOT NULL
            );
            CREATE TABLE slabs_magic_links (
                id TEXT PRIMARY KEY NOT NULL,
                email TEXT NOT NULL,
                purpose TEXT NOT NULL DEFAULT 'sign_in',
                code_hash TEXT NOT NULL UNIQUE,
                expires_at TEXT NOT NULL,
                created_at TEXT NOT NULL
            );",
        )
        .execute(db.writer())
        .await
        .unwrap();

        // Running init_system_tables twice should upgrade once and stay idempotent
        db.init_system_tables().await.unwrap();
        db.init_system_tables().await.unwrap();

        let job_cols: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM pragma_table_info('slabs_jobs')")
                .fetch_all(db.reader())
                .await
                .unwrap();
        assert!(job_cols.iter().any(|(c,)| c == "locked_until"));

        let idem_cols: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM pragma_table_info('slabs_idempotency_keys')")
                .fetch_all(db.reader())
                .await
                .unwrap();
        assert!(idem_cols.iter().any(|(c,)| c == "expires_at"));

        let blob_cols: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM pragma_table_info('slabs_blobs')")
                .fetch_all(db.reader())
                .await
                .unwrap();
        assert!(blob_cols.iter().any(|(c,)| c == "scope"));
        assert!(SYSTEM_SCHEMA_SQL.contains("scope TEXT"));

        let incident_cols: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM pragma_table_info('slabs_incidents')")
                .fetch_all(db.reader())
                .await
                .unwrap();
        assert!(
            incident_cols
                .iter()
                .any(|(c,)| c == "recent_occurrences_json"),
            "missing upgraded column recent_occurrences_json"
        );
        assert!(SYSTEM_SCHEMA_SQL.contains("recent_occurrences_json"));
        for removed in ["assignee", "external_issue_key", "external_issue_url"] {
            assert!(!SYSTEM_SCHEMA_SQL.contains(removed));
        }

        let webhook_cols: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM pragma_table_info('slabs_webhooks')")
                .fetch_all(db.reader())
                .await
                .unwrap();
        for upgraded in ["consecutive_failures", "disabled_at"] {
            assert!(
                webhook_cols.iter().any(|(c,)| c == upgraded),
                "missing upgraded column {upgraded}"
            );
        }

        let magic_link_cols: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM pragma_table_info('slabs_magic_links')")
                .fetch_all(db.reader())
                .await
                .unwrap();
        for upgraded in [
            "failed_attempts",
            "max_attempts",
            "lockout_secs",
            "failures_reset_at",
        ] {
            assert!(
                magic_link_cols.iter().any(|(c,)| c == upgraded),
                "missing upgraded column {upgraded}"
            );
        }

        // Verify security pragmas
        let (trusted_schema,): (i64,) = sqlx::query_as("PRAGMA trusted_schema")
            .fetch_one(db.writer())
            .await
            .unwrap();
        assert_eq!(trusted_schema, 0);

        let (secure_delete,): (i64,) = sqlx::query_as("PRAGMA secure_delete")
            .fetch_one(db.writer())
            .await
            .unwrap();
        assert_eq!(secure_delete, 1);
    }

    #[tokio::test]
    async fn audit_log_clamps_limits_to_1_through_500() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let audit = AuditLog::new(db.clone());

        let mut tx = db.begin().await.unwrap();
        for i in 0..3 {
            audit
                .record_in_tx(
                    &mut tx,
                    Some("usr_1"),
                    "item.updated",
                    "item",
                    "item_1",
                    &serde_json::json!({ "n": i }),
                )
                .await
                .unwrap();
        }
        tx.commit().await.unwrap();

        // Non-positive limits clamp up to 1 (never SQLite's unlimited -1)
        assert_eq!(audit.list_recent(-1).await.unwrap().len(), 1);
        assert_eq!(audit.list_recent(0).await.unwrap().len(), 1);
        assert_eq!(
            audit
                .list_for_target("item", "item_1", -5)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            audit
                .list_for_target("item", "item_1", 0)
                .await
                .unwrap()
                .len(),
            1
        );
        // Huge limit clamps to 500 and still succeeds
        assert_eq!(audit.list_recent(10_000).await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn execute_sql_file_rolls_back_on_error() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE items (id TEXT PRIMARY KEY)")
            .execute(db.writer())
            .await
            .unwrap();

        let seed_path = std::env::temp_dir().join(format!(
            "slabs_seed_rollback_{}.sql",
            slabs_core::id::new("sql")
        ));
        std::fs::write(
            &seed_path,
            "INSERT INTO items (id) VALUES ('ok_1');\n\
             INSERT INTO items (id) VALUES ('ok_1');\n",
        )
        .unwrap();

        assert!(db.execute_sql_file(&seed_path).await.is_err());
        let _ = std::fs::remove_file(&seed_path);

        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM items")
            .fetch_one(db.reader())
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn incidents_record_deduplicate_list_get_resolve_and_reopen() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let incidents = Incidents::new(db.clone());

        assert!(SYSTEM_SCHEMA_SQL.contains("slabs_incidents"));

        // Multibyte UTF-8 strings exceeding limits truncate cleanly on char boundaries
        let long_msg = "é".repeat(700); // 1400 bytes > 1024
        let long_detail = "€".repeat(2000); // 6000 bytes > 4096

        let input = IncidentInput {
            kind: "panic".into(),
            source_file: "slabs/rooms/send_message.rs".into(),
            route_pattern: Some("/api/rooms/{room_id}/messages".into()),
            status_code: Some(500),
            error_message: long_msg.clone(),
            detail: Some(long_detail),
            context_json: serde_json::json!({ "request_id": "req_1" }),
            git_sha: Some("sha_aaa".into()),
            custom_fingerprint: None,
        };

        let (first, is_new) = incidents.record(input.clone()).await.unwrap();
        assert!(is_new);
        assert!(first.id.starts_with("inc_"));
        assert_eq!(first.occurrences, 1);
        assert_eq!(first.status, "open");
        assert!(first.error_message.len() <= MAX_INCIDENT_ERROR_BYTES);
        assert!(first.detail.as_deref().unwrap().len() <= MAX_INCIDENT_DETAIL_BYTES);
        assert_eq!(incidents.count_open().await.unwrap(), 1);

        // Second identical incident deduplicates and increments occurrences
        let mut second_input = input.clone();
        second_input.detail = Some("updated detail".into());
        second_input.git_sha = Some("sha_bbb".into());
        let (second, is_new_second) = incidents.record(second_input).await.unwrap();
        assert!(!is_new_second);
        assert_eq!(second.id, first.id);
        assert_eq!(second.occurrences, 2);
        assert_eq!(second.status, "open");
        assert_eq!(second.detail.as_deref(), Some("updated detail"));
        assert_eq!(second.git_sha.as_deref(), Some("sha_bbb"));

        // Fetch by id
        let fetched = incidents.get(&first.id).await.unwrap().unwrap();
        assert_eq!(fetched.id, first.id);
        assert_eq!(fetched.occurrences, 2);
        assert!(incidents.get("inc_missing").await.unwrap().is_none());

        // Resolve incident
        assert!(incidents.resolve(&first.id, Some("sha_fix")).await.unwrap());
        assert!(!incidents.resolve("inc_missing", None).await.unwrap());
        assert_eq!(incidents.count_open().await.unwrap(), 0);
        assert!(incidents.list(Some("open"), 10).await.unwrap().is_empty());
        let resolved_list = incidents.list(Some("resolved"), 10).await.unwrap();
        assert_eq!(resolved_list.len(), 1);
        assert_eq!(resolved_list[0].resolved_in_sha.as_deref(), Some("sha_fix"));

        // Re-occurring resolved incident transitions to "reopened" and returns is_new = true
        let (reopened, is_reopened) = incidents.record(input.clone()).await.unwrap();
        assert!(is_reopened);
        assert_eq!(reopened.id, first.id);
        assert_eq!(reopened.status, "reopened");
        assert_eq!(reopened.occurrences, 3);
        assert!(reopened.resolved_in_sha.is_none());
        assert_eq!(incidents.count_open().await.unwrap(), 1);

        // Another occurrence while "reopened" keeps status "reopened" and returns is_new = false
        let (still_reopened, is_new_again) = incidents.record(input).await.unwrap();
        assert!(!is_new_again);
        assert_eq!(still_reopened.status, "reopened");
        assert_eq!(still_reopened.occurrences, 4);

        // Listing with None / "active" / "reopened" / "all" filters accurately and clamps limits
        assert_eq!(incidents.list(None, -1).await.unwrap().len(), 1);
        assert_eq!(incidents.list(Some("active"), 10).await.unwrap().len(), 1);
        assert_eq!(incidents.list(Some("reopened"), 10).await.unwrap().len(), 1);
        assert!(incidents.list(Some("open"), 10).await.unwrap().is_empty());
        assert_eq!(incidents.list(Some("all"), 999).await.unwrap().len(), 1);

        // Resolving a "reopened" incident transitions back to "resolved"
        assert!(incidents
            .resolve(&first.id, Some("sha_fix_2"))
            .await
            .unwrap());
        assert_eq!(incidents.count_open().await.unwrap(), 0);
        assert!(incidents.list(Some("active"), 10).await.unwrap().is_empty());
        assert!(incidents.list(None, 10).await.unwrap().is_empty());
        assert_eq!(incidents.list(Some("resolved"), 10).await.unwrap().len(), 1);
        assert_eq!(incidents.list(Some("all"), 10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn incidents_record_with_outcome_lifecycle_and_user_bug_reports() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let incidents = Incidents::new(db);

        let base = IncidentInput {
            kind: "http_5xx".into(),
            source_file: "slabs/rooms/show.rs".into(),
            route_pattern: Some("/rooms/{id}".into()),
            status_code: Some(500),
            error_message: "boom".into(),
            detail: None,
            context_json: serde_json::json!({}),
            git_sha: Some("sha_1".into()),
            custom_fingerprint: None,
        };

        let (rec1, outcome1) = incidents.record_with_outcome(base.clone()).await.unwrap();
        assert_eq!(outcome1, IncidentOutcome::Opened);
        assert_eq!(rec1.status, "open");
        assert_eq!(rec1.occurrences, 1);

        let (rec2, outcome2) = incidents.record_with_outcome(base.clone()).await.unwrap();
        assert_eq!(outcome2, IncidentOutcome::Incremented);
        assert_eq!(rec2.id, rec1.id);
        assert_eq!(rec2.status, "open");
        assert_eq!(rec2.occurrences, 2);

        assert!(incidents.resolve(&rec1.id, Some("sha_fix")).await.unwrap());
        let (rec3, outcome3) = incidents.record_with_outcome(base.clone()).await.unwrap();
        assert_eq!(outcome3, IncidentOutcome::Reopened);
        assert_eq!(rec3.id, rec1.id);
        assert_eq!(rec3.status, "reopened");
        assert_eq!(rec3.occurrences, 3);
        assert!(rec3.resolved_in_sha.is_none());

        let (rec4, outcome4) = incidents.record_with_outcome(base).await.unwrap();
        assert_eq!(outcome4, IncidentOutcome::Incremented);
        assert_eq!(rec4.status, "reopened");
        assert_eq!(rec4.occurrences, 4);

        assert!(incidents.resolve(&rec1.id, Some("sha_fix2")).await.unwrap());
        let resolved_row = incidents.get(&rec1.id).await.unwrap().unwrap();
        assert_eq!(resolved_row.status, "resolved");
        assert_eq!(resolved_row.resolved_in_sha.as_deref(), Some("sha_fix2"));

        // User bug reports without custom_fingerprint create distinct open incidents
        let bug = IncidentInput {
            kind: "user_bug_report".into(),
            source_file: "slabs/rooms/show.rs".into(),
            route_pattern: Some("/rooms/1".into()),
            status_code: None,
            error_message: "Button does not respond".into(),
            detail: Some("Button does not respond".into()),
            context_json: serde_json::json!({ "reporter_user_id": "usr_1" }),
            git_sha: None,
            custom_fingerprint: None,
        };
        let (bug1, first_bug_outcome) = incidents.record_with_outcome(bug.clone()).await.unwrap();
        let (bug2, second_bug_outcome) = incidents.record_with_outcome(bug).await.unwrap();
        assert_eq!(first_bug_outcome, IncidentOutcome::Opened);
        assert_eq!(second_bug_outcome, IncidentOutcome::Opened);
        assert_ne!(bug1.id, bug2.id);

        // Explicit custom_fingerprint deduplicates deterministically when reused
        let mut custom = IncidentInput {
            kind: "user_bug_report".into(),
            source_file: "slabs/rooms/show.rs".into(),
            route_pattern: None,
            status_code: None,
            error_message: "Grouped bug".into(),
            detail: None,
            context_json: serde_json::json!({}),
            git_sha: None,
            custom_fingerprint: Some("bug_group_key".into()),
        };
        let (c1, grouped_first) = incidents.record_with_outcome(custom.clone()).await.unwrap();
        let (c2, grouped_second) = incidents.record_with_outcome(custom.clone()).await.unwrap();
        assert_eq!(grouped_first, IncidentOutcome::Opened);
        assert_eq!(grouped_second, IncidentOutcome::Incremented);
        assert_eq!(c1.id, c2.id);
        assert_eq!(c2.occurrences, 2);

        custom.custom_fingerprint = Some(slabs_core::id::new("bug"));
        let (c3, unique_custom) = incidents.record_with_outcome(custom).await.unwrap();
        assert_eq!(unique_custom, IncidentOutcome::Opened);
        assert_ne!(c3.id, c1.id);
    }

    #[tokio::test]
    async fn explain_query_plan_detects_scan_vs_index_and_rejects_non_select_sql() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        sqlx::raw_sql(
            "CREATE TABLE messages (
                id TEXT PRIMARY KEY NOT NULL,
                room_id TEXT NOT NULL,
                body TEXT NOT NULL
            );
            CREATE INDEX idx_messages_room ON messages(room_id);",
        )
        .execute(db.writer())
        .await
        .unwrap();

        // Unindexed filter -> full table SCAN
        let scan_plan = db
            .explain_query_plan("SELECT id FROM messages WHERE body = 'hello'")
            .await
            .unwrap();
        assert!(
            scan_plan.iter().any(|line| line.contains("SCAN messages")),
            "expected SCAN in plan: {scan_plan:?}"
        );

        // Indexed filter -> SEARCH ... USING INDEX
        let index_plan = db
            .explain_query_plan("SELECT id FROM messages WHERE room_id = 'room_1'")
            .await
            .unwrap();
        assert!(
            index_plan
                .iter()
                .any(|line| line.contains("USING INDEX idx_messages_room")
                    || line.contains("USING COVERING INDEX idx_messages_room")),
            "expected USING INDEX in plan: {index_plan:?}"
        );

        // CTE WITH query is permitted
        let cte_plan = db
            .explain_query_plan(
                "WITH r AS (SELECT id FROM messages WHERE room_id = 'r1') SELECT id FROM r",
            )
            .await
            .unwrap();
        assert!(
            cte_plan
                .iter()
                .any(|line| line.contains("idx_messages_room")),
            "expected idx_messages_room in CTE plan: {cte_plan:?}"
        );

        // Reject empty, semicolons, and non-SELECT statements
        assert!(db.explain_query_plan("   ").await.is_err());
        assert!(db
            .explain_query_plan("SELECT 1; DROP TABLE messages")
            .await
            .is_err());
        assert!(db.explain_query_plan("DELETE FROM messages").await.is_err());
        assert!(db
            .explain_query_plan("UPDATE messages SET body = 'x'")
            .await
            .is_err());
        assert!(db
            .explain_query_plan("INSERT INTO messages VALUES ('1','r','b')")
            .await
            .is_err());
        assert!(db.explain_query_plan("DROP TABLE messages").await.is_err());
        assert!(db
            .explain_query_plan("PRAGMA table_info(messages)")
            .await
            .is_err());
    }

    #[tokio::test]
    async fn incidents_ring_buffer_active_filtering_and_close_stale() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let incidents = Incidents::new(db.clone());

        // Record 12 occurrences of the same fingerprinted incident; ring buffer keeps last 10
        let mut inc_id = String::new();
        for idx in 1..=12 {
            let input = IncidentInput {
                kind: "http_5xx".into(),
                source_file: "slabs/orders/charge.rs".into(),
                route_pattern: Some("/api/orders/charge".into()),
                status_code: Some(500),
                error_message: "gateway timeout".into(),
                detail: Some(format!("attempt {idx}")),
                context_json: serde_json::json!({
                    "request_id": format!("req_{idx}"),
                    "latency_ms": idx * 100,
                }),
                git_sha: Some(format!("sha_{idx:02}")),
                custom_fingerprint: None,
            };
            let (rec, outcome) = incidents.record_with_outcome(input).await.unwrap();
            if idx == 1 {
                assert_eq!(outcome, IncidentOutcome::Opened);
                inc_id = rec.id.clone();
            } else {
                assert_eq!(outcome, IncidentOutcome::Incremented);
            }
            if idx == 12 {
                let history: Vec<serde_json::Value> =
                    serde_json::from_str(&rec.recent_occurrences_json).unwrap();
                assert_eq!(history.len(), 10);
                assert_eq!(history[0]["git_sha"], "sha_03");
                assert_eq!(history[0]["request_id"], "req_3");
                assert_eq!(history[0]["latency_ms"], 300);
                assert_eq!(history[9]["git_sha"], "sha_12");
                assert_eq!(history[9]["request_id"], "req_12");
                assert_eq!(history[9]["latency_ms"], 1200);
                assert!(history[9]["seen_at"].as_str().is_some());
            }
        }

        // Resolve then recur -> transitions to "reopened" and clears resolved_in_sha
        assert!(incidents.resolve(&inc_id, Some("sha_fix")).await.unwrap());
        let recur_input = IncidentInput {
            kind: "http_5xx".into(),
            source_file: "slabs/orders/charge.rs".into(),
            route_pattern: Some("/api/orders/charge".into()),
            status_code: Some(500),
            error_message: "gateway timeout".into(),
            detail: None,
            context_json: serde_json::json!({ "request_id": "req_13", "latency_ms": 1300 }),
            git_sha: Some("sha_13".into()),
            custom_fingerprint: None,
        };
        let (reopened, outcome) = incidents
            .record_with_outcome(recur_input.clone())
            .await
            .unwrap();
        assert_eq!(outcome, IncidentOutcome::Reopened);
        assert_eq!(reopened.status, "reopened");
        assert!(reopened.resolved_in_sha.is_none());

        // Add a second fresh "open" incident so active = 1 open + 1 reopened = 2
        let fresh_input = IncidentInput {
            kind: "slow_request".into(),
            source_file: "slabs/orders/list.rs".into(),
            route_pattern: Some("/api/orders".into()),
            status_code: Some(200),
            error_message: "slow query".into(),
            detail: None,
            context_json: serde_json::json!({ "latency_ms": 900 }),
            git_sha: Some("sha_13".into()),
            custom_fingerprint: None,
        };
        let (fresh, fresh_outcome) = incidents.record_with_outcome(fresh_input).await.unwrap();
        assert_eq!(fresh_outcome, IncidentOutcome::Opened);

        assert_eq!(incidents.count_open().await.unwrap(), 2);
        assert_eq!(incidents.list(Some("active"), 10).await.unwrap().len(), 2);
        assert_eq!(incidents.list(None, 10).await.unwrap().len(), 2);
        assert_eq!(incidents.list(Some("open"), 10).await.unwrap().len(), 1);
        assert_eq!(incidents.list(Some("reopened"), 10).await.unwrap().len(), 1);

        // Age the reopened incident past 30 days (45 days old)
        let old_ts = format_rfc3339(time::OffsetDateTime::now_utc() - time::Duration::days(45));
        sqlx::query("UPDATE slabs_incidents SET last_seen_at = ? WHERE id = ?")
            .bind(&old_ts)
            .bind(&inc_id)
            .execute(db.writer())
            .await
            .unwrap();

        // close_stale(0) is a no-op
        assert_eq!(incidents.close_stale(0).await.unwrap(), 0);
        assert_eq!(incidents.count_open().await.unwrap(), 2);

        // close_stale(30) auto-resolves only the stale incident and stamps 'auto:stale'
        assert_eq!(incidents.close_stale(30).await.unwrap(), 1);
        assert_eq!(incidents.count_open().await.unwrap(), 1);
        let stale_closed = incidents.get(&inc_id).await.unwrap().unwrap();
        assert_eq!(stale_closed.status, "resolved");
        assert_eq!(stale_closed.resolved_in_sha.as_deref(), Some("auto:stale"));
        let still_fresh = incidents.get(&fresh.id).await.unwrap().unwrap();
        assert_eq!(still_fresh.status, "open");

        // If the stale-closed incident recurs, it transitions to "reopened" with resolved_in_sha cleared
        let (reopened_after_stale, outcome_after_stale) =
            incidents.record_with_outcome(recur_input).await.unwrap();
        assert_eq!(outcome_after_stale, IncidentOutcome::Reopened);
        assert_eq!(reopened_after_stale.status, "reopened");
        assert!(reopened_after_stale.resolved_in_sha.is_none());
        assert_eq!(incidents.count_open().await.unwrap(), 2);
    }

    #[tokio::test]
    async fn db_checkpoint_and_close_flushes_wal_and_closes_pools() {
        let path = std::env::temp_dir().join(format!(
            "slabs_checkpoint_close_{}.db",
            slabs_core::id::new("db")
        ));
        let url = format!("sqlite://{}", path.display());
        let db = Db::connect(&url).await.unwrap();
        db.init_system_tables().await.unwrap();

        let mut tx = db.begin().await.unwrap();
        sqlx::query("CREATE TABLE notes (id TEXT PRIMARY KEY, body TEXT NOT NULL)")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO notes (id, body) VALUES ('n_1', 'hello wal')")
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        // Exercise reader pool before shutdown
        let (before,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM notes")
            .fetch_one(db.reader())
            .await
            .unwrap();
        assert_eq!(before, 1);

        db.checkpoint_and_close().await;
        assert!(db.reader().is_closed());
        assert!(db.pool().is_closed());

        // Re-open the database file and verify data is durably persisted
        let reopened = Db::connect(&url).await.unwrap();
        let (body,): (String,) = sqlx::query_as("SELECT body FROM notes WHERE id = 'n_1'")
            .fetch_one(reopened.reader())
            .await
            .unwrap();
        assert_eq!(body, "hello wal");
        reopened.checkpoint_and_close().await;

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[tokio::test]
    async fn connect_reports_engine_and_rejects_postgres_urls() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        assert_eq!(db.engine(), DbEngine::Sqlite);
        assert!(matches!(db.adapter(), DbAdapter::Sqlite(_)));

        for pg_url in [
            "postgres://user:pass@localhost:5432/slabs",
            "postgresql://localhost/slabs",
        ] {
            let err = Db::connect(pg_url).await.unwrap_err();
            assert_eq!(err.status_code().as_u16(), 400);
            assert!(
                err.to_string()
                    .contains("PostgreSQL adapter is not enabled in this Slabs release"),
                "unexpected error message: {err}"
            );
        }
    }

    #[tokio::test]
    async fn validate_sql_verifies_queries_against_schema_without_executing() {
        let path = std::env::temp_dir().join(format!(
            "slabs_validate_sql_{}.db",
            slabs_core::id::new("db")
        ));
        let url = format!("sqlite://{}", path.display());
        let db = Db::connect(&url).await.unwrap();
        sqlx::raw_sql(
            "CREATE TABLE tasks (
                id TEXT PRIMARY KEY NOT NULL,
                title TEXT NOT NULL,
                done INTEGER NOT NULL DEFAULT 0
            );",
        )
        .execute(db.writer())
        .await
        .unwrap();

        // Valid SELECT, WITH, INSERT, UPDATE, and DELETE pass without executing
        db.validate_sql("SELECT id, title FROM tasks WHERE done = ?")
            .await
            .unwrap();
        db.validate_sql(
            "WITH pending AS (SELECT id FROM tasks WHERE done = 0) SELECT id FROM pending",
        )
        .await
        .unwrap();
        db.validate_sql("INSERT INTO tasks (id, title, done) VALUES (?, ?, ?)")
            .await
            .unwrap();
        db.validate_sql("UPDATE tasks SET done = 1 WHERE id = ?")
            .await
            .unwrap();
        db.validate_sql("DELETE FROM tasks WHERE id = ?")
            .await
            .unwrap();

        // None of the validated mutations were executed
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM tasks")
            .fetch_one(db.reader())
            .await
            .unwrap();
        assert_eq!(count, 0);

        // Empty SQL, multi-statement SQL, misspelled column/table, and syntax errors fail
        assert_eq!(
            db.validate_sql("   ")
                .await
                .unwrap_err()
                .status_code()
                .as_u16(),
            400
        );
        assert_eq!(
            db.validate_sql("SELECT id FROM tasks; DROP TABLE tasks")
                .await
                .unwrap_err()
                .status_code()
                .as_u16(),
            400
        );
        assert!(db
            .validate_sql("SELECT nonexistent_col FROM tasks")
            .await
            .is_err());
        assert!(db
            .validate_sql("SELECT id FROM nonexistent_table")
            .await
            .is_err());
        assert!(db
            .validate_sql("INSERT INTO tasks (id, bogus_col) VALUES (?, ?)")
            .await
            .is_err());
        assert!(db.validate_sql("SELEC id FROM tasks").await.is_err());

        db.checkpoint_and_close().await;
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[tokio::test]
    async fn dump_schema_sql_strips_fts5_shadow_and_system_tables_and_reexecutes_cleanly() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        sqlx::raw_sql(
            "CREATE TABLE docs (
                id TEXT PRIMARY KEY NOT NULL,
                title TEXT NOT NULL,
                body TEXT NOT NULL
            );
            CREATE INDEX idx_docs_title ON docs(title);
            CREATE VIRTUAL TABLE docs_fts USING fts5(title, body);
            CREATE TRIGGER docs_ai AFTER INSERT ON docs BEGIN
                INSERT INTO docs_fts (title, body) VALUES (new.title, new.body);
            END;
            CREATE VIEW docs_titles AS SELECT id, title FROM docs;",
        )
        .execute(db.writer())
        .await
        .unwrap();

        let domain_sql = db.dump_schema_sql().await.unwrap();

        // Domain tables, FTS5 virtual table, domain index, trigger, and view are preserved
        assert!(domain_sql.contains("CREATE TABLE docs"));
        assert!(domain_sql.contains("CREATE INDEX idx_docs_title"));
        assert!(domain_sql.contains("CREATE VIRTUAL TABLE docs_fts USING fts5"));
        assert!(domain_sql.contains("CREATE TRIGGER docs_ai"));
        assert!(domain_sql.contains("CREATE VIEW docs_titles"));

        // All 5 SQLite FTS5 internal shadow tables are stripped
        for shadow in [
            "docs_fts_config",
            "docs_fts_content",
            "docs_fts_data",
            "docs_fts_docsize",
            "docs_fts_idx",
        ] {
            assert!(
                !domain_sql.contains(shadow),
                "unexpected FTS5 shadow table `{shadow}` in domain dump:\n{domain_sql}"
            );
        }

        // Managed slabs_* system tables & idx_slabs_* indexes are excluded from domain dump
        assert!(!domain_sql.contains("CREATE TABLE slabs_"));
        assert!(!domain_sql.contains("idx_slabs_"));
        assert!(domain_sql
            .contains("-- Managed framework system tables (created automatically by slabs-db):"));
        assert!(domain_sql.contains("slabs_jobs"));
        assert!(domain_sql.contains("slabs_sessions"));

        // dump_full_schema_sql includes slabs_* system tables/indexes while still stripping FTS5 shadows
        let full_sql = db.dump_full_schema_sql().await.unwrap();
        assert!(full_sql.contains("CREATE TABLE docs"));
        assert!(full_sql.contains("CREATE VIRTUAL TABLE docs_fts USING fts5"));
        assert!(full_sql.contains("CREATE TABLE slabs_jobs"));
        assert!(full_sql.contains("idx_slabs_jobs_poll"));
        assert!(!full_sql
            .contains("-- Managed framework system tables (created automatically by slabs-db):"));
        for shadow in [
            "docs_fts_config",
            "docs_fts_content",
            "docs_fts_data",
            "docs_fts_docsize",
            "docs_fts_idx",
        ] {
            assert!(
                !full_sql.contains(shadow),
                "unexpected FTS5 shadow table `{shadow}` in full dump:\n{full_sql}"
            );
        }

        // Re-executing dump_schema_sql() + init_system_tables() into a fresh DB succeeds cleanly
        let fresh = Db::connect("sqlite::memory:").await.unwrap();
        sqlx::raw_sql(AssertSqlSafe(domain_sql))
            .execute(fresh.writer())
            .await
            .unwrap();
        fresh.init_system_tables().await.unwrap();

        sqlx::query("INSERT INTO docs (id, title, body) VALUES ('d_1', 'Hello', 'Slabs FTS5')")
            .execute(fresh.writer())
            .await
            .unwrap();
        let (hits,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM docs_fts WHERE docs_fts MATCH '\"Slabs\"*'")
                .fetch_one(fresh.reader())
                .await
                .unwrap();
        assert_eq!(hits, 1);

        let (sys_jobs,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM slabs_jobs")
            .fetch_one(fresh.reader())
            .await
            .unwrap();
        assert_eq!(sys_jobs, 0);
    }

    #[tokio::test]
    async fn background_wal_checkpointer_and_over_capacity_write_contention_succeed() {
        let path = std::env::temp_dir().join(format!(
            "slabs_wal_checkpointer_{}.db",
            slabs_core::id::new("db")
        ));
        let url = format!("sqlite://{}", path.display());
        let db = Db::connect(&url).await.unwrap();

        let (autockpt,): (i64,) = sqlx::query_as("PRAGMA wal_autocheckpoint")
            .fetch_one(db.writer())
            .await
            .unwrap();
        assert_eq!(autockpt, 0);

        sqlx::query("CREATE TABLE events (id TEXT PRIMARY KEY, seq INTEGER NOT NULL)")
            .execute(db.writer())
            .await
            .unwrap();

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let ckpt_handle = db
            .spawn_wal_checkpointer_with_shutdown(&shutdown_rx)
            .expect("file-backed db must spawn checkpointer");

        // Exercise 32 concurrent writers (> writer pool capacity of 1) + 20 concurrent readers (> reader pool capacity of 16)
        let mut handles = Vec::new();
        for seq in 0..32_i64 {
            let db_w = db.clone();
            handles.push(tokio::spawn(async move {
                let mut tx = db_w.begin().await.unwrap();
                let id = slabs_core::id::new("evt");
                sqlx::query("INSERT INTO events (id, seq) VALUES (?, ?)")
                    .bind(&id)
                    .bind(seq)
                    .execute(&mut *tx)
                    .await
                    .unwrap();
                tx.commit().await.unwrap();
            }));
        }
        for _ in 0..20 {
            let db_r = db.clone();
            handles.push(tokio::spawn(async move {
                let (_count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM events")
                    .fetch_one(db_r.reader())
                    .await
                    .unwrap();
            }));
        }
        for handle in handles {
            handle.await.unwrap();
        }

        let (distinct_ids,): (i64,) = sqlx::query_as("SELECT COUNT(DISTINCT id) FROM events")
            .fetch_one(db.reader())
            .await
            .unwrap();
        assert_eq!(distinct_ids, 32);

        let passive = db.checkpoint_passive().await.unwrap();
        assert!(passive.log_frames >= 0);
        let restart = db.checkpoint_restart().await.unwrap();
        assert_eq!(restart.busy, 0);

        let _ = shutdown_tx.send(true);
        ckpt_handle.await.unwrap();
        db.checkpoint_and_close().await;

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[tokio::test]
    async fn incidents_redact_secrets_before_fingerprinting_and_storage() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let incidents = Incidents::new(db);

        let (first, opened_first) = incidents
            .record(IncidentInput {
                kind: "http_5xx".to_owned(),
                source_file: "slabs/auth/callback.rs".to_owned(),
                route_pattern: Some("/auth/callback".to_owned()),
                status_code: Some(500),
                error_message: "upstream rejected Bearer secret_token_111111 at /cb?code=aaa111"
                    .to_owned(),
                detail: Some("slb_0123456789abcdef012345".to_owned()),
                context_json: serde_json::json!({
                    "status_code": 500,
                    "author_id": "usr_alice",
                    "password": "hunter2",
                    "authorization": "Bearer secret_token_111111"
                }),
                git_sha: None,
                custom_fingerprint: None,
            })
            .await
            .unwrap();
        assert!(opened_first);
        assert!(first.error_message.contains("Bearer [FILTERED]"));
        assert!(first.error_message.contains("?code=[FILTERED]"));
        assert!(!first.error_message.contains("secret_token_111111"));
        assert_eq!(first.detail.as_deref(), Some("slb_[FILTERED]"));
        let ctx_val: serde_json::Value = serde_json::from_str(&first.context_json).unwrap();
        assert_eq!(ctx_val["status_code"], 500);
        assert_eq!(ctx_val["author_id"], "usr_alice");
        assert_eq!(ctx_val["password"], "[FILTERED]");
        assert_eq!(ctx_val["authorization"], "[FILTERED]");

        // A second 500 carrying a different leaked token collapses into the same incident fingerprint
        let (second, opened_second) = incidents
            .record(IncidentInput {
                kind: "http_5xx".to_owned(),
                source_file: "slabs/auth/callback.rs".to_owned(),
                route_pattern: Some("/auth/callback".to_owned()),
                status_code: Some(500),
                error_message: "upstream rejected Bearer secret_token_222222 at /cb?code=bbb222"
                    .to_owned(),
                detail: None,
                context_json: serde_json::json!({ "status_code": 500 }),
                git_sha: None,
                custom_fingerprint: None,
            })
            .await
            .unwrap();
        assert!(!opened_second);
        assert_eq!(second.id, first.id);
        assert_eq!(second.occurrences, 2);
    }

    #[tokio::test]
    async fn incidents_record_sanitizes_error_message_to_a_single_line() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let incidents = Incidents::new(db);

        let (record, opened) = incidents
            .record(IncidentInput {
                kind: "user_bug_report".to_owned(),
                source_file: "slabs/support/report_bug.rs".to_owned(),
                route_pattern: Some("/support/report_bug".to_owned()),
                status_code: None,
                error_message: "Save fails\r\nBcc: evil@example.test\t\x07now  please".to_owned(),
                detail: None,
                context_json: serde_json::json!({}),
                git_sha: None,
                custom_fingerprint: None,
            })
            .await
            .unwrap();
        assert!(opened);
        assert_eq!(
            record.error_message,
            "Save fails Bcc: evil@example.test now please"
        );
        assert!(!record.error_message.chars().any(char::is_control));
    }
}
