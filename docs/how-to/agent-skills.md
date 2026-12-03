# Use Slabs agent skills in your workflow

Pair always-on repository rules in `AGENTS.md` and `CLAUDE.md` with the five procedural skills in `skills/`. Every new project created by `slabs new app` bundles all five skills under `.claude/skills/`.

## Why static rules live in `AGENTS.md` and `CLAUDE.md`

Coding agents load `AGENTS.md` (and Claude Code loads `CLAUDE.md`) at the start of every session. Keep short repository invariants in `AGENTS.md` and point `CLAUDE.md` at it with one line:

```markdown
@AGENTS.md
```

This keeps one source of truth across coding tools with no duplicated instructions. Reserve `AGENTS.md` for rules that apply to every edit:

- One endpoint per file under `slabs/<feature>/<action>.rs` and one background job per file under `jobs/<name>.rs` (exporting optional `pub fn schedule() -> ScheduleDef` for automatic discovery via `collect_schedules()`).
- No `models/`, `controllers/`, `repositories/`, `services/`, or central `routes.rs`. Duplicate small read queries and DTOs freely, but never duplicate security invariants, rate limits, or multi-step write state machines across sibling API and HTML slabs (use content negotiation in one slab or `slabs/<feature>/_helpers.rs`).
- Pool selection (`ctx.db.reader()` for reads, `ctx.db.begin().await?` for multi-step writes), clean domain-only `schema.sql`, UTC-timestamped migrations (`slabs new migration <name>`), and parameterized SQL.
- Explicit line-1 auth, ownership scoping, and rate-limit guards, safe Markdown rendering (`html::render_markdown`), gitignored `assets/styles/app.css`, and verification commands (`slabs doctor`, `slabs check`).

Multi-step procedures do not belong in `AGENTS.md`. Putting long checklists into the root file inflates every session prompt even when an agent is doing unrelated work. Move repeatable workflows into focused `SKILL.md` files that agents load on demand.

## The five Slabs agent skills

The [Slabs repository](https://github.com/sogamoso/slabs) ships five skills under `skills/`, and `slabs new app` copies all five into `.claude/skills/`:

| Skill file | When to use it | What it enforces |
| --- | --- | --- |
| `skills/add-slab/SKILL.md` | Adding a new HTTP endpoint, HTML page, or HTMX fragment handler. | Inspect `schema.sql`, create `slabs/<feature>/<action>.rs` with Axum 0.8 `{param}` syntax, put auth, ownership scoping, and rate-limit guards on line 1, use `ctx.db.reader()` or `BEGIN IMMEDIATE` transactions, enqueue jobs and webhooks inside `tx`, render user Markdown with `html::render_markdown`, write co-located tests, keep `assets/styles/app.css` gitignored, and run `slabs check --changed` or `slabs check`. |
| `skills/add-migration/SKILL.md` | Adding or changing SQLite tables, columns, indexes, or FTS5 tables. | Create a UTC-timestamped `migrations/<YYYYMMDDHHMMSS>_<slug>.sql` with `slabs new migration <description>` without editing applied migrations, follow expand-and-contract safety, avoid colliding with the twelve `slabs_*` system tables, run `slabs db migrate` and `slabs db dump-schema` to refresh domain-only `schema.sql`, update `.sqlx/` with `slabs db prepare` when using macros, and run `slabs check`. |
| `skills/review-slab/SKILL.md` | Auditing a pull request or completed feature before merging. | Check for stray MVC folders or `src/lib.rs` route/schedule edits, leading `_` prefixes on helper files, duplicated security invariants or multi-step write state machines across sibling API and HTML slabs (prefer one slab or `_helpers.rs`), Axum 0.8 syntax, `ctx.db.reader()` vs `BEGIN IMMEDIATE`, parameterized binds, `fts5_query` escaping, atomic job enqueues instead of in-tx `ctx.mail.send`, line-1 auth, `possible-idor` ownership scoping, rate limits, `html::render_markdown`, `BlobMeta::into_safe_response` or `into_safe_stream_response`, `json_script`, `fingerprint` checks on optimistic updates, co-located tests, and `slabs check`. |
| `skills/deploy-app/SKILL.md` | Shipping a release or rolling back a production deploy on Kamal 2, Fly.io, or a Linux VPS. | Run `slabs doctor` and `slabs check --no-docs`, generate single-writer SQLite configs with `slabs deploy init --target kamal\|fly\|vps`, verify `SLABS_ENV=production` and a 32-byte `SLABS_SECRET_KEY`, confirm expand-and-contract migrations, take a pre-deploy SQLite or Litestream backup, tag Docker images with an immutable git SHA (the `Dockerfile` compiles minified Tailwind CSS `v4.1.4` automatically), respect SQLite single-writer rollout limits and `PRAGMA wal_checkpoint(TRUNCATE)` drain, check `/health/ready` and `/_slabs/metrics`, and keep rollback commands ready. |
| `skills/fix-incident/SKILL.md` | Triaging and fixing active (`open` or `reopened`) runtime errors, slow routes, slow jobs, or user bug reports from `slabs_incidents`. | Pull `slabs incidents list --json` and `slabs incidents perf --json`, inspect `slabs incidents show <id>` (including its `repro_test` skeleton and `recent_occurrences_json`), read only the reported `source_file` and `schema.sql`, write a failing co-located test (using `Db::explain_query_plan` for slow queries), fix the bug, run `slabs check`, and resolve with `slabs incidents resolve <id> --sha <sha>`. See [Track incidents, bug reports, and performance](incidents-and-performance.md). |

## Use skills in an existing Slabs app

1. Keep `AGENTS.md` at your application root with your commands, schema notes, and architecture rules.
2. Add `CLAUDE.md` at your application root containing `@AGENTS.md`.
3. Copy `skills/add-slab/`, `skills/add-migration/`, `skills/review-slab/`, `skills/deploy-app/`, and `skills/fix-incident/` from `sogamoso/slabs` into `.claude/skills/` (or link them into your agent's global skills folder) so every agent follows the same build, migration, review, deployment, and incident-triage procedures.

## Keep skills focused as your app grows

Add a new skill only for a repeatable, multi-step procedure with clear verification commands (such as adding a billing webhook or rotating keys). Keep each `SKILL.md` short, concrete, and scoped to one task. Move one-line rules that apply to every edit back into `AGENTS.md`.
