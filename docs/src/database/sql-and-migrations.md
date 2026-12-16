# Raw SQL, migrations, and schema

Slabs uses runtime-bound `sqlx::query` and `sqlx::query_as` by default so your crate compiles without a running database. `slabs check` validates every static SQL query and its `?` vs `.bind(...)` count offline against your schema automatically.

## Automatic offline SQL validation

Whenever `migrations/` or `schema.sql` exists, `slabs check` (full, `--changed`, and `--slab`) boots an in-memory SQLite database with the 12 system tables plus your schema, validates every static `SELECT`, `WITH`, `INSERT`, `UPDATE`, `DELETE`, and `REPLACE` statement in `slabs/` and `jobs/` via `Db::validate_sql`, and checks `?` placeholder counts against chained `.bind(...)` calls.

Misspelled tables, unknown columns, bad SQL syntax, and bind-count mismatches fail CI immediately. Opt out for runtime-created tables or custom bind wrappers with a comment on the same or preceding line:

```rust
// slabs:allow-sql: virtual table created at runtime during import
let rows: Vec<(String,)> = sqlx::query_as("SELECT id FROM runtime_import_stage WHERE batch_id = ?")
    .bind(&batch_id)
    .fetch_all(ctx.db.reader())
    .await?;
```

Pair this with `slabs check --strict-explain` to run SQLite `EXPLAIN QUERY PLAN` on read queries and catch unintended full-table `SCAN`s before merge.

## UTC migrations and domain-only `schema.sql`

Generate migrations with UTC timestamps so parallel branches never collide on sequential numbers:

```bash
slabs new migration add_card_labels
# Creates migrations/<YYYYMMDDHHMMSS>_add_card_labels.sql (+1s on collision)
```

`slabs db migrate` applies pending files and refreshes `schema.sql` locally (skip with `--no-dump` or `SLABS_ENV=production`). Run `slabs db dump-schema` standalone to regenerate `schema.sql` deterministically in memory via `Db::dump_schema_sql()`, which strips SQLite FTS5 shadow tables and summarizes `slabs_*` tables in a two-line footer. `slabs check` fails with `[SCHEMA]` if `schema.sql` drifts from `migrations/`. Call `Db::dump_full_schema_sql()` in Rust when you need `slabs_*` DDL too.

## Avoid `REFERENCES` with a non-NULL `DEFAULT` on `ALTER TABLE`

SQLite 3.46 rejects adding a `REFERENCES` column with a non-NULL `DEFAULT` when `PRAGMA foreign_keys = ON` and the table already has rows (`Cannot add a REFERENCES column with non-NULL default value`). Fresh test databases pass because the table is empty, then production crashes on deploy. `slabs check` catches this shape as `sqlite-add-column-fk`.

Add the column with a non-NULL default and no `REFERENCES` (or make it nullable with `REFERENCES` and backfill in the same migration):

```sql
ALTER TABLE monitors ADD COLUMN organization_id TEXT NOT NULL DEFAULT 'org_beacon';
```

## Optional compile-time column checks (`slabs db prepare`)

To verify column and bind types in `rustc` via `sqlx::query!` or `sqlx::query_as!`:

1. Add `"macros"` to your `sqlx` feature list in `Cargo.toml`.
2. Write checked queries against `ctx.db.reader()` or `&mut *tx`.
3. Run `slabs db prepare` (creates an ephemeral migrated SQLite DB, runs `cargo sqlx prepare`, and cleans up) and commit `.sqlx/` to git so `SQLX_OFFLINE=true` works in CI.

## Store timestamps as fixed-width UTC text

SQLite has no native timestamp type. Slabs stores instants in `TEXT` columns as fixed-width UTC RFC 3339 strings with six fractional digits (`2030-01-02T03:04:05.123456Z`). Because every string has the same width and ends in `Z`, `<`, `>`, `ORDER BY`, and indexes match chronological order.

Stamp the current time with `ctx.clock.now_rfc3339()`. Compute offsets on `ctx.clock.now()` (`time::OffsetDateTime`) and format with `format_rfc3339` (`slabs::time` re-exports `time`):

```rust
use slabs::time::Duration;

let cutoff = format_rfc3339(ctx.clock.now() - Duration::days(30));
let stale: Vec<(String,)> = sqlx::query_as("SELECT id FROM cards WHERE updated_at <= ?")
    .bind(&cutoff)
    .fetch_all(ctx.db.reader())
    .await?;
```

Always bind formatted strings when SQL compares the column; SQLx formats `OffsetDateTime` with variable fractional digits (`...05Z` vs `...05.5Z`), which breaks text sorting within the same second. Decoding into `slabs::time::OffsetDateTime` reads fixed-width strings, SQLite `datetime()`, and Unix seconds cleanly.

## Dynamic filters with `QueryBuilder`

Build optional filters or sorts with `slabs::db::QueryBuilder`. Pass only fixed SQL strings to `push` and request values to `push_bind`:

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

Map requested sort columns through a `match` before calling `push`. Only wrap assembled fixed SQL in `sqlx::AssertSqlSafe` with `// slabs:allow-dynamic-sql: <reason>` on the same or preceding line.

## Safe FTS5 search

Never pass raw user input to `MATCH ?` on an FTS5 table; stray quotes, `AND`, `NOT`, or `col:term` cause syntax errors. Escape it with `slabs::db::fts5_query`:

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

`fts5_query` strips quotes and control characters, splits on whitespace, caps at 16 tokens of 64 chars, quotes each as `"token"*`, and joins them with `AND`. Blank input and quote-only input such as `"""` return `None`. Branch on `!user_input.trim().is_empty()` first so a non-empty query that produces `None` returns zero rows instead of falling back to an unfiltered list.

## Multi-database adapter boundary

`slabs-db` puts SQLite internals behind `SqliteAdapter` inside `#[non_exhaustive] DbAdapter` (`Db::adapter()`, `Db::engine()`). Calling `Db::connect` with `postgres://` or `postgresql://` fails closed with `400 Bad Request` until those adapters ship. See [SQLite WAL split pools](sqlite-wal.md).
