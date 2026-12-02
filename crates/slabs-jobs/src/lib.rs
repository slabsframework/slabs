//! Durable SQLite-backed background job queue for Slabs applications.
//!
//! # Owned table
//!
//! This crate reads and writes the `slabs_jobs` table created by `Db::init_system_tables`.
//! Each row stores `id` (`job_<ulid>`), `job_name`, `queue`, `payload_json`, `status`,
//! `attempts`, `max_attempts`, `run_at`, `last_error`, `created_at`, and `updated_at`.
//! Job polling uses the `idx_slabs_jobs_poll` index on `(status, run_at, created_at)`.
//!
//! # Agent invariants
//!
//! - Prefer [`Jobs::enqueue_in_tx`] or [`Jobs::enqueue_with_options_in_tx`] inside an open
//!   domain transaction so domain writes and background jobs commit or roll back atomically.
//! - Use [`Jobs::enqueue`] only when no surrounding database mutation exists.
//! - Failed jobs retry with exponential backoff (`2^attempts` seconds, capped at 1024 seconds).
//! - Jobs move to `dead` status once `attempts >= max_attempts` (default `5`).
//! - Pass a `job_name` that matches a registered runtime job handler.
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

use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use slabs_core::{id, SlabResult};
use slabs_db::Db;
use sqlx::{Sqlite, Transaction};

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
    /// RFC 3339 timestamp when the job becomes eligible to run.
    pub run_at: String,
    /// Error message recorded from the most recent failed attempt.
    pub last_error: Option<String>,
    /// RFC 3339 creation timestamp.
    pub created_at: String,
    /// RFC 3339 timestamp of the last status update.
    pub updated_at: String,
}

/// Handle for enqueueing, claiming, and updating jobs in `slabs_jobs`.
///
/// Supports enqueueing inside a SQLite transaction so domain writes and background jobs
/// commit or roll back atomically without an external broker.
#[derive(Debug, Clone)]
pub struct Jobs {
    db: Db,
}

impl Jobs {
    /// Create a job queue handle backed by `db`.
    #[must_use]
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Enqueue a job inside an open SQLite transaction on the `"default"` queue.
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

    /// Enqueue a job inside an open SQLite transaction with explicit queue, retry limit, and delay.
    ///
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
        let job_id = id::new("job");
        let now = Utc::now();
        let run_at = now + Duration::seconds(delay_seconds);
        let now_str = now.to_rfc3339();
        let run_at_str = run_at.to_rfc3339();
        let payload_json = payload.to_string();

        sqlx::query(
            "INSERT INTO slabs_jobs
                (id, job_name, queue, payload_json, status, attempts, max_attempts, run_at, created_at, updated_at)
             VALUES (?, ?, ?, ?, 'pending', 0, ?, ?, ?, ?)",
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

    /// Claim the oldest ready job atomically using SQLite `UPDATE ... RETURNING`.
    ///
    /// Selects one `pending` row with `run_at <= now`, sets `status` to `running`, and
    /// increments `attempts` by 1. Returns `None` when no job is ready.
    pub async fn claim_next(&self) -> SlabResult<Option<JobRecord>> {
        let now_str = Utc::now().to_rfc3339();
        let job: Option<JobRecord> = sqlx::query_as(
            "UPDATE slabs_jobs
             SET status = 'running',
                 attempts = attempts + 1,
                 updated_at = ?
             WHERE id = (
                 SELECT id FROM slabs_jobs
                 WHERE status = 'pending' AND run_at <= ?
                 ORDER BY run_at ASC, created_at ASC
                 LIMIT 1
             )
             RETURNING id, job_name, queue, payload_json, status, attempts, max_attempts,
                       run_at, last_error, created_at, updated_at",
        )
        .bind(&now_str)
        .bind(&now_str)
        .fetch_optional(self.db.pool())
        .await?;

        Ok(job)
    }

    /// Mark `job_id` as `done` in `slabs_jobs`.
    pub async fn mark_done(&self, job_id: &str) -> SlabResult<()> {
        let now_str = Utc::now().to_rfc3339();
        sqlx::query("UPDATE slabs_jobs SET status = 'done', updated_at = ? WHERE id = ?")
            .bind(&now_str)
            .bind(job_id)
            .execute(self.db.pool())
            .await?;
        Ok(())
    }

    /// Record a failed execution attempt for `job` and reschedule or dead-letter it.
    ///
    /// Sets `status` to `dead` when `job.attempts >= job.max_attempts`. Otherwise resets
    /// `status` to `pending` and sets `run_at` to `now + 2^attempts` seconds (capped at 1024 seconds).
    pub async fn mark_failed(&self, job: &JobRecord, err_msg: &str) -> SlabResult<()> {
        let now = Utc::now();
        let now_str = now.to_rfc3339();

        if job.attempts >= job.max_attempts {
            sqlx::query(
                "UPDATE slabs_jobs
                 SET status = 'dead', last_error = ?, updated_at = ?
                 WHERE id = ?",
            )
            .bind(err_msg)
            .bind(&now_str)
            .bind(&job.id)
            .execute(self.db.pool())
            .await?;
        } else {
            let exp = u32::try_from(job.attempts.clamp(0, 10)).unwrap_or(0);
            let backoff_secs = 2_i64.pow(exp);
            let next_run = (now + Duration::seconds(backoff_secs)).to_rfc3339();
            sqlx::query(
                "UPDATE slabs_jobs
                 SET status = 'pending', run_at = ?, last_error = ?, updated_at = ?
                 WHERE id = ?",
            )
            .bind(&next_run)
            .bind(err_msg)
            .bind(&now_str)
            .bind(&job.id)
            .execute(self.db.pool())
            .await?;
        }

        Ok(())
    }

    /// Return up to `limit` jobs ordered from newest to oldest `created_at`.
    pub async fn list_recent(&self, limit: i64) -> SlabResult<Vec<JobRecord>> {
        let rows: Vec<JobRecord> = sqlx::query_as(
            "SELECT id, job_name, queue, payload_json, status, attempts, max_attempts,
                    run_at, last_error, created_at, updated_at
             FROM slabs_jobs
             ORDER BY created_at DESC
             LIMIT ?",
        )
        .bind(limit)
        .fetch_all(self.db.pool())
        .await?;
        Ok(rows)
    }
}
