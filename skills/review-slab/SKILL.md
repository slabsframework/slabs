---
name: review-slab
description: Audit a Slabs application or pull request for common agent and Rust pitfalls specific to the Slabs architecture. Use before merging or handing off a feature.
---

# Review a slab

Inspect every added or modified file in `slabs/` and `jobs/` against this checklist and `DOCTRINE.md`. Report concrete `file:line` references for every defect found.

## Architecture and discovery

- No `models/`, `controllers/`, `repositories/`, `services/`, or central `routes.rs` directories were added.
- `src/lib.rs` was not edited to register routes or jobs, and `test_app()` is gated behind `#[cfg(test)]`.
- Helper files inside `slabs/` or `jobs/` start with `_` (so `slabs-build` skips them) rather than breaking discovery.
- Every route path uses Axum 0.8 `{param}` and `{*wildcard}` syntax, never `:param` or `*wildcard`.

## Database and transactions

- Read-only `SELECT` queries use `ctx.db.reader()`.
- Multi-step writes and domain writes paired with jobs or webhooks use `let mut tx = ctx.db.begin().await?;` (`BEGIN IMMEDIATE`), never `ctx.db.pool()` across multiple statements.
- All SQL uses parameterized binds (`.bind(...)`), with zero `format!(` or `+` concatenation inside `sqlx::query(`, `sqlx::query_as(`, or `sqlx::raw_sql(`.
- FTS5 search queries sanitize user input through `slabs::db::fts5_query`.
- `ctx.mail.send(...)` is not called inside a `tx` block with the expectation of rollback; atomic mail delivery enqueues a job via `ctx.jobs.enqueue_in_tx(&mut tx, ...)`.
- Static read queries avoid unindexed full-table scans (`slabs check --explain` or `--strict-explain`), and any intentional table scan carries `// slabs:allow-scan: <reason>` on the same or preceding line.
- `schema.sql` matches the latest SQL in `migrations/`.

## Security and HTML

- Protected endpoints call `ctx.auth.require_session`, `require_admin`, `require_auth`, or `require_write_auth` on line 1 of `handle`, and verify resource ownership against `session.user_id`.
- Auth, magic-link, and expensive endpoints call `ctx.rate_limit.check(...)`.
- State-changing HTML form endpoints rely on Slabs Fetch Metadata CSRF checks and do not disable origin protections.
- User-authored Markdown is rendered with `html::render_markdown(&text)` rather than `PreEscaped(`. Any legitimate `PreEscaped(` outside `#[cfg(test)]` has a justifying `// slabs:allow-raw-html: <reason>` comment on the same or preceding line.
- Blob download slabs set safe `Content-Disposition` headers for untrusted uploads and do not serve user HTML or SVG inline under the app origin.
- No hardcoded secrets (`sk_live_`, `re_` API keys, PEM `-----BEGIN ` headers, or `dev-only-change-me-in-production`) exist anywhere in source or config files.
- `Cargo.toml` enforces `unsafe_code = "forbid"`, and no `unsafe {`, `unsafe fn`, or `#![allow(unsafe_code)]` appears in the codebase.
- Shared form edits that risk overwriting concurrent updates use an opt-in Optimistic Offline Lock (`version INTEGER NOT NULL DEFAULT 1`, `WHERE id = ? AND version = ?`, returning `SlabError::conflict(...)` `409 Conflict` when `rows_affected() == 0`) or a `fingerprint` check. Skip optimistic locks on append-only rows, hot counters, and CRDT collaborative documents.

## Reliability, formatting, and tests

- No `.unwrap()` or `.expect(` calls appear outside `#[cfg(test)]` in `slabs/` or `jobs/`.
- Every new slab includes a co-located `#[cfg(test)] mod tests` block using `crate::test_app().await`.
- Run `slabs manifest --diff HEAD` (or `--diff origin/main`) to review added, removed, and changed routes, tables, and jobs and confirm zero `[SECURITY]` auth guard downgrades.
- Run `slabs fmt --check` (instead of `cargo fmt --check` alone, which skips `slabs/` and `jobs/`).
- Run `slabs doctor` and `slabs check --no-docs --strict-explain` (includes `[security]` static scan, SQLite `EXPLAIN QUERY PLAN` gate, Clippy `-D warnings`, and parallel tests).
