//! Durable `SQLite`-backed background job queue for Slabs applications.
//!
//! # Owned table
//!
//! This crate reads and writes the `slabs_jobs` table created by `Db::init_system_tables`.
//! Each row stores `id` (`job_<ulid>`), `job_name`, `queue`, `payload_json`, `status`,
//! `attempts`, `max_attempts`, `run_at`, `locked_until`, `last_error`, `created_at`, and
//! `updated_at`.
//! Job polling uses the `idx_slabs_jobs_poll` index on `(status, run_at, created_at)` and
//! stale-lease reclamation uses `idx_slabs_jobs_locked_until` on `(status, locked_until)`.
//!
//! # Agent invariants
//!
//! - Prefer [`Jobs::enqueue_in_tx`] or [`Jobs::enqueue_with_options_in_tx`] inside an open
//!   domain transaction so domain writes and background jobs commit or roll back atomically.
//! - Use [`Jobs::enqueue`] only when no surrounding database mutation exists.
//! - Failed jobs retry with jittered exponential backoff (`2^attempts` seconds + 0..=30% jitter,
//!   base capped at 1024 seconds).
//! - Jobs move to `dead` status once `attempts >= max_attempts` (default `5`, clamped to `1..=25`).
//! - All timestamps are serialized as fixed-width UTC RFC 3339 microsecond strings so `SQLite`
//!   lexicographic text ordering matches chronological order.
//! - Pass a `job_name` that matches a registered runtime job handler.
//! - [`Jobs::enqueue_unless_active`] inserts a job only when no `pending` or `running` row with
//!   the same `job_name` and payload exists, in one atomic statement. Recurring schedules use it
//!   to skip a tick while the previous run is still queued or running.
//! - [`Jobs::spawn_worker_pools_with_telemetry`] runs separate worker pools, each claiming only
//!   the job names its [`ClaimFilter`] allows, so a flood of one kind of job cannot occupy every
//!   worker.
//!
//! # Example
//!
//! ```rust,no_run
//! use serde_json::json;
//! use slabs_db::Db;
//! use slabs_jobs::Jobs;
//!
//! # async fn run() -> slabs_core::SlabResult<()> {
//! let db = Db::connect("sqlite::memory:").await?;
//! db.init_system_tables().await?;
//! let jobs = Jobs::new(db.clone());
//!
//! let mut tx = db.begin().await?;
//! let job_id = jobs
//!     .enqueue_in_tx(&mut tx, "send_welcome_email", json!({ "user_id": "usr_1" }))
//!     .await?;
//! tx.commit().await?;
//!
//! if let Some(job) = jobs.claim_next().await? {
//!     assert_eq!(job.id, job_id);
//!     jobs.mark_done(&job.id).await?;
//! }
//! # Ok(())
//! # }
//! ```

use futures_util::FutureExt as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use slabs_core::{format_rfc3339, id, Clock, SlabError, SlabResult};
use slabs_db::{Db, IncidentInput, Incidents};
use sqlx::{Sqlite, Transaction};
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Instant;
use time::Duration;

const MAX_PAYLOAD_BYTES: usize = 256 * 1024;
const MAX_ERROR_BYTES: usize = 4096;
const JOB_LEASE_SECONDS: i64 = 330;
const JOB_TIMEOUT_SECONDS: u64 = 300;
const STALE_RECLAIM_INTERVAL_SECS: u64 = 30;

fn truncate_error(msg: &str) -> &str {
    if msg.len() <= MAX_ERROR_BYTES {
        return msg;
    }
    let mut end = MAX_ERROR_BYTES;
    while end > 0 && !msg.is_char_boundary(end) {
        end -= 1;
    }
    &msg[..end]
}

/// Aggregate job counts grouped by queue lifecycle state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobQueueStats {
    /// Jobs waiting to be claimed (`status = 'pending'`).
    pub pending: i64,
    /// Jobs currently leased by a worker (`status = 'running'`).
    pub running: i64,
    /// Jobs that exhausted retries or failed permanently (`status = 'dead'`).
    pub dead: i64,
    /// Jobs that completed successfully (`status = 'done'`).
    pub completed: i64,
}

/// Persisted row in the `slabs_jobs` queue table.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct JobRecord {
    /// Unique job identifier (`job_<ulid>`).
    pub id: String,
    /// Registered job handler name.
    pub job_name: String,
    /// Logical queue name (defaults to `"default"`).
    pub queue: String,
    /// JSON-serialized job payload.
    pub payload_json: String,
    /// Current lifecycle state (`pending`, `running`, `done`, or `dead`).
    pub status: String,
    /// Number of execution attempts started so far.
    pub attempts: i64,
    /// Maximum number of attempts before the job moves to `dead` status.
    pub max_attempts: i64,
    /// Fixed-width UTC RFC 3339 timestamp when the job becomes eligible to run.
    pub run_at: String,
    /// Fixed-width UTC RFC 3339 lease deadline while `status = 'running'`.
    #[serde(default)]
    pub locked_until: Option<String>,
    /// Error message recorded from the most recent failed attempt.
    pub last_error: Option<String>,
    /// Fixed-width UTC RFC 3339 creation timestamp.
    pub created_at: String,
    /// Fixed-width UTC RFC 3339 timestamp of the last status update.
    pub updated_at: String,
}

/// Which jobs a worker may claim, matched by `job_name`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ClaimFilter {
    /// Claim any ready job.
    #[default]
    Any,
    /// Claim only jobs whose `job_name` is in this list.
    Only(Vec<String>),
    /// Claim any ready job whose `job_name` is not in this list.
    Except(Vec<String>),
}

/// A group of workers that claim the same set of jobs, passed to
/// [`Jobs::spawn_worker_pools_with_telemetry`].
#[derive(Debug, Clone)]
pub struct WorkerPool {
    /// Name used in worker logs, such as a queue name or `"general"`.
    pub name: String,
    /// Number of worker tasks in this pool (at least 1 is spawned).
    pub concurrency: usize,
    /// Which jobs these workers claim.
    pub filter: ClaimFilter,
}

impl WorkerPool {
    /// Create a pool of `concurrency` workers named `name` that claim jobs allowed by `filter`.
    #[must_use]
    pub fn new(name: impl Into<String>, concurrency: usize, filter: ClaimFilter) -> Self {
        Self {
            name: name.into(),
            concurrency,
            filter,
        }
    }
}

macro_rules! claim_next_sql {
    ($filter:literal) => {
        concat!(
            "UPDATE slabs_jobs
             SET status = 'running',
                 attempts = attempts + 1,
                 locked_until = ?,
                 updated_at = ?
             WHERE id = (
                 SELECT id FROM slabs_jobs
                 WHERE status = 'pending' AND run_at <= ?",
            $filter,
            "
                 ORDER BY run_at ASC, created_at ASC
                 LIMIT 1
             )
             RETURNING id, job_name, queue, payload_json, status, attempts, max_attempts,
                       run_at, locked_until, last_error, created_at, updated_at"
        )
    };
}

const CLAIM_NEXT_ANY_SQL: &str = claim_next_sql!("");
const CLAIM_NEXT_ONLY_SQL: &str =
    claim_next_sql!(" AND job_name IN (SELECT value FROM json_each(?))");
const CLAIM_NEXT_EXCEPT_SQL: &str =
    claim_next_sql!(" AND job_name NOT IN (SELECT value FROM json_each(?))");

/// Handle for enqueueing, claiming, and updating jobs in `slabs_jobs`.
///
/// Supports enqueueing inside a `SQLite` transaction so domain writes and background jobs
/// commit or roll back atomically without an external broker.
#[derive(Debug, Clone)]
pub struct Jobs {
    db: Db,
    clock: Clock,
}

impl Jobs {
    /// Create a job queue handle backed by `db`.
    #[must_use]
    pub fn new(db: Db) -> Self {
        Self {
            db,
            clock: Clock::system(),
        }
    }

    /// Attach an injectable [`Clock`] for deterministic scheduling and backoff tests.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Return aggregate job counts across lifecycle states using the read pool.
    pub async fn stats(&self) -> SlabResult<JobQueueStats> {
        let (pending, running, dead, completed): (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT
                 COALESCE(SUM(CASE WHEN status = 'pending' THEN 1 ELSE 0 END), 0),
                 COALESCE(SUM(CASE WHEN status = 'running' THEN 1 ELSE 0 END), 0),
                 COALESCE(SUM(CASE WHEN status = 'dead' THEN 1 ELSE 0 END), 0),
                 COALESCE(SUM(CASE WHEN status = 'done' THEN 1 ELSE 0 END), 0)
             FROM slabs_jobs",
        )
        .fetch_one(self.db.reader())
        .await?;

        Ok(JobQueueStats {
            pending,
            running,
            dead,
            completed,
        })
    }

    /// Enqueue a job inside an open `SQLite` transaction on the `"default"` queue.
    ///
    /// Sets `max_attempts` to `5` and schedules immediate execution (`delay_seconds = 0`).
    /// Returns the generated `job_<ulid>` identifier.
    pub async fn enqueue_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        job_name: &str,
        payload: Value,
    ) -> SlabResult<String> {
        self.enqueue_with_options_in_tx(tx, job_name, "default", payload, 5, 0)
            .await
    }

    /// Enqueue a job inside an open `SQLite` transaction with explicit queue, retry limit, and delay.
    ///
    /// Clamps `max_attempts` to `1..=25` and `delay_seconds` to `0..=2_592_000` (30 days),
    /// and rejects serialized payloads larger than 256 KiB.
    /// Returns the generated `job_<ulid>` identifier.
    pub async fn enqueue_with_options_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        job_name: &str,
        queue: &str,
        payload: Value,
        max_attempts: i64,
        delay_seconds: i64,
    ) -> SlabResult<String> {
        let payload_json = payload.to_string();
        if payload_json.len() > MAX_PAYLOAD_BYTES {
            return Err(SlabError::bad_request(format!(
                "job payload exceeds maximum size of {MAX_PAYLOAD_BYTES} bytes"
            )));
        }

        let max_attempts = max_attempts.clamp(1, 25);
        let delay_seconds = delay_seconds.clamp(0, 2_592_000);

        let job_id = id::new("job");
        let now = self.clock.now();
        let run_at = now
            .checked_add(Duration::seconds(delay_seconds))
            .ok_or_else(|| SlabError::internal("job run_at timestamp overflow"))?;
        let now_str = format_rfc3339(now);
        let run_at_str = format_rfc3339(run_at);

        sqlx::query(
            "INSERT INTO slabs_jobs
                (id, job_name, queue, payload_json, status, attempts, max_attempts, run_at, locked_until, created_at, updated_at)
             VALUES (?, ?, ?, ?, 'pending', 0, ?, ?, NULL, ?, ?)",
        )
        .bind(&job_id)
        .bind(job_name)
        .bind(queue)
        .bind(&payload_json)
        .bind(max_attempts)
        .bind(&run_at_str)
        .bind(&now_str)
        .bind(&now_str)
        .execute(&mut **tx)
        .await?;

        Ok(job_id)
    }

    /// Enqueue a job in its own auto-committed transaction on the `"default"` queue.
    ///
    /// Prefer [`Jobs::enqueue_in_tx`] whenever the caller also writes to domain tables.
    pub async fn enqueue(&self, job_name: &str, payload: Value) -> SlabResult<String> {
        let mut tx = self.db.begin().await?;
        let id = self.enqueue_in_tx(&mut tx, job_name, payload).await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Enqueue a job on `queue` unless a `pending` or `running` job with the same `job_name` and
    /// payload already exists, checked and inserted in one atomic statement.
    ///
    /// Returns `Ok(Some(job_id))` when a job was inserted and `Ok(None)` when an earlier one is
    /// still queued, running, or waiting to retry. Clamps `max_attempts` to `1..=25` and rejects
    /// serialized payloads larger than 256 KiB.
    pub async fn enqueue_unless_active(
        &self,
        job_name: &str,
        queue: &str,
        payload: Value,
        max_attempts: i64,
    ) -> SlabResult<Option<String>> {
        let payload_json = payload.to_string();
        if payload_json.len() > MAX_PAYLOAD_BYTES {
            return Err(SlabError::bad_request(format!(
                "job payload exceeds maximum size of {MAX_PAYLOAD_BYTES} bytes"
            )));
        }
        let max_attempts = max_attempts.clamp(1, 25);
        let job_id = id::new("job");
        let now_str = self.clock.now_rfc3339();

        let res = sqlx::query(
            "INSERT INTO slabs_jobs
                (id, job_name, queue, payload_json, status, attempts, max_attempts, run_at, locked_until, created_at, updated_at)
             SELECT ?, ?, ?, ?, 'pending', 0, ?, ?, NULL, ?, ?
             WHERE NOT EXISTS (
                 SELECT 1 FROM slabs_jobs
                 WHERE status IN ('pending', 'running') AND job_name = ? AND payload_json = ?
             )",
        )
        .bind(&job_id)
        .bind(job_name)
        .bind(queue)
        .bind(&payload_json)
        .bind(max_attempts)
        .bind(&now_str)
        .bind(&now_str)
        .bind(&now_str)
        .bind(job_name)
        .bind(&payload_json)
        .execute(self.db.pool())
        .await?;

        Ok((res.rows_affected() > 0).then_some(job_id))
    }

    /// Claim the oldest ready job atomically using `SQLite` `UPDATE ... RETURNING`.
    ///
    /// Selects one `pending` row with `run_at <= now`, sets `status` to `running`, increments
    /// `attempts` by 1, and records a 300-second lease in `locked_until`. Returns `None` when
    /// no job is ready.
    pub async fn claim_next(&self) -> SlabResult<Option<JobRecord>> {
        self.claim_next_matching(&ClaimFilter::Any).await
    }

    /// Claim the oldest ready job whose `job_name` passes `filter`, with the same lease and
    /// attempt accounting as [`Jobs::claim_next`].
    pub async fn claim_next_matching(&self, filter: &ClaimFilter) -> SlabResult<Option<JobRecord>> {
        let now = self.clock.now();
        let now_str = format_rfc3339(now);
        let locked_until = now
            .checked_add(Duration::seconds(JOB_LEASE_SECONDS))
            .ok_or_else(|| SlabError::internal("job lease timestamp overflow"))?;
        let locked_until_str = format_rfc3339(locked_until);

        let (sql, names) = match filter {
            ClaimFilter::Any => (CLAIM_NEXT_ANY_SQL, None),
            ClaimFilter::Only(names) => (CLAIM_NEXT_ONLY_SQL, Some(names)),
            ClaimFilter::Except(names) => (CLAIM_NEXT_EXCEPT_SQL, Some(names)),
        };
        let mut query = sqlx::query_as::<_, JobRecord>(sql)
            .bind(locked_until_str)
            .bind(now_str.clone())
            .bind(now_str);
        if let Some(names) = names {
            let names_json = serde_json::to_string(names)
                .map_err(|e| SlabError::internal(format!("serialize job names: {e}")))?;
            query = query.bind(names_json);
        }
        let job = query.fetch_optional(self.db.pool()).await?;

        Ok(job)
    }

    /// Reclaim `running` jobs whose `locked_until` lease has expired.
    ///
    /// Resets rows with `attempts < max_attempts` back to `pending` for immediate retry,
    /// and marks rows with `attempts >= max_attempts` as `dead`. Returns the total number
    /// of reclaimed jobs.
    pub async fn reclaim_stale_jobs(&self) -> SlabResult<u64> {
        let now_str = self.clock.now_rfc3339();
        let mut tx = self.db.begin().await?;

        let dead_res = sqlx::query(
            "UPDATE slabs_jobs
             SET status = 'dead',
                 locked_until = NULL,
                 last_error = COALESCE(last_error, 'job lease expired'),
                 updated_at = ?
             WHERE status = 'running'
               AND locked_until IS NOT NULL
               AND locked_until < ?
               AND attempts >= max_attempts",
        )
        .bind(&now_str)
        .bind(&now_str)
        .execute(&mut *tx)
        .await?;

        let pending_res = sqlx::query(
            "UPDATE slabs_jobs
             SET status = 'pending',
                 locked_until = NULL,
                 run_at = ?,
                 last_error = COALESCE(last_error, 'job lease expired; reclaimed'),
                 updated_at = ?
             WHERE status = 'running'
               AND locked_until IS NOT NULL
               AND locked_until < ?
               AND attempts < max_attempts",
        )
        .bind(&now_str)
        .bind(&now_str)
        .bind(&now_str)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(dead_res.rows_affected() + pending_res.rows_affected())
    }

    /// Mark `job_id` as `done` in `slabs_jobs` and clear its lease.
    ///
    /// Prefer [`Jobs::mark_done_attempt`] inside concurrent workers so a stalled attempt cannot
    /// overwrite a newer worker's active lease after reclamation.
    pub async fn mark_done(&self, job_id: &str) -> SlabResult<()> {
        let now_str = self.clock.now_rfc3339();
        sqlx::query(
            "UPDATE slabs_jobs
             SET status = 'done', locked_until = NULL, updated_at = ?
             WHERE id = ? AND status = 'running'",
        )
        .bind(&now_str)
        .bind(job_id)
        .execute(self.db.pool())
        .await?;
        Ok(())
    }

    /// Mark `job` as `done` only if it is still `running` on `job.attempts`, returning `true` if
    /// the row was updated or `false` if its lease was already reclaimed by another attempt.
    pub async fn mark_done_attempt(&self, job: &JobRecord) -> SlabResult<bool> {
        let now_str = self.clock.now_rfc3339();
        let res = sqlx::query(
            "UPDATE slabs_jobs
             SET status = 'done', locked_until = NULL, updated_at = ?
             WHERE id = ? AND status = 'running' AND attempts = ?",
        )
        .bind(&now_str)
        .bind(&job.id)
        .bind(job.attempts)
        .execute(self.db.pool())
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Permanently mark `job_id` as `dead`, redacting secrets and truncating `error` to 4096 bytes.
    ///
    /// Prefer [`Jobs::mark_dead_attempt`] inside concurrent workers so a stalled attempt cannot
    /// dead-letter a newer worker's active lease after reclamation.
    pub async fn mark_dead(&self, job_id: &str, error: &str) -> SlabResult<()> {
        let now_str = self.clock.now_rfc3339();
        let redacted = slabs_core::redact::redact_text(error);
        let truncated = truncate_error(&redacted);
        sqlx::query(
            "UPDATE slabs_jobs
             SET status = 'dead', locked_until = NULL, last_error = ?, updated_at = ?
             WHERE id = ? AND status = 'running'",
        )
        .bind(truncated)
        .bind(&now_str)
        .bind(job_id)
        .execute(self.db.pool())
        .await?;
        Ok(())
    }

    /// Permanently mark `job` as `dead` only if it is still `running` on `job.attempts`,
    /// redacting secrets and truncating `error` to 4096 bytes. Returns `true` if the row was
    /// updated or `false` if its lease was already reclaimed by another attempt.
    pub async fn mark_dead_attempt(&self, job: &JobRecord, error: &str) -> SlabResult<bool> {
        let now_str = self.clock.now_rfc3339();
        let redacted = slabs_core::redact::redact_text(error);
        let truncated = truncate_error(&redacted);
        let res = sqlx::query(
            "UPDATE slabs_jobs
             SET status = 'dead', locked_until = NULL, last_error = ?, updated_at = ?
             WHERE id = ? AND status = 'running' AND attempts = ?",
        )
        .bind(truncated)
        .bind(&now_str)
        .bind(&job.id)
        .bind(job.attempts)
        .execute(self.db.pool())
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Record a failed execution attempt for `job` and reschedule or dead-letter it.
    ///
    /// Truncates `err_msg` to 4096 bytes and clears `locked_until`. Sets `status` to `dead`
    /// when `job.attempts >= job.max_attempts`. Otherwise resets `status` to `pending` and
    /// schedules `run_at` with exponential backoff (`2^attempts` seconds, base capped at
    /// 1024 seconds) plus 0..=30% jitter.
    pub async fn mark_failed(&self, job: &JobRecord, err_msg: &str) -> SlabResult<()> {
        let now = self.clock.now();
        let now_str = format_rfc3339(now);
        let redacted = slabs_core::redact::redact_text(err_msg);
        let truncated = truncate_error(&redacted);

        if job.attempts >= job.max_attempts {
            sqlx::query(
                "UPDATE slabs_jobs
                 SET status = 'dead', locked_until = NULL, last_error = ?, updated_at = ?
                 WHERE id = ? AND status = 'running' AND attempts = ?",
            )
            .bind(truncated)
            .bind(&now_str)
            .bind(&job.id)
            .bind(job.attempts)
            .execute(self.db.pool())
            .await?;
        } else {
            let exp = u32::try_from(job.attempts.clamp(0, 10)).unwrap_or(0);
            let base_backoff_ms = 2_i64.pow(exp) * 1000;
            let jitter_pct = i64::from(now.nanosecond() % 31);
            let backoff_ms = base_backoff_ms + (base_backoff_ms * jitter_pct) / 100;
            let next_run = now
                .checked_add(Duration::milliseconds(backoff_ms))
                .ok_or_else(|| SlabError::internal("job backoff timestamp overflow"))?;
            let next_run_str = format_rfc3339(next_run);
            sqlx::query(
                "UPDATE slabs_jobs
                 SET status = 'pending', locked_until = NULL, run_at = ?, last_error = ?, updated_at = ?
                 WHERE id = ? AND status = 'running' AND attempts = ?",
            )
            .bind(&next_run_str)
            .bind(truncated)
            .bind(&now_str)
            .bind(&job.id)
            .bind(job.attempts)
            .execute(self.db.pool())
            .await?;
        }

        Ok(())
    }

    /// Permanently delete completed (`status = 'done'`) jobs whose `updated_at` is older than
    /// `older_than_days` days.
    ///
    /// Passing `0` disables pruning and returns `Ok(0)`. Returns the number of rows deleted.
    pub async fn purge_completed(&self, older_than_days: u64) -> SlabResult<u64> {
        if older_than_days == 0 {
            return Ok(0);
        }
        let days = i64::try_from(older_than_days).unwrap_or(i64::MAX);
        let cutoff = days
            .checked_mul(86_400)
            .and_then(|secs| self.clock.now().checked_sub(Duration::seconds(secs)))
            .ok_or_else(|| SlabError::internal("job retention cutoff timestamp overflow"))?;
        let cutoff_str = format_rfc3339(cutoff);
        let res = sqlx::query(
            "DELETE FROM slabs_jobs
             WHERE status = 'done'
               AND updated_at < ?",
        )
        .bind(&cutoff_str)
        .execute(self.db.writer())
        .await?;
        Ok(res.rows_affected())
    }

    /// Return up to `limit` (clamped to `1..=500`) jobs ordered from newest to oldest `created_at`
    /// using the read pool.
    pub async fn list_recent(&self, limit: i64) -> SlabResult<Vec<JobRecord>> {
        let limit = limit.clamp(1, 500);
        let rows: Vec<JobRecord> = sqlx::query_as(
            "SELECT id, job_name, queue, payload_json, status, attempts, max_attempts,
                    run_at, locked_until, last_error, created_at, updated_at
             FROM slabs_jobs
             ORDER BY created_at DESC, id DESC
             LIMIT ?",
        )
        .bind(limit)
        .fetch_all(self.db.reader())
        .await?;
        Ok(rows)
    }

    /// Spawn `concurrency` background worker tasks that claim jobs, run `handler`,
    /// periodically reclaim stale leases, and exit cleanly when `shutdown` becomes `true`.
    ///
    /// Delegates to [`Jobs::spawn_workers_with_telemetry`] with incident telemetry disabled.
    /// Returns the spawned [`tokio::task::JoinHandle`]s so callers can await graceful drain.
    pub fn spawn_workers_with_shutdown<F, Fut>(
        &self,
        concurrency: usize,
        poll_interval: std::time::Duration,
        shutdown: &tokio::sync::watch::Receiver<bool>,
        handler: F,
    ) -> Vec<tokio::task::JoinHandle<()>>
    where
        F: Fn(JobRecord) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = SlabResult<()>> + Send + 'static,
    {
        self.spawn_workers_with_telemetry(
            concurrency,
            poll_interval,
            shutdown,
            handler,
            None,
            5_000,
            None,
        )
    }

    /// Spawn `concurrency` background worker tasks with runtime incident and slow-job telemetry.
    ///
    /// Each handler invocation is timed with [`Instant::now`] and runs under a 300-second timeout
    /// and `AssertUnwindSafe(...).catch_unwind()`:
    /// - Panics record `"job handler panicked"` via [`Jobs::mark_failed`] without killing the worker.
    /// - Timeouts record `"job handler timed out"` via [`Jobs::mark_failed`].
    /// - Permanent client/validation errors (`BadRequest`, `Validation`, `ValidationErrors`)
    ///   immediately dead-letter the job via [`Jobs::mark_dead`].
    /// - All other errors retry via [`Jobs::mark_failed`].
    /// - When `incidents` is `Some(...)`, any job transitioning to `dead` records a `"job_dead"`
    ///   incident, and any job finishing in `>= slow_job_ms` records a `"slow_job"` incident.
    ///
    /// Returns the spawned [`tokio::task::JoinHandle`]s so callers can await graceful drain.
    #[allow(
        clippy::too_many_arguments,
        clippy::needless_pass_by_value,
        reason = "public worker spawner preserves explicit telemetry parameters without an extra config struct"
    )]
    pub fn spawn_workers_with_telemetry<F, Fut>(
        &self,
        concurrency: usize,
        poll_interval: std::time::Duration,
        shutdown: &tokio::sync::watch::Receiver<bool>,
        handler: F,
        incidents: Option<Incidents>,
        slow_job_ms: u64,
        git_sha: Option<String>,
    ) -> Vec<tokio::task::JoinHandle<()>>
    where
        F: Fn(JobRecord) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = SlabResult<()>> + Send + 'static,
    {
        self.spawn_worker_pools_with_telemetry(
            &[WorkerPool::new("general", concurrency, ClaimFilter::Any)],
            poll_interval,
            shutdown,
            handler,
            incidents,
            slow_job_ms,
            git_sha,
        )
    }

    /// Spawn one or more [`WorkerPool`]s with the same execution, retry, and telemetry behavior as
    /// [`Jobs::spawn_workers_with_telemetry`].
    ///
    /// Each pool's workers claim only jobs allowed by its [`ClaimFilter`]. Worker 0 of the first
    /// pool also reclaims expired leases for every job, so list a pool that claims broadly first.
    /// Returns every spawned [`tokio::task::JoinHandle`] so callers can await graceful drain.
    #[allow(
        clippy::too_many_arguments,
        clippy::needless_pass_by_value,
        clippy::too_many_lines,
        reason = "public worker spawner preserves explicit telemetry parameters without an extra config struct"
    )]
    pub fn spawn_worker_pools_with_telemetry<F, Fut>(
        &self,
        pools: &[WorkerPool],
        poll_interval: std::time::Duration,
        shutdown: &tokio::sync::watch::Receiver<bool>,
        handler: F,
        incidents: Option<Incidents>,
        slow_job_ms: u64,
        git_sha: Option<String>,
    ) -> Vec<tokio::task::JoinHandle<()>>
    where
        F: Fn(JobRecord) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = SlabResult<()>> + Send + 'static,
    {
        let poll_interval = poll_interval.max(std::time::Duration::from_millis(50));
        let handler = Arc::new(handler);
        let mut worker_tasks = Vec::new();

        for (pool_idx, pool) in pools.iter().enumerate() {
            for worker_idx in 0..pool.concurrency.max(1) {
                let jobs = self.clone();
                let handler = Arc::clone(&handler);
                let mut rx = shutdown.clone();
                let incidents = incidents.clone();
                let git_sha = git_sha.clone();
                let filter = pool.filter.clone();
                let pool_name = pool.name.clone();
                let reclaims_stale = pool_idx == 0 && worker_idx == 0;
                let handle = tokio::spawn(async move {
                    let mut last_reclaim = tokio::time::Instant::now();
                    let reclaim_interval =
                        std::time::Duration::from_secs(STALE_RECLAIM_INTERVAL_SECS);

                    loop {
                        if *rx.borrow() {
                            break;
                        }

                        if reclaims_stale && last_reclaim.elapsed() >= reclaim_interval {
                            last_reclaim = tokio::time::Instant::now();
                            if let Err(err) = jobs.reclaim_stale_jobs().await {
                                tracing::error!(
                                    worker = worker_idx,
                                    error = %err,
                                    "failed to reclaim stale jobs"
                                );
                            }
                        }

                        match jobs.claim_next_matching(&filter).await {
                            Ok(Some(job)) => {
                                let started = Instant::now();
                                let exec_fut = tokio::time::timeout(
                                    std::time::Duration::from_secs(JOB_TIMEOUT_SECONDS),
                                    AssertUnwindSafe(handler(job.clone())).catch_unwind(),
                                );
                                let outcome = exec_fut.await;
                                let latency_ms = u64::try_from(started.elapsed().as_millis())
                                    .unwrap_or(u64::MAX);
                                let source_file = format!("jobs/{}.rs", job.job_name);

                                match outcome {
                                    Ok(Ok(Ok(()))) => match jobs.mark_done_attempt(&job).await {
                                        Ok(false) => {
                                            tracing::warn!(
                                                job_id = %job.id,
                                                attempt = job.attempts,
                                                "skipped marking stale job attempt done after lease reclamation"
                                            );
                                        }
                                        Err(err) => {
                                            tracing::error!(
                                                job_id = %job.id,
                                                error = %err,
                                                "failed to mark job done"
                                            );
                                        }
                                        Ok(true) => {
                                            if latency_ms >= slow_job_ms {
                                                if let Some(ref inc) = incidents {
                                                    let input = IncidentInput {
                                                    kind: "slow_job".into(),
                                                    source_file,
                                                    route_pattern: Some(job.job_name.clone()),
                                                    status_code: None,
                                                    error_message: format!(
                                                        "slow job `{}` exceeded {slow_job_ms}ms threshold",
                                                        job.job_name
                                                    ),
                                                    detail: Some(format!(
                                                        "job {} ({}) finished in {latency_ms}ms (threshold {slow_job_ms}ms)",
                                                        job.id, job.job_name
                                                    )),
                                                    context_json: json!({
                                                        "job_id": job.id,
                                                        "job_type": job.job_name,
                                                        "latency_ms": latency_ms,
                                                        "threshold_ms": slow_job_ms,
                                                    }),
                                                    git_sha: git_sha.clone(),
                                                    custom_fingerprint: None,
                                                };
                                                    if let Err(inc_err) = inc.record(input).await {
                                                        tracing::error!(
                                                            job_id = %job.id,
                                                            error = %inc_err,
                                                            "failed to record slow_job incident"
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                    },
                                    Ok(Ok(Err(err))) => {
                                        let err_str = err.to_string();
                                        let is_permanent = matches!(
                                            err,
                                            SlabError::BadRequest(_)
                                                | SlabError::Validation { .. }
                                                | SlabError::ValidationErrors(_)
                                        );
                                        let mut became_dead =
                                            is_permanent || job.attempts >= job.max_attempts;
                                        if is_permanent {
                                            tracing::warn!(
                                                job_id = %job.id,
                                                job_name = %job.job_name,
                                                error = %err,
                                                "job failed permanently; dead-lettering"
                                            );
                                            match jobs.mark_dead_attempt(&job, &err_str).await {
                                                Ok(true) => {}
                                                Ok(false) => {
                                                    became_dead = false;
                                                    tracing::warn!(
                                                        job_id = %job.id,
                                                        attempt = job.attempts,
                                                        "skipped dead-lettering stale job attempt after lease reclamation"
                                                    );
                                                }
                                                Err(mark_err) => {
                                                    tracing::error!(
                                                        job_id = %job.id,
                                                        error = %mark_err,
                                                        "failed to mark job dead"
                                                    );
                                                }
                                            }
                                        } else {
                                            tracing::warn!(
                                                job_id = %job.id,
                                                job_name = %job.job_name,
                                                error = %err,
                                                "job execution failed"
                                            );
                                            if let Err(mark_err) =
                                                jobs.mark_failed(&job, &err_str).await
                                            {
                                                tracing::error!(
                                                    job_id = %job.id,
                                                    error = %mark_err,
                                                    "failed to mark job failed"
                                                );
                                            }
                                        }
                                        if became_dead {
                                            if let Some(ref inc) = incidents {
                                                let input = IncidentInput {
                                                kind: "job_dead".into(),
                                                source_file,
                                                route_pattern: Some(job.job_name.clone()),
                                                status_code: None,
                                                error_message: err_str.clone(),
                                                detail: Some(format!(
                                                    "job {} ({}) dead-lettered after {}/{} attempts: {err_str}",
                                                    job.id, job.job_name, job.attempts, job.max_attempts
                                                )),
                                                context_json: json!({
                                                    "job_id": job.id,
                                                    "job_type": job.job_name,
                                                    "attempts": job.attempts,
                                                    "max_attempts": job.max_attempts,
                                                    "latency_ms": latency_ms,
                                                }),
                                                git_sha: git_sha.clone(),
                                                custom_fingerprint: None,
                                            };
                                                if let Err(inc_err) = inc.record(input).await {
                                                    tracing::error!(
                                                        job_id = %job.id,
                                                        error = %inc_err,
                                                        "failed to record job_dead incident"
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    Ok(Err(panic_payload)) => {
                                        let panic_msg =
                                            if let Some(s) = panic_payload.downcast_ref::<&str>() {
                                                (*s).to_owned()
                                            } else if let Some(s) =
                                                panic_payload.downcast_ref::<String>()
                                            {
                                                s.clone()
                                            } else {
                                                "job handler panicked".to_owned()
                                            };
                                        tracing::error!(
                                            job_id = %job.id,
                                            job_name = %job.job_name,
                                            panic = %panic_msg,
                                            "job handler panicked"
                                        );
                                        if let Err(mark_err) =
                                            jobs.mark_failed(&job, "job handler panicked").await
                                        {
                                            tracing::error!(
                                                job_id = %job.id,
                                                error = %mark_err,
                                                "failed to mark panicked job failed"
                                            );
                                        }
                                        if job.attempts >= job.max_attempts {
                                            if let Some(ref inc) = incidents {
                                                let input = IncidentInput {
                                                kind: "job_dead".into(),
                                                source_file,
                                                route_pattern: Some(job.job_name.clone()),
                                                status_code: None,
                                                error_message: format!(
                                                    "job handler panicked: {panic_msg}"
                                                ),
                                                detail: Some(format!(
                                                    "job {} ({}) panicked on final attempt {}/{}: {panic_msg}",
                                                    job.id, job.job_name, job.attempts, job.max_attempts
                                                )),
                                                context_json: json!({
                                                    "job_id": job.id,
                                                    "job_type": job.job_name,
                                                    "attempts": job.attempts,
                                                    "max_attempts": job.max_attempts,
                                                    "latency_ms": latency_ms,
                                                }),
                                                git_sha: git_sha.clone(),
                                                custom_fingerprint: None,
                                            };
                                                if let Err(inc_err) = inc.record(input).await {
                                                    tracing::error!(
                                                        job_id = %job.id,
                                                        error = %inc_err,
                                                        "failed to record job_dead panic incident"
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    Err(_elapsed) => {
                                        tracing::error!(
                                            job_id = %job.id,
                                            job_name = %job.job_name,
                                            "job handler timed out"
                                        );
                                        if let Err(mark_err) =
                                            jobs.mark_failed(&job, "job handler timed out").await
                                        {
                                            tracing::error!(
                                                job_id = %job.id,
                                                error = %mark_err,
                                                "failed to mark timed-out job failed"
                                            );
                                        }
                                        if job.attempts >= job.max_attempts {
                                            if let Some(ref inc) = incidents {
                                                let input = IncidentInput {
                                                    kind: "job_dead".into(),
                                                    source_file,
                                                    route_pattern: Some(job.job_name.clone()),
                                                    status_code: None,
                                                    error_message: "job handler timed out".into(),
                                                    detail: Some(format!(
                                                    "job {} ({}) timed out after {}/{} attempts",
                                                    job.id,
                                                    job.job_name,
                                                    job.attempts,
                                                    job.max_attempts
                                                )),
                                                    context_json: json!({
                                                        "job_id": job.id,
                                                        "job_type": job.job_name,
                                                        "attempts": job.attempts,
                                                        "max_attempts": job.max_attempts,
                                                        "latency_ms": latency_ms,
                                                    }),
                                                    git_sha: git_sha.clone(),
                                                    custom_fingerprint: None,
                                                };
                                                if let Err(inc_err) = inc.record(input).await {
                                                    tracing::error!(
                                                        job_id = %job.id,
                                                        error = %inc_err,
                                                        "failed to record job_dead timeout incident"
                                                    );
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            Ok(None) => {
                                tokio::select! {
                                    () = tokio::time::sleep(poll_interval) => {},
                                    _ = rx.changed() => { break; }
                                }
                            }
                            Err(err) => {
                                tracing::error!(pool = %pool_name, worker = worker_idx, error = %err, "job worker error");
                                tokio::select! {
                                    () = tokio::time::sleep(std::time::Duration::from_secs(1)) => {},
                                    _ = rx.changed() => { break; }
                                }
                            }
                        }
                    }
                    tracing::debug!(pool = %pool_name, worker = worker_idx, "job worker shut down cleanly");
                });
                worker_tasks.push(handle);
            }
        }

        worker_tasks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    async fn setup_jobs() -> (Db, Jobs) {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let jobs = Jobs::new(db.clone());
        (db, jobs)
    }

    /// Jobs queued while Slabs used chrono keep their stored `run_at` text. New jobs must claim
    /// in `run_at` order alongside them, and only once due.
    #[tokio::test]
    async fn jobs_stored_before_the_move_to_time_claim_in_run_at_order() {
        let (db, jobs) = setup_jobs().await;
        let clock = Clock::fixed(time::macros::datetime!(2030-01-02 03:04:05.5 UTC));
        let jobs = jobs.with_clock(clock.clone());

        // `run_at` and `created_at` exactly as chrono's `to_rfc3339_opts(SecondsFormat::Micros, true)`
        // wrote them.
        for (job_name, run_at) in [
            ("old_due_now", "2030-01-02T03:04:05.500000Z"),
            ("old_not_due", "2030-01-02T03:04:05.500001Z"),
            ("old_due_earlier", "2030-01-02T03:04:05.499999Z"),
            ("old_due_yesterday", "2030-01-01T03:04:05.000000Z"),
        ] {
            sqlx::query(
                "INSERT INTO slabs_jobs
                     (id, job_name, queue, payload_json, status, attempts, max_attempts, run_at,
                      created_at, updated_at)
                 VALUES (?, ?, 'default', '{}', 'pending', 0, 5, ?,
                         '2029-12-31T00:00:00.000000Z', '2029-12-31T00:00:00.000000Z')",
            )
            .bind(id::new("job"))
            .bind(job_name)
            .bind(run_at)
            .execute(db.pool())
            .await
            .unwrap();
        }
        // Runs at the clock's now, the same instant as `old_due_now`, but was created later.
        jobs.enqueue("new_due_now", json!({})).await.unwrap();

        let mut claimed = Vec::new();
        while let Some(job) = jobs.claim_next().await.unwrap() {
            claimed.push(job.job_name);
        }
        assert_eq!(
            claimed,
            [
                "old_due_yesterday",
                "old_due_earlier",
                "old_due_now",
                "new_due_now"
            ]
        );

        clock.advance(std::time::Duration::from_millis(1));
        let job = jobs.claim_next().await.unwrap().unwrap();
        assert_eq!(job.job_name, "old_not_due");
        assert_eq!(
            job.locked_until.as_deref(),
            Some("2030-01-02T03:09:35.501000Z")
        );
    }

    #[tokio::test]
    async fn enqueue_clamps_options_and_rejects_oversized_payloads() {
        let (db, jobs) = setup_jobs().await;

        // Oversized payload > 256 KiB is rejected
        let big = "x".repeat(MAX_PAYLOAD_BYTES + 1);
        let mut tx = db.begin().await.unwrap();
        let err = jobs
            .enqueue_with_options_in_tx(&mut tx, "big_job", "default", json!({ "data": big }), 5, 0)
            .await
            .unwrap_err();
        assert_eq!(err.status_code(), http_status_bad_request());
        tx.rollback().await.unwrap();

        // Clamping max_attempts (0 -> 1, 999 -> 25) and delay_seconds (-10 -> 0)
        let mut tx = db.begin().await.unwrap();
        let id_low = jobs
            .enqueue_with_options_in_tx(&mut tx, "low_job", "default", json!({}), 0, -10)
            .await
            .unwrap();
        let id_high = jobs
            .enqueue_with_options_in_tx(&mut tx, "high_job", "default", json!({}), 999, 9_999_999)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let rows = jobs.list_recent(10).await.unwrap();
        let low = rows.iter().find(|r| r.id == id_low).unwrap();
        let high = rows.iter().find(|r| r.id == id_high).unwrap();
        assert_eq!(low.max_attempts, 1);
        assert_eq!(high.max_attempts, 25);
        assert!(low.run_at.ends_with('Z'));
        assert_eq!(low.run_at.len(), 27); // YYYY-MM-DDTHH:MM:SS.ffffffZ
    }

    fn http_status_bad_request() -> u16 {
        400
    }

    #[tokio::test]
    async fn claim_sets_lease_and_reclaim_stale_jobs_recovers_or_dead_letters() {
        let (db, jobs) = setup_jobs().await;

        let mut tx = db.begin().await.unwrap();
        let retryable_id = jobs
            .enqueue_with_options_in_tx(&mut tx, "retryable", "default", json!({}), 3, 0)
            .await
            .unwrap();
        let exhausted_id = jobs
            .enqueue_with_options_in_tx(&mut tx, "exhausted", "default", json!({}), 1, 0)
            .await
            .unwrap();
        let active_id = jobs
            .enqueue_with_options_in_tx(&mut tx, "active", "default", json!({}), 3, 0)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let j1 = jobs.claim_next().await.unwrap().unwrap();
        let j2 = jobs.claim_next().await.unwrap().unwrap();
        let j3 = jobs.claim_next().await.unwrap().unwrap();
        assert!(j1.locked_until.is_some());
        assert!(j2.locked_until.is_some());
        assert!(j3.locked_until.is_some());

        // Expire leases for retryable and exhausted jobs, leave active lease in the future
        let past = format_rfc3339(time::OffsetDateTime::now_utc() - Duration::seconds(60));
        sqlx::query("UPDATE slabs_jobs SET locked_until = ? WHERE id IN (?, ?)")
            .bind(&past)
            .bind(&retryable_id)
            .bind(&exhausted_id)
            .execute(db.writer())
            .await
            .unwrap();

        let reclaimed = jobs.reclaim_stale_jobs().await.unwrap();
        assert_eq!(reclaimed, 2);

        let stats = jobs.stats().await.unwrap();
        assert_eq!(
            stats,
            JobQueueStats {
                pending: 1,
                running: 1,
                dead: 1,
                completed: 0,
            }
        );

        let rows = jobs.list_recent(10).await.unwrap();
        let r_retryable = rows.iter().find(|r| r.id == retryable_id).unwrap();
        let r_exhausted = rows.iter().find(|r| r.id == exhausted_id).unwrap();
        let r_active = rows.iter().find(|r| r.id == active_id).unwrap();
        assert_eq!(r_retryable.status, "pending");
        assert!(r_retryable.locked_until.is_none());
        assert_eq!(r_exhausted.status, "dead");
        assert!(r_exhausted.locked_until.is_none());
        assert_eq!(r_active.status, "running");
        assert!(r_active.locked_until.is_some());
    }

    #[tokio::test]
    async fn mark_dead_and_mark_failed_truncate_errors_and_clear_lease() {
        let (_db, jobs) = setup_jobs().await;

        let id1 = jobs.enqueue("j1", json!({})).await.unwrap();
        let id2 = jobs.enqueue("j2", json!({})).await.unwrap();

        let rec1 = jobs.claim_next().await.unwrap().unwrap();
        let rec2 = jobs.claim_next().await.unwrap().unwrap();

        // Multibyte UTF-8 error > 4096 bytes
        let huge_err = "é".repeat(3000); // 6000 bytes
        jobs.mark_dead(&rec1.id, &huge_err).await.unwrap();
        jobs.mark_failed(&rec2, &huge_err).await.unwrap();

        let rows = jobs.list_recent(10).await.unwrap();
        let r1 = rows.iter().find(|r| r.id == id1).unwrap();
        let r2 = rows.iter().find(|r| r.id == id2).unwrap();

        assert_eq!(r1.status, "dead");
        assert!(r1.locked_until.is_none());
        assert!(r1.last_error.as_ref().unwrap().len() <= MAX_ERROR_BYTES);

        assert_eq!(r2.status, "pending");
        assert!(r2.locked_until.is_none());
        assert!(r2.last_error.as_ref().unwrap().len() <= MAX_ERROR_BYTES);
    }

    #[tokio::test]
    async fn list_recent_clamps_limit_and_stats_counts_all_states() {
        let (_db, jobs) = setup_jobs().await;

        for i in 0..3 {
            jobs.enqueue(&format!("job_{i}"), json!({})).await.unwrap();
        }
        assert_eq!(jobs.list_recent(-1).await.unwrap().len(), 1);
        assert_eq!(jobs.list_recent(0).await.unwrap().len(), 1);
        assert_eq!(jobs.list_recent(9999).await.unwrap().len(), 3);

        let j = jobs.claim_next().await.unwrap().unwrap();
        jobs.mark_done(&j.id).await.unwrap();
        let stats = jobs.stats().await.unwrap();
        assert_eq!(stats.completed, 1);
        assert_eq!(stats.pending, 2);
    }

    #[tokio::test]
    async fn spawn_workers_catches_panics_dead_letters_permanent_errors_and_drains() {
        let (_db, jobs) = setup_jobs().await;

        let panic_id = jobs.enqueue("panic_job", json!({})).await.unwrap();
        let bad_id = jobs.enqueue("bad_req_job", json!({})).await.unwrap();
        let ok_id = jobs.enqueue("ok_job", json!({})).await.unwrap();

        let ok_ran = Arc::new(AtomicUsize::new(0));
        let ok_ran_worker = Arc::clone(&ok_ran);

        let (tx, rx) = tokio::sync::watch::channel(false);
        let handles = jobs.spawn_workers_with_shutdown(
            1,
            std::time::Duration::from_millis(50),
            &rx,
            move |job| {
                let ok_ran = Arc::clone(&ok_ran_worker);
                async move {
                    match job.job_name.as_str() {
                        "panic_job" => panic!("boom from handler"),
                        "bad_req_job" => Err(SlabError::bad_request("invalid payload")),
                        "ok_job" => {
                            ok_ran.fetch_add(1, Ordering::SeqCst);
                            Ok(())
                        }
                        _ => Ok(()),
                    }
                }
            },
        );

        // Wait until ok_job has been processed (proving the worker survived the panic)
        for _ in 0..40 {
            if ok_ran.load(Ordering::SeqCst) > 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert_eq!(ok_ran.load(Ordering::SeqCst), 1);

        let _ = tx.send(true);
        for handle in handles {
            handle.await.unwrap();
        }

        let rows = jobs.list_recent(10).await.unwrap();
        let r_panic = rows.iter().find(|r| r.id == panic_id).unwrap();
        let r_bad = rows.iter().find(|r| r.id == bad_id).unwrap();
        let r_ok = rows.iter().find(|r| r.id == ok_id).unwrap();

        assert_eq!(r_panic.status, "pending");
        assert_eq!(r_panic.last_error.as_deref(), Some("job handler panicked"));
        assert_eq!(r_bad.status, "dead");
        assert_eq!(r_ok.status, "done");
    }

    #[tokio::test]
    async fn claim_next_matching_filters_by_job_name() {
        let (_db, jobs) = setup_jobs().await;
        let a = jobs.enqueue("a", json!({})).await.unwrap();
        let b = jobs.enqueue("b", json!({})).await.unwrap();
        let c = jobs.enqueue("c", json!({})).await.unwrap();

        let only_missing = ClaimFilter::Only(vec!["zzz".to_string()]);
        assert!(jobs
            .claim_next_matching(&only_missing)
            .await
            .unwrap()
            .is_none());
        assert!(jobs
            .claim_next_matching(&ClaimFilter::Only(Vec::new()))
            .await
            .unwrap()
            .is_none());

        let only_b = ClaimFilter::Only(vec!["b".to_string()]);
        assert_eq!(
            jobs.claim_next_matching(&only_b).await.unwrap().unwrap().id,
            b
        );
        let except_a = ClaimFilter::Except(vec!["a".to_string()]);
        let claimed_c = jobs.claim_next_matching(&except_a).await.unwrap().unwrap();
        assert_eq!(claimed_c.id, c);
        assert_eq!(claimed_c.status, "running");
        assert_eq!(claimed_c.attempts, 1);
        assert_eq!(jobs.claim_next().await.unwrap().unwrap().id, a);
        assert!(jobs
            .claim_next_matching(&ClaimFilter::Except(Vec::new()))
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn enqueue_unless_active_skips_while_pending_or_running() {
        let (_db, jobs) = setup_jobs().await;
        let payload = json!({ "sweep": true });

        let first = jobs
            .enqueue_unless_active("sweep", "checks", payload.clone(), 2)
            .await
            .unwrap()
            .expect("first enqueue inserts");
        assert!(jobs
            .enqueue_unless_active("sweep", "checks", payload.clone(), 2)
            .await
            .unwrap()
            .is_none());
        // A different payload is a different schedule.
        assert!(jobs
            .enqueue_unless_active("sweep", "checks", json!({ "sweep": false }), 2)
            .await
            .unwrap()
            .is_some());

        let claimed = jobs
            .claim_next_matching(&ClaimFilter::Only(vec!["sweep".to_string()]))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claimed.id, first);
        assert_eq!(claimed.queue, "checks");
        assert_eq!(claimed.max_attempts, 2);
        assert!(jobs
            .enqueue_unless_active("sweep", "checks", payload.clone(), 2)
            .await
            .unwrap()
            .is_none());

        assert!(jobs.mark_done_attempt(&claimed).await.unwrap());
        assert!(jobs
            .enqueue_unless_active("sweep", "checks", payload, 2)
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn worker_pools_keep_a_blocked_lane_from_stalling_other_jobs() {
        let (_db, jobs) = setup_jobs().await;
        let release = Arc::new(tokio::sync::Notify::new());
        let fast_ran = Arc::new(AtomicUsize::new(0));

        let slow_id = jobs.enqueue("slow", json!({})).await.unwrap();
        let fast_id = jobs.enqueue("fast", json!({})).await.unwrap();

        let (tx, rx) = tokio::sync::watch::channel(false);
        let handler_release = Arc::clone(&release);
        let handler_fast_ran = Arc::clone(&fast_ran);
        let handles = jobs.spawn_worker_pools_with_telemetry(
            &[
                WorkerPool::new("general", 1, ClaimFilter::Except(vec!["slow".into()])),
                WorkerPool::new("slow", 1, ClaimFilter::Only(vec!["slow".into()])),
            ],
            std::time::Duration::from_millis(50),
            &rx,
            move |job| {
                let release = Arc::clone(&handler_release);
                let fast_ran = Arc::clone(&handler_fast_ran);
                async move {
                    if job.job_name == "slow" {
                        release.notified().await;
                    } else {
                        fast_ran.fetch_add(1, Ordering::SeqCst);
                    }
                    Ok(())
                }
            },
            None,
            60_000,
            None,
        );
        assert_eq!(handles.len(), 2);

        for _ in 0..40 {
            if fast_ran.load(Ordering::SeqCst) > 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert_eq!(fast_ran.load(Ordering::SeqCst), 1);
        let rows = jobs.list_recent(10).await.unwrap();
        assert_eq!(
            rows.iter().find(|r| r.id == fast_id).unwrap().status,
            "done"
        );
        assert_eq!(
            rows.iter().find(|r| r.id == slow_id).unwrap().status,
            "running"
        );

        release.notify_one();
        for _ in 0..40 {
            let rows = jobs.list_recent(10).await.unwrap();
            if rows.iter().find(|r| r.id == slow_id).unwrap().status == "done" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let _ = tx.send(true);
        for handle in handles {
            handle.await.unwrap();
        }
        let rows = jobs.list_recent(10).await.unwrap();
        assert_eq!(
            rows.iter().find(|r| r.id == slow_id).unwrap().status,
            "done"
        );
    }

    #[tokio::test]
    async fn spawn_workers_with_telemetry_records_dead_and_slow_job_incidents() {
        let (db, jobs) = setup_jobs().await;
        let incidents = Incidents::new(db.clone());

        let mut tx = db.begin().await.unwrap();
        jobs.enqueue_with_options_in_tx(&mut tx, "send_email", "default", json!({}), 1, 0)
            .await
            .unwrap();
        jobs.enqueue_with_options_in_tx(&mut tx, "crash_once", "default", json!({}), 1, 0)
            .await
            .unwrap();
        jobs.enqueue_with_options_in_tx(&mut tx, "heavy_report", "default", json!({}), 1, 0)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let done_count = Arc::new(AtomicUsize::new(0));
        let done_worker = Arc::clone(&done_count);

        let (tx_shut, rx_shut) = tokio::sync::watch::channel(false);
        let handles = jobs.spawn_workers_with_telemetry(
            1,
            std::time::Duration::from_millis(50),
            &rx_shut,
            move |job| {
                let done = Arc::clone(&done_worker);
                async move {
                    match job.job_name.as_str() {
                        "send_email" => Err(SlabError::bad_request("invalid recipient")),
                        "crash_once" => panic!("unexpected nil pointer"),
                        "heavy_report" => {
                            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                            done.fetch_add(1, Ordering::SeqCst);
                            Ok(())
                        }
                        _ => Ok(()),
                    }
                }
            },
            Some(incidents.clone()),
            10,
            Some("sha_test_jobs".into()),
        );

        for _ in 0..60 {
            if done_count.load(Ordering::SeqCst) > 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert_eq!(done_count.load(Ordering::SeqCst), 1);

        // Give the worker loop a moment to finish recording the slow_job incident
        for _ in 0..40 {
            if incidents.list(Some("open"), 20).await.unwrap().len() >= 3 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }

        let _ = tx_shut.send(true);
        for handle in handles {
            handle.await.unwrap();
        }

        let recorded = incidents.list(Some("open"), 20).await.unwrap();
        assert_eq!(recorded.len(), 3, "expected 3 incidents, got: {recorded:?}");

        let email_inc = recorded
            .iter()
            .find(|i| i.source_file == "jobs/send_email.rs")
            .unwrap();
        assert_eq!(email_inc.kind, "job_dead");
        assert_eq!(email_inc.git_sha.as_deref(), Some("sha_test_jobs"));
        let email_ctx: Value = serde_json::from_str(&email_inc.context_json).unwrap();
        assert_eq!(email_ctx["job_type"], "send_email");
        assert_eq!(email_ctx["attempts"], 1);
        assert_eq!(email_ctx["max_attempts"], 1);

        let panic_inc = recorded
            .iter()
            .find(|i| i.source_file == "jobs/crash_once.rs")
            .unwrap();
        assert_eq!(panic_inc.kind, "job_dead");
        assert!(panic_inc.error_message.contains("unexpected nil pointer"));

        let slow_inc = recorded
            .iter()
            .find(|i| i.source_file == "jobs/heavy_report.rs")
            .unwrap();
        assert_eq!(slow_inc.kind, "slow_job");
        let slow_ctx: Value = serde_json::from_str(&slow_inc.context_json).unwrap();
        assert_eq!(slow_ctx["job_type"], "heavy_report");
        assert_eq!(slow_ctx["threshold_ms"], 10);
        assert!(slow_ctx["latency_ms"].as_u64().unwrap() >= 10);
    }

    #[tokio::test]
    async fn purge_completed_removes_only_old_done_jobs_and_respects_zero() {
        let (db, jobs) = setup_jobs().await;

        let old_done_id = jobs.enqueue("old_done", json!({})).await.unwrap();
        let recent_done_id = jobs.enqueue("recent_done", json!({})).await.unwrap();
        let old_dead_id = jobs.enqueue("old_dead", json!({})).await.unwrap();
        let old_pending_id = jobs.enqueue("old_pending", json!({})).await.unwrap();

        // Mark first two done and third dead; leave fourth pending
        let j1 = jobs.claim_next().await.unwrap().unwrap();
        jobs.mark_done(&j1.id).await.unwrap();
        let j2 = jobs.claim_next().await.unwrap().unwrap();
        jobs.mark_done(&j2.id).await.unwrap();
        let j3 = jobs.claim_next().await.unwrap().unwrap();
        jobs.mark_dead(&j3.id, "fatal").await.unwrap();

        let ten_days_ago = format_rfc3339(time::OffsetDateTime::now_utc() - Duration::days(10));
        sqlx::query("UPDATE slabs_jobs SET updated_at = ? WHERE id IN (?, ?, ?)")
            .bind(&ten_days_ago)
            .bind(&old_done_id)
            .bind(&old_dead_id)
            .bind(&old_pending_id)
            .execute(db.writer())
            .await
            .unwrap();

        // 0 disables pruning
        assert_eq!(jobs.purge_completed(0).await.unwrap(), 0);
        assert_eq!(jobs.list_recent(10).await.unwrap().len(), 4);

        // Purging completed jobs older than 7 days deletes only old_done_id
        assert_eq!(jobs.purge_completed(7).await.unwrap(), 1);

        let remaining = jobs.list_recent(10).await.unwrap();
        assert_eq!(remaining.len(), 3);
        assert!(!remaining.iter().any(|r| r.id == old_done_id));
        assert!(remaining.iter().any(|r| r.id == recent_done_id));
        assert!(remaining.iter().any(|r| r.id == old_dead_id));
        assert!(remaining.iter().any(|r| r.id == old_pending_id));
    }
}
