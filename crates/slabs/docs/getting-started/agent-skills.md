# Use Slabs agent skills in your workflow

Pair always-on repository rules in `AGENTS.md` and `CLAUDE.md` with the eight procedural skills in `skills/`. Every new project created by `slabs new app` writes canonical copies of all eight skills to `.agents/skills/` and symlinks `.claude/skills -> ../.agents/skills` (with a copy fallback on Windows) so Claude Code, Codex, Antigravity, Pi, Cursor, and Copilot discover the exact same skill files with zero duplication.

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

## The eight Slabs agent skills

The [Slabs repository](https://github.com/slabsframework/slabs) ships eight skills under `skills/` following the open Agent Skills specification (`SKILL.md` with YAML frontmatter). A workspace unit test asserts that the copies bundled by `slabs new app` match `skills/*/SKILL.md` and the bundled UI reference files byte for byte on every release:

| Skill file | When to use it | What it enforces |
| --- | --- | --- |
| `skills/add-slab/SKILL.md` | Adding a new HTTP endpoint, HTML page, or HTMX fragment handler. | Inspect `schema.sql` and `slabs docs read <topic>`, create `slabs/<feature>/<action>.rs` with Axum 0.8 `{param}` syntax, put auth, ownership scoping, and rate-limit guards on line 1 (or declare `.public()` on intentionally public routes), use `ctx.db.reader()` or `BEGIN IMMEDIATE` transactions, enqueue jobs and webhooks inside `tx`, render user Markdown with `html::render_markdown`, write co-located tests, keep `assets/styles/app.css` gitignored, update `tests/bombadil/*.ts` and run `slabs verify ui` for UI/behavior changes, and run `slabs check --changed` or `slabs check`. |
| `skills/add-migration/SKILL.md` | Adding or changing SQLite tables, columns, indexes, or FTS5 tables. | Read `schema.sql` and `slabs docs read sql-and-migrations`, create a UTC-timestamped `migrations/<YYYYMMDDHHMMSS>_<slug>.sql` with `slabs new migration <description>` without editing applied migrations, follow expand-and-contract safety, avoid colliding with the twelve `slabs_*` system tables, run `slabs db migrate` (which automatically refreshes domain-only `schema.sql` locally, or run `slabs db dump-schema` in memory without a live database), update `.sqlx/` with `slabs db prepare` when using macros, and run `slabs check` (including `[SCHEMA]` drift and `[sql]` validation). |
| `skills/review-slab/SKILL.md` | Auditing a pull request or completed feature before merging. | Consult `slabs docs read authentication` and `slabs docs read sqlite-wal`, check for stray MVC folders or `src/lib.rs` route/schedule edits, leading `_` prefixes on helper files, duplicated security invariants or multi-step write state machines across sibling API and HTML slabs (prefer one slab or `_helpers.rs`), Axum 0.8 syntax, `ctx.db.reader()` vs `BEGIN IMMEDIATE`, parameterized binds, `fts5_query` escaping, atomic job enqueues instead of in-tx `ctx.mail.send`, explicit line-1 auth guards or `.public()`, `possible-idor` ownership scoping, rate limits, `html::render_markdown`, `BlobMeta::into_safe_response` or `into_safe_stream_response`, `json_script`, `fingerprint` checks on optimistic updates, co-located tests, `tests/bombadil/*.ts` UI coverage (`slabs verify ui`), `slabs skills sync --check`, `slabs manifest --diff origin/main --fail-on-auth-downgrade`, and `slabs check`. |
| `skills/deploy-app/SKILL.md` | Shipping a release, verifying production health after rollout, or rolling back on Kamal 2, Fly.io, or a Linux VPS. | Check `slabs docs read deployment`, run `slabs doctor` and `slabs check --no-docs`, generate single-writer SQLite configs with `slabs deploy init --target kamal\|fly\|vps`, build Fly.io images in GitHub Actions instead of on Fly.io's builder, verify `SLABS_ENV=production`, a 32-byte `SLABS_SECRET_KEY`, and zero unknown `SLABS_*` env vars, confirm expand-and-contract migrations, take a pre-deploy SQLite or Litestream backup, tag Docker images with an immutable git SHA (the `Dockerfile` compiles minified Tailwind CSS `v4.1.4` automatically), respect SQLite single-writer rollout limits and `PRAGMA wal_checkpoint(TRUNCATE)` drain, verify post-deploy health via `/health/ready`, `/_slabs/metrics` (`Authorization: Bearer $SLABS_METRICS_TOKEN`), and `slabs incidents list`, and keep rollback commands ready. |
| `skills/fix-incident/SKILL.md` | Triaging and fixing active (`open` or `reopened`) runtime errors, slow routes, slow jobs, or user bug reports from `slabs_incidents`. | Check `slabs docs read incidents-and-performance`, pull `slabs incidents list --json` and `slabs incidents perf --json`, inspect `slabs incidents show <id>` (including its `repro_test` skeleton and `recent_occurrences_json`), read only the reported `source_file` and `schema.sql`, write a failing co-located test (using `Db::explain_query_plan` for slow queries), fix the bug, run `slabs check`, and resolve with `slabs incidents resolve <id> --sha <sha>`. See [Track incidents, bug reports, and performance](../digging-deeper/incidents-and-performance.md). |
| `skills/build-ui/SKILL.md` | Building or updating HTML, CSS, forms, navigation, tables, or live UI. | Load only the relevant offline recipes for Maud and HTMX, honor the browser-support policy, use native elements and minimal assets, and verify accessibility and dynamic updates. |
| `skills/verify-ui/SKILL.md` | Running autonomous browser UI property-based verification after UI, HTMX, SSE, layout, or client-behavior changes. | Scaffold `tests/bombadil/app.ts` with `slabs verify init` and run `slabs verify ui` against an isolated ephemeral sandbox. It first crawls up to 200 public pages and fails on a canonical link on a noindex page, a `robots.txt` rule that blocks a noindex page, or a sitemap URL that redirects, errors, carries noindex, is blocked, or names another canonical URL. Fix those conflicts in the app, and pass `--skip-seo-check` only for targets that search engines should never see. The browser run then uses the standalone `bombadil` binary (zero Node.js). Inspect any violation trace with `bombadil browser inspect`, and promote failures into co-located regression tests without weakening properties. |
| `skills/verify-model/SKILL.md` | Exhaustively model checking backend state machines, optimistic locks, `BEGIN IMMEDIATE` TOCTOU races, transactional idempotency, or fractional list ordering with Stateright. | Add `stateright = "0.31"` under `[dev-dependencies]`, model exact SQL transaction boundaries in `tests/formal_<domain>.rs` with `Property::always` + `Property::sometimes` + `unique_state_count()` floors and a negative counterexample test, run `slabs verify model`, and promote any counterexample into a co-located SQLite test without weakening invariants. |

## Use and sync skills in an existing Slabs app

1. Keep `AGENTS.md` at your application root with your commands, schema notes, and architecture rules.
2. Add `CLAUDE.md` at your application root containing `@AGENTS.md`.
3. Run `slabs skills sync` after creating or upgrading an existing app to install or refresh all eight framework-owned skills in `.agents/skills/` and keep `.claude/skills -> ../.agents/skills` synced without overwriting app-owned specs (`tests/bombadil/*.ts`, `tests/formal_*.rs`) or custom skills under `.agents/skills/`:

```bash
# Refresh framework-owned skills in place
slabs skills sync

# Check in CI or pre-flight whether bundled skills are up to date
slabs skills sync --check
```

`slabs doctor` also checks whether all eight bundled skills are present and current, warns if `tests/bombadil/*.ts` is missing, and reports any discovered `tests/formal_*.rs` Stateright models.

## Version-matched offline documentation

`slabs-framework` bundles the complete Markdown documentation matching the exact crate version pinned in your `Cargo.lock`. Instead of relying on memorized signatures or web searches, agents can read the installed guides offline from any Slabs project directory:

```bash
# Print the directory containing the bundled Markdown docs for your Cargo.lock version
slabs docs path

# List all bundled topics and relative paths
slabs docs list

# Read the index or a specific guide directly
slabs docs read
slabs docs read authentication
slabs docs read database/sqlite-wal
```

`slabs docs` uses `cargo metadata` so it works identically on macOS, Linux, and Windows across crates.io packages, Git dependencies, and local path checkouts.

To make offline documentation discoverable without manual prompting:

- `slabs new app` includes `slabs docs list` and `slabs docs read <topic>` in the generated `AGENTS.md`, and `slabs doctor` warns if an existing `AGENTS.md` omits `slabs docs`.
- Every bundled skill under `.agents/skills/` points to its matching topic (`sql-and-migrations`, `authentication`, `sqlite-wal`, `deployment`, `incidents-and-performance`).
- Failed `[security]`, `[sql]`, `[explain]`, and `slabs manifest --diff --fail-on-auth-downgrade` gates print the exact `slabs docs read <topic>` hint for that failure class.
- `crates/slabs/src/lib.rs` links directly to the bundled `docs/INDEX.md` inside rustdoc and cargo source inspection.

## Keep skills focused as your app grows

Add a new skill only for a repeatable, multi-step procedure with clear verification commands (such as adding a billing webhook or rotating keys). Keep each `SKILL.md` short, concrete, and scoped to one task. Move one-line rules that apply to every edit back into `AGENTS.md`.

## Focused UI guidance

`build-ui/SKILL.md` routes to seven supporting files: browser support, dialogs, forms, menus, navigation, tables, and live updates. Read the support policy and only the recipes relevant to the change. Each recipe includes Maud markup, browser behavior, HTMX lifecycle considerations, and observable checks. The files are bundled with the CLI for offline use; no Node or npm installer is needed.

`slabs skills sync` refreshes the framework-owned reference files as well as skill entrypoints. It preserves additional app-owned files, custom skills, `AGENTS.md`, and existing browser specifications. `slabs skills sync --check` and `slabs doctor` detect missing or stale reference files too. If an app customizes a bundled recipe, copy it to an app-owned filename before syncing.

The framework's `evals/ui/` harness compares guided and unguided implementations on isolated Maud tasks, using browser behavior rather than source-text resemblance to grade results. Calibration against known working and broken implementations checks the graders before agent trials. Scores measure the covered scenarios, not complete accessibility or browser compatibility.
