# Use Slabs Agent Skills with `AGENTS.md` and `CLAUDE.md`

Use this guide to pair Slabs' always-on rules in `AGENTS.md` and `CLAUDE.md` with its three procedural Agent Skills in `skills/`.

## Why static rules live in `AGENTS.md` and `CLAUDE.md`

Coding agents load `AGENTS.md` (and Claude Code loads `CLAUDE.md`) on every session. Keep static repository invariants in `AGENTS.md` and point `CLAUDE.md` at it with a single line:

```markdown
@AGENTS.md
```

This layout keeps one source of truth across tools without duplicating instructions. Reserve `AGENTS.md` for short rules that apply to every edit:

- One endpoint per file under `slabs/<feature>/<action>.rs` and one background job per file under `jobs/<name>.rs`.
- No `models/`, `controllers/`, `repositories/`, `services/`, or central `routes.rs`.
- Pool selection (`ctx.db.reader()` for reads, `ctx.db.begin().await?` for multi-step writes) and parameterized SQL.
- Explicit line-1 auth and rate-limit guards, safe Markdown rendering (`html::render_markdown`), and lint commands.

Multi-step procedures do not belong in `AGENTS.md`. Putting long checklists into the root instruction file inflates every session's prompt even when the agent is doing unrelated work. Move repeatable workflows into focused `SKILL.md` files that agents load on demand.

## The three Slabs Agent Skills

The [Slabs repository](https://github.com/sogamoso/slabs) ships three focused Agent Skills under `skills/`:

| Skill file | When to use it | What it enforces |
| --- | --- | --- |
| `skills/add-slab/SKILL.md` | Adding any new HTTP endpoint, HTML page, or HTMX fragment handler. | Inspect `schema.sql`, create `slabs/<feature>/<action>.rs` with Axum 0.8 `{param}` syntax, put auth and rate-limit guards on line 1, use `ctx.db.reader()` or `BEGIN IMMEDIATE` transactions, enqueue jobs/webhooks inside `tx`, render user Markdown with `html::render_markdown`, write a co-located `#[cfg(test)] mod tests`, and run `slabs css`, `slabs fmt`, `cargo clippy`, and `cargo nextest run`. |
| `skills/add-migration/SKILL.md` | Adding or changing SQLite or PostgreSQL tables, columns, indexes, or FTS5 virtual tables. | Create a new numbered `migrations/<NNNN>_<description>.sql` without editing applied migrations, avoid colliding with the eleven `slabs_*` system tables, run `slabs db migrate` and `slabs db dump-schema` to refresh `schema.sql`, update `.sqlx/` with `slabs db prepare` when using compile-time macros, and run `cargo nextest run`. |
| `skills/review-slab/SKILL.md` | Auditing a pull request or completed feature before merging or handing off. | Check for stray MVC directories or `src/lib.rs` route edits, leading `_` prefixes on helper files, Axum 0.8 syntax, `ctx.db.reader()` vs `BEGIN IMMEDIATE`, parameterized binds, `fts5_query` escaping, atomic job enqueueing instead of in-tx `ctx.mail.send`, line-1 auth and rate limits, `html::render_markdown`, `fingerprint` checks on optimistic updates, co-located tests, and `slabs fmt --check`. |

## Copy or reference skills in your own Slabs app

1. Keep `AGENTS.md` at your application root with your project's commands, schema notes, and architecture rules.
2. Add `CLAUDE.md` at your application root containing `@AGENTS.md`.
3. Copy `skills/add-slab/`, `skills/add-migration/`, and `skills/review-slab/` from `sogamoso/slabs` into your app's `skills/` directory (or link them into your agent's global skills folder) so every agent working on the repo runs the same build, migration, and review steps.

## Keep skills focused as your app grows

Add a new skill only for a repeatable, multi-step procedure with clear verification commands (for example, adding a webhook event or deploying a release). Keep each `SKILL.md` short, concrete, and scoped to one job. Put one-line constraints that always apply back into `AGENTS.md`.
