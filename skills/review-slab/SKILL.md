---
name: review-slab
description: Audit a Slabs application or pull request for common agent and Rust pitfalls specific to the Slabs architecture. Use before merging or handing off a feature.
---

# Review a slab

Inspect every added or modified file in `slabs/` and `jobs/` against this checklist. Report concrete file paths and line numbers for every defect found.

## Architecture and discovery

- No `models/`, `controllers/`, `repositories/`, `services/`, or central `routes.rs` directories were added.
- `src/lib.rs` was not edited to register routes or jobs.
- Helper files inside `slabs/` or `jobs/` start with `_` (so `slabs-build` skips them) rather than breaking discovery.
- Every route path uses Axum 0.8 `{param}` and `{*wildcard}` syntax, never `:param` or `*wildcard`.

## Database and transactions

- Read-only `SELECT` queries use `ctx.db.reader()`.
- Multi-step writes and domain writes paired with jobs or webhooks use `let mut tx = ctx.db.begin().await?;` (`BEGIN IMMEDIATE`), never `ctx.db.pool()` across multiple statements.
- All SQL uses parameterized binds (`.bind(...)`), with zero `format!` interpolation of user input.
- FTS5 search queries sanitize user input through `slabs::db::fts5_query`.
- `ctx.mail.send(...)` is not called inside a `tx` block with the expectation of rollback; atomic mail delivery enqueues a job via `ctx.jobs.enqueue_in_tx(&mut tx, ...)`.

## Security and HTML

- Protected endpoints call `ctx.auth.require_session`, `require_admin`, `require_auth`, or `require_write_auth` on line 1 of `handle`.
- Auth, magic-link, and expensive endpoints call `ctx.rate_limit.check(...)`.
- User-authored Markdown is rendered with `html::render_markdown(&text)` rather than `PreEscaped` raw HTML (preventing `<script>`, `on*`, and `hx-*`/`x-init` injection).
- Optimistic concurrency or sync writes validate `fingerprint` when stale updates could overwrite data.

## Formatting, lints, and tests

- Every new slab includes a co-located `#[cfg(test)] mod tests` block using `crate::test_app().await`.
- Run `slabs fmt --check` (not only `cargo fmt --check`, which misses `slabs/` and `jobs/`).
- Run `cargo clippy --all-targets -- -D warnings` and `cargo nextest run`.
