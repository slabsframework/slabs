//! Worked example of app-level workflow verification in Slabs:
//!
//! 1. Pure Rust transition core (`order_state::apply`) with zero I/O or SQL.
//! 2. Thin `SQLite` transaction shell (`execute_order_command`) using `BEGIN IMMEDIATE`,
//!    `INSERT OR IGNORE` idempotency, optimistic version locking (`WHERE id = ? AND version = ?`),
//!    and transactional job enqueues (`Jobs::enqueue_in_tx`).
//! 3. Bounded Stateright model calling the exact `order_state::apply` function under concurrent
//!    actors, stale reads, duplicate payment keys, and transaction rollbacks.
//! 4. Live `SQLite` conformance tests replaying model traces against an in-memory `Db` + `Jobs`
//!    and verifying `CHECK`/`UNIQUE` schema constraints backstop the transition core.

use serde_json::json;
use slabs::db::Db;
use slabs::jobs::Jobs;
use slabs::Clock;
use stateright::{Checker, Model, Property};

/// Pure transition core. In an application, place this either in the owning slab
/// (`slabs/orders/pay_order.rs`) or in a feature-local helper (`slabs/orders/_state.rs`)
/// shared by sibling `slabs/orders/*.rs` handlers and `jobs/*.rs` workers.
mod order_state {
    /// Lifecycle status stored in `orders.status`.
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    pub(super) enum OrderStatus {
        Pending,
        Paid,
        Cancelled,
        Refunded,
    }

    impl OrderStatus {
        pub(super) const fn as_str(self) -> &'static str {
            match self {
                Self::Pending => "pending",
                Self::Paid => "paid",
                Self::Cancelled => "cancelled",
                Self::Refunded => "refunded",
            }
        }

        pub(super) fn parse(raw: &str) -> Result<Self, String> {
            match raw {
                "pending" => Ok(Self::Pending),
                "paid" => Ok(Self::Paid),
                "cancelled" => Ok(Self::Cancelled),
                "refunded" => Ok(Self::Refunded),
                other => Err(format!("unknown order status `{other}`")),
            }
        }

        pub(super) const fn is_terminal(self) -> bool {
            matches!(self, Self::Cancelled | Self::Refunded)
        }
    }

    /// Persisted order state relevant to transition guards.
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    pub(super) struct OrderSnapshot {
        pub(super) status: OrderStatus,
        pub(super) version: u8,
    }

    /// Domain command issued by an HTTP slab, webhook handler, or background job.
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    pub(super) enum OrderCommand {
        Pay { payment_key: u8 },
        Cancel,
        Refund,
    }

    /// Transactional outbox side effect emitted by a valid transition.
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    pub(super) enum SideEffect {
        EnqueueFulfillment,
    }

    /// Output of a valid state transition.
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    pub(super) struct Transition {
        pub(super) next: OrderSnapshot,
        pub(super) side_effect: Option<SideEffect>,
    }

    /// Pure domain rejection (maps to HTTP 409 Conflict / 422 in the slab shell).
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    pub(super) enum TransitionError {
        InvalidTransition {
            from: OrderStatus,
            cmd: OrderCommand,
        },
    }

    /// Pure transition function executed identically by production handlers and Stateright.
    pub(super) fn apply(
        current: OrderSnapshot,
        cmd: OrderCommand,
    ) -> Result<Transition, TransitionError> {
        let next_version = current.version.saturating_add(1);
        match (current.status, cmd) {
            (OrderStatus::Pending, OrderCommand::Pay { .. }) => Ok(Transition {
                next: OrderSnapshot {
                    status: OrderStatus::Paid,
                    version: next_version,
                },
                side_effect: Some(SideEffect::EnqueueFulfillment),
            }),
            (OrderStatus::Pending, OrderCommand::Cancel) => Ok(Transition {
                next: OrderSnapshot {
                    status: OrderStatus::Cancelled,
                    version: next_version,
                },
                side_effect: None,
            }),
            (OrderStatus::Paid, OrderCommand::Refund) => Ok(Transition {
                next: OrderSnapshot {
                    status: OrderStatus::Refunded,
                    version: next_version,
                },
                side_effect: None,
            }),
            (from, cmd) => Err(TransitionError::InvalidTransition { from, cmd }),
        }
    }
}

use order_state::{OrderCommand, OrderSnapshot, OrderStatus, SideEffect, Transition};

// ---------------------------------------------------------------------------
// Thin SQLite transaction shell (production execution path)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ExecOutcome {
    Applied(OrderSnapshot),
    IdempotentReplay,
    Conflict,
    InvalidTransition,
}

async fn setup_schema(db: &Db) {
    sqlx::query(
        "CREATE TABLE orders (
            id TEXT PRIMARY KEY,
            status TEXT NOT NULL CHECK (status IN ('pending', 'paid', 'cancelled', 'refunded')),
            version INTEGER NOT NULL DEFAULT 1
        )",
    )
    .execute(db.writer())
    .await
    .unwrap();

    sqlx::query(
        "CREATE TABLE order_payments (
            order_id TEXT NOT NULL REFERENCES orders(id),
            payment_key TEXT NOT NULL,
            PRIMARY KEY (order_id, payment_key)
        )",
    )
    .execute(db.writer())
    .await
    .unwrap();
}

async fn load_order(db: &Db, order_id: &str) -> OrderSnapshot {
    let (status, version): (String, i64) =
        sqlx::query_as("SELECT status, version FROM orders WHERE id = ?")
            .bind(order_id)
            .fetch_one(db.reader())
            .await
            .unwrap();
    OrderSnapshot {
        status: OrderStatus::parse(&status).unwrap(),
        version: u8::try_from(version).unwrap(),
    }
}

async fn count_fulfillment_jobs(db: &Db) -> u8 {
    let (count,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM slabs_jobs WHERE job_name = 'fulfill_order'")
            .fetch_one(db.reader())
            .await
            .unwrap();
    u8::try_from(count).unwrap()
}

/// Thin SQLite shell wrapping `order_state::apply` in a `BEGIN IMMEDIATE` transaction.
///
/// Setting `commit = false` exercises transaction rollback atomicity in conformance tests.
async fn execute_order_command(
    db: &Db,
    jobs: &Jobs,
    order_id: &str,
    expected_version: u8,
    cmd: OrderCommand,
    commit: bool,
) -> ExecOutcome {
    let mut tx = db.begin().await.unwrap();

    // 1. Idempotency check before optimistic version check so retries of an already-committed
    //    payment key return an idempotent no-op even when carrying a stale version.
    if let OrderCommand::Pay { payment_key } = cmd {
        let key_str = format!("pay_{payment_key}");
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO order_payments (order_id, payment_key) VALUES (?, ?)",
        )
        .bind(order_id)
        .bind(&key_str)
        .execute(&mut *tx)
        .await
        .unwrap();

        if inserted.rows_affected() == 0 {
            tx.rollback().await.unwrap();
            return ExecOutcome::IdempotentReplay;
        }
    }

    // 2. Read authoritative row inside `BEGIN IMMEDIATE` and verify optimistic lock version.
    let (raw_status, raw_version): (String, i64) =
        sqlx::query_as("SELECT status, version FROM orders WHERE id = ?")
            .bind(order_id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let current = OrderSnapshot {
        status: OrderStatus::parse(&raw_status).unwrap(),
        version: u8::try_from(raw_version).unwrap(),
    };

    if current.version != expected_version {
        tx.rollback().await.unwrap();
        return ExecOutcome::Conflict;
    }

    // 3. Call the exact pure transition core verified by Stateright.
    let Ok(transition) = order_state::apply(current, cmd) else {
        tx.rollback().await.unwrap();
        return ExecOutcome::InvalidTransition;
    };

    // 4. Persist with conditional CAS predicate (`WHERE id = ? AND version = ?`).
    let updated =
        sqlx::query("UPDATE orders SET status = ?, version = ? WHERE id = ? AND version = ?")
            .bind(transition.next.status.as_str())
            .bind(i64::from(transition.next.version))
            .bind(order_id)
            .bind(i64::from(expected_version))
            .execute(&mut *tx)
            .await
            .unwrap();

    if updated.rows_affected() == 0 {
        tx.rollback().await.unwrap();
        return ExecOutcome::Conflict;
    }

    // 5. Enqueue outbox side effect atomically inside the same SQLite transaction.
    if let Some(SideEffect::EnqueueFulfillment) = transition.side_effect {
        jobs.enqueue_in_tx(&mut tx, "fulfill_order", json!({ "order_id": order_id }))
            .await
            .unwrap();
    }

    if commit {
        tx.commit().await.unwrap();
    } else {
        tx.rollback().await.unwrap();
    }

    ExecOutcome::Applied(transition.next)
}

// ---------------------------------------------------------------------------
// Bounded Stateright model calling production `order_state::apply` directly
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct PendingTx {
    next_order: OrderSnapshot,
    payment_key_bit: u8,
    enqueues_fulfillment: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct WorkflowState {
    db_order: OrderSnapshot,
    committed_payment_keys: u8,
    fulfillment_jobs: u8,
    actors: [Option<OrderSnapshot>; 2],
    in_flight: Option<PendingTx>,
    terminal_snapshot: Option<OrderStatus>,
    saw_conflict: bool,
    saw_idempotent_replay: bool,
    saw_rollback: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum WorkflowAction {
    ReadSnapshot { actor: usize },
    BeginCommand { actor: usize, cmd: OrderCommand },
    CommitTx,
    RollbackTx,
}

#[derive(Clone, Copy, Debug)]
struct OrderWorkflowModel {
    /// Two distinct payment keys (`0`, `1`) cover both duplicate-key retries and distinct races.
    num_payment_keys: u8,
    /// When true, restricts the scheduler to fair progress (commits open txs, avoids infinite
    /// idle re-reads) so `Property::eventually` can prove liveness.
    fair_liveness: bool,
}

impl OrderWorkflowModel {
    fn evaluate_command(
        state: &WorkflowState,
        expected_version: u8,
        cmd: OrderCommand,
    ) -> (ExecOutcome, Option<PendingTx>) {
        if let OrderCommand::Pay { payment_key } = cmd {
            let bit = 1_u8 << payment_key;
            if (state.committed_payment_keys & bit) != 0 {
                return (ExecOutcome::IdempotentReplay, None);
            }
        }

        if state.db_order.version != expected_version {
            return (ExecOutcome::Conflict, None);
        }

        let Ok(Transition { next, side_effect }) = order_state::apply(state.db_order, cmd) else {
            return (ExecOutcome::InvalidTransition, None);
        };

        let payment_key_bit = match cmd {
            OrderCommand::Pay { payment_key } => 1_u8 << payment_key,
            OrderCommand::Cancel | OrderCommand::Refund => 0,
        };

        (
            ExecOutcome::Applied(next),
            Some(PendingTx {
                next_order: next,
                payment_key_bit,
                enqueues_fulfillment: side_effect == Some(SideEffect::EnqueueFulfillment),
            }),
        )
    }
}

impl Model for OrderWorkflowModel {
    type State = WorkflowState;
    type Action = WorkflowAction;

    fn init_states(&self) -> Vec<Self::State> {
        vec![WorkflowState {
            db_order: OrderSnapshot {
                status: OrderStatus::Pending,
                version: 1,
            },
            committed_payment_keys: 0,
            fulfillment_jobs: 0,
            actors: [None, None],
            in_flight: None,
            terminal_snapshot: None,
            saw_conflict: false,
            saw_idempotent_replay: false,
            saw_rollback: false,
        }]
    }

    fn actions(&self, state: &Self::State, actions: &mut Vec<Self::Action>) {
        // Single-writer SQLite (`BEGIN IMMEDIATE`): while a write transaction is open,
        // it must commit or roll back before another write transaction enters.
        if state.in_flight.is_some() {
            actions.push(WorkflowAction::CommitTx);
            if !self.fair_liveness {
                actions.push(WorkflowAction::RollbackTx);
            }
            return;
        }

        if self.fair_liveness && state.db_order.status != OrderStatus::Pending {
            return;
        }

        for actor in 0..state.actors.len() {
            // Symmetry breaking: actor 1 reads only after actor 0 has read at least once.
            if actor == 1 && state.actors[0].is_none() {
                continue;
            }
            if state.actors[actor] != Some(state.db_order) {
                actions.push(WorkflowAction::ReadSnapshot { actor });
            }
            if state.actors[actor].is_some() {
                for payment_key in 0..self.num_payment_keys {
                    actions.push(WorkflowAction::BeginCommand {
                        actor,
                        cmd: OrderCommand::Pay { payment_key },
                    });
                }
                actions.push(WorkflowAction::BeginCommand {
                    actor,
                    cmd: OrderCommand::Cancel,
                });
                actions.push(WorkflowAction::BeginCommand {
                    actor,
                    cmd: OrderCommand::Refund,
                });
            }
        }
    }

    fn next_state(&self, last_state: &Self::State, action: Self::Action) -> Option<Self::State> {
        let mut next = *last_state;

        match action {
            WorkflowAction::ReadSnapshot { actor } => {
                next.actors[actor] = Some(next.db_order);
            }
            WorkflowAction::BeginCommand { actor, cmd } => {
                if next.in_flight.is_some() {
                    return None;
                }
                let snapshot = next.actors[actor]?;
                let (outcome, pending) = Self::evaluate_command(&next, snapshot.version, cmd);
                match outcome {
                    ExecOutcome::Applied(_) => {
                        next.in_flight = pending;
                    }
                    ExecOutcome::Conflict => {
                        next.saw_conflict = true;
                    }
                    ExecOutcome::IdempotentReplay => {
                        next.saw_idempotent_replay = true;
                    }
                    ExecOutcome::InvalidTransition => return None,
                }
            }
            WorkflowAction::CommitTx => {
                let pending = next.in_flight.take()?;
                next.db_order = pending.next_order;
                next.committed_payment_keys |= pending.payment_key_bit;
                if pending.enqueues_fulfillment {
                    next.fulfillment_jobs = next.fulfillment_jobs.saturating_add(1);
                }
                if next.terminal_snapshot.is_none() && next.db_order.status.is_terminal() {
                    next.terminal_snapshot = Some(next.db_order.status);
                }
            }
            WorkflowAction::RollbackTx => {
                let _ = next.in_flight.take()?;
                next.saw_rollback = true;
            }
        }

        Some(next)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        let mut props = vec![
            Property::<Self>::always("at_most_one_fulfillment_job", |_model, state| {
                state.fulfillment_jobs <= 1
            }),
            Property::<Self>::always("fulfillment_iff_paid_or_refunded", |_model, state| {
                let paid_or_refunded = matches!(
                    state.db_order.status,
                    OrderStatus::Paid | OrderStatus::Refunded
                );
                (state.fulfillment_jobs == 1) == paid_or_refunded
            }),
            Property::<Self>::always("cancelled_never_fulfilled", |_model, state| {
                state.db_order.status != OrderStatus::Cancelled || state.fulfillment_jobs == 0
            }),
            Property::<Self>::always("terminal_states_are_monotonic", |_model, state| match state
                .terminal_snapshot
            {
                None => true,
                Some(term) => state.db_order.status == term,
            }),
            Property::<Self>::always("version_matches_status_depth", |_model, state| {
                let expected_version = match state.db_order.status {
                    OrderStatus::Pending => 1,
                    OrderStatus::Paid | OrderStatus::Cancelled => 2,
                    OrderStatus::Refunded => 3,
                };
                state.db_order.version == expected_version
            }),
        ];

        if self.fair_liveness {
            props.push(Property::<Self>::eventually(
                "order_reaches_settled_state",
                |_model, state| {
                    state.in_flight.is_none() && state.db_order.status != OrderStatus::Pending
                },
            ));
        } else {
            props.push(Property::<Self>::sometimes(
                "reaches_paid_with_fulfillment",
                |_model, state| {
                    state.db_order.status == OrderStatus::Paid && state.fulfillment_jobs == 1
                },
            ));
            props.push(Property::<Self>::sometimes(
                "reaches_refunded",
                |_model, state| state.db_order.status == OrderStatus::Refunded,
            ));
            props.push(Property::<Self>::sometimes(
                "reaches_cancelled",
                |_model, state| state.db_order.status == OrderStatus::Cancelled,
            ));
            props.push(Property::<Self>::sometimes(
                "stale_actor_rejected_with_conflict",
                |_model, state| state.saw_conflict,
            ));
            props.push(Property::<Self>::sometimes(
                "duplicate_payment_key_is_idempotent",
                |_model, state| state.saw_idempotent_replay,
            ));
            props.push(Property::<Self>::sometimes(
                "rolled_back_tx_leaves_zero_side_effects",
                |_model, state| {
                    state.saw_rollback
                        && state.db_order.status == OrderStatus::Pending
                        && state.fulfillment_jobs == 0
                },
            ));
        }

        props
    }
}

#[test]
fn stateright_order_workflow_safety_and_reachability() {
    let model = OrderWorkflowModel {
        num_payment_keys: 2,
        fair_liveness: false,
    };
    let checker = model.checker().threads(1).spawn_bfs().join();
    checker.assert_properties();
    assert!(
        checker.unique_state_count() > 200,
        "expected a non-trivial state space, got {}",
        checker.unique_state_count()
    );
}

#[test]
fn stateright_order_workflow_liveness_under_fair_progress() {
    let model = OrderWorkflowModel {
        num_payment_keys: 1,
        fair_liveness: true,
    };
    let checker = model.checker().threads(1).spawn_bfs().join();
    checker.assert_properties();
}

/// Trace-equivalence conformance test: replays representative concurrent, retry, invalid, and
/// rollback traces against both the Stateright model transition logic and real in-memory `SQLite`.
#[tokio::test]
async fn real_sqlite_conformance_matches_model_transitions() {
    #[derive(Clone, Copy)]
    struct TraceStep {
        expected_version: u8,
        cmd: OrderCommand,
        commit: bool,
    }

    let traces: &[(&str, &[TraceStep])] = &[
        (
            "pay_conflict_retry_refund",
            &[
                // Actor 0 pays with payment_key=0 (Pending v1 -> Paid v2, 1 job)
                TraceStep {
                    expected_version: 1,
                    cmd: OrderCommand::Pay { payment_key: 0 },
                    commit: true,
                },
                // Actor 1 holds stale snapshot v1 and tries to cancel -> Conflict
                TraceStep {
                    expected_version: 1,
                    cmd: OrderCommand::Cancel,
                    commit: true,
                },
                // Webhook retry delivers same payment_key=0 with stale v1 -> IdempotentReplay
                TraceStep {
                    expected_version: 1,
                    cmd: OrderCommand::Pay { payment_key: 0 },
                    commit: true,
                },
                // Distinct payment_key=1 with fresh v2 -> InvalidTransition (already Paid)
                TraceStep {
                    expected_version: 2,
                    cmd: OrderCommand::Pay { payment_key: 1 },
                    commit: true,
                },
                // Actor 0 refunds with fresh v2 -> Refunded v3, still 1 fulfillment job
                TraceStep {
                    expected_version: 2,
                    cmd: OrderCommand::Refund,
                    commit: true,
                },
                // Second refund attempt with fresh v3 -> InvalidTransition
                TraceStep {
                    expected_version: 3,
                    cmd: OrderCommand::Refund,
                    commit: true,
                },
            ],
        ),
        (
            "rollback_then_cancel_blocks_late_payment",
            &[
                // Rolled-back Pay leaves DB at Pending v1, 0 jobs, payment_key=0 released
                TraceStep {
                    expected_version: 1,
                    cmd: OrderCommand::Pay { payment_key: 0 },
                    commit: false,
                },
                // Cancel commits (Pending v1 -> Cancelled v2, 0 jobs)
                TraceStep {
                    expected_version: 1,
                    cmd: OrderCommand::Cancel,
                    commit: true,
                },
                // Late Pay with fresh v2 cannot resurrect Cancelled order
                TraceStep {
                    expected_version: 2,
                    cmd: OrderCommand::Pay { payment_key: 0 },
                    commit: true,
                },
            ],
        ),
    ];

    let clock = Clock::fixed(slabs::time::OffsetDateTime::UNIX_EPOCH);

    for (trace_name, steps) in traces {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        setup_schema(&db).await;
        let jobs = Jobs::new(db.clone()).with_clock(clock.clone());

        sqlx::query("INSERT INTO orders (id, status, version) VALUES ('ord_1', 'pending', 1)")
            .execute(db.writer())
            .await
            .unwrap();

        let mut model_state = OrderWorkflowModel {
            num_payment_keys: 2,
            fair_liveness: false,
        }
        .init_states()[0];

        for (step_idx, step) in steps.iter().enumerate() {
            let (model_outcome, pending) =
                OrderWorkflowModel::evaluate_command(&model_state, step.expected_version, step.cmd);
            if let Some(tx) = pending {
                if step.commit {
                    model_state.db_order = tx.next_order;
                    model_state.committed_payment_keys |= tx.payment_key_bit;
                    if tx.enqueues_fulfillment {
                        model_state.fulfillment_jobs += 1;
                    }
                }
            }

            let sql_outcome = execute_order_command(
                &db,
                &jobs,
                "ord_1",
                step.expected_version,
                step.cmd,
                step.commit,
            )
            .await;

            assert_eq!(
                sql_outcome, model_outcome,
                "trace `{trace_name}` step {step_idx}: SQLite outcome diverged from model"
            );
            assert_eq!(
                load_order(&db, "ord_1").await,
                model_state.db_order,
                "trace `{trace_name}` step {step_idx}: persisted order diverged from model"
            );
            assert_eq!(
                count_fulfillment_jobs(&db).await,
                model_state.fulfillment_jobs,
                "trace `{trace_name}` step {step_idx}: outbox job count diverged from model"
            );
        }
    }
}

/// Verifies `SQLite` schema constraints (`CHECK` and `PRIMARY KEY`) backstop the Rust state machine.
#[tokio::test]
async fn real_sqlite_constraints_backstop_transition_core() {
    let db = Db::connect("sqlite::memory:").await.unwrap();
    db.init_system_tables().await.unwrap();
    setup_schema(&db).await;

    let bad_status =
        sqlx::query("INSERT INTO orders (id, status, version) VALUES ('ord_bad', 'bogus', 1)")
            .execute(db.writer())
            .await;
    assert!(
        bad_status.is_err(),
        "CHECK constraint must reject invalid order status"
    );

    sqlx::query("INSERT INTO orders (id, status, version) VALUES ('ord_1', 'pending', 1)")
        .execute(db.writer())
        .await
        .unwrap();
    sqlx::query("INSERT INTO order_payments (order_id, payment_key) VALUES ('ord_1', 'pay_0')")
        .execute(db.writer())
        .await
        .unwrap();
    let dup_key =
        sqlx::query("INSERT INTO order_payments (order_id, payment_key) VALUES ('ord_1', 'pay_0')")
            .execute(db.writer())
            .await;
    assert!(
        dup_key.is_err(),
        "PRIMARY KEY constraint must reject duplicate payment keys"
    );
}
