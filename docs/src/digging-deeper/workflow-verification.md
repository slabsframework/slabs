# Verify stateful workflows with Stateright

Use this guide when an application workflow has multi-step state transitions, concurrent writers, optimistic locks, retries, or idempotent webhooks — such as checkout and orders, bookings, approvals, or multi-step onboarding.

Slabs uses [Stateright](https://docs.rs/stateright) internally to formally verify its `slabs-jobs` durable queue (`crates/slabs-jobs/tests/formal_job_model.rs`). You can apply the exact same pure-Rust pattern to your own application workflows without introducing TLA+, Lean, or a separate specification language.

## Pick the right rung on the verification ladder

Formal model checking is a sharp tool for concurrency and state transitions, not a replacement for simpler checks. Use the lightest rung that catches the failure class:

| Rung | Tool | Use when | Catches |
| --- | --- | --- | --- |
| 1 | Rust types + `slabs check` (`[sql]`, `--explain`) + SQLite `CHECK` / `UNIQUE` | Every slab and migration | Bad SQL, missing binds, full-table scans, auth/CSRF regressions, invalid column values |
| 2 | `proptest` (`[dev-dependencies]`) | Pure data logic: pricing/tax rounding, permission predicates, parsers, cursor/slug round-trips | Edge-case inputs, boundary overflows, round-trip mismatches |
| 3 | **Stateright + SQLite conformance** | Multi-step state machines, concurrent HTTP/webhook writers, optimistic version locks, retries, transactional outbox jobs | Double charges, stale-read overwrites, race conditions between cancel/pay, phantom jobs on rollback, state-machine deadlocks |
| 4 | Kani (optional) | Safety-critical pure Rust algorithms (ledger arithmetic, custom crypto/bit logic) | Integer overflows, panics, and unreachable-branch proofs over all bit patterns |

Skip Stateright for ordinary single-row CRUD slabs. Reach for it whenever two concurrent requests, a webhook replay, or a retried background job could interleave on the same domain record.

### Preserve coverage when replacing a model

Classify the workflow by what can go wrong. Two webhook deliveries can race even if each runs in one transaction. Replacing a disconnected model for this Rung 3 workflow takes both a bounded model that calls production logic and a real SQLite test in the same change. Keep concurrent delivery tests as well.

Before removing a model, list its bounds, safety properties, and reachability witnesses. Name the replacement check for each one and explain any gap. For example, check that an expired delivery leaves no claim, a replay produces no extra audit entry, and an audit failure permits a successful retry. A model can cover every ordering within a small bound while SQLite tests check the real signature, constraint, and rollback behavior.

For critical checks, CI can run each required test separately with `cargo nextest run --no-tests fail -E 'test(=FULL_TEST_NAME)'`. Use the full name from `cargo nextest list`. A combined filter can still match one surviving test. This catches missing tests. Review the assertions and confirm a deliberately broken production decision fails the model.

## Zero spec drift: pure transition core + thin SQLite shell

Traditional formal specifications drift from production code because the spec lives in a separate language. In Slabs, eliminate spec drift by putting your workflow's transition rules in one pure Rust function and calling that exact function from both your HTTP/job handlers and your Stateright model:

- **Single-slab workflow:** Keep `apply(state, cmd) -> Result<Transition, TransitionError>` directly inside `slabs/<feature>/<action>.rs` and its tests in co-located `#[cfg(test)] mod tests`.
- **Same-feature multi-slab or slab + job workflow:** Place `apply` in a feature-local helper module `slabs/<feature>/_state.rs`. Because the filename starts with `_`, `slabs-build` exposes it as `pub mod _state;` without registering a route. Sibling slabs import `super::_state::*` and background jobs import `crate::discovered_slabs::<feature>::_state::*`.
- **Cross-folder workflow (such as API slabs plus `slabs/web/*_form.rs` twins, or multiple features sharing one lifecycle):** Place `apply` in a top-level helper module `slabs/_<name>_state.rs` (for example `slabs/_card_state.rs`). `slabs-build` exposes it as `crate::discovered_slabs::_<name>_state`, which every slab and job can import without tripping `cross-slab-import` — keeping Slabs' zero-MVC isolation intact (no `models/` or `services/` directories).

Avoid disconnected "shadow" models that reimplement transition rules inside `tests/` without importing your app crate's `apply(...)`. A shadow model stays green even when production SQL or an HTML form twin breaks an invariant.

This matches [Principle 4](../architecture/principles.md): state lives in explicit SQL columns updated inside `BEGIN IMMEDIATE` transactions, never in hidden callbacks or opaque replay logs.

## Worked example: order payment, cancellation, and refund

The full runnable version of this example lives in [`crates/slabs/tests/workflow_verification_example.rs`](https://github.com/slabsframework/slabs/blob/main/crates/slabs/tests/workflow_verification_example.rs) and runs on every workspace test pass.

### 1. Schema constraints in `migrations/`

Backstop your Rust enum and idempotency rules at the SQLite layer:

```sql
CREATE TABLE orders (
    id TEXT PRIMARY KEY,
    status TEXT NOT NULL CHECK (status IN ('pending', 'paid', 'cancelled', 'refunded')),
    version INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE order_payments (
    order_id TEXT NOT NULL REFERENCES orders(id),
    payment_key TEXT NOT NULL,
    PRIMARY KEY (order_id, payment_key)
);
```

### 2. Pure transition core (`slabs/orders/_state.rs`)

Keep the transition function free of SQL, `AppCtx`, clocks, and `.unwrap()`:

```rust
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum OrderStatus {
    Pending,
    Paid,
    Cancelled,
    Refunded,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct OrderSnapshot {
    pub status: OrderStatus,
    pub version: u8,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum OrderCommand {
    Pay { payment_key: u8 },
    Cancel,
    Refund,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SideEffect {
    EnqueueFulfillment,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Transition {
    pub next: OrderSnapshot,
    pub side_effect: Option<SideEffect>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TransitionError {
    InvalidTransition { from: OrderStatus, cmd: OrderCommand },
}

pub fn apply(current: OrderSnapshot, cmd: OrderCommand) -> Result<Transition, TransitionError> {
    let next_version = current.version.saturating_add(1);
    match (current.status, cmd) {
        (OrderStatus::Pending, OrderCommand::Pay { .. }) => Ok(Transition {
            next: OrderSnapshot { status: OrderStatus::Paid, version: next_version },
            side_effect: Some(SideEffect::EnqueueFulfillment),
        }),
        (OrderStatus::Pending, OrderCommand::Cancel) => Ok(Transition {
            next: OrderSnapshot { status: OrderStatus::Cancelled, version: next_version },
            side_effect: None,
        }),
        (OrderStatus::Paid, OrderCommand::Refund) => Ok(Transition {
            next: OrderSnapshot { status: OrderStatus::Refunded, version: next_version },
            side_effect: None,
        }),
        (from, cmd) => Err(TransitionError::InvalidTransition { from, cmd }),
    }
}
```

### 3. Thin SQLite shell inside the slab

Execute the transition inside `ctx.db.begin().await?` (`BEGIN IMMEDIATE`), checking idempotency before the optimistic version check so retries of an already-committed payment key return an idempotent no-op instead of a spurious `409 Conflict`:

```rust
let mut tx = ctx.db.begin().await?;

if let OrderCommand::Pay { payment_key } = cmd {
    let inserted = sqlx::query(
        "INSERT OR IGNORE INTO order_payments (order_id, payment_key) VALUES (?, ?)",
    )
    .bind(&order_id)
    .bind(format!("pay_{payment_key}"))
    .execute(&mut *tx)
    .await?;

    if inserted.rows_affected() == 0 {
        tx.rollback().await?;
        return Ok(ExecOutcome::IdempotentReplay);
    }
}

let current = load_order_in_tx(&mut tx, &order_id).await?;
if current.version != expected_version {
    return Err(SlabError::conflict("order was modified concurrently"));
}

let transition = super::_state::apply(current, cmd)
    .map_err(|_| SlabError::conflict("invalid order state transition"))?;

let updated = sqlx::query(
    "UPDATE orders SET status = ?, version = ? WHERE id = ? AND version = ?",
)
.bind(transition.next.status.as_str())
.bind(i64::from(transition.next.version))
.bind(&order_id)
.bind(i64::from(expected_version))
.execute(&mut *tx)
.await?;

if updated.rows_affected() == 0 {
    return Err(SlabError::conflict("order was modified concurrently"));
}

if let Some(SideEffect::EnqueueFulfillment) = transition.side_effect {
    ctx.jobs
        .enqueue_in_tx(&mut tx, "fulfill_order", json!({ "order_id": order_id }))
        .await?;
}

tx.commit().await?;
```

Notice what happens on failure: if `current.version != expected_version` or `apply` rejects the transition, dropping or rolling back `tx` also rolls back the `order_payments` insert and never enqueues `fulfill_order`.

### 4. Bounded Stateright model (`[dev-dependencies]`)

Add `stateright` only as a dev-dependency so your production binary stays untouched:

```bash
cargo add --dev stateright
```

Build a Stateright `Model` that calls production `apply(...)` directly and explores every interleaving of two concurrent actors reading stale snapshots, submitting commands, retrying payment keys, and committing or rolling back `BEGIN IMMEDIATE` transactions:

```rust
// Inside #[cfg(test)] mod tests or tests/orders_workflow.rs
use stateright::{Checker, Model, Property};

// Safety invariants (`Property::always`) — must hold in every reachable state:
// - `at_most_one_fulfillment_job`: state.fulfillment_jobs <= 1
// - `fulfillment_iff_paid_or_refunded`: (state.fulfillment_jobs == 1) == matches!(status, Paid | Refunded)
// - `cancelled_never_fulfilled`: status != Cancelled || state.fulfillment_jobs == 0
// - `terminal_states_are_monotonic`: once Cancelled or Refunded, status never changes
// - `version_matches_status_depth`: Pending => 1, Paid|Cancelled => 2, Refunded => 3
//
// Reachability witnesses (`Property::sometimes`) — prove safety is not vacuous:
// - `reaches_paid_with_fulfillment`, `reaches_refunded`, `reaches_cancelled`
// - `stale_actor_rejected_with_conflict`, `duplicate_payment_key_is_idempotent`
// - `rolled_back_tx_leaves_zero_side_effects`
//
// Liveness (`Property::eventually`, under fair progress — add when leases, retries,
// timeouts, or multi-step external waits could stall; skip for 2-state CRUD flows):
// - `order_reaches_settled_state`: in_flight.is_none() && status != Pending
```

Run it directly with normal Cargo test runners — no separate CLI or external tool required:

```bash
cargo nextest run
# Or target one integration test file:
cargo test --test orders_workflow
```

### 5. Real-SQLite conformance test

A model proves your transition core and protocol; a conformance test proves your actual SQL queries and schema constraints implement them. Replay representative action traces (concurrent stale-version conflict, idempotent retry with a stale version, rollback atomicity, invalid terminal transitions) against both the model step function and live in-memory SQLite (`crate::test_app().await` or `Db::connect("sqlite::memory:")` + `Clock::fixed`), asserting identical outcomes, persisted `(status, version)`, and `slabs_jobs` counts at every step.

## Keep state spaces small and fast

Stateright runs inside ordinary `cargo test` / `cargo nextest run` runs, so keep models fast (tens of milliseconds to under 2 seconds):

- **Small finite bounds:** 1–2 domain entities, 2 concurrent actors, 1–2 idempotency keys, and `u8` counters/versions.
- **No heap strings or wall-clock timestamps in `Model::State`:** Derive `Copy` on `State` when possible; abstract timestamps into small monotonic `u8` logical ticks.
- **Symmetry breaking:** Avoid exploring identical permutations (for example, let Actor 1 read only after Actor 0 has read, or allocate job slot `i` only after `i - 1`).
- **Non-vacuous assertions:** Always include `Property::sometimes(...)` witnesses and assert a minimum `checker.unique_state_count()` so an accidental bug in `actions()` cannot pass by exploring 1 state.

## Triage failures: real bug vs. model drift

When a Stateright check fails, it prints the shortest counterexample `Path[...]`:

1. **Replay the path on live SQLite** using `Clock::fixed` and your actual slab or transaction helper.
2. **If live SQLite reproduces the violation:** You found a real bug. Fix `apply(...)` or your SQL guard (`WHERE version = ?`, `INSERT OR IGNORE`, `BEGIN IMMEDIATE`), keep the property intact, and keep the SQLite reproducer as a permanent regression test.
3. **If live SQLite blocks the bad transition because production SQL has a stronger guard:** It is model drift. Tighten the model's SQL guard simulation to match the real query and confirm a temporary mutation breaks the property.
4. **Never weaken a safety property** just to turn CI green. If business rules intentionally change, update the documented invariant first.

## Use the bundled `verify-workflow` agent skill

Every app scaffolded by `slabs new app` (or updated via `slabs skills sync`) includes `.agents/skills/verify-workflow/SKILL.md`. Point your coding agent at `verify-workflow` whenever you add or change a stateful workflow so it follows the verification ladder, isolates a pure transition core, writes the bounded Stateright model, and pairs it with a real-SQLite conformance test automatically.
