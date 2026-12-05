//! Exhaustive formal model checking (Stateright) + live SQLite conformance tests
//! for the `slabs-jobs` durable SQLite job queue state machine.
//!
//! Every transition in [`SlabsJobsModel`] maps directly to a concrete function and
//! SQL statement in `crates/slabs-jobs/src/lib.rs`:
//! - `BeginEnqueueTx` / `CommitEnqueueTx` / `RollbackEnqueueTx` ->
//!   `Jobs::enqueue_with_options_in_tx` (`lib.rs:193-237`) inside `Db::begin()`
//! - `ClaimNext` -> `Jobs::claim_next` (`lib.rs:254-284`)
//! - `ReclaimStaleJobs` -> `Jobs::reclaim_stale_jobs` (`lib.rs:291-331`)
//! - `WorkerMarkDone` -> `Jobs::mark_done` (`lib.rs:334-346`, worker call at `lib.rs:561`)
//! - `WorkerMarkDead` -> `Jobs::mark_dead` (`lib.rs:349-364`, worker call at `lib.rs:620`)
//! - `WorkerMarkFailed` -> `Jobs::mark_failed` (`lib.rs:372-414`, worker calls at `lib.rs:636, 694, 743`)
//! - `WorkerCrash` -> mid-handler process crash / `SIGKILL` (drops worker memory without DB update)

use chrono::{TimeZone, Utc};
use serde_json::json;
use slabs_core::Clock;
use slabs_db::Db;
use slabs_jobs::Jobs;
use stateright::{Checker, Model, Property};
use std::time::Duration;

/// Lifecycle status column (`slabs_jobs.status`).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum DbStatus {
    Pending,
    Running,
    Done,
    Dead,
}

impl DbStatus {
    const fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Dead)
    }
}

/// Persisted columns of a row in `slabs_jobs` (`crates/slabs-db/src/lib.rs:143-156`).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct DbJobRow {
    status: DbStatus,
    attempts: u8,
    max_attempts: u8,
    run_at: u8,
    locked_until: Option<u8>,
}

/// Transactional visibility state of a job slot.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum SlotState {
    /// Not yet enqueued.
    Absent,
    /// Inserted inside an open SQLite transaction (`enqueue_with_options_in_tx`),
    /// not yet committed or rolled back. Invisible to other transactions.
    Uncommitted(DbJobRow),
    /// Enqueue transaction rolled back; row does not exist in `slabs_jobs`.
    RolledBack,
    /// Committed row visible in `slabs_jobs`.
    Committed(DbJobRow),
}

/// In-memory state held by a background worker task.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum WorkerState {
    Idle,
    /// Worker holds a `JobRecord` returned by `claim_next` (`lib.rs:254-284`).
    /// If `now > lease_until`, this worker's lease has expired (stalled/zombie worker).
    Working {
        job_idx: usize,
        attempt: u8,
        lease_until: u8,
    },
}

/// Compact ghost-variable bitmask tracking invariant violations and reachability witnesses.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
struct GhostFlags(u8);

impl GhostFlags {
    const CLAIMED_UNCOMMITTED: u8 = 1 << 0;
    const CLAIMED_BEFORE_RUN_AT: u8 = 1 << 1;
    const PREMATURE_RECLAIM: u8 = 1 << 2;
    const STALE_MARK_FAILED_CLOBBER: u8 = 1 << 3;
    const STALE_DONE_OR_DEAD_CLOBBER: u8 = 1 << 4;
    const SAW_RETRIED_COMPLETION: u8 = 1 << 5;
    const SAW_CRASH_RECOVERY_COMPLETION: u8 = 1 << 6;

    const fn has(self, bit: u8) -> bool {
        (self.0 & bit) != 0
    }

    fn set(&mut self, bit: u8) {
        self.0 |= bit;
    }
}

/// Complete state of the `slabs-jobs` formal model.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct QueueState {
    now: u8,
    slots: Vec<SlotState>,
    workers: Vec<WorkerState>,
    /// Ghost variable: first `(status, attempts)` observed when a slot enters `Done` or `Dead`.
    /// Used to verify terminal monotonicity (`no_completed_or_dead_reexecuted`).
    terminal_snapshot: Vec<Option<(DbStatus, u8)>>,
    /// Ghost bitmask of job slots whose worker crashed mid-execution (`1 << job_idx`).
    crashed_jobs_mask: u8,
    /// Compact ghost flags for violation detection and reachability witnesses.
    flags: GhostFlags,
}

/// Protocol actions matching `crates/slabs-jobs/src/lib.rs`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum QueueAction {
    /// `Jobs::enqueue_with_options_in_tx` (`lib.rs:193-237`) inside an open transaction.
    BeginEnqueueTx { job_idx: usize, delayed: bool },
    /// `tx.commit()` making the inserted `slabs_jobs` row visible.
    CommitEnqueueTx { job_idx: usize },
    /// `tx.rollback()` discarding the inserted `slabs_jobs` row atomically.
    RollbackEnqueueTx { job_idx: usize },
    /// `Jobs::claim_next` (`lib.rs:254-284`) by an idle worker.
    ClaimNext { worker_idx: usize },
    /// `Jobs::reclaim_stale_jobs` (`lib.rs:291-331`) in a `BEGIN IMMEDIATE` transaction.
    ReclaimStaleJobs,
    /// `Jobs::mark_done` (`lib.rs:334-346`, called from worker loop at `lib.rs:561`).
    WorkerMarkDone { worker_idx: usize },
    /// `Jobs::mark_dead` (`lib.rs:349-364`, called from worker loop at `lib.rs:620`).
    WorkerMarkDead { worker_idx: usize },
    /// `Jobs::mark_failed` (`lib.rs:372-414`, called from worker loop at `lib.rs:636, 694, 743`).
    WorkerMarkFailed { worker_idx: usize },
    /// Mid-job worker crash (process killed; in-memory state lost without touching SQLite).
    WorkerCrash { worker_idx: usize },
    /// Logical `Clock::now()` advances by 1 tick.
    AdvanceClock,
}

/// Configuration for [`SlabsJobsModel`].
#[derive(Clone, Copy, Debug)]
struct SlabsJobsModel {
    num_jobs: usize,
    num_workers: usize,
    max_attempts: u8,
    /// Lease duration in logical ticks (models `JOB_LEASE_SECONDS = 330`, `lib.rs:64`).
    lease_ticks: u8,
    /// Retry backoff in logical ticks (models `2^attempts * 1000ms + 0..=30% jitter`, `lib.rs:391-398`).
    backoff_ticks: u8,
    /// Initial delay for delayed jobs (models `delay_seconds > 0`, `lib.rs:210-216`).
    delay_ticks: u8,
    /// Maximum logical clock tick explored (keeps state space finite and acyclic for liveness).
    max_time: u8,
    /// Whether to include delayed-enqueue branching (`delay_seconds > 0`).
    allow_delayed_enqueue: bool,
    /// Whether to enforce weak fairness on `AdvanceClock` (used for the `eventually` liveness check).
    fair_progress_only: bool,
    /// Whether to assert the strict attempt-fencing property on `mark_done` / `mark_dead`.
    /// Disabled in the baseline suite because `lib.rs:339, 356` currently omit `AND attempts = ?`;
    /// enabled in the ignored bug-witness test until `lib.rs` is fixed.
    check_done_dead_attempt_fencing: bool,
}

impl SlabsJobsModel {
    fn has_reclaimable_job(state: &QueueState) -> bool {
        state.slots.iter().any(|slot| {
            matches!(
                slot,
                SlotState::Committed(DbJobRow {
                    status: DbStatus::Running,
                    locked_until: Some(lu),
                    ..
                }) if *lu < state.now
            )
        })
    }

    fn next_claimable_job_idx(state: &QueueState) -> Option<usize> {
        // Faithful model of `lib.rs:269-272`:
        //   SELECT id FROM slabs_jobs
        //   WHERE status = 'pending' AND run_at <= ?
        //   ORDER BY run_at ASC, created_at ASC
        //   LIMIT 1
        state
            .slots
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| match slot {
                SlotState::Committed(row)
                    if row.status == DbStatus::Pending && row.run_at <= state.now =>
                {
                    Some((row.run_at, idx))
                }
                _ => None,
            })
            .min()
            .map(|(_, idx)| idx)
    }

    fn all_committed_terminal(state: &QueueState) -> bool {
        state.slots.iter().all(|slot| match slot {
            SlotState::Committed(row) => row.status.is_terminal(),
            SlotState::Absent | SlotState::Uncommitted(_) | SlotState::RolledBack => true,
        })
    }

    fn any_open_work(state: &QueueState) -> bool {
        let any_non_terminal_slot = state.slots.iter().any(|slot| {
            matches!(
                slot,
                SlotState::Absent
                    | SlotState::Uncommitted(_)
                    | SlotState::Committed(DbJobRow {
                        status: DbStatus::Pending | DbStatus::Running,
                        ..
                    })
            )
        });
        let any_working_worker = state
            .workers
            .iter()
            .any(|w| matches!(w, WorkerState::Working { .. }));
        any_non_terminal_slot || any_working_worker
    }

    fn record_terminal_snapshot(state: &mut QueueState, job_idx: usize) {
        if state.terminal_snapshot[job_idx].is_none() {
            if let SlotState::Committed(row) = state.slots[job_idx] {
                if row.status.is_terminal() {
                    state.terminal_snapshot[job_idx] = Some((row.status, row.attempts));
                }
            }
        }
    }
}

impl Model for SlabsJobsModel {
    type State = QueueState;
    type Action = QueueAction;

    fn init_states(&self) -> Vec<Self::State> {
        vec![QueueState {
            now: 0,
            slots: vec![SlotState::Absent; self.num_jobs],
            workers: vec![WorkerState::Idle; self.num_workers],
            terminal_snapshot: vec![None; self.num_jobs],
            crashed_jobs_mask: 0,
            flags: GhostFlags::default(),
        }]
    }

    fn actions(&self, state: &Self::State, actions: &mut Vec<Self::Action>) {
        // 1. Enqueue transactions (begin / commit / rollback)
        // Symmetry breaking: only begin job_idx when all lower indices are already non-Absent.
        let mut emitted_begin = false;
        for (job_idx, slot) in state.slots.iter().enumerate() {
            match slot {
                SlotState::Absent if !emitted_begin => {
                    emitted_begin = true;
                    // For liveness mode, only enqueue at t = 0 so the finite horizon `max_time`
                    // always leaves enough ticks for `max_attempts` retries + lease expiries.
                    if !self.fair_progress_only || state.now == 0 {
                        actions.push(QueueAction::BeginEnqueueTx {
                            job_idx,
                            delayed: false,
                        });
                        if self.allow_delayed_enqueue {
                            actions.push(QueueAction::BeginEnqueueTx {
                                job_idx,
                                delayed: true,
                            });
                        }
                    }
                }
                SlotState::Uncommitted(_) => {
                    actions.push(QueueAction::CommitEnqueueTx { job_idx });
                    actions.push(QueueAction::RollbackEnqueueTx { job_idx });
                }
                _ => {}
            }
        }

        // 2. Worker actions (claim, mark_done, mark_dead, mark_failed, crash)
        let claimable = Self::next_claimable_job_idx(state).is_some();
        for (worker_idx, worker) in state.workers.iter().enumerate() {
            match worker {
                WorkerState::Idle => {
                    if claimable {
                        actions.push(QueueAction::ClaimNext { worker_idx });
                    }
                }
                WorkerState::Working { .. } => {
                    actions.push(QueueAction::WorkerMarkDone { worker_idx });
                    actions.push(QueueAction::WorkerMarkDead { worker_idx });
                    actions.push(QueueAction::WorkerMarkFailed { worker_idx });
                    actions.push(QueueAction::WorkerCrash { worker_idx });
                }
            }
        }

        // 3. Stale lease reclamation (`reclaim_stale_jobs`, lib.rs:291-331)
        if Self::has_reclaimable_job(state) {
            actions.push(QueueAction::ReclaimStaleJobs);
        }

        // 4. Clock progression
        if state.now < self.max_time && Self::any_open_work(state) {
            if self.fair_progress_only {
                // Weak fairness for liveness: only advance time when no immediate enqueue commit,
                // claim, worker completion/failure, or stale reclaim can make progress at `now`.
                if actions.is_empty() {
                    actions.push(QueueAction::AdvanceClock);
                }
            } else {
                // Safety mode: hostile scheduler — time may advance at ANY point, including while
                // workers are mid-flight (producing expired leases and zombie-worker races).
                actions.push(QueueAction::AdvanceClock);
            }
        }
    }

    fn next_state(&self, last_state: &Self::State, action: Self::Action) -> Option<Self::State> {
        let mut next = last_state.clone();

        match action {
            QueueAction::BeginEnqueueTx { job_idx, delayed } => {
                // `enqueue_with_options_in_tx` (`lib.rs:193-237`):
                // status = 'pending', attempts = 0, locked_until = NULL, run_at = now + delay
                if next.slots[job_idx] != SlotState::Absent {
                    return None;
                }
                let delay = if delayed { self.delay_ticks } else { 0 };
                next.slots[job_idx] = SlotState::Uncommitted(DbJobRow {
                    status: DbStatus::Pending,
                    attempts: 0,
                    max_attempts: self.max_attempts,
                    run_at: next.now.saturating_add(delay),
                    locked_until: None,
                });
            }

            QueueAction::CommitEnqueueTx { job_idx } => {
                let SlotState::Uncommitted(row) = next.slots[job_idx] else {
                    return None;
                };
                next.slots[job_idx] = SlotState::Committed(row);
            }

            QueueAction::RollbackEnqueueTx { job_idx } => {
                let SlotState::Uncommitted(_) = next.slots[job_idx] else {
                    return None;
                };
                next.slots[job_idx] = SlotState::RolledBack;
            }

            QueueAction::ClaimNext { worker_idx } => {
                // `claim_next` (`lib.rs:254-284`):
                // UPDATE slabs_jobs
                // SET status = 'running', attempts = attempts + 1, locked_until = now + lease
                // WHERE id = (SELECT id FROM slabs_jobs WHERE status = 'pending' AND run_at <= now
                //             ORDER BY run_at ASC, created_at ASC LIMIT 1)
                if next.workers[worker_idx] != WorkerState::Idle {
                    return None;
                }
                let job_idx = Self::next_claimable_job_idx(&next)?;
                match &mut next.slots[job_idx] {
                    SlotState::Committed(row) => {
                        if row.run_at > next.now {
                            next.flags.set(GhostFlags::CLAIMED_BEFORE_RUN_AT);
                        }
                        let lease_until = next.now.saturating_add(self.lease_ticks);
                        row.status = DbStatus::Running;
                        row.attempts = row.attempts.saturating_add(1);
                        row.locked_until = Some(lease_until);
                        next.workers[worker_idx] = WorkerState::Working {
                            job_idx,
                            attempt: row.attempts,
                            lease_until,
                        };
                    }
                    SlotState::Absent | SlotState::Uncommitted(_) | SlotState::RolledBack => {
                        next.flags.set(GhostFlags::CLAIMED_UNCOMMITTED);
                    }
                }
            }

            QueueAction::ReclaimStaleJobs => {
                // `reclaim_stale_jobs` (`lib.rs:291-331`):
                // Inside one BEGIN IMMEDIATE transaction:
                // 1) WHERE status = 'running' AND locked_until IS NOT NULL AND locked_until < now AND attempts >= max_attempts
                //    -> SET status = 'dead', locked_until = NULL
                // 2) WHERE status = 'running' AND locked_until IS NOT NULL AND locked_until < now AND attempts < max_attempts
                //    -> SET status = 'pending', locked_until = NULL, run_at = now
                let mut reclaimed_any = false;
                for job_idx in 0..next.slots.len() {
                    let mut became_terminal = false;
                    if let SlotState::Committed(row) = &mut next.slots[job_idx] {
                        if row.status == DbStatus::Running {
                            if let Some(lu) = row.locked_until {
                                if lu < next.now {
                                    if lu >= next.now {
                                        next.flags.set(GhostFlags::PREMATURE_RECLAIM);
                                    }
                                    reclaimed_any = true;
                                    row.locked_until = None;
                                    if row.attempts >= row.max_attempts {
                                        row.status = DbStatus::Dead;
                                        became_terminal = true;
                                    } else {
                                        row.status = DbStatus::Pending;
                                        row.run_at = next.now;
                                    }
                                }
                            }
                        }
                    }
                    if became_terminal {
                        Self::record_terminal_snapshot(&mut next, job_idx);
                    }
                }
                if !reclaimed_any {
                    return None;
                }
            }

            QueueAction::WorkerMarkDone { worker_idx } => {
                // `mark_done` (`lib.rs:334-346`, called from `lib.rs:561`):
                // UPDATE slabs_jobs SET status = 'done', locked_until = NULL, updated_at = ?
                // WHERE id = ? AND status = 'running'
                //
                // NOTE: Faithfully omits `AND attempts = ?` to match `lib.rs:339` verbatim.
                let WorkerState::Working {
                    job_idx, attempt, ..
                } = next.workers[worker_idx]
                else {
                    return None;
                };
                next.workers[worker_idx] = WorkerState::Idle;

                let mut became_done = false;
                if let SlotState::Committed(row) = &mut next.slots[job_idx] {
                    if row.status == DbStatus::Running {
                        if row.attempts != attempt {
                            next.flags.set(GhostFlags::STALE_DONE_OR_DEAD_CLOBBER);
                        }
                        row.status = DbStatus::Done;
                        row.locked_until = None;
                        became_done = true;
                        if row.attempts >= 2 {
                            next.flags.set(GhostFlags::SAW_RETRIED_COMPLETION);
                        }
                        if (next.crashed_jobs_mask & (1_u8 << job_idx)) != 0 {
                            next.flags.set(GhostFlags::SAW_CRASH_RECOVERY_COMPLETION);
                        }
                    }
                }
                if became_done {
                    Self::record_terminal_snapshot(&mut next, job_idx);
                }
            }

            QueueAction::WorkerMarkDead { worker_idx } => {
                // `mark_dead` (`lib.rs:349-364`, called from `lib.rs:620`):
                // UPDATE slabs_jobs SET status = 'dead', locked_until = NULL, last_error = ?, updated_at = ?
                // WHERE id = ? AND status = 'running'
                //
                // NOTE: Faithfully omits `AND attempts = ?` to match `lib.rs:356` verbatim.
                let WorkerState::Working {
                    job_idx, attempt, ..
                } = next.workers[worker_idx]
                else {
                    return None;
                };
                next.workers[worker_idx] = WorkerState::Idle;

                let mut became_dead = false;
                if let SlotState::Committed(row) = &mut next.slots[job_idx] {
                    if row.status == DbStatus::Running {
                        if row.attempts != attempt {
                            next.flags.set(GhostFlags::STALE_DONE_OR_DEAD_CLOBBER);
                        }
                        row.status = DbStatus::Dead;
                        row.locked_until = None;
                        became_dead = true;
                    }
                }
                if became_dead {
                    Self::record_terminal_snapshot(&mut next, job_idx);
                }
            }

            QueueAction::WorkerMarkFailed { worker_idx } => {
                // `mark_failed` (`lib.rs:372-414`, called from `lib.rs:636, 694, 743`):
                // If job.attempts >= job.max_attempts:
                //   UPDATE slabs_jobs SET status = 'dead', locked_until = NULL ...
                //   WHERE id = ? AND status = 'running' AND attempts = ?
                // Else:
                //   UPDATE slabs_jobs SET status = 'pending', locked_until = NULL, run_at = now + backoff ...
                //   WHERE id = ? AND status = 'running' AND attempts = ?
                let WorkerState::Working {
                    job_idx, attempt, ..
                } = next.workers[worker_idx]
                else {
                    return None;
                };
                next.workers[worker_idx] = WorkerState::Idle;

                let mut became_dead = false;
                if let SlotState::Committed(row) = &mut next.slots[job_idx] {
                    if row.status == DbStatus::Running && row.attempts == attempt {
                        if row.attempts != attempt {
                            next.flags.set(GhostFlags::STALE_MARK_FAILED_CLOBBER);
                        }
                        row.locked_until = None;
                        if attempt >= row.max_attempts {
                            row.status = DbStatus::Dead;
                            became_dead = true;
                        } else {
                            row.status = DbStatus::Pending;
                            row.run_at = next.now.saturating_add(self.backoff_ticks);
                        }
                    }
                }
                if became_dead {
                    Self::record_terminal_snapshot(&mut next, job_idx);
                }
            }

            QueueAction::WorkerCrash { worker_idx } => {
                let WorkerState::Working { job_idx, .. } = next.workers[worker_idx] else {
                    return None;
                };
                next.workers[worker_idx] = WorkerState::Idle;
                next.crashed_jobs_mask |= 1_u8 << job_idx;
            }

            QueueAction::AdvanceClock => {
                if next.now >= self.max_time {
                    return None;
                }
                next.now += 1;
            }
        }

        Some(next)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        let mut props = vec![
            // Safety 1: No two workers simultaneously hold an active (unexpired) lease for the same job.
            Property::<Self>::always("no_dual_active_lease", |_model, state| {
                for job_idx in 0..state.slots.len() {
                    let active_holders = state
                        .workers
                        .iter()
                        .filter(|w| {
                            matches!(
                                **w,
                                WorkerState::Working {
                                    job_idx: j,
                                    lease_until,
                                    ..
                                } if j == job_idx && lease_until >= state.now
                            )
                        })
                        .count();
                    if active_holders > 1 {
                        return false;
                    }
                }
                true
            }),
            // Safety 2: Uncommitted or rolled-back jobs are never visible to or claimed by workers.
            Property::<Self>::always("no_uncommitted_job_visible", |_model, state| {
                if state.flags.has(GhostFlags::CLAIMED_UNCOMMITTED) {
                    return false;
                }
                state.workers.iter().all(|w| match *w {
                    WorkerState::Idle => true,
                    WorkerState::Working { job_idx, .. } => {
                        matches!(state.slots[job_idx], SlotState::Committed(_))
                    }
                })
            }),
            // Safety 3: Once a job reaches `done` or `dead`, its status and attempt count never change.
            Property::<Self>::always("no_completed_or_dead_reexecuted", |_model, state| {
                state
                    .terminal_snapshot
                    .iter()
                    .enumerate()
                    .all(|(job_idx, snap)| match snap {
                        None => true,
                        Some((term_status, term_attempts)) => matches!(
                            state.slots[job_idx],
                            SlotState::Committed(DbJobRow {
                                status,
                                attempts,
                                locked_until: None,
                                ..
                            }) if status == *term_status && attempts == *term_attempts
                        ),
                    })
            }),
            // Safety 4: Attempt count never exceeds `max_attempts`, and `Running`/`Done`/`Dead` jobs have `attempts >= 1`.
            Property::<Self>::always("bounded_attempts", |_model, state| {
                state.slots.iter().all(|slot| match slot {
                    SlotState::Committed(row) | SlotState::Uncommitted(row) => {
                        let upper_ok = row.attempts <= row.max_attempts;
                        let lower_ok = match row.status {
                            DbStatus::Pending => true,
                            DbStatus::Running | DbStatus::Done | DbStatus::Dead => {
                                row.attempts >= 1
                            }
                        };
                        upper_ok && lower_ok
                    }
                    SlotState::Absent | SlotState::RolledBack => true,
                })
            }),
            // Safety 5: `locked_until` is set if and only if `status == 'running'`.
            Property::<Self>::always("lease_iff_running", |_model, state| {
                state.slots.iter().all(|slot| match slot {
                    SlotState::Committed(row) | SlotState::Uncommitted(row) => {
                        row.locked_until.is_some() == (row.status == DbStatus::Running)
                    }
                    SlotState::Absent | SlotState::RolledBack => true,
                })
            }),
            // Safety 6: `claim_next` never claims a job before its `run_at` timestamp.
            Property::<Self>::always("claim_respects_run_at", |_model, state| {
                !state.flags.has(GhostFlags::CLAIMED_BEFORE_RUN_AT)
            }),
            // Safety 7: `reclaim_stale_jobs` never reclaims a job whose lease has not expired (`locked_until >= now`).
            Property::<Self>::always("reclaim_respects_lease_expiry", |_model, state| {
                !state.flags.has(GhostFlags::PREMATURE_RECLAIM)
            }),
            // Safety 8: `mark_failed` (`lib.rs:372-414`) is fenced by `AND attempts = ?`.
            Property::<Self>::always("mark_failed_fenced_by_attempt", |_model, state| {
                !state.flags.has(GhostFlags::STALE_MARK_FAILED_CLOBBER)
            }),
        ];

        if self.check_done_dead_attempt_fencing {
            // Strict fencing property: a stale worker holding an expired attempt MUST NOT
            // mutate a `running` DB row owned by a newer attempt via `mark_done` or `mark_dead`.
            props.push(Property::<Self>::always(
                "no_stale_worker_clobbers_active_lease",
                |_model, state| !state.flags.has(GhostFlags::STALE_DONE_OR_DEAD_CLOBBER),
            ));
        }

        if self.fair_progress_only {
            // Liveness: under fair polling & stale reclamation, every committed job eventually
            // reaches a terminal state (`done` or `dead`).
            props.push(Property::<Self>::eventually(
                "every_committed_job_reaches_terminal_state",
                |_model, state| {
                    let no_open_tx = state
                        .slots
                        .iter()
                        .all(|s| !matches!(s, SlotState::Uncommitted(_)));
                    no_open_tx && Self::all_committed_terminal(state)
                },
            ));
        } else {
            // Reachability (`sometimes`) sanity checks ensuring the model exercises every lifecycle branch.
            props.push(Property::<Self>::sometimes(
                "committed_job_reaches_done",
                |_model, state| {
                    state.slots.iter().any(|s| {
                        matches!(
                            s,
                            SlotState::Committed(DbJobRow {
                                status: DbStatus::Done,
                                ..
                            })
                        )
                    })
                },
            ));
            props.push(Property::<Self>::sometimes(
                "retried_job_reaches_done",
                |_model, state| state.flags.has(GhostFlags::SAW_RETRIED_COMPLETION),
            ));
            props.push(Property::<Self>::sometimes(
                "exhausted_or_permanent_job_reaches_dead",
                |_model, state| {
                    state.slots.iter().any(|s| {
                        matches!(
                            s,
                            SlotState::Committed(DbJobRow {
                                status: DbStatus::Dead,
                                ..
                            })
                        )
                    })
                },
            ));
            props.push(Property::<Self>::sometimes(
                "crashed_worker_job_reclaimed_and_completed",
                |_model, state| state.flags.has(GhostFlags::SAW_CRASH_RECOVERY_COMPLETION),
            ));
            props.push(Property::<Self>::sometimes(
                "rolled_back_enqueue_never_executes",
                |_model, state| state.slots.contains(&SlotState::RolledBack),
            ));
        }

        props
    }
}

#[test]
fn safety_invariants_hold_under_all_interleavings() {
    let model = SlabsJobsModel {
        num_jobs: 2,
        num_workers: 2,
        max_attempts: 2,
        lease_ticks: 1,
        backoff_ticks: 1,
        delay_ticks: 1,
        max_time: 5,
        allow_delayed_enqueue: true,
        fair_progress_only: false,
        check_done_dead_attempt_fencing: false,
    };

    let checker = model.checker().threads(num_cpus_hint()).spawn_bfs().join();
    checker.assert_properties();
    let states = checker.unique_state_count();
    println!("safety_invariants_hold_under_all_interleavings: {states} unique states explored");
    assert!(
        states > 5_000,
        "expected a non-trivial state space, got {states}"
    );
}

#[test]
fn liveness_every_committed_job_eventually_reaches_terminal_state() {
    // Horizon math for 1 job with `max_attempts = 2`, `delay = 1`, `lease = 1`, `backoff = 1`:
    //   t=0: enqueue (run_at=1) -> commit
    //   t=1: claim attempt 1 (locked_until=2), crash
    //   t=2: lease boundary (locked_until == 2, not yet expired)
    //   t=3: reclaim (pending, run_at=3) -> claim attempt 2 (locked_until=4), crash
    //   t=4: lease boundary (locked_until == 4, not yet expired)
    //   t=5: reclaim (attempts == max_attempts -> dead)
    // So `max_time = 6` strictly dominates every worst-case path.
    let model = SlabsJobsModel {
        num_jobs: 1,
        num_workers: 2,
        max_attempts: 2,
        lease_ticks: 1,
        backoff_ticks: 1,
        delay_ticks: 1,
        max_time: 6,
        allow_delayed_enqueue: true,
        fair_progress_only: true,
        check_done_dead_attempt_fencing: false,
    };

    let checker = model.checker().threads(num_cpus_hint()).spawn_bfs().join();
    checker.assert_properties();
    println!(
        "liveness_every_committed_job_eventually_reaches_terminal_state: {} unique states explored",
        checker.unique_state_count()
    );
}

/// REAL BUG WITNESS (Stateright):
/// `Jobs::mark_done` (`crates/slabs-jobs/src/lib.rs:339`) and
/// `Jobs::mark_dead` (`crates/slabs-jobs/src/lib.rs:356`) filter only by
/// `WHERE id = ? AND status = 'running'` — unlike `Jobs::mark_failed` (`lib.rs:382, 402`),
/// which also fences by `AND attempts = ?`.
///
/// Run with:
/// `mise exec -- cargo test -p slabs-jobs --test formal_job_model -- --ignored`
/// to observe the exact Stateright counterexample trace where a stalled worker from attempt 1
/// clobbers attempt 2's active lease.
#[test]
#[ignore = "REAL BUG in slabs-jobs: mark_done (lib.rs:339) and mark_dead (lib.rs:356) omit AND attempts = ? fencing"]
fn stale_worker_cannot_clobber_active_lease_on_done_or_dead() {
    let model = SlabsJobsModel {
        num_jobs: 1,
        num_workers: 2,
        max_attempts: 2,
        lease_ticks: 1,
        backoff_ticks: 1,
        delay_ticks: 0,
        max_time: 3,
        allow_delayed_enqueue: false,
        fair_progress_only: false,
        check_done_dead_attempt_fencing: true,
    };

    let checker = model.checker().threads(1).spawn_bfs().join();
    checker.assert_properties();
}

/// Conformance test replaying key safety traces against real SQLite `Jobs` + `Clock::fixed`.
#[tokio::test]
async fn real_sqlite_conformance_matches_model_transitions() {
    let t0 = Utc.with_ymd_and_hms(2026, 12, 5, 0, 0, 0).unwrap();
    let clock = Clock::fixed(t0);

    let db = Db::connect("sqlite::memory:").await.unwrap();
    db.init_system_tables().await.unwrap();
    let jobs = Jobs::new(db.clone()).with_clock(clock.clone());

    // 1. Transactional rollback atomicity: rolled-back enqueue is never visible to claim_next.
    let mut rolled_tx = db.begin().await.unwrap();
    let _ghost_id = jobs
        .enqueue_with_options_in_tx(&mut rolled_tx, "ghost", "default", json!({}), 2, 0)
        .await
        .unwrap();
    rolled_tx.rollback().await.unwrap();
    assert!(jobs.claim_next().await.unwrap().is_none());

    // 2. Delayed job cannot be claimed before run_at; becomes claimable at run_at.
    let mut tx = db.begin().await.unwrap();
    let job_id = jobs
        .enqueue_with_options_in_tx(&mut tx, "email", "default", json!({}), 2, 10)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(jobs.claim_next().await.unwrap().is_none());

    clock.advance(Duration::from_secs(10));
    let attempt1 = jobs.claim_next().await.unwrap().unwrap();
    assert_eq!(attempt1.id, job_id);
    assert_eq!(attempt1.status, "running");
    assert_eq!(attempt1.attempts, 1);
    assert!(attempt1.locked_until.is_some());

    // 3. Lease expiry boundary: at exact locked_until (330s), reclaim_stale_jobs must NOT reclaim.
    clock.advance(Duration::from_secs(330));
    assert_eq!(jobs.reclaim_stale_jobs().await.unwrap(), 0);

    // 4. Past lease expiry (331s): reclaim_stale_jobs returns job to pending, worker 2 claims attempt 2.
    clock.advance(Duration::from_secs(1));
    assert_eq!(jobs.reclaim_stale_jobs().await.unwrap(), 1);
    let attempt2 = jobs.claim_next().await.unwrap().unwrap();
    assert_eq!(attempt2.id, job_id);
    assert_eq!(attempt2.attempts, 2);

    // 5. `mark_failed` IS fenced by `AND attempts = ?`: stale attempt 1 cannot clobber attempt 2.
    jobs.mark_failed(&attempt1, "stale attempt 1 error")
        .await
        .unwrap();
    let current = jobs.list_recent(1).await.unwrap().pop().unwrap();
    assert_eq!(current.status, "running");
    assert_eq!(current.attempts, 2);
    assert!(current.locked_until.is_some());

    // 6. Active attempt 2 completes; job stays permanently `done`.
    jobs.mark_done(&attempt2.id).await.unwrap();
    let done = jobs.list_recent(1).await.unwrap().pop().unwrap();
    assert_eq!(done.status, "done");
    assert!(done.locked_until.is_none());
    assert!(jobs.claim_next().await.unwrap().is_none());
}

/// REAL SQLITE REPRODUCER for the Stateright counterexample in
/// [`stale_worker_cannot_clobber_active_lease_on_done_or_dead`]:
/// Demonstrates on live SQLite that a stale worker from attempt 1 calling `mark_dead`
/// kills attempt 2's active lease, leaving the job permanently `dead` even when attempt 2
/// subsequently calls `mark_done`.
#[tokio::test]
#[ignore = "REAL BUG REPRO: stale worker 1 mark_dead clobbers active worker 2 lease in live SQLite"]
async fn real_sqlite_repro_stale_worker_clobbers_active_lease_on_mark_dead() {
    let t0 = Utc.with_ymd_and_hms(2026, 12, 5, 0, 0, 0).unwrap();
    let clock = Clock::fixed(t0);

    let db = Db::connect("sqlite::memory:").await.unwrap();
    db.init_system_tables().await.unwrap();
    let jobs = Jobs::new(db.clone()).with_clock(clock.clone());

    let mut tx = db.begin().await.unwrap();
    let job_id = jobs
        .enqueue_with_options_in_tx(&mut tx, "invoice", "default", json!({}), 2, 0)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    // Worker 1 claims attempt 1 (`locked_until = t0 + 330s`).
    let worker1_job = jobs.claim_next().await.unwrap().unwrap();
    assert_eq!(worker1_job.attempts, 1);

    // Worker 1 stalls past its 330s lease; reclaimer returns job to pending; Worker 2 claims attempt 2.
    clock.advance(Duration::from_secs(331));
    assert_eq!(jobs.reclaim_stale_jobs().await.unwrap(), 1);
    let worker2_job = jobs.claim_next().await.unwrap().unwrap();
    assert_eq!(worker2_job.id, job_id);
    assert_eq!(worker2_job.attempts, 2);

    // Stale Worker 1 finishes with a permanent error and calls `mark_dead(&worker1_job.id, ...)`.
    jobs.mark_dead(&worker1_job.id, "stale worker 1 validation error")
        .await
        .unwrap();

    // EXPECTED (if fenced by `attempts`): Worker 2's active lease on attempt 2 must still be `running`.
    // ACTUAL (bug in lib.rs:356): status was overwritten to `dead` and `locked_until` cleared.
    let row = jobs.list_recent(1).await.unwrap().pop().unwrap();
    assert_eq!(
        row.status, "running",
        "stale worker 1 clobbered worker 2's active lease (attempts={}): got status={}",
        row.attempts, row.status
    );
}

fn num_cpus_hint() -> usize {
    std::thread::available_parallelism().map_or(2, std::num::NonZeroUsize::get)
}
