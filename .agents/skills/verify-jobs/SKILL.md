---
name: verify-jobs
description: Exhaustive Stateright formal model checking and live SQLite conformance verification for the slabs-jobs durable background job queue state machine. Run after editing crates/slabs-jobs/src/lib.rs or the slabs_jobs schema.
---

# Verify `slabs-jobs` State Machine

Run exhaustive BFS model checking (`stateright`) plus live SQLite conformance checks on the `slabs-jobs` transactional outbox, atomic lease acquisition, stale-lease reclamation, retry backoff, and dead-letter transitions.

## Covered Code & Sync Point

- **Sync commit:** `20c848040ec008fc35a42439251a573d52a9a40b`
- **Model & conformance suite:** `crates/slabs-jobs/tests/formal_job_model.rs`
- **Covered source files & functions:**
  - `crates/slabs-jobs/src/lib.rs`:
    - `Jobs::enqueue_in_tx` (`lib.rs:178-186`) and `Jobs::enqueue_with_options_in_tx` (`lib.rs:193-237`)
    - `Jobs::claim_next` (`lib.rs:254-284`)
    - `Jobs::reclaim_stale_jobs` (`lib.rs:291-331`)
    - `Jobs::mark_done` (`lib.rs:334-346`)
    - `Jobs::mark_dead` (`lib.rs:349-364`)
    - `Jobs::mark_failed` (`lib.rs:372-414`)
    - `Jobs::spawn_workers_with_telemetry` worker state transitions (`lib.rs:531-786`)
  - `crates/slabs-db/src/lib.rs`:
    - `slabs_jobs` table & indexes (`lib.rs:143-160`)

## One-Command Rerun

```bash
mise exec -- cargo test -p slabs-jobs --test formal_job_model
```

To inspect state counts (~106,010 safety states + 55 liveness states, ~0.1s total):

```bash
mise exec -- cargo test -p slabs-jobs --test formal_job_model -- --nocapture
```

To reproduce the open real bug witness (`mark_done` / `mark_dead` missing `AND attempts = ?` fencing):

```bash
mise exec -- cargo test -p slabs-jobs --test formal_job_model -- --ignored --nocapture
```

## Verified Properties & Production Harm Prevented

### Safety Properties (`Property::always`, hostile scheduler — 106,010 states)

| Property | Plain-English Meaning | Production Harm Prevented |
| --- | --- | --- |
| `no_dual_active_lease` | At any timestamp `now`, at most one worker holds an unexpired lease (`lease_until >= now`) for the same job. | Duplicate concurrent execution of billing, email, or webhook jobs caused by premature lease reclamation or non-atomic `claim_next`. |
| `no_uncommitted_job_visible` | A job inserted inside `enqueue_in_tx` is never claimed before `tx.commit()`, and never appears if `tx.rollback()` runs. | Phantom jobs firing for failed/rolled-back database writes (broken transactional outbox). |
| `no_completed_or_dead_reexecuted` | Once a job enters `done` or `dead`, its status and `attempts` count never change and its lease stays `NULL`. | Re-running already-finished side effects or resurrecting dead-lettered jobs. |
| `bounded_attempts` | `attempts <= max_attempts` always, and `running`/`done`/`dead` rows always have `attempts >= 1`. | Infinite retry loops or off-by-one retry exhaustion. |
| `lease_iff_running` | `locked_until` is `Some` if and only if `status == 'running'`. | Orphaned leases blocking future inspection or `running` rows that `reclaim_stale_jobs` can never recover (`locked_until IS NOT NULL`). |
| `claim_respects_run_at` | `claim_next` never claims a job with `run_at > now`. | Delayed jobs or backoff retries firing immediately and hammering failing downstreams. |
| `reclaim_respects_lease_expiry` | `reclaim_stale_jobs` never reclaims a job while `locked_until >= now` (strict `<` boundary). | Reclaiming a live worker's job at the exact lease boundary and creating dual active leases. |
| `mark_failed_fenced_by_attempt` | A stale worker calling `mark_failed` (`WHERE id = ? AND status = 'running' AND attempts = ?`) cannot mutate a newer attempt. | A slow/stalled worker from attempt 1 resetting or dead-lettering attempt 2's live run. |

### Liveness & Reachability (`Property::eventually` & `Property::sometimes`)

- `every_committed_job_reaches_terminal_state` (`eventually`, under weak fairness): Every committed job eventually reaches `done` or `dead` even across crashes, lease expiries, and retries — catches stuck-job deadlocks and missing `attempts >= max_attempts` dead-letter transitions.
- Reachability witnesses (`sometimes`): Confirms the model exercises normal completion, retried completion (`attempts >= 2`), dead-lettering, mid-job crash recovery, and rolled-back enqueue transactions (prevents vacuous safety proofs).

### Open Real Finding (Currently `#[ignore]` Until Fixed)

- `no_stale_worker_clobbers_active_lease` (`stale_worker_cannot_clobber_active_lease_on_done_or_dead`) and live SQLite reproducer (`real_sqlite_repro_stale_worker_clobbers_active_lease_on_mark_dead`):
  - **Root cause:** Unlike `Jobs::mark_failed` (`lib.rs:382, 402`), `Jobs::mark_done` (`lib.rs:339`) and `Jobs::mark_dead` (`lib.rs:356`) filter only by `WHERE id = ? AND status = 'running'` and omit `AND attempts = ?`.
  - **Harm:** If Worker 0 stalls past its 330s lease, `reclaim_stale_jobs` returns the job to `pending`, Worker 1 claims attempt 2, and stale Worker 0 then calls `mark_dead(&job.id, ...)` or `mark_done(&job.id)`, it overwrites Worker 1's active attempt 2.
  - **Promotion rule:** Once `mark_done` / `mark_dead` (or attempt-fenced equivalents used by workers) enforce `AND attempts = ?`, update `WorkerMarkDone` / `WorkerMarkDead` in `formal_job_model.rs`, set `check_done_dead_attempt_fencing: true` in `safety_invariants_hold_under_all_interleavings`, and remove `#[ignore]` from both witness tests.

## Bounds & Explicit Assumptions

What this proof **does** and **does not** cover:

1. **Finite exploration bounds:**
   - Safety check: `num_jobs = 2`, `num_workers = 2`, `max_attempts = 2`, `lease_ticks = 1`, `backoff_ticks = 1`, `delay_ticks = 1`, `max_time = 5`.
   - Liveness check: `num_jobs = 1`, `num_workers = 2`, `max_attempts = 2`, `max_time = 6`, weak fairness (ready work and stale reclamation run before the clock runs out).
2. **Single-writer serialized SQL execution:** Models `Db::pool()` / `Db::writer()` having `max_connections(1)` in `slabs-db` (`BEGIN IMMEDIATE` transactions, no concurrent multi-writer race inside `claim_next`'s `UPDATE ... WHERE id = (SELECT ...)`). If Slabs adds a multi-writer database adapter (e.g., PostgreSQL), re-model `claim_next` for concurrent writers (`FOR UPDATE SKIP LOCKED`).
3. **Discrete logical clock:** Abstracts wall-clock RFC 3339 microsecond timestamps (`JOB_LEASE_SECONDS = 330`, exponential backoff `2^attempts * 1000ms + 0..=30% jitter`) into monotonic ticks preserving exact ordering (`locked_until < now`, `run_at <= now`, `next_run > now`). Does not check clock skew across multiple hosts or timestamp overflow.
4. **Reclaimer liveness caveat:** In `spawn_workers_with_telemetry` (`lib.rs:536`), only `worker_idx == 0` invokes `reclaim_stale_jobs` between jobs (every 30s). If `worker_idx == 0` is blocked running a long job, reclamation waits until that job returns or times out (up to 300s).
5. **Out of scope:** Payload size clamping, error truncation/redaction, incident telemetry writes, and `purge_completed` retention deletes (covered by unit tests in `crates/slabs-jobs/src/lib.rs`).

## Real Bug vs. Model Drift — Triage Procedure

When `formal_job_model` fails:

1. **Check for code drift first:**
   ```bash
   git diff 20c848040ec008fc35a42439251a573d52a9a40b -- crates/slabs-jobs/src/lib.rs crates/slabs-db/src/lib.rs
   ```
   - If the failure is in `real_sqlite_conformance_matches_model_transitions`, production SQL behavior diverged from the model — inspect the diff immediately.
   - If a Stateright `Property::always` or `Property::eventually` fails, read the printed action `Path[...]` step by step.
2. **Replay the Stateright trace on live SQLite:**
   Translate the counterexample actions directly into `Jobs` calls using `Clock::fixed` + `Clock::advance` (as in `real_sqlite_conformance_matches_model_transitions`).
   - **If live SQLite reproduces the counterexample:** You found a **real bug** in `slabs-jobs`. Fix `crates/slabs-jobs/src/lib.rs`, keep the property intact, and keep the SQLite reproducer as a regression test.
   - **If live SQLite rejects the bad transition because `lib.rs` has a stronger guard than the model:** It is **model drift**. Update `SlabsJobsModel` in `crates/slabs-jobs/tests/formal_job_model.rs` to match the real SQL predicates in `lib.rs`, verify the model can still fail on a scratch mutation, and update the **Sync commit** above.
3. **Never weaken a property** to make the checker pass. If a contract intentionally changed, document the new invariant and its rationale in `PRINCIPLES.md` and this skill first.
