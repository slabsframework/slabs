---
name: add-slab
description: End-to-end procedure for creating a new self-contained HTTP Transaction Script in a Slabs application. Use when adding any new endpoint, page, or HTMX fragment handler.
---

# Add a slab

Follow every step in order. Do not create `models/`, `controllers/`, `repositories/`, `services/`, or a central `routes.rs`, and do not edit `src/lib.rs` to wire up the route. See `DOCTRINE.md` for the design rules behind this layout.

## 1. Inspect the schema

Read `schema.sql` in the application directory before writing any SQL. Confirm exact table names, column types, foreign keys, and indexes.

## 2. Create the slab file

Place the file at `slabs/<feature>/<action>.rs` (for example `slabs/cards/create_card.rs`), or generate a starter with:

```bash
slabs new slab <feature> <action> --method <get|post|put|patch|delete> --path <route>
```

Use Axum 0.8 path syntax: `{id}` for parameters and `{*path}` for wildcards. Never use `:id` or `*path`. Keep `<feature>` and `<action>` lowercase snake_case Rust identifiers.

## 3. Implement the Transaction Script

Structure the file from top to bottom:

1. `pub fn slab() -> SlabDef` with `.name("<feature>.<action>")` and `.summary("...")`.
2. Local `Input` and `Output` structs (owned by this file; duplicate small structs instead of extracting shared DTO modules).
3. `async fn handle(...)`:
   - Put authentication and rate-limit guards on line 1 (`ctx.auth.require_session(&jar).await?`, `require_admin`, `require_auth`, `require_write_auth`, and `ctx.rate_limit.check(&key, limit, window_secs)?` on auth or expensive routes).
   - Verify resource ownership or role permissions against `session.user_id` before reading private data or mutating rows.
   - Validate and trim inputs, returning `SlabError::validation(field, message)`, `SlabError::ValidationErrors`, or `SlabError::bad_request(message)`.
   - Never use `.unwrap()` or `.expect()` in request handler code; propagate errors with `?`. `slabs check` fails on `.unwrap()` and `.expect()` outside `#[cfg(test)]` in `slabs/` and `jobs/`.
   - For read-only `SELECT` queries, execute against `ctx.db.reader()`.
   - For any multi-step write or write with side effects, open `let mut tx = ctx.db.begin().await?;` (`BEGIN IMMEDIATE` on the single writer pool).
   - Use parameterized `sqlx::query` / `sqlx::query_as` only. Never build SQL strings with `format!(` or `+`. Escape FTS5 search terms with `slabs::db::fts5_query`.
   - Enqueue background jobs inside the transaction with `ctx.jobs.enqueue_in_tx(&mut tx, ...)` and queue webhooks with `ctx.webhooks.dispatch_in_tx(&mut tx, ...)`. Never rely on `ctx.mail.send(...)` being atomic with `tx`; enqueue a job instead.
   - Commit with `tx.commit().await?;`.
   - For HTML responses, render with `maud!`, `html::document(title, &ctx.assets.stylesheet_urls(), &ctx.assets.behavior_urls(), body)`, and `html::render_markdown(&untrusted_md)` for user-authored Markdown. Avoid `PreEscaped(`; if a trusted static snippet requires it, document why on the same or preceding line with `// slabs:allow-raw-html: <reason>`.

## 4. Add a co-located test

Add `#[cfg(test)] mod tests` at the bottom of the same slab file using `crate::test_app().await`. Assert status codes, database state or JSON/HTML output, and at least one unauthorized or invalid-input case. `slabs check` warns on any slab file missing `#[cfg(test)]`.

## 5. Verify before finishing

Run these commands from the application directory:

```bash
# Only needed if you added new Tailwind CSS classes in slabs/
slabs css

slabs fmt --check || slabs fmt
slabs check --no-docs
```
