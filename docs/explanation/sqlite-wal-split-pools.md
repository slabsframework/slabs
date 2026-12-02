# SQLite WAL split pools and `BEGIN IMMEDIATE`

SQLite runs inside the same process as your Axum server, eliminating network hops for every query. Out of the box, however, default SQLite settings cause `SQLITE_BUSY` and `SQLITE_BUSY_SNAPSHOT` errors under concurrent web traffic. `slabs-db` avoids both failure modes with split connection pools, tuned pragmas, and `BEGIN IMMEDIATE` write transactions.

## Why single-pool SQLite fails under web concurrency

SQLite allows many concurrent readers alongside one active writer in Write-Ahead Logging (WAL) mode. When an application puts both reads and writes onto one general-purpose `SqlitePool` and opens default `DEFERRED` transactions (`BEGIN`), two problems happen under load:

1. **Write-upgrade deadlocks (`SQLITE_BUSY_SNAPSHOT`).** Connection A starts `BEGIN` (deferred), runs a `SELECT`, and holds a read snapshot. Connection B writes and commits. When Connection A later runs an `INSERT` or `UPDATE` inside the same transaction, SQLite cannot upgrade its stale read snapshot to a write lock and fails immediately with `SQLITE_BUSY_SNAPSHOT`, even if `busy_timeout` is set to 10 seconds.
2. **Writer starvation and lock contention.** Multiple connections competing for the write lock inside SQLite trigger retry loops and busy waits instead of queueing cleanly in Tokio.

## How `slabs_db::Db` solves it

For every file-backed SQLite database, `Db::connect` creates two distinct `SqlitePool` instances:

- **Read pool (`ctx.db.reader()`):** up to 16 connections opened with `read_only(true)` and a 5-second `busy_timeout`. Concurrent HTTP requests execute `SELECT` queries in parallel without blocking writers or each other.
- **Writer pool (`ctx.db.writer()`, aliased as `ctx.db.pool()`):** a single connection (`max_connections(1)`) with a 10-second `busy_timeout`. Tokio queues concurrent writers in memory on the pool semaphore rather than letting multiple SQLite connections collide on the file lock.

When you call `ctx.db.begin().await?`, `slabs-db` runs `BEGIN IMMEDIATE` on the single writer connection (`begin_with("BEGIN IMMEDIATE")`). SQLite acquires the write lock up front before any read runs inside the transaction, so a write-upgrade deadlock cannot occur.

## Pragmas applied automatically

`Db::connect` configures these SQLite pragmas on startup:

| Pragma | Value | Effect |
| --- | --- | --- |
| `journal_mode` | `WAL` (file-backed only) | Readers do not block writers, and writers do not block readers. |
| `synchronous` | `NORMAL` | Safe durability in WAL mode without an `fsync` on every transaction commit. |
| `foreign_keys` | `ON` | Enforces `REFERENCES` and `ON DELETE CASCADE` constraints on every connection. |
| `cache_size` | `-64000` | Allocates roughly 64 MiB of page cache per connection. |
| `temp_store` | `MEMORY` | Keeps temporary B-trees and sort buffers in RAM. |
| `mmap_size` | `268435456` (file-backed only) | Memory-maps up to 256 MiB of the database file for fast read access. |
| `busy_timeout` | `10s` writer, `5s` reader | Waits cleanly during brief checkpoints or external CLI migrations. |

## In-memory databases during parallel tests

SQLite isolates `:memory:` databases per connection: opening a second connection creates a separate empty database. When `database_url` is `"sqlite::memory:"` or contains `"mode=memory"`, `Db::connect` detects that and clones the single writer pool for `reader()`. Your slabs still call `ctx.db.reader()` and `ctx.db.begin()` identically in production and in `cargo nextest run`.

## Choosing between SQLite and PostgreSQL

SQLite with split WAL pools handles single-node web applications with thousands of reads per second and zero external database operations. Move to `slabs_db::PgDb` (`DATABASE_URL=postgres://...`) when you need multi-node horizontal write scaling, managed cloud database backups, or PostgreSQL-specific extensions.
