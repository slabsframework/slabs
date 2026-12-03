---
name: add-migration
description: Procedure for adding or updating SQLite or PostgreSQL database schema migrations in a Slabs application and keeping schema.sql and offline SQLx metadata in sync.
---

# Add a database migration

Follow every step in order so `migrations/`, `schema.sql`, and any `.sqlx/` cache stay consistent and rollbacks remain safe. See `DOCTRINE.md` for why raw SQL and `schema.sql` are the source of truth.

## 1. Check existing migrations

List `migrations/` and read `schema.sql` to see the next sequential number and existing naming conventions. Do not modify an already-applied migration file; create a new numbered file.

## 2. Design for expand-and-contract rollbacks

Production deployments may need to roll back to the previous container image in seconds. Avoid breaking the previous binary on the first deploy:

- **Expand first:** add new nullable columns, columns with `DEFAULT` values, new tables, and new indexes. Ship code that reads and writes both shapes if renaming or replacing a column.
- **Contract later:** drop obsolete columns, tables, or tight `NOT NULL` constraints in a follow-up migration after the new binary is stable in production.

## 3. Write the migration SQL

Create `migrations/<NNNN>_<description>.sql` (for example `migrations/0002_add_card_labels.sql`).

- Use explicit `NOT NULL`, `PRIMARY KEY`, `FOREIGN KEY (...) REFERENCES ... ON DELETE CASCADE`, and indexes for common `WHERE` and `ORDER BY` columns.
- Avoid colliding with the 11 framework system tables (`slabs_sessions`, `slabs_magic_links`, `slabs_access_tokens`, `slabs_jobs`, `slabs_mail_outbox`, `slabs_blobs`, `slabs_cache`, `slabs_webhooks`, `slabs_webhook_deliveries`, `slabs_idempotency_keys`, `slabs_audit_log`).
- For full-text search tables, use SQLite `CREATE VIRTUAL TABLE ... USING fts5(...)` and document the exact columns so slabs update the index inside the same `BEGIN IMMEDIATE` transaction.

## 4. Apply and dump `schema.sql`

Apply migrations against a local or temporary SQLite database and regenerate `schema.sql` so future agents have single-file schema truth:

```bash
slabs db migrate --database-url sqlite://dev.db?mode=rwc
slabs db dump-schema --database-url sqlite://dev.db?mode=rwc
```

## 5. Refresh compile-time SQLx cache (if used)

If the app uses `sqlx::query!` or `sqlx::query_as!` macros, regenerate `.sqlx/`:

```bash
slabs db prepare
```

## 6. Run the full verification suite

Every test boots a fresh in-memory database and runs `MIGRATOR` from scratch:

```bash
slabs check --no-docs
```
