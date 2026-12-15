# Directory structure and Transaction Scripts

Slabs organizes every application around Martin Fowler's Transaction Script pattern. Each HTTP endpoint lives in `slabs/<feature>/<action>.rs` and each background job lives in `jobs/<name>.rs`. This layout removes the shared files and indirection layers that stall parallel humans and coding agents. See [Architectural principles](principles.md) for all eight rules.

## The cost of layered MVC

Traditional web frameworks split one user action across a route table, a controller, a service class, an ORM model, a serializer, and a separate test directory. That causes three concrete problems when multiple engineers or agents ship at once:

1. Every new endpoint edits the central router, `models/mod.rs`, or a shared service file. Ten parallel branches guarantee merge conflicts.
2. Verifying one write requires reading six files and tracing implicit ORM callbacks (`before_save`, `after_commit`) and before-action filters.
3. Shared DTOs and generic repository traits break unrelated endpoints whenever one feature changes a field or query shape.

## How Slabs removes shared hotspots

- **Compile-time discovery.** `slabs-build` runs from `build.rs`, scans `slabs/<feature>/*.rs` and `jobs/*.rs`, and generates `$OUT_DIR/discovered_slabs.rs` (`collect_slabs()`, `collect_jobs()`, and `collect_schedules()`). Adding an endpoint, job, schedule, or UTC-timestamped migration (`slabs new migration <name>`) touches zero existing files. Compiled `assets/styles/app.css` stays gitignored.
- **One file per request.** A single slab holds `pub fn slab() -> SlabDef`, request and response structs, line-1 auth and rate-limit guards, parameterized SQL, `BEGIN IMMEDIATE` transactions, side effects, HTML markup, and `#[cfg(test)] mod tests`. Read one file plus `schema.sql` and you see the entire behavior.
- **Cheap local duplication.** Repeating a four-field `FromRow` struct or a five-line `SELECT` in two slabs keeps features independent. You can delete or rewrite any slab without touching another.
- **Single-file schema and manifest.** `schema.sql` holds every domain table, column, index, and trigger (with FTS5 shadow tables and `slabs_*` tables stripped automatically). `slabs manifest` and `GET /_slabs/manifest` (in dev) print every route and job.

## When to extract shared code

Slabs does not ban all shared code. Duplicate small read queries and DTOs freely, and never duplicate security invariants, rate limits, or multi-step write state machines across sibling API and HTML slabs. Put shared code in a `_`-prefixed helper (such as `slabs/<feature>/_helpers.rs` or `slabs/_layout.rs`, which `slabs-build` skips as routes) or a library crate when both conditions hold:

1. The code enforces a security invariant, rate limit, protocol (Argon2id, HMAC signing, FTS5 escaping, CSRF), or multi-step write state machine.
2. Two copies drifting apart would create a correctness or security bug.

Everything else, including small queries, projections, form structs, and HTML fragments, stays inside each slab.

## Trade-offs to expect

- You write explicit SQL and local `FromRow` structs instead of `User::find(id)`. Every query stays visible, tunable, and tested in place.
- Because `cargo fmt` skips files included from `OUT_DIR`, run `slabs fmt` (or `slabs check`) instead of `cargo fmt` alone.
- Because slabs query tables directly, `slabs db migrate` refreshes `schema.sql` locally and `slabs check` fails on schema drift.
