# SQLite WAL split pools and `BEGIN IMMEDIATE`

SQLite runs inside the same process as your Axum server, so queries pay zero network latency. Out of the box, however, default SQLite settings trigger `SQLITE_BUSY` and `SQLITE_BUSY_SNAPSHOT` errors under concurrent web traffic. `slabs-db` avoids both failure modes with split connection pools, tuned pragmas, and `BEGIN IMMEDIATE` write transactions.

## Why single-pool SQLite fails under web concurrency

SQLite allows many concurrent readers alongside one active writer in Write-Ahead Logging (WAL) mode. When an application puts both reads and writes onto one general-purpose `SqlitePool` and opens default `DEFERRED` transactions (`BEGIN`), two bugs appear under load:

1. Connection A starts a deferred `BEGIN`, runs a `SELECT`, and holds a read snapshot. Connection B writes and commits. When Connection A later runs an `INSERT` or `UPDATE` inside the same transaction, SQLite cannot upgrade its stale read snapshot to a write lock and fails immediately with `SQLITE_BUSY_SNAPSHOT`, even with a 10-second `busy_timeout`.
2. Multiple connections competing for the write lock inside SQLite trigger retry loops and busy waits instead of queueing cleanly in Tokio.

## How `slabs_db::Db` and `SqliteAdapter` solve it

`Db` wraps an explicit `#[non_exhaustive]` `DbAdapter` enum (`DbAdapter::Sqlite(SqliteAdapter)`). For every file-backed SQLite database, `SqliteAdapter::connect` opens split pools plus an off-path WAL checkpointer connection:

- `ctx.db.reader()` holds up to 16 connections opened with `read_only(true)` and a 5-second `busy_timeout`. Concurrent HTTP requests execute `SELECT` queries in parallel without blocking writers or each other.
- `ctx.db.writer()` (aliased as `ctx.db.pool()`) holds a single connection (`max_connections(1)`) with a 10-second `busy_timeout` and `PRAGMA wal_autocheckpoint = 0`. Tokio queues concurrent writers in memory on the pool semaphore instead of letting multiple SQLite connections collide on the file lock, and HTTP write transactions never stall on inline checkpoints.
- `SlabsApp::serve` automatically spawns a dedicated background WAL checkpointer (`ctx.db.spawn_wal_checkpointer_with_shutdown(&shutdown_rx)`) on its own 1-connection pool. Every 2 seconds, it inspects the `-wal` file size and runs `PRAGMA wal_checkpoint(PASSIVE)` above 4 MiB or `PRAGMA wal_checkpoint(RESTART)` above 40 MiB, plus a final `TRUNCATE` checkpoint during graceful shutdown (`checkpoint_and_close()`).

When you call `ctx.db.begin().await?`, `slabs-db` runs `BEGIN IMMEDIATE` on the single writer connection (`begin_with("BEGIN IMMEDIATE")`). SQLite acquires the write lock up front before any read runs inside the transaction, so a write-upgrade deadlock cannot happen.

## Pragmas applied automatically

`Db::connect` sets these SQLite pragmas on startup:

| Pragma | Value | Effect |
| --- | --- | --- |
| `journal_mode` | `WAL` (file-backed only) | Readers do not block writers, and writers do not block readers. |
| `synchronous` | `NORMAL` | Safe durability in WAL mode without an `fsync` on every transaction commit. |
| `foreign_keys` | `ON` | Enforces `REFERENCES` and `ON DELETE CASCADE` constraints on every connection. |
| `cache_size` | `-64000` | Allocates roughly 64 MiB of page cache per connection. |
| `temp_store` | `MEMORY` | Keeps temporary B-trees and sort buffers in RAM. |
| `trusted_schema` | `OFF` | Blocks untrusted SQL functions or triggers from running inside views or schemas. |
| `secure_delete` | `ON` | Overwrites deleted row content with zeros so freed pages do not retain old data. |
| `mmap_size` | `268435456` (file-backed only) | Memory-maps up to 256 MiB of the database file for fast read access. |
| `wal_autocheckpoint` | `0` (file-backed writer only) | Disables inline write-path checkpoints so the background checkpointer runs `PASSIVE` / `RESTART` checkpoints off the HTTP request path. |
| `busy_timeout` | `10s` writer, `5s` reader | Waits cleanly during brief checkpoints or external CLI migrations. |

## In-memory databases during parallel tests

SQLite isolates `:memory:` databases per connection, so opening a second connection creates a separate empty database. When `database_url` is `"sqlite::memory:"` or contains `"mode=memory"`, `SqliteAdapter::connect` clones the single writer pool for `reader()`. Your slabs still call `ctx.db.reader()` and `ctx.db.begin()` identically in production and in `cargo nextest run`.

## SQLite-first architecture and the multi-database `DbAdapter` seam

SQLite with split WAL pools and off-path background checkpointing handles single-node web applications with thousands of reads per second and zero external database operations, while Litestream replicates WAL frames continuously to S3-compatible storage.

At the same time, Slabs is designed so teams are never locked out of networked SQL databases as requirements grow. `slabs-db` isolates all SQLite pool management, WAL tuning, migrations, and query validation behind `SqliteAdapter` inside `#[non_exhaustive] DbAdapter` (`Db::adapter()`, `Db::engine()`), keeping SQLx as the shared async foundation. Calling `Db::connect` with a `postgres://` or `postgresql://` URL fails closed immediately with `400 Bad Request` so SQLite never creates a stray file named `postgres:`. Future adapters for PostgreSQL, MySQL, and other SQL engines will plug into `DbAdapter` without breaking application code.
