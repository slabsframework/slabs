# Verify stateful workflows with Stateright

Use this guide when a workflow has multi-step state transitions, concurrent writers, optimistic locks, retries, or idempotent webhooks (orders, bookings, approvals, onboarding).

Slabs verifies its own `slabs-jobs` queue with [Stateright](https://docs.rs/stateright) (`crates/slabs-jobs/tests/formal_job_model.rs`). You can apply the same pure-Rust pattern to your application workflows without TLA+, Lean, or a separate specification language.

## Pick the right rung on the verification ladder

Skip Stateright for ordinary single-row CRUD slabs. Use the lightest tool that catches the bug class:

| Rung | Tool | Use when | Catches |
| --- | --- | --- | --- |
| 1 | Rust types + `slabs check` (`[sql]`, `--explain`) + SQLite `CHECK` / `UNIQUE` | Every slab and migration | Bad SQL, missing binds, full-table scans, auth regressions, invalid column values |
| 2 | `proptest` (`[dev-dependencies]`) | Pure data logic (pricing, permissions, parsers, round-trips) | Boundary overflows, edge-case inputs |
| 3 | Stateright + SQLite conformance | Multi-step state machines, concurrent writers, optimistic locks, retries, outbox jobs | Double charges, stale overwrites, cancel/pay races, phantom jobs on rollback, deadlocks |
| 4 | Kani (optional) | Safety-critical pure algorithms (ledger math, custom crypto) | Overflows, panics, unreachable-branch proofs |

Before replacing an existing model, list its bounds, safety properties, and reachability witnesses, and name the replacement check for each. Run critical checks individually in CI with `cargo nextest run --no-tests fail -E 'test(=FULL_TEST_NAME)'` so a missing test cannot hide behind a broad filter.

## Pure transition core + thin SQLite shell

Separate specification languages drift from production code. Keep one pure Rust `apply(state, cmd) -> Result<Transition, TransitionError>` function and call it from both your production handlers and your Stateright model:

- **Single-slab workflow.** Keep `apply` inside `slabs/<feature>/<action>.rs` and its tests in `#[cfg(test)] mod tests`.
- **Same-feature workflow.** Put `apply` in `slabs/<feature>/_state.rs` (imported via `super::_state::*` from sibling slabs and `crate::discovered_slabs::<feature>::_state::*` from jobs).
- **Cross-folder workflow.** Put `apply` in `slabs/_<name>_state.rs` (imported via `crate::discovered_slabs::_<name>_state` without tripping `cross-slab-import`).

Never write disconnected shadow models in `tests/` that duplicate transition rules without importing production `apply(...)`.

## Worked example: order payment, cancellation, and refund

The full runnable test lives in [`crates/slabs/tests/workflow_verification_example.rs`](https://github.com/slabsframework/slabs/blob/main/crates/slabs/tests/workflow_verification_example.rs).

### 1. Schema constraints in `migrations/`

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

Keep `apply` free of SQL, `AppCtx`, clocks, and `.unwrap()`:

```rust
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum OrderStatus { Pending, Paid, Cancelled, Refunded }

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct OrderSnapshot { pub status: OrderStatus, pub version: u8 }

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum OrderCommand { Pay { payment_key: u8 }, Cancel, Refund }

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SideEffect { EnqueueFulfillment }

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Transition { pub next: OrderSnapshot, pub side_effect: Option<SideEffect> }

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TransitionError { InvalidTransition { from: OrderStatus, cmd: OrderCommand } }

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

Check idempotency before the version check inside `ctx.db.begin().await?` so a retried payment key returns an idempotent no-op instead of `409 Conflict`:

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

If any check fails, dropping `tx` rolls back `order_payments` and enqueues zero jobs.

### 4. Bounded Stateright model and SQLite conformance test

Add `stateright` to `[dev-dependencies]` (`cargo add --dev stateright`) so production binaries stay untouched.

Write a `Model` that calls `apply(...)` directly across two concurrent actors reading stale snapshots, retrying payment keys, and committing or rolling back transactions:

- **Safety (`Property::always`).** Check `fulfillment_jobs <= 1`, fulfillment job exists if and only if status is `Paid` or `Refunded`, `Cancelled` orders never enqueue fulfillment, terminal states (`Cancelled`, `Refunded`) never change, and `version` matches state depth.
- **Reachability (`Property::sometimes`).** Prove `Paid`, `Refunded`, `Cancelled`, stale-version conflicts, idempotent replays, and rollback atomicity are all reachable, and assert a minimum `checker.unique_state_count()`.
- **Liveness (`Property::eventually`).** Add under fair progress when leases, retries, or timeouts could stall; skip for simple 2-state CRUD.
- **SQLite conformance.** Replay key traces against both the model step function and live in-memory SQLite (`crate::test_app().await` + `Clock::fixed`), asserting identical outcomes, `(status, version)`, and `slabs_jobs` counts.

Keep state spaces small (1 to 2 entities, 2 actors, `Copy` state with `u8` counters and logical ticks, symmetry breaking) so `cargo nextest run` finishes in under 2 seconds.

## Triage counterexamples

When Stateright prints a counterexample `Path[...]`:

1. Replay the path against live SQLite with `Clock::fixed`.
2. If SQLite reproduces the bug, fix `apply(...)` or your SQL guard and keep the SQLite case as a permanent test.
3. If SQLite already blocks it with a stronger guard, tighten the model to match production SQL and verify a temporary mutation breaks the check.
4. Never weaken a safety property just to turn CI green.

Point your coding agent at `.agents/skills/verify-workflow/SKILL.md` whenever changing stateful workflows.
