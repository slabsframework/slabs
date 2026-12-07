# Raw SQL, migrations, and schema

Slabs endpoints use runtime-bound `sqlx::query` and `sqlx::query_as` calls by default so every file compiles without a running database. `slabs check` validates every static SQL query and its `?` placeholder vs chained `.bind(...)` count offline against your schema automatically. When you also want compile-time Rust type inference on columns, generate offline `.sqlx/` metadata with `slabs db prepare`.

## Automatic offline SQL validation in `slabs check`

Whenever an application has a `migrations/` directory or `schema.sql`, `slabs check` runs an automatic `[sql]` verification stage before Clippy and tests (in both full runs and targeted `--changed` or `--slab` runs):

```bash
slabs check
slabs check --changed
slabs check --slab rooms/create_room
```

The `[sql]` checker boots an ephemeral in-memory SQLite database, loads the 12 framework system tables plus `migrations/` (or `schema.sql`), extracts every static `SELECT`, `WITH`, `INSERT`, `UPDATE`, `DELETE`, and `REPLACE` query from `slabs/` and `jobs/` (outside `#[cfg(test)]`), prepares each statement with `Db::validate_sql` without executing it, and compares the query's `?` placeholder count against its chained `.bind(...)` calls.

- Misspelled tables, missing columns, invalid SQL syntax, mismatched `VALUES` counts, and definite `?` vs `.bind(...)` count mismatches fail CI immediately without requiring `sqlx::query!` macros or `.sqlx/` cache files.
- If a query intentionally references a virtual table created only at runtime or binds parameters through a custom helper, add an explicit opt-out comment on the same line or the line directly above it:

```rust
// slabs:allow-sql: virtual table created at runtime during import
let rows: Vec<(String,)> = sqlx::query_as("SELECT id FROM runtime_import_stage WHERE batch_id = ?")
    .bind(&batch_id)
    .fetch_all(ctx.db.reader())
    .await?;
```

Pair `[sql]` validation with `slabs check --explain` (or `--strict-explain`) to run SQLite `EXPLAIN QUERY PLAN` on static read queries (`SELECT` and `WITH`) and catch unintended full-table `SCAN`s before merge.

## Keep `schema.sql` domain-only with `slabs db dump-schema`

Generate new migrations with UTC timestamps so parallel agents never collide on sequential numbers:

```bash
slabs new migration add_card_labels
# Creates migrations/<YYYYMMDDHHMMSS>_add_card_labels.sql (bumps +1s on collision)
```

`slabs db migrate` automatically refreshes `schema.sql` after applying local migrations (pass `--no-dump` or set `SLABS_ENV=production` to skip). You can also run `slabs db dump-schema` standalone with no database file: when `--database-url` is omitted, it migrates an ephemeral `sqlite::memory:` database from `migrations/` and writes deterministic domain-only DDL via `Db::dump_schema_sql()` (stripping SQLite FTS5 internal shadow tables and summarizing `slabs_*` system tables in a 2-line footer). `slabs check` verifies `schema.sql` against `migrations/` on every run and fails with `[SCHEMA]` if it has drifted. Call `Db::dump_full_schema_sql()` in Rust when you need the full DDL including `slabs_*` system tables.

## Do not add a foreign key and a default in one `ALTER TABLE`

SQLite 3.46, which Slabs embeds, rejects this statement when `PRAGMA foreign_keys = ON` (every Slabs connection) and the table already has rows:

```sql
ALTER TABLE monitors ADD COLUMN organization_id TEXT NOT NULL DEFAULT 'org_beacon'
    REFERENCES organizations(id);
```

The error is `Cannot add a REFERENCES column with non-NULL default value`. An empty table accepts the statement, so a fresh test database and `slabs db dump-schema` both pass, and the failure shows up on the next deploy as a crash loop. `slabs check` reports `sqlite-add-column-fk` for that shape even when the table is empty.

Add the column with a non-NULL default and no `REFERENCES`. Existing rows take the default, and a previous binary that does not yet write the column can still insert:

```sql
ALTER TABLE monitors ADD COLUMN organization_id TEXT NOT NULL DEFAULT 'org_beacon';
```

A nullable column that `REFERENCES` another table, including `DEFAULT NULL`, is also accepted. Backfill it in the same migration. Put the foreign key on `CREATE TABLE` when the table is new.

## Enable compile-time SQL checks with `slabs db prepare`

If you want `rustc` to verify SQL column types and bind types at compile time, opt individual queries into `sqlx::query!` or `sqlx::query_as!`.

### 1. Enable the `macros` feature on `sqlx`

In your app's `Cargo.toml`, add `"macros"` to the `sqlx` feature list:

```toml
sqlx = { version = "0.9", default-features = false, features = [
    "runtime-tokio",
    "tls-rustls",
    "sqlite",
    "migrate",
    "time",
    "json",
    "macros",
] }
```

### 2. Write checked queries in your slab

Use `sqlx::query!` or `sqlx::query_as!` against `ctx.db.reader()` or `&mut *tx`:

```rust
let row = sqlx::query!(
    "SELECT id, title FROM doc_pages WHERE section = ? AND slug = ?",
    section,
    slug,
)
.fetch_optional(ctx.db.reader())
.await?;
```

### 3. Generate offline `.sqlx/` metadata

Run `slabs db prepare`. When `DATABASE_URL` is omitted, `slabs db prepare` creates a temporary SQLite file, runs `Db::init_system_tables()` and your `migrations/` directory, executes `cargo sqlx prepare`, and deletes the temporary file:

```bash
slabs db prepare
```

To target a specific package or an existing SQLite database file:

```bash
slabs --app-dir examples/fizzy db prepare --package fizzy
DATABASE_URL="sqlite://app.db?mode=rwc" slabs db prepare
```

Commit the generated `.sqlx/` directory to git. During CI builds (`SQLX_OFFLINE=true`), `rustc` verifies every `sqlx::query!` call against `.sqlx/` without a database connection.

## Store timestamps as fixed-width UTC text

SQLite has no timestamp type, so Slabs keeps times in `TEXT` columns as UTC RFC 3339 strings with exactly six fractional digits, such as `2030-01-02T03:04:05.123456Z`. Every value has the same width and ends in `Z`, so `<`, `>`, `ORDER BY`, and indexes compare the text in the same order as the instants. Every framework table uses this format, from `slabs_sessions.expires_at` to `slabs_jobs.run_at`.

Stamp the current time with `ctx.clock.now_rfc3339()`. For any other instant, such as a cutoff, do the arithmetic on `ctx.clock.now()`, which returns a `time::OffsetDateTime` in UTC, and format the result with `format_rfc3339` from the prelude. `slabs::time` re-exports the `time` crate, so you need no extra dependency:

```rust
use slabs::time::Duration;

let cutoff = format_rfc3339(ctx.clock.now() - Duration::days(30));
let stale: Vec<(String,)> = sqlx::query_as("SELECT id FROM cards WHERE updated_at <= ?")
    .bind(&cutoff)
    .fetch_all(ctx.db.reader())
    .await?;
```

Bind these strings, not an `OffsetDateTime`, wherever SQL compares the column. sqlx writes an `OffsetDateTime` with only the fractional digits it needs (`...05Z`, `...05.5Z`), and two such values in the same second do not sort correctly against each other or against the fixed-width strings.

To read a column as a value, decode it into `slabs::time::OffsetDateTime`. sqlx reads the fixed-width strings, other RFC 3339 strings, the `YYYY-MM-DD HH:MM:SS` text from SQLite's `datetime()`, and integer Unix seconds. To parse a string you already hold, call `OffsetDateTime::parse(&text, &Rfc3339)` with `slabs::time::format_description::well_known::Rfc3339`.

## Build dynamic queries with `QueryBuilder`

When a filter, sort, or page size depends on the request, build the query with `slabs::db::QueryBuilder` (a re-export of `sqlx::QueryBuilder`). `push` appends fixed SQL fragments from your own source, and `push_bind` appends a `?` placeholder and binds the value:

```rust
use slabs::db::QueryBuilder;

let mut qb = QueryBuilder::<sqlx::Sqlite>::new(
    "SELECT id, title FROM cards WHERE board_id = ",
);
qb.push_bind(&board_id);
if let Some(tag) = &input.tag {
    qb.push(" AND tag = ").push_bind(tag);
}
qb.push(" ORDER BY created_at DESC LIMIT 50");
let rows: Vec<CardRow> = qb.build_query_as().fetch_all(ctx.db.reader()).await?;
```

Never pass request data to `push`. Map a requested sort column to a fixed fragment with a `match` first.

`sqlx::query`, `query_as`, `query_scalar`, and `raw_sql` accept only a `&'static str` literal or a string wrapped in `sqlx::AssertSqlSafe`. The wrapper switches off sqlx's guard against SQL built at runtime, so use it only for SQL your code assembles from fixed fragments, and justify each use on the same line or the line above:

```rust
// slabs:allow-dynamic-sql: the table name comes from the fixed EXPORT_TABLES list
let rows: Vec<(String,)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
    .fetch_all(ctx.db.reader())
    .await?;
```

`slabs check` reports every `AssertSqlSafe(` outside `#[cfg(test)]` that lacks the comment as an `assert-sql-safe` error. The `[sql]` validator cannot see SQL assembled at runtime, so these queries rely on your tests.

## Escape FTS5 search queries safely

On SQLite FTS5 tables, never pass raw user input directly to `MATCH ?`. Characters like unmatched quotes, `AND`, `NOT`, or column prefixes (`title:foo`) cause SQLite syntax errors. Pass input through `slabs::db::fts5_query`:

```rust
if let Some(expr) = slabs::db::fts5_query(user_input) {
    let rows: Vec<SearchRow> = sqlx::query_as(
        "SELECT p.slug, p.title
         FROM doc_pages_fts fts
         JOIN doc_pages p ON p.slug = fts.slug
         WHERE doc_pages_fts MATCH ?
         ORDER BY bm25(doc_pages_fts)
         LIMIT 20",
    )
    .bind(&expr)
    .fetch_all(ctx.db.reader())
    .await?;
}
```

`fts5_query` strips double quotes and ASCII control characters, splits on whitespace, caps tokens at 64 characters (up to 16 tokens), wraps each token as `"token"*`, and joins them with `AND`. Blank input returns `None`.

## Database adapters: SQLite today, PostgreSQL / MySQL / other engines next

Slabs is **SQLite-first**, not SQLite-only. `slabs-db` isolates all SQLite pool management, WAL tuning, migrations, schema dumping, and query validation behind `SqliteAdapter` inside a `#[non_exhaustive]` `DbAdapter` enum on top of SQLx:

```rust
use slabs::db::{Db, DbAdapter, DbEngine};

let db = Db::connect("sqlite://app.db?mode=rwc").await?;
assert_eq!(db.engine(), DbEngine::Sqlite);
assert!(matches!(db.adapter(), DbAdapter::Sqlite(_)));
```

Why this seam matters:

- **Zero-ops SQLite out of the box:** Single-node web apps ship with split WAL pools, `BEGIN IMMEDIATE` write transactions, off-path background WAL checkpointing, embedded `sqlx::migrate!`, and Litestream replication.
- **Clean path for PostgreSQL, MySQL, and other SQL adapters:** Because `Db` delegates engine behavior through `#[non_exhaustive] DbAdapter` and `sqlx` already supports PostgreSQL and MySQL, future adapters (`PostgresAdapter`, `MysqlAdapter`, or custom SQL engines) can plug into `Db` without rewriting `AppCtx`, `SlabsApp`, or slab architecture.
- **Fail-closed engine detection:** `Db::connect` checks `DbEngine::detect(database_url)` first and returns `SlabError::BadRequest` (`400 Bad Request`) when given a `postgres://` or `postgresql://` URL, preventing SQLite from creating a stray local file named `postgres:`.
- **Stable inspection API:** `Db::adapter()` exposes the active `DbAdapter` variant (`DbAdapter::Sqlite(SqliteAdapter)`), and `Db::engine()` returns `DbEngine::Sqlite`. Because `DbAdapter` is `#[non_exhaustive]`, downstream `match` expressions stay forward-compatible as new adapters arrive.
