# Why Transaction Scripts work for parallel AI agents

Slabs organizes every application around Martin Fowler's Transaction Script pattern: one file per HTTP endpoint (`slabs/<feature>/<action>.rs`) and one file per background job (`jobs/<name>.rs`). This design removes the shared files and indirection layers that stall parallel development by both human teams and AI coding agents.

## The cost of layered MVC architectures

Traditional web frameworks split one user action across five or more directories: a route table, a controller, a service class, a repository or ORM model, a serializer, and a separate test tree. That layout creates three concrete problems when multiple engineers or AI agents work concurrently:

1. **Merge conflict hotspots.** Every new endpoint edits the central router, `models/mod.rs`, or a shared service file. Running 10 agents in parallel guarantees rebase collisions on those shared files.
2. **Context window fragmentation.** To verify a single mutation, an agent must read six files and trace implicit ORM callbacks, before-action filters, and dependency injection graphs. Hidden callbacks (`before_save`, `after_commit`) make side effects invisible at the call site.
3. **Coupled abstractions.** Shared DTO structs and generic repository traits break unrelated endpoints whenever one feature adds a field or changes a query shape.

## How Slabs eliminates shared hotspots

Slabs replaces those layers with four concrete rules:

- **Compile-time file discovery (`slabs-build`).** A one-line `build.rs` scans `slabs/<feature>/*.rs` and `jobs/*.rs` and writes `$OUT_DIR/discovered_slabs.rs`. Adding an endpoint touches zero existing files. Twenty agents can write twenty slabs simultaneously with zero git merge conflicts.
- **Complete vertical locality.** One slab file contains the route definition (`pub fn slab() -> SlabDef`), request and response types, explicit line-1 auth and rate-limit guards, parameterized SQL, explicit `BEGIN IMMEDIATE` transaction boundaries, side-effect enqueues, HTML markup, and co-located `#[cfg(test)] mod tests`. An agent reads one file plus `schema.sql` and sees the entire behavior.
- **Duplication over shared abstractions.** Repeating a 4-field `FromRow` struct or a 5-line `SELECT` query in two slabs costs almost nothing and keeps features independent. You can delete or rewrite any slab without breaking any other slab.
- **Machine-readable ground truth.** `schema.sql` holds every table, column, and index in one file, and `GET /_slabs/manifest` (or `slabs list`) exposes every route and background job as structured metadata.

## When to extract shared code

Slabs does not ban all shared code; it raises the bar for introducing it. Put code in a library crate or an underscore-prefixed helper (`_helpers.rs`, which `slabs-build` ignores) only when two criteria hold:

1. The logic is a stable, security-sensitive protocol or invariant (such as Argon2id hashing, HMAC webhook signing, FTS5 escaping, or CSRF verification).
2. Divergent copies would cause a correctness or security bug.

Everything else, including query projections, form structs, validation rules, and HTML fragments, belongs directly inside each slab.

## Trade-offs to keep in mind

- **More files, slightly more code per feature.** You write explicit SQL and local `FromRow` structs instead of calling `User::find(id)`. In return, every query is visible, tunable, and verified by co-located tests.
- **Formatting requires `slabs fmt`.** Because `cargo fmt` skips files included from `OUT_DIR`, teams and CI pipelines must run `slabs fmt` (or `rustfmt --edition 2021 slabs/*/*.rs`) alongside `cargo fmt`.
- **Schema discipline matters.** Because slabs query tables directly, keep `schema.sql` up to date with `slabs db dump-schema` after every migration so every contributor reads accurate column names.
