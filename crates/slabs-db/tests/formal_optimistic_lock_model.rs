//! Exhaustive formal model checking (Stateright) + live SQLite conformance tests
//! for Slabs' Optimistic Offline Lock pattern (Principle 3 in `PRINCIPLES.md` and
//! `docs/src/digging-deeper/transactions-and-jobs.md`).
//!
//! Every transition in [`OptimisticLockModel`] maps directly to the documented
//! Slabs SQL + `Db` transaction semantics:
//! - `ReadRecord` -> `SELECT body, version FROM cards WHERE id = ?` on `ctx.db.reader()`
//!   (WAL snapshot read; concurrent with open `BEGIN IMMEDIATE` writers, never sees uncommitted rows)
//! - `BeginUpdateTx` / `BeginDeleteTx` -> `ctx.db.begin().await?`
//!   (`BEGIN IMMEDIATE` on `Db::writer()` single-connection pool)
//! - `ExecuteUpdate` ->
//!   `UPDATE cards SET ..., version = version + 1 WHERE id = ? AND version = ?` on `&mut *tx`
//! - `ExecuteDelete` ->
//!   `DELETE FROM cards WHERE id = ? AND version = ?` (or unprotected `WHERE id = ?`) on `&mut *tx`
//! - `ResolveZeroRows` -> `if res.rows_affected() == 0` branch inside `&mut *tx`
//!   (optional `SELECT 1 FROM cards WHERE id = ?` to distinguish `404 Not Found` vs `409 Conflict`)
//! - `CommitTx` -> `tx.commit().await?`
//! - `RollbackTx` -> `tx.rollback().await?` / drop on error before commit

use slabs_core::SlabError;
use slabs_db::Db;
use stateright::{Checker, Model, Property};
use std::collections::BTreeSet;

/// Persisted row in an optimistic-locked application table (`version INTEGER NOT NULL DEFAULT 1`).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct RecordRow {
    version: u8,
    /// Bitmask of logical edits present in the record's persisted fields.
    /// Each client edit sets one distinct bit onto the snapshot it read, modeling
    /// a full-record form save where overwriting a concurrent change drops its bit.
    applied_edits_mask: u8,
}

/// Committed table state visible to `ctx.db.reader()` (SQLite WAL committed snapshot).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum TableState {
    Present(RecordRow),
    Deleted,
}

/// Write operation kind inside an open `BEGIN IMMEDIATE` transaction.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum WriteKind {
    Update,
    Delete,
}

/// In-flight state of the single active SQLite `BEGIN IMMEDIATE` transaction (`Db::begin()`).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum TxOutcome {
    /// `BEGIN IMMEDIATE` acquired; SQL write statement not yet executed.
    Open(WriteKind),
    /// `UPDATE` matched 1 row; staged row is invisible to WAL readers until `tx.commit()`.
    StagedUpdate {
        staged_row: RecordRow,
        base_version: u8,
        edit_bit: u8,
    },
    /// `DELETE` matched 1 row; staged delete is invisible to WAL readers until `tx.commit()`.
    StagedDelete { base_version: u8 },
    /// `UPDATE` or version-checked `DELETE` returned `rows_affected() == 0`.
    ZeroRowsAffected,
}

/// Active single-writer transaction (`Db::writer()` has `max_connections(1)`).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct ActiveWriteTx {
    client_idx: usize,
    outcome: TxOutcome,
}

/// Lifecycle phase of an HTTP client editing a shared record across requests.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum ClientPhase {
    /// Ready to load the record (`GET` via `ctx.db.reader()`).
    Idle,
    /// Loaded `(observed_version, observed_edits_mask)` and prepared an offline edit/delete.
    Prepared {
        observed_version: u8,
        observed_edits_mask: u8,
    },
    /// Currently holds the single `BEGIN IMMEDIATE` writer transaction (`state.active_tx`).
    InWriteTx {
        observed_version: u8,
        observed_edits_mask: u8,
    },
    /// Received HTTP `409 Conflict`; must reload via `ReadRecord` before retrying.
    Conflicted,
    /// Received HTTP `404 Not Found` (record was deleted); stops retrying.
    SawNotFound,
    /// Completed all planned edits (or committed a delete).
    Done,
}

/// Per-client state tracked across concurrent requests and retries.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct ClientState {
    phase: ClientPhase,
    edits_committed: u8,
    rollbacks_used: u8,
}

/// Compact ghost-variable bitmask tracking invariant violations and reachability witnesses.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
struct GhostFlags(u16);

impl GhostFlags {
    const LOST_UPDATE_BASE_MISMATCH: u16 = 1 << 0;
    const LOST_UPDATE_EDIT_CLOBBERED: u16 = 1 << 1;
    const NON_MONOTONIC_VERSION: u16 = 1 << 2;
    const DIRTY_READ: u16 = 1 << 3;
    const ROLLBACK_MUTATED_STATE: u16 = 1 << 4;
    const SPURIOUS_CONFLICT: u16 = 1 << 5;
    const DELETED_RETURNED_CONFLICT: u16 = 1 << 6;
    const PRESENT_RETURNED_NOT_FOUND: u16 = 1 << 7;
    const STALE_DELETE_CLOBBER: u16 = 1 << 8;

    // Reachability (`sometimes`) witnesses preventing vacuous proofs.
    const SAW_CONFLICT_THEN_RETRY_COMMIT: u16 = 1 << 9;
    const SAW_READ_DURING_OPEN_TX: u16 = 1 << 10;
    const SAW_ROLLBACK: u16 = 1 << 11;
    const SAW_ROLLBACK_THEN_COMMIT: u16 = 1 << 12;
    const SAW_MULTI_VERSION_STALE_CONFLICT: u16 = 1 << 13;
    const SAW_NOT_FOUND_AFTER_DELETE: u16 = 1 << 14;

    const fn has(self, bit: u16) -> bool {
        (self.0 & bit) != 0
    }

    fn set(&mut self, bit: u16) {
        self.0 |= bit;
    }
}

/// Complete state of the Slabs Optimistic Offline Lock formal model.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct LockState {
    committed: TableState,
    active_tx: Option<ActiveWriteTx>,
    clients: Vec<ClientState>,
    /// Ghost variable: highest committed `version` ever observed (monotonicity witness).
    last_committed_version: u8,
    /// Ghost variable: total number of committed `UPDATE` statements.
    total_committed_updates: u8,
    /// Ghost bitmask of every client edit bit ever committed.
    ever_committed_edits_mask: u8,
    /// Ghost bitmask of clients that encountered at least one `409 Conflict`.
    conflicted_clients_mask: u8,
    /// Compact ghost flags for violation detection and reachability witnesses.
    flags: GhostFlags,
}

/// Protocol actions matching Slabs' `Db::reader()` + `Db::begin()` + Optimistic Offline Lock SQL.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum LockAction {
    /// `SELECT body, version FROM cards WHERE id = ?` on `ctx.db.reader()`.
    ReadRecord { client_idx: usize },
    /// `let mut tx = ctx.db.begin().await?;` for an `UPDATE` request.
    BeginUpdateTx { client_idx: usize },
    /// `let mut tx = ctx.db.begin().await?;` for a `DELETE` request.
    BeginDeleteTx { client_idx: usize },
    /// `UPDATE cards SET ..., version = version + 1 WHERE id = ? [AND version = ?]` on `&mut *tx`.
    ExecuteUpdate { client_idx: usize },
    /// `DELETE FROM cards WHERE id = ? [AND version = ?]` on `&mut *tx`.
    ExecuteDelete { client_idx: usize },
    /// `if res.rows_affected() == 0` handler inside `&mut *tx` (`404` vs `409`).
    ResolveZeroRows { client_idx: usize },
    /// `tx.commit().await?`.
    CommitTx { client_idx: usize },
    /// `tx.rollback().await?` (or error drop before commit, e.g. failed secondary write).
    RollbackTx { client_idx: usize },
}

/// Concurrent `DELETE` mode modeled alongside optimistic `UPDATE`s.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DeleteMode {
    /// Clients only perform `UPDATE`s.
    Disabled,
    /// Clients may issue `DELETE FROM cards WHERE id = ? AND version = ?`.
    VersionChecked,
    /// Clients may issue unversioned `DELETE FROM cards WHERE id = ?` (stale-delete witness).
    Unchecked,
}

/// How the `rows_affected() == 0` branch inside `&mut *tx` maps missing vs stale rows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ZeroRowsBehavior {
    /// Always return `409 Conflict` without checking row existence.
    AlwaysConflict,
    /// Run `SELECT 1 FROM cards WHERE id = ?` inside `&mut *tx` to return `404` vs `409`.
    DisambiguateNotFound,
}

/// Configuration for [`OptimisticLockModel`].
#[derive(Clone, Copy, Debug)]
struct OptimisticLockModel {
    num_clients: usize,
    edits_per_client: u8,
    /// Maximum mid-transaction rollbacks allowed per client (`0` disables rollbacks).
    max_rollbacks_per_client: u8,
    delete_mode: DeleteMode,
    /// When `true`, `UPDATE` includes `AND version = ?` (Slabs Principle 3).
    /// When `false`, models an unprotected `UPDATE ... WHERE id = ?` (baseline bug check).
    enforce_version_check: bool,
    zero_rows_behavior: ZeroRowsBehavior,
}

impl OptimisticLockModel {
    fn edit_bit(&self, client_idx: usize, edit_seq: u8) -> u8 {
        let client_u8 = u8::try_from(client_idx).expect("client_idx fits in u8");
        client_u8 * self.edits_per_client + edit_seq
    }

    fn all_edits_mask(&self) -> u8 {
        let total =
            u8::try_from(self.num_clients).expect("num_clients fits in u8") * self.edits_per_client;
        assert!(total <= 8, "model bitmask supports up to 8 total edits");
        if total == 8 {
            u8::MAX
        } else {
            (1_u8 << total) - 1
        }
    }

    fn all_clients_terminated(state: &LockState) -> bool {
        state.active_tx.is_none()
            && state
                .clients
                .iter()
                .all(|c| matches!(c.phase, ClientPhase::Done | ClientPhase::SawNotFound))
    }
}

impl Model for OptimisticLockModel {
    type State = LockState;
    type Action = LockAction;

    fn init_states(&self) -> Vec<Self::State> {
        vec![LockState {
            committed: TableState::Present(RecordRow {
                version: 1,
                applied_edits_mask: 0,
            }),
            active_tx: None,
            clients: vec![
                ClientState {
                    phase: ClientPhase::Idle,
                    edits_committed: 0,
                    rollbacks_used: 0,
                };
                self.num_clients
            ],
            last_committed_version: 1,
            total_committed_updates: 0,
            ever_committed_edits_mask: 0,
            conflicted_clients_mask: 0,
            flags: GhostFlags::default(),
        }]
    }

    fn actions(&self, state: &Self::State, actions: &mut Vec<Self::Action>) {
        // 1. Active single-writer transaction actions (`Db::begin()` / `BEGIN IMMEDIATE`).
        if let Some(tx) = state.active_tx {
            let client_idx = tx.client_idx;
            match tx.outcome {
                TxOutcome::Open(WriteKind::Update) => {
                    actions.push(LockAction::ExecuteUpdate { client_idx });
                }
                TxOutcome::Open(WriteKind::Delete) => {
                    actions.push(LockAction::ExecuteDelete { client_idx });
                }
                TxOutcome::StagedUpdate { .. } | TxOutcome::StagedDelete { .. } => {
                    actions.push(LockAction::CommitTx { client_idx });
                    if state.clients[client_idx].rollbacks_used < self.max_rollbacks_per_client {
                        actions.push(LockAction::RollbackTx { client_idx });
                    }
                }
                TxOutcome::ZeroRowsAffected => {
                    actions.push(LockAction::ResolveZeroRows { client_idx });
                }
            }
        }

        // 2. Client read and transaction-begin actions.
        // Readers (`ctx.db.reader()`) are NEVER blocked by `active_tx` in SQLite WAL mode.
        for (client_idx, client) in state.clients.iter().enumerate() {
            match client.phase {
                ClientPhase::Idle | ClientPhase::Conflicted => {
                    actions.push(LockAction::ReadRecord { client_idx });
                }
                ClientPhase::Prepared { .. } => {
                    if state.active_tx.is_none() {
                        actions.push(LockAction::BeginUpdateTx { client_idx });
                        if self.delete_mode != DeleteMode::Disabled {
                            actions.push(LockAction::BeginDeleteTx { client_idx });
                        }
                    }
                }
                ClientPhase::InWriteTx { .. } | ClientPhase::SawNotFound | ClientPhase::Done => {}
            }
        }
    }

    fn next_state(&self, last_state: &Self::State, action: Self::Action) -> Option<Self::State> {
        let mut next = last_state.clone();

        match action {
            LockAction::ReadRecord { client_idx } => {
                // `SELECT body, version FROM cards WHERE id = ?` on `ctx.db.reader()`.
                // In WAL mode, readers ALWAYS see `state.committed`, never an uncommitted `staged_row`.
                if !matches!(
                    next.clients[client_idx].phase,
                    ClientPhase::Idle | ClientPhase::Conflicted
                ) {
                    return None;
                }

                if let Some(ActiveWriteTx {
                    outcome: TxOutcome::StagedUpdate { staged_row, .. },
                    ..
                }) = next.active_tx
                {
                    next.flags.set(GhostFlags::SAW_READ_DURING_OPEN_TX);
                    if let TableState::Present(committed_row) = next.committed {
                        if committed_row.version == staged_row.version {
                            next.flags.set(GhostFlags::DIRTY_READ);
                        }
                    }
                }

                match next.committed {
                    TableState::Present(row) => {
                        if row.version > next.last_committed_version {
                            next.flags.set(GhostFlags::DIRTY_READ);
                        }
                        next.clients[client_idx].phase = ClientPhase::Prepared {
                            observed_version: row.version,
                            observed_edits_mask: row.applied_edits_mask,
                        };
                    }
                    TableState::Deleted => {
                        next.clients[client_idx].phase = ClientPhase::SawNotFound;
                        next.flags.set(GhostFlags::SAW_NOT_FOUND_AFTER_DELETE);
                    }
                }
            }

            LockAction::BeginUpdateTx { client_idx } => {
                if next.active_tx.is_some() {
                    return None;
                }
                let ClientPhase::Prepared {
                    observed_version,
                    observed_edits_mask,
                } = next.clients[client_idx].phase
                else {
                    return None;
                };
                next.clients[client_idx].phase = ClientPhase::InWriteTx {
                    observed_version,
                    observed_edits_mask,
                };
                next.active_tx = Some(ActiveWriteTx {
                    client_idx,
                    outcome: TxOutcome::Open(WriteKind::Update),
                });
            }

            LockAction::BeginDeleteTx { client_idx } => {
                if self.delete_mode == DeleteMode::Disabled || next.active_tx.is_some() {
                    return None;
                }
                let ClientPhase::Prepared {
                    observed_version,
                    observed_edits_mask,
                } = next.clients[client_idx].phase
                else {
                    return None;
                };
                next.clients[client_idx].phase = ClientPhase::InWriteTx {
                    observed_version,
                    observed_edits_mask,
                };
                next.active_tx = Some(ActiveWriteTx {
                    client_idx,
                    outcome: TxOutcome::Open(WriteKind::Delete),
                });
            }

            LockAction::ExecuteUpdate { client_idx } => {
                let Some(ActiveWriteTx {
                    client_idx: owner,
                    outcome: TxOutcome::Open(WriteKind::Update),
                }) = next.active_tx
                else {
                    return None;
                };
                if owner != client_idx {
                    return None;
                }
                let ClientPhase::InWriteTx {
                    observed_version,
                    observed_edits_mask,
                } = next.clients[client_idx].phase
                else {
                    return None;
                };

                let edit_bit = self.edit_bit(client_idx, next.clients[client_idx].edits_committed);
                let proposed_mask = observed_edits_mask | (1_u8 << edit_bit);

                match next.committed {
                    TableState::Present(row)
                        if !self.enforce_version_check || row.version == observed_version =>
                    {
                        let staged_row = RecordRow {
                            version: row.version.saturating_add(1),
                            applied_edits_mask: proposed_mask,
                        };
                        next.active_tx = Some(ActiveWriteTx {
                            client_idx,
                            outcome: TxOutcome::StagedUpdate {
                                staged_row,
                                base_version: observed_version,
                                edit_bit,
                            },
                        });
                    }
                    TableState::Present(row) => {
                        if row.version == observed_version {
                            next.flags.set(GhostFlags::SPURIOUS_CONFLICT);
                        }
                        if row.version >= observed_version.saturating_add(2) {
                            next.flags.set(GhostFlags::SAW_MULTI_VERSION_STALE_CONFLICT);
                        }
                        next.active_tx = Some(ActiveWriteTx {
                            client_idx,
                            outcome: TxOutcome::ZeroRowsAffected,
                        });
                    }
                    TableState::Deleted => {
                        next.active_tx = Some(ActiveWriteTx {
                            client_idx,
                            outcome: TxOutcome::ZeroRowsAffected,
                        });
                    }
                }
            }

            LockAction::ExecuteDelete { client_idx } => {
                let Some(ActiveWriteTx {
                    client_idx: owner,
                    outcome: TxOutcome::Open(WriteKind::Delete),
                }) = next.active_tx
                else {
                    return None;
                };
                if owner != client_idx {
                    return None;
                }
                let ClientPhase::InWriteTx {
                    observed_version, ..
                } = next.clients[client_idx].phase
                else {
                    return None;
                };

                match next.committed {
                    TableState::Present(row)
                        if self.delete_mode == DeleteMode::Unchecked
                            || row.version == observed_version =>
                    {
                        next.active_tx = Some(ActiveWriteTx {
                            client_idx,
                            outcome: TxOutcome::StagedDelete {
                                base_version: observed_version,
                            },
                        });
                    }
                    TableState::Present(row) => {
                        if row.version == observed_version {
                            next.flags.set(GhostFlags::SPURIOUS_CONFLICT);
                        }
                        next.active_tx = Some(ActiveWriteTx {
                            client_idx,
                            outcome: TxOutcome::ZeroRowsAffected,
                        });
                    }
                    TableState::Deleted => {
                        next.active_tx = Some(ActiveWriteTx {
                            client_idx,
                            outcome: TxOutcome::ZeroRowsAffected,
                        });
                    }
                }
            }

            LockAction::ResolveZeroRows { client_idx } => {
                let Some(ActiveWriteTx {
                    client_idx: owner,
                    outcome: TxOutcome::ZeroRowsAffected,
                }) = next.active_tx
                else {
                    return None;
                };
                if owner != client_idx {
                    return None;
                }
                next.active_tx = None;

                match self.zero_rows_behavior {
                    ZeroRowsBehavior::DisambiguateNotFound => {
                        // `SELECT 1 FROM cards WHERE id = ?` inside the same `&mut *tx`.
                        match next.committed {
                            TableState::Deleted => {
                                next.clients[client_idx].phase = ClientPhase::SawNotFound;
                                next.flags.set(GhostFlags::SAW_NOT_FOUND_AFTER_DELETE);
                            }
                            TableState::Present(_) => {
                                next.clients[client_idx].phase = ClientPhase::Conflicted;
                                next.conflicted_clients_mask |= 1_u8 << client_idx;
                            }
                        }
                    }
                    ZeroRowsBehavior::AlwaysConflict => {
                        // Without `SELECT 1` disambiguation, every `rows_affected() == 0` returns 409.
                        if next.committed == TableState::Deleted {
                            next.flags.set(GhostFlags::DELETED_RETURNED_CONFLICT);
                        }
                        next.clients[client_idx].phase = ClientPhase::Conflicted;
                        next.conflicted_clients_mask |= 1_u8 << client_idx;
                    }
                }
            }

            LockAction::CommitTx { client_idx } => {
                let ActiveWriteTx {
                    client_idx: owner,
                    outcome,
                } = next.active_tx?;
                if owner != client_idx {
                    return None;
                }

                match outcome {
                    TxOutcome::StagedUpdate {
                        staged_row,
                        base_version,
                        edit_bit,
                    } => {
                        let TableState::Present(prev_row) = next.committed else {
                            return None;
                        };
                        if base_version != prev_row.version {
                            next.flags.set(GhostFlags::LOST_UPDATE_BASE_MISMATCH);
                        }
                        if (staged_row.applied_edits_mask & next.ever_committed_edits_mask)
                            != next.ever_committed_edits_mask
                        {
                            next.flags.set(GhostFlags::LOST_UPDATE_EDIT_CLOBBERED);
                        }
                        if staged_row.version != prev_row.version.saturating_add(1)
                            || staged_row.version <= next.last_committed_version
                        {
                            next.flags.set(GhostFlags::NON_MONOTONIC_VERSION);
                        }

                        next.committed = TableState::Present(staged_row);
                        next.last_committed_version = staged_row.version;
                        next.total_committed_updates =
                            next.total_committed_updates.saturating_add(1);
                        next.ever_committed_edits_mask |= 1_u8 << edit_bit;
                        next.active_tx = None;

                        if (next.conflicted_clients_mask & (1_u8 << client_idx)) != 0 {
                            next.flags.set(GhostFlags::SAW_CONFLICT_THEN_RETRY_COMMIT);
                        }
                        if next.flags.has(GhostFlags::SAW_ROLLBACK) {
                            next.flags.set(GhostFlags::SAW_ROLLBACK_THEN_COMMIT);
                        }

                        let client = &mut next.clients[client_idx];
                        client.edits_committed = client.edits_committed.saturating_add(1);
                        if client.edits_committed < self.edits_per_client {
                            client.phase = ClientPhase::Idle;
                        } else {
                            client.phase = ClientPhase::Done;
                        }
                    }

                    TxOutcome::StagedDelete { base_version } => {
                        let TableState::Present(prev_row) = next.committed else {
                            return None;
                        };
                        if base_version != prev_row.version {
                            next.flags.set(GhostFlags::STALE_DELETE_CLOBBER);
                        }
                        next.committed = TableState::Deleted;
                        next.active_tx = None;
                        next.clients[client_idx].phase = ClientPhase::Done;
                    }

                    TxOutcome::Open(_) | TxOutcome::ZeroRowsAffected => return None,
                }
            }

            LockAction::RollbackTx { client_idx } => {
                let Some(ActiveWriteTx {
                    client_idx: owner,
                    outcome: TxOutcome::StagedUpdate { .. } | TxOutcome::StagedDelete { .. },
                }) = next.active_tx
                else {
                    return None;
                };
                if owner != client_idx {
                    return None;
                }
                let ClientPhase::InWriteTx {
                    observed_version,
                    observed_edits_mask,
                } = next.clients[client_idx].phase
                else {
                    return None;
                };

                let before_committed = next.committed;
                let before_version = next.last_committed_version;
                next.active_tx = None;
                if next.committed != before_committed
                    || next.last_committed_version != before_version
                {
                    next.flags.set(GhostFlags::ROLLBACK_MUTATED_STATE);
                }

                // Client keeps its prepared draft (same observed version); it can retry
                // directly, succeeding if nobody else wrote or hitting 409 if someone did.
                let client = &mut next.clients[client_idx];
                client.rollbacks_used = client.rollbacks_used.saturating_add(1);
                client.phase = ClientPhase::Prepared {
                    observed_version,
                    observed_edits_mask,
                };
                next.flags.set(GhostFlags::SAW_ROLLBACK);
            }
        }

        // Cross-check: `SawNotFound` must never occur while the row still exists.
        if matches!(next.committed, TableState::Present(_))
            && next
                .clients
                .iter()
                .any(|c| c.phase == ClientPhase::SawNotFound)
        {
            next.flags.set(GhostFlags::PRESENT_RETURNED_NOT_FOUND);
        }

        Some(next)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        let mut props = vec![
            // Safety 1: Every committed write is based on the immediately preceding committed
            // version, and no previously committed edit is ever silently clobbered.
            Property::<Self>::always("no_lost_update", |_model, state| {
                let flags_ok = !state.flags.has(GhostFlags::LOST_UPDATE_BASE_MISMATCH)
                    && !state.flags.has(GhostFlags::LOST_UPDATE_EDIT_CLOBBERED)
                    && !state.flags.has(GhostFlags::STALE_DELETE_CLOBBER);
                let mask_ok = match state.committed {
                    TableState::Present(row) => {
                        (row.applied_edits_mask & state.ever_committed_edits_mask)
                            == state.ever_committed_edits_mask
                    }
                    TableState::Deleted => true,
                };
                flags_ok && mask_ok
            }),
            // Safety 2: `version` starts at 1, never decreases, and advances by exactly +1 per
            // committed UPDATE (exact bijection with committed updates, making ABA impossible).
            Property::<Self>::always("monotonic_version", |_model, state| {
                if state.flags.has(GhostFlags::NON_MONOTONIC_VERSION) {
                    return false;
                }
                let expected_version = 1_u8.saturating_add(state.total_committed_updates);
                let version_matches_history = state.last_committed_version >= 1
                    && state.last_committed_version == expected_version;
                let row_ok = match state.committed {
                    TableState::Present(row) => row.version == expected_version,
                    TableState::Deleted => true,
                };
                version_matches_history && row_ok
            }),
            // Safety 3: WAL readers (`ctx.db.reader()`) never observe uncommitted staged writes.
            Property::<Self>::always("no_dirty_read", |_model, state| {
                if state.flags.has(GhostFlags::DIRTY_READ) {
                    return false;
                }
                state.clients.iter().all(|c| match c.phase {
                    ClientPhase::Prepared {
                        observed_version, ..
                    }
                    | ClientPhase::InWriteTx {
                        observed_version, ..
                    } => observed_version >= 1 && observed_version <= state.last_committed_version,
                    ClientPhase::Idle
                    | ClientPhase::Conflicted
                    | ClientPhase::SawNotFound
                    | ClientPhase::Done => true,
                })
            }),
            // Safety 4: `Db::begin()` serializes write transactions via single writer pool.
            Property::<Self>::always("single_active_writer", |_model, state| {
                let writers: Vec<usize> = state
                    .clients
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, c)| {
                        matches!(c.phase, ClientPhase::InWriteTx { .. }).then_some(idx)
                    })
                    .collect();
                match state.active_tx {
                    None => writers.is_empty(),
                    Some(tx) => writers == [tx.client_idx],
                }
            }),
            // Safety 5: Rolled-back transactions never mutate committed version or edits.
            Property::<Self>::always("rollback_preserves_committed_state", |_model, state| {
                !state.flags.has(GhostFlags::ROLLBACK_MUTATED_STATE)
            }),
            // Safety 6: Conflicts happen only on stale versions (never spurious), and `404` vs
            // `409` disambiguation never misclassifies deleted vs present rows.
            Property::<Self>::always("conflict_only_on_stale_or_deleted", |_model, state| {
                !state.flags.has(GhostFlags::SPURIOUS_CONFLICT)
                    && !state.flags.has(GhostFlags::DELETED_RETURNED_CONFLICT)
                    && !state.flags.has(GhostFlags::PRESENT_RETURNED_NOT_FOUND)
            }),
            // Liveness / Progress: under retry after 409 Conflict, every interleaving completes
            // without deadlock or livelock, and all committed edits are preserved.
            Property::<Self>::eventually(
                "all_clients_complete_without_blocking",
                |model, state| {
                    if !Self::all_clients_terminated(state) {
                        return false;
                    }
                    match state.committed {
                        TableState::Present(row) => {
                            let expected_edits = model.all_edits_mask();
                            let expected_version = 1_u8.saturating_add(
                                u8::try_from(model.num_clients).expect("num_clients fits in u8")
                                    * model.edits_per_client,
                            );
                            row.applied_edits_mask == expected_edits
                                && row.version == expected_version
                        }
                        TableState::Deleted => model.delete_mode != DeleteMode::Disabled,
                    }
                },
            ),
        ];

        // Reachability (`sometimes`) sanity witnesses ensuring non-vacuous exploration.
        if self.enforce_version_check && self.num_clients >= 2 {
            props.push(Property::<Self>::sometimes(
                "conflict_then_retry_succeeds",
                |_model, state| state.flags.has(GhostFlags::SAW_CONFLICT_THEN_RETRY_COMMIT),
            ));
            props.push(Property::<Self>::sometimes(
                "read_during_open_write_tx",
                |_model, state| state.flags.has(GhostFlags::SAW_READ_DURING_OPEN_TX),
            ));
            if self.max_rollbacks_per_client >= 1 {
                props.push(Property::<Self>::sometimes(
                    "rollback_then_recovery_commit",
                    |_model, state| state.flags.has(GhostFlags::SAW_ROLLBACK_THEN_COMMIT),
                ));
            }
            if self.num_clients * usize::from(self.edits_per_client) >= 3
                && self.delete_mode == DeleteMode::Disabled
            {
                props.push(Property::<Self>::sometimes(
                    "multi_version_stale_write_rejected",
                    |_model, state| {
                        state
                            .flags
                            .has(GhostFlags::SAW_MULTI_VERSION_STALE_CONFLICT)
                    },
                ));
            }
            if self.delete_mode != DeleteMode::Disabled
                && self.zero_rows_behavior == ZeroRowsBehavior::DisambiguateNotFound
            {
                props.push(Property::<Self>::sometimes(
                    "deleted_row_observed_as_not_found",
                    |_model, state| state.flags.has(GhostFlags::SAW_NOT_FOUND_AFTER_DELETE),
                ));
            }
        }

        props
    }
}

/// Exhaustive BFS verification for 3 concurrent clients editing the same record
/// with arbitrary read/write/conflict/retry/rollback interleavings.
#[test]
fn safety_and_liveness_hold_for_three_concurrent_clients() {
    let model = OptimisticLockModel {
        num_clients: 3,
        edits_per_client: 1,
        max_rollbacks_per_client: 1,
        delete_mode: DeleteMode::Disabled,
        enforce_version_check: true,
        zero_rows_behavior: ZeroRowsBehavior::DisambiguateNotFound,
    };

    let checker = model.checker().threads(num_cpus_hint()).spawn_bfs().join();
    checker.assert_properties();
    let states = checker.unique_state_count();
    println!(
        "safety_and_liveness_hold_for_three_concurrent_clients: {states} unique states explored"
    );
    assert!(
        states > 5_000,
        "expected a non-trivial state space, got {states}"
    );
}

/// Exhaustive BFS verification for 2 concurrent clients performing multiple sequential
/// edits each (4 total updates across versions 1 -> 5, exercising 2- and 3-version-stale writes).
#[test]
fn safety_and_liveness_hold_for_multi_round_concurrent_edits() {
    let model = OptimisticLockModel {
        num_clients: 2,
        edits_per_client: 2,
        max_rollbacks_per_client: 1,
        delete_mode: DeleteMode::Disabled,
        enforce_version_check: true,
        zero_rows_behavior: ZeroRowsBehavior::DisambiguateNotFound,
    };

    let checker = model.checker().threads(num_cpus_hint()).spawn_bfs().join();
    checker.assert_properties();
    let states = checker.unique_state_count();
    println!(
        "safety_and_liveness_hold_for_multi_round_concurrent_edits: {states} unique states explored"
    );
    assert!(
        states > 1_000,
        "expected a non-trivial multi-round state space, got {states}"
    );
}

/// Exhaustive BFS verification with 3 concurrent clients, version-checked `DELETE`,
/// and in-transaction `SELECT 1` `404 Not Found` vs `409 Conflict` disambiguation.
#[test]
fn version_checked_delete_and_not_found_disambiguation_hold() {
    let model = OptimisticLockModel {
        num_clients: 3,
        edits_per_client: 1,
        max_rollbacks_per_client: 1,
        delete_mode: DeleteMode::VersionChecked,
        enforce_version_check: true,
        zero_rows_behavior: ZeroRowsBehavior::DisambiguateNotFound,
    };

    let checker = model.checker().threads(num_cpus_hint()).spawn_bfs().join();
    checker.assert_properties();
    let states = checker.unique_state_count();
    println!(
        "version_checked_delete_and_not_found_disambiguation_hold: {states} unique states explored"
    );
    assert!(
        states > 5_000,
        "expected a non-trivial delete-interleaving state space, got {states}"
    );
}

/// Non-vacuity check: omitting `AND version = ?` from `UPDATE` immediately produces a
/// minimal counterexample violating `no_lost_update`.
#[test]
fn unprotected_update_violates_no_lost_update() {
    let model = OptimisticLockModel {
        num_clients: 2,
        edits_per_client: 1,
        max_rollbacks_per_client: 0,
        delete_mode: DeleteMode::Disabled,
        enforce_version_check: false,
        zero_rows_behavior: ZeroRowsBehavior::DisambiguateNotFound,
    };

    let checker = model.checker().threads(1).spawn_bfs().join();
    let counterexample = checker.discovery("no_lost_update");
    assert!(
        counterexample.is_some(),
        "expected unprotected UPDATE without `AND version = ?` to violate `no_lost_update`"
    );
}

/// Edge-case witness: an unversioned `DELETE FROM cards WHERE id = ?` can silently destroy a
/// concurrent edit committed after the deleter read the row.
#[test]
fn unversioned_delete_violates_no_lost_update() {
    let model = OptimisticLockModel {
        num_clients: 2,
        edits_per_client: 1,
        max_rollbacks_per_client: 0,
        delete_mode: DeleteMode::Unchecked,
        enforce_version_check: true,
        zero_rows_behavior: ZeroRowsBehavior::DisambiguateNotFound,
    };

    let checker = model.checker().threads(1).spawn_bfs().join();
    let counterexample = checker.discovery("no_lost_update");
    assert!(
        counterexample.is_some(),
        "expected unversioned DELETE to silently clobber a concurrent edit"
    );
}

/// Edge-case witness: omitting the in-transaction `SELECT 1` check on `rows_affected() == 0`
/// causes concurrent deletion to surface as a misleading `409 Conflict` instead of `404 Not Found`.
#[test]
fn missing_not_found_disambiguation_misclassifies_deleted_row_as_conflict() {
    let model = OptimisticLockModel {
        num_clients: 2,
        edits_per_client: 1,
        max_rollbacks_per_client: 0,
        delete_mode: DeleteMode::VersionChecked,
        enforce_version_check: true,
        zero_rows_behavior: ZeroRowsBehavior::AlwaysConflict,
    };

    let checker = model.checker().threads(1).spawn_bfs().join();
    let counterexample = checker.discovery("conflict_only_on_stale_or_deleted");
    assert!(
        counterexample.is_some(),
        "expected missing `SELECT 1` disambiguation to misclassify deleted row as 409 Conflict"
    );
}

/// Helper implementing the documented Slabs Optimistic Offline Lock update transaction
/// (`docs/src/digging-deeper/transactions-and-jobs.md`):
/// `BEGIN IMMEDIATE` -> `UPDATE ... SET ..., version = version + 1 WHERE id = ? AND version = ?`
/// -> in-tx `SELECT 1` disambiguation on `rows_affected() == 0` -> `commit()`.
async fn optimistic_update_card(
    db: &Db,
    card_id: &str,
    new_body: &str,
    expected_version: i64,
) -> Result<i64, SlabError> {
    let mut tx = db.begin().await?;

    let res = sqlx::query(
        "UPDATE cards
         SET body = ?, version = version + 1
         WHERE id = ? AND version = ?",
    )
    .bind(new_body)
    .bind(card_id)
    .bind(expected_version)
    .execute(&mut *tx)
    .await?;

    if res.rows_affected() == 0 {
        let exists: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM cards WHERE id = ?")
            .bind(card_id)
            .fetch_optional(&mut *tx)
            .await?;
        if exists.is_none() {
            return Err(SlabError::not_found("Card was deleted."));
        }
        return Err(SlabError::conflict(
            "Card was modified by another request. Reload and retry.",
        ));
    }

    let (new_version,): (i64,) = sqlx::query_as("SELECT version FROM cards WHERE id = ?")
        .bind(card_id)
        .fetch_one(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(new_version)
}

/// Helper implementing version-checked deletion with `404` vs `409` disambiguation.
async fn optimistic_delete_card(
    db: &Db,
    card_id: &str,
    expected_version: i64,
) -> Result<(), SlabError> {
    let mut tx = db.begin().await?;

    let res = sqlx::query("DELETE FROM cards WHERE id = ? AND version = ?")
        .bind(card_id)
        .bind(expected_version)
        .execute(&mut *tx)
        .await?;

    if res.rows_affected() == 0 {
        let exists: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM cards WHERE id = ?")
            .bind(card_id)
            .fetch_optional(&mut *tx)
            .await?;
        if exists.is_none() {
            return Err(SlabError::not_found("Card was already deleted."));
        }
        return Err(SlabError::conflict(
            "Card was modified by another request. Reload before deleting.",
        ));
    }

    tx.commit().await?;
    Ok(())
}

/// Conformance test replaying key Stateright safety traces against real SQLite:
/// stale writes, conflict detection (`409`), reload-and-retry convergence, invalid/future versions,
/// rollback atomicity, and version-checked delete with `404 Not Found` disambiguation.
#[tokio::test]
async fn real_sqlite_conformance_matches_model_transitions() {
    let db = Db::connect("sqlite::memory:").await.unwrap();
    sqlx::query(
        "CREATE TABLE cards (
            id TEXT PRIMARY KEY NOT NULL,
            body TEXT NOT NULL,
            version INTEGER NOT NULL DEFAULT 1
        )",
    )
    .execute(db.writer())
    .await
    .unwrap();

    sqlx::query("INSERT INTO cards (id, body) VALUES (?, ?)")
        .bind("card_1")
        .bind("init")
        .execute(db.writer())
        .await
        .unwrap();

    // 1. Both clients read version 1 concurrently.
    let (body_a, ver_a): (String, i64) =
        sqlx::query_as("SELECT body, version FROM cards WHERE id = ?")
            .bind("card_1")
            .fetch_one(db.reader())
            .await
            .unwrap();
    let (body_b, ver_b): (String, i64) =
        sqlx::query_as("SELECT body, version FROM cards WHERE id = ?")
            .bind("card_1")
            .fetch_one(db.reader())
            .await
            .unwrap();
    assert_eq!((body_a.as_str(), ver_a), ("init", 1));
    assert_eq!((body_b.as_str(), ver_b), ("init", 1));

    // 2. Client A commits first: version advances 1 -> 2.
    let v2 = optimistic_update_card(&db, "card_1", &format!("{body_a}+A"), ver_a)
        .await
        .unwrap();
    assert_eq!(v2, 2);

    // 3. Client B submits stale version 1: rejected with 409 Conflict, Client A's edit intact.
    let err = optimistic_update_card(&db, "card_1", &format!("{body_b}+B"), ver_b)
        .await
        .unwrap_err();
    assert!(matches!(err, SlabError::Conflict(_)));

    let (after_conflict_body, after_conflict_ver): (String, i64) =
        sqlx::query_as("SELECT body, version FROM cards WHERE id = ?")
            .bind("card_1")
            .fetch_one(db.reader())
            .await
            .unwrap();
    assert_eq!(
        (after_conflict_body.as_str(), after_conflict_ver),
        ("init+A", 2)
    );

    // 4. Client B reloads version 2, merges its edit, and retries: version advances 2 -> 3.
    let v3 = optimistic_update_card(
        &db,
        "card_1",
        &format!("{after_conflict_body}+B"),
        after_conflict_ver,
    )
    .await
    .unwrap();
    assert_eq!(v3, 3);

    // 5. Multi-version stale (v=1), invalid (v=0), and future (v=99) writes all return 409 Conflict.
    for bad_version in [0_i64, 1, 2, 99] {
        let err = optimistic_update_card(&db, "card_1", "stale", bad_version)
            .await
            .unwrap_err();
        assert!(
            matches!(err, SlabError::Conflict(_)),
            "expected 409 Conflict for version {bad_version}, got {err:?}"
        );
    }

    // 6. Rolled-back transaction preserves version = 3 and does not block the next writer.
    let mut rolled_tx = db.begin().await.unwrap();
    let res = sqlx::query(
        "UPDATE cards SET body = ?, version = version + 1 WHERE id = ? AND version = ?",
    )
    .bind("rolled_back")
    .bind("card_1")
    .bind(3_i64)
    .execute(&mut *rolled_tx)
    .await
    .unwrap();
    assert_eq!(res.rows_affected(), 1);
    rolled_tx.rollback().await.unwrap();

    let (after_rb_body, after_rb_ver): (String, i64) =
        sqlx::query_as("SELECT body, version FROM cards WHERE id = ?")
            .bind("card_1")
            .fetch_one(db.reader())
            .await
            .unwrap();
    assert_eq!((after_rb_body.as_str(), after_rb_ver), ("init+A+B", 3));

    // Next update conditioned on version 3 succeeds cleanly (3 -> 4).
    let v4 = optimistic_update_card(&db, "card_1", &format!("{after_rb_body}+C"), 3)
        .await
        .unwrap();
    assert_eq!(v4, 4);

    // 7. Stale version-checked delete (v=3) returns 409 Conflict; current delete (v=4) succeeds.
    let stale_del = optimistic_delete_card(&db, "card_1", 3).await.unwrap_err();
    assert!(matches!(stale_del, SlabError::Conflict(_)));
    optimistic_delete_card(&db, "card_1", 4).await.unwrap();

    // 8. Update after concurrent delete returns 404 Not Found via in-tx `SELECT 1` disambiguation.
    let after_del = optimistic_update_card(&db, "card_1", "after_delete", 4)
        .await
        .unwrap_err();
    assert!(matches!(after_del, SlabError::NotFound(_)));
}

/// Live file-backed SQLite WAL split-pool conformance test verifying:
/// 1. `no_dirty_read`: `db.reader()` sees only the committed version while `db.begin()` holds an
///    uncommitted `UPDATE ... SET version = version + 1`.
/// 2. Concurrent retry convergence: 8 parallel Tokio tasks contending on the same row converge
///    to `version == 9` with all 8 edits preserved and zero `SQLITE_BUSY_SNAPSHOT` errors.
#[tokio::test]
async fn real_sqlite_wal_split_pool_isolation_and_concurrent_retry_convergence() {
    const NUM_TASKS: usize = 8;

    let path = std::env::temp_dir().join(format!(
        "slabs_optimistic_lock_{}.db",
        slabs_core::id::new("olock")
    ));
    let url = format!("sqlite://{}", path.display());
    let db = Db::connect(&url).await.unwrap();

    sqlx::query(
        "CREATE TABLE cards (
            id TEXT PRIMARY KEY NOT NULL,
            body TEXT NOT NULL,
            version INTEGER NOT NULL DEFAULT 1
        )",
    )
    .execute(db.writer())
    .await
    .unwrap();

    sqlx::query("INSERT INTO cards (id, body) VALUES (?, ?)")
        .bind("shared")
        .bind("")
        .execute(db.writer())
        .await
        .unwrap();

    // Part 1: WAL snapshot isolation during open `BEGIN IMMEDIATE` transaction (`no_dirty_read`).
    let mut open_tx = db.begin().await.unwrap();
    let staged = sqlx::query(
        "UPDATE cards SET body = ?, version = version + 1 WHERE id = ? AND version = ?",
    )
    .bind("uncommitted")
    .bind("shared")
    .bind(1_i64)
    .execute(&mut *open_tx)
    .await
    .unwrap();
    assert_eq!(staged.rows_affected(), 1);

    // Concurrent WAL reader MUST NOT block and MUST still observe committed version 1.
    let (reader_body, reader_ver): (String, i64) =
        sqlx::query_as("SELECT body, version FROM cards WHERE id = ?")
            .bind("shared")
            .fetch_one(db.reader())
            .await
            .unwrap();
    assert_eq!((reader_body.as_str(), reader_ver), ("", 1));

    // Roll back and confirm version remains 1.
    open_tx.rollback().await.unwrap();
    let (after_rb_body, after_rb_ver): (String, i64) =
        sqlx::query_as("SELECT body, version FROM cards WHERE id = ?")
            .bind("shared")
            .fetch_one(db.reader())
            .await
            .unwrap();
    assert_eq!((after_rb_body.as_str(), after_rb_ver), ("", 1));

    // Part 2: 8 concurrent tasks contend on the same record with optimistic retry loops.
    let mut handles = Vec::with_capacity(NUM_TASKS);
    for task_id in 0..NUM_TASKS {
        let db_clone = db.clone();
        handles.push(tokio::spawn(async move {
            let token = format!("t{task_id}");
            loop {
                let (current_body, current_ver): (String, i64) =
                    sqlx::query_as("SELECT body, version FROM cards WHERE id = ?")
                        .bind("shared")
                        .fetch_one(db_clone.reader())
                        .await
                        .unwrap();

                let next_body = if current_body.is_empty() {
                    token.clone()
                } else {
                    format!("{current_body},{token}")
                };

                match optimistic_update_card(&db_clone, "shared", &next_body, current_ver).await {
                    Ok(_) => break,
                    Err(SlabError::Conflict(_)) => tokio::task::yield_now().await,
                    Err(other) => panic!("unexpected error in retry loop: {other:?}"),
                }
            }
        }));
    }

    for handle in handles {
        handle.await.unwrap();
    }

    let (final_body, final_version): (String, i64) =
        sqlx::query_as("SELECT body, version FROM cards WHERE id = ?")
            .bind("shared")
            .fetch_one(db.reader())
            .await
            .unwrap();

    assert_eq!(final_version, 1 + i64::try_from(NUM_TASKS).unwrap());
    let observed_tokens: BTreeSet<&str> = final_body.split(',').collect();
    assert_eq!(observed_tokens.len(), NUM_TASKS);
    for task_id in 0..NUM_TASKS {
        let token = format!("t{task_id}");
        assert!(
            observed_tokens.contains(token.as_str()),
            "lost update: missing {token} in final body {final_body:?}"
        );
    }

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
}

fn num_cpus_hint() -> usize {
    std::thread::available_parallelism().map_or(2, std::num::NonZeroUsize::get)
}
