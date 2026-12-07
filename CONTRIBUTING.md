# Contributing to Slabs

Read [`PRINCIPLES.md`](PRINCIPLES.md) and [`AGENTS.md`](AGENTS.md) before opening a pull request. Together they define the eight engineering principles, database invariants, security defaults, and lint policy enforced across all 16 crates in this workspace.

## What to contribute

Agent-written contributions are welcome and encouraged. Bug fixes and performance improvements are always welcome. New features and breaking changes must follow the eight engineering principles in [`PRINCIPLES.md`](PRINCIPLES.md).

- **Bug fixes:** Include a focused unit or integration test that fails before the fix and passes after it.
- **Performance improvements:** Include a benchmark or measurement showing the improvement without weakening safety defaults.
- **Security and guardrail improvements:** Strengthen core crates, `slabs check`, `slabs doctor`, or `slabs manifest`.
- **New features and breaking changes:** Must preserve Slabs' Transaction Script architecture (no ORM layers, hidden model callbacks, or central route registries). Open an issue first for large design changes, breaking API changes, or new workspace crates so we align on the approach before writing code.
- **Documentation, rustdoc, and skill fixes:** Keep crate docs, `skills/*/SKILL.md`, and bundled offline docs in `crates/slabs/docs/` accurate.

## Workspace layout

All 16 crates live under `crates/` and share one workspace version in the root [`Cargo.toml`](Cargo.toml):

- `crates/slabs-core`: IDs, slugs, fractional positions, SHA-256 fingerprints, `Validate`, `SlabError`, `AppEnv`, `AppConfig`, and `AppManifest`.
- `crates/slabs-build`: compile-time discovery (`slabs_build::discover()`) for `slabs/<feature>/*.rs`, `_`-prefixed helper modules (`slabs/_layout.rs`, `slabs/<feature>/_helpers.rs`), and `jobs/*.rs`.
- `crates/slabs-db`: SQLite WAL split pools (`Db`, `SqliteAdapter`, `DbAdapter`), 12-table system schema, `Incidents`, `AuditLog`, `QueryBuilder`, `fts5_query`, and schema dump/validation.
- `crates/slabs-auth`, `crates/slabs-html`, `crates/slabs-http`, `crates/slabs-assets`: authentication, Maud HTML/HTMX helpers, Axum 0.8 router and middleware stack, and content-hashed static assets.
- `crates/slabs-jobs`, `crates/slabs-mail`, `crates/slabs-storage`, `crates/slabs-cache`, `crates/slabs-realtime`, `crates/slabs-webhooks`: durable SQLite jobs, mailers, streaming blob storage, TTL cache, SSE/WebSocket hub, and signed webhooks.
- `crates/slabs-test`: isolated parallel `TestApp` runner with in-memory SQLite and temporary blob storage.
- `crates/slabs`: top-level `slabs-framework` facade (imported in Rust as `slabs`), `slabs::prelude::*`, `SlabsApp`, and bundled offline docs in `crates/slabs/docs/`.
- `crates/slabs-cli`: the `slabs` CLI (`new`, `check`, `doctor`, `fmt`, `manifest`, `docs`, `db`, `dev`, `css`, `deploy`, `incidents`, `list`).
- `skills/`: five agent skills (`add-slab`, `add-migration`, `review-slab`, `deploy-app`, `fix-incident`). Their contents must stay byte-for-byte identical to the embedded `SKILL_*` constants in `crates/slabs-cli/src/main.rs` (verified by `bundled_skills_match_repo_skill_files_byte_for_byte`).
- `docs/`: mdBook documentation site (`docs/src/`, `docs/book.toml`, `docs/versions.json`, `docs/theme/`, `docs/scripts/`), deployed to `https://slabsframework.github.io/slabs/docs/`. Not packaged into crates.io releases.
- `site/`: static homepage (`site/index.html`, `site/styles.css`, `site/app.js`, `site/assets/`), deployed to `https://slabsframework.github.io/slabs/`. Not packaged into crates.io releases.

## Local setup

Install the pinned Rust toolchain (1.94+), standalone Tailwind CSS v4 binary, and `cargo-nextest` with [mise](https://mise.jdx.dev/):

```bash
mise install
```

## Required checks before opening a pull request

Every pull request must pass all checks with zero warnings. Run the full suite with one command:

```bash
mise exec -- cargo run -q -p slabs-cli -- check --workspace
```

Or run each gate individually:

```bash
mise exec -- cargo fmt --all -- --check
mise exec -- cargo clippy --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" mise exec -- cargo doc --workspace --no-deps
mise exec -- cargo test --doc --workspace
mise exec -- cargo nextest run --workspace
```

If you add or update any dependency in `Cargo.toml`, also verify license and advisory compliance against [`deny.toml`](deny.toml):

```bash
cargo deny check
```

## Coding, safety, and documentation standards

- **No unsafe code:** Every crate sets `unsafe_code = "forbid"`.
- **Strict lints:** Satisfy `missing_docs`, `missing_debug_implementations`, `unreachable_pub`, `rust_2018_idioms`, and `clippy::pedantic` with zero warnings.
- **Explicit error handling:** Propagate errors with `?` and return `SlabResult` / `SlabError`. Do not call `.unwrap()` or `.expect()` in production crate or CLI paths.
- **SQL and transaction invariants:** Use parameterized `sqlx::query` / `sqlx::query_as` only. Run read-only queries on `ctx.db.reader()` and multi-step writes inside `ctx.db.begin().await?` (`BEGIN IMMEDIATE`).
- **Fail closed and redact secrets:** Unsafe configuration in `staging` and `production` must fail at boot (`AppConfig::validate()`). Custom `Debug` implementations on types holding keys, tokens, or credentials must redact secret values.
- **Formatting:** Use default `rustfmt` with no custom `rustfmt.toml`.
- **Dependencies:** Only add permissive open-source crates (MIT, Apache-2.0, BSD, 0BSD, ISC, Zlib, Unicode-3.0). Keep the dependency tree lean and avoid requiring Node.js or external runtime daemons.
- **Docs and skills parity:** When a PR changes a public API, CLI flag, environment variable, system table, or `slabs check` rule, update the matching rustdoc comments, `skills/*/SKILL.md` (plus `SKILL_*` constants in `slabs-cli`), `docs/src/` (and `crates/slabs/docs/`), and `site/index.html` if homepage examples are affected.

## Pull request checklist

1. Keep each pull request scoped to one clear change and explain the behavior before and after in the description.
2. Add tests covering both normal behavior and failure, validation, or security edge cases.
3. Confirm every check under **Required checks before opening a pull request** passes locally with zero warnings.
4. Confirm any modified `skills/*/SKILL.md` matches its embedded `SKILL_*` constant in `crates/slabs-cli/src/main.rs`.
5. Confirm framework behavior changes are reflected in `docs/src/`, synced into `crates/slabs/docs/` (`sh docs/scripts/sync-crate-docs.sh --check`), and reflected in `site/index.html` when homepage examples or capability cards are affected.

## Security vulnerabilities

Do not open public issues for security vulnerabilities. Follow the private disclosure process in [`SECURITY.md`](SECURITY.md).

## Releasing

Maintainers releasing a new workspace version to crates.io should follow [`RELEASING.md`](RELEASING.md) and sync updated docs into `crates/slabs/docs/` before tagging.
