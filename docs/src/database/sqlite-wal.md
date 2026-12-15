# SQLite WAL split pools and `BEGIN IMMEDIATE`

SQLite runs in-process with zero network latency, but default SQLite settings trigger `SQLITE_BUSY` and `SQLITE_BUSY_SNAPSHOT` under concurrent web traffic. `slabs-db` prevents both with split pools, tuned pragmas, off-path WAL checkpointing, and `BEGIN IMMEDIATE` transactions.

## Why single-pool SQLite fails under load

When reads and writes share one `SqlitePool` with default `DEFERRED` transactions (`BEGIN`), two bugs appear:

1. Connection A starts `BEGIN`, runs a `SELECT`, and holds a read snapshot. Connection B commits a write. When Connection A tries to `INSERT` or `UPDATE`, SQLite cannot upgrade the stale snapshot and fails immediately with `SQLITE_BUSY_SNAPSHOT`, ignoring `busy_timeout`.
2. Multiple connections fighting for SQLite's file write lock spin on busy retries instead of queueing cleanly in Tokio.

## How `slabs_db::Db` solves it

For file-backed databases, `SqliteAdapter::connect` opens three connections/pools:

- **`ctx.db.reader()`.** Up to 16 `read_only(true)` connections with a 5-second `busy_timeout`. Concurrent HTTP `SELECT` queries run in parallel without blocking writers.
- **`ctx.db.writer()` (alias `pool()`).** One writer connection with a 10-second `busy_timeout` and `PRAGMA wal_autocheckpoint = 0`. Tokio queues concurrent writers in memory on the pool semaphore, and HTTP writes never stall on inline checkpoints.
- **Background WAL checkpointer.** `SlabsApp::serve` spawns a 1-connection checkpointer every 2 seconds. It runs `PASSIVE` above 4 MiB, `RESTART` above 40 MiB, and `TRUNCATE` on graceful shutdown (`checkpoint_and_close()`).

Calling `ctx.db.begin().await?` executes `BEGIN IMMEDIATE` on the writer connection so SQLite acquires the write lock up front. That prevents `SQLITE_BUSY_SNAPSHOT` deadlocks.

## Pragmas applied at startup

| Pragma | Value | Effect |
| --- | --- | --- |
| `journal_mode` | `WAL` (file-backed) | Readers and writers do not block each other. |
| `synchronous` | `NORMAL` | Safe WAL durability without `fsync` on every commit. |
| `foreign_keys` | `ON` | Enforces `REFERENCES` and `ON DELETE CASCADE`. |
| `cache_size` | `-64000` | ~64 MiB page cache per connection. |
| `temp_store` | `MEMORY` | Keeps temporary B-trees and sorts in RAM. |
| `trusted_schema` | `OFF` | Blocks untrusted SQL functions or triggers inside views. |
| `secure_delete` | `ON` | Zeroes freed pages on delete. |
| `mmap_size` | `268435456` (file-backed) | Memory-maps up to 256 MiB for fast reads. |
| `wal_autocheckpoint` | `0` (file-backed writer) | Moves checkpoints off the HTTP write path. |
| `busy_timeout` | `10s` writer, `5s` reader | Waits cleanly during checkpoints or CLI migrations. |

## In-memory tests and future SQL adapters

For `sqlite::memory:` (or `mode=memory`), `SqliteAdapter::connect` clones the single writer pool for `reader()` so `crate::test_app().await` sees one database across all calls without changing slab code.

All SQLite internals sit behind `#[non_exhaustive] DbAdapter` (`Db::adapter()`, `Db::engine()`) on top of SQLx so future PostgreSQL and MySQL adapters can plug in without changing application slabs. Passing a `postgres://` URL today fails closed with `400 Bad Request` instead of creating a stray local file.
