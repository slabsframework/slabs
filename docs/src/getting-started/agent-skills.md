# Use Slabs agent skills in your workflow

`slabs new app` writes root rules to `AGENTS.md`, points `CLAUDE.md` at `@AGENTS.md`, copies eight procedural skills into `.agents/skills/`, and symlinks `.claude/skills -> ../.agents/skills` (or copies on Windows). Claude Code, Codex, Antigravity, Pi, Cursor, and Copilot all read the same files.

## Keep `AGENTS.md` short and move checklists into skills

Agents load `AGENTS.md` on every session. Keep only always-on invariants there:

- One endpoint per file in `slabs/<feature>/<action>.rs` and one job per file in `jobs/<name>.rs`.
- No `models/`, `controllers/`, `repositories/`, `services/`, or central `routes.rs`. Share security invariants or multi-step write state machines via content negotiation or `slabs/<feature>/_helpers.rs`.
- Pool selection (`ctx.db.reader()` for reads, `ctx.db.begin().await?` for writes), domain-only `schema.sql`, UTC migrations, and parameterized SQL.
- Line-1 auth, ownership, and rate-limit guards, `html::render_markdown`, gitignored `assets/styles/app.css`, and `slabs check`.

Long multi-step procedures inflate every session prompt. Put them in focused `SKILL.md` files that agents load only when running that workflow.

## The eight bundled skills

A workspace test verifies that every skill copied by `slabs new app` matches `skills/*/SKILL.md` byte for byte:

| Skill | When to use it | What it covers |
| --- | --- | --- |
| `add-slab` | Adding an HTTP endpoint, HTML page, or HTMX fragment. | Inspecting `schema.sql`, writing `slabs/<feature>/<action>.rs` with line-1 guards and transactions, co-located tests, and `slabs check --changed`. |
| `add-migration` | Adding or changing SQLite tables, columns, or indexes. | UTC-timestamped migrations, expand-and-contract safety, refreshing `schema.sql`, and running `slabs check`. |
| `review-slab` | Auditing a PR or completed feature before merge. | Checking layout rules, pool usage, SQL binds, FTS5 escaping, auth/IDOR guards, `slabs manifest --diff`, and `slabs check`. |
| `deploy-app` | Shipping a release or rolling back on Kamal 2, Fly.io, or VPS. | Pre-flight `slabs doctor`, single-writer SQLite configs, backups, immutable SHA tags, post-deploy health checks, and rollback commands. |
| `fix-incident` | Triaging active errors, slow routes, or user bug reports. | Pulling `slabs incidents list` and `show`, opening only `source_file` and `schema.sql`, writing a failing test, fixing, and resolving. |
| `build-ui` | Building HTML, CSS, forms, dialogs, menus, tables, or live UI. | Loading only the relevant offline Maud and HTMX recipes, honoring browser support, and checking keyboard and accessibility behavior. |
| `verify-ui` | Running browser property checks after UI or HTMX changes. | Running `slabs verify ui` with Bombadil against an isolated sandbox and turning violations into regression tests. |
| `verify-workflow` | Changing stateful workflows, optimistic locks, or retries. | Extracting a pure `apply(state, cmd)` core, writing a bounded Stateright model, and pairing it with a live SQLite conformance test. |

## Sync skills after upgrading Slabs

Run `slabs skills sync` after upgrading `slabs-framework` and `slabs-cli`. It refreshes all eight framework-owned skills and the seven `build-ui` reference files without touching `AGENTS.md`, `tests/bombadil/*.ts`, or your custom skills:

```bash
slabs skills sync
slabs skills sync --check
```

`slabs doctor` checks that all bundled skills and UI recipes are present and up to date. If you customize a bundled UI recipe, copy it to an app-owned filename first.

## Version-matched offline documentation

`slabs-framework` ships Markdown documentation matching the exact crate version in `Cargo.lock`. Agents read it offline from any Slabs project directory instead of guessing signatures:

```bash
slabs docs path
slabs docs list
slabs docs read
slabs docs read authentication
slabs docs read database/sqlite-wal
```

`slabs docs` uses `cargo metadata`, so it works across crates.io packages, Git dependencies, and local path checkouts. Generated `AGENTS.md`, bundled skills, `slabs check` diagnostics, and `crates/slabs/src/lib.rs` all point to the relevant `slabs docs read <topic>` command.

## Keep custom skills small

Add an app-owned skill only for a repeatable, multi-step procedure with clear verification commands (such as adding a billing webhook or rotating keys). Keep each `SKILL.md` scoped to one task, and move one-line rules back into `AGENTS.md`.

The framework's `evals/ui/` suite grades guided versus unguided implementations on isolated Maud tasks using browser behavior rather than source-text matching. Calibration against known working and broken pages checks the graders before agent trials.
