# Verify raw SQL at compile time and connect PostgreSQL

By default, Slabs slabs use runtime-bound `sqlx::query` and `sqlx::query_as` calls so every slab compiles immediately without a running database. When you want compile-time SQL type and column verification, generate offline `.sqlx/` metadata with `slabs db prepare`. When you need a networked PostgreSQL database alongside or instead of SQLite, connect with `slabs_db::PgDb`.

## Enable compile-time SQL checks with `slabs db prepare`

### 1. Enable the `macros` feature on `sqlx`

In your app's `Cargo.toml`, add `"macros"` to the `sqlx` feature list:

```toml
sqlx = { version = "0.8", default-features = false, features = [
    "runtime-tokio",
    "tls-rustls",
    "sqlite",
    "migrate",
    "chrono",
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

Run `slabs db prepare`. When `DATABASE_URL` is omitted, `slabs db prepare` creates a temporary SQLite file, runs `Db::init_system_tables()` and your `migrations/` directory, runs `cargo sqlx prepare`, and cleans up the temporary file:

```bash
slabs db prepare
```

To target a specific package or live database:

```bash
slabs --app-dir examples/fizzy db prepare --package fizzy
DATABASE_URL="postgres://user:pass@localhost:5432/app" slabs db prepare
```

Commit the generated `.sqlx/` directory to git. During CI builds (`SQLX_OFFLINE=true`), `rustc` verifies every `sqlx::query!` call against `.sqlx/` with no database connection required.

## Migrate and dump a PostgreSQL database

`slabs-cli` detects the engine automatically via `DbEngine::detect(database_url)`. URLs starting with `postgres://` or `postgresql://` route to `PgDb`:

```bash
DATABASE_URL="postgres://user:pass@localhost:5432/mydb" slabs db migrate
DATABASE_URL="postgres://user:pass@localhost:5432/mydb" slabs db dump-schema
```

`PgDb::migrate` applies `POSTGRES_SYSTEM_SCHEMA_SQL` (creating all eleven `slabs_*` system tables with `TIMESTAMPTZ`, `JSONB`, `BIGINT`, and `BOOLEAN` columns) before running your SQL files in `migrations/`. `PgDb::dump_schema_sql` exports all `public` tables and indexes from `information_schema.columns` and `pg_indexes`, skipping internal `_sqlx_%` tables.

## Connect `PgDb` in Rust

`AppCtx.db` is SQLite (`slabs_db::Db`). To query a standalone PostgreSQL database from Rust code, use `slabs::db::PgDb`:

```rust
use slabs::db::PgDb;
use slabs::SlabResult;

async fn load_accounts(database_url: &str) -> SlabResult<Vec<(String, String)>> {
    let pg = PgDb::connect(database_url).await?;
    pg.init_system_tables().await?;

    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, email FROM accounts ORDER BY created_at DESC LIMIT 50",
    )
    .fetch_all(pg.pool())
    .await?;

    Ok(rows)
}
```

`PgDb::connect` configures a `PgPool` with up to 20 connections and a 5-second acquire timeout. Open transactions with `let mut tx = pg.begin().await?;` and check connectivity with `pg.ping().await?`.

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

`fts5_query` strips double quotes, splits on whitespace, wraps each token as `"token"*`, and joins them with `AND`. Blank input returns `None`.
