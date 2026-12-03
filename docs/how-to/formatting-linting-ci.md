# Format, lint, and test Slabs apps in CI

Run formatting, static security scanning, Clippy, Rustdoc, and parallel tests locally and in GitHub Actions without missing auto-discovered slab files.

## Run the 6-step `slabs check` gate

In `v0.3.0`, `slabs check` runs the complete verification pipeline in one command:

```bash
slabs check
# Or skip Rustdoc checks in an application repo:
slabs check --no-docs
```

`slabs check` executes six stages in order:

1. Formatting check (`cargo fmt --all -- --check` plus `rustfmt --edition 2021 --check` across discovered `slabs/` and `jobs/` files).
2. Static `[security]` scanner across the workspace (auto-discovered through `cargo metadata`).
3. `cargo clippy --all-targets -- -D warnings`.
4. `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` (unless `--no-docs` is passed).
5. `cargo test --doc`.
6. `cargo nextest run` (falling back to `cargo test` when `cargo-nextest` is not installed).

### What the `[security]` static scanner checks

Every `slabs check` and `slabs doctor` run inspects your crate and discovered slab files for six classes of bugs:

- String interpolation or `format!(` inside `sqlx::query*` calls.
- Unannotated `PreEscaped(` HTML escapes without an explicit safety justification.
- `unsafe` blocks or missing `unsafe_code = "forbid"` in `Cargo.toml`.
- Hardcoded secrets or default keys in source files.
- `.unwrap()` or `.expect(` in production handler code under `slabs/` and `jobs/` (outside `#[cfg(test)]`).
- Slab files under `slabs/` that have no co-located `#[cfg(test)]` module.

## Run `slabs doctor` for environment checks

Before deploying or opening a pull request, run `slabs doctor`:

```bash
slabs doctor
```

`slabs doctor` verifies your Rust toolchain, `unsafe_code = "forbid"`, `schema.sql`, `.dockerignore`, `SLABS_ENV` and `SLABS_SECRET_KEY` rules, and prints a summary of the `[security]` static scan.

## Format both `src/` and auto-discovered `slabs/` and `jobs/`

`slabs-build` writes `$OUT_DIR/discovered_slabs.rs` with `#[path = "..."]` attributes pointing to files under `slabs/` and `jobs/`. Because `cargo fmt` does not expand `include!` from `OUT_DIR`, running `cargo fmt` alone skips every file in `slabs/` and `jobs/`.

Use `slabs fmt`:

```bash
# Format in place
slabs fmt

# Check in CI without modifying files
slabs fmt --check
```

If you run in an environment without the `slabs` binary on `PATH`, run `cargo fmt` followed by `rustfmt`:

```bash
mise exec -- cargo fmt --all -- --check
mise exec -- rustfmt --edition 2021 --check slabs/*/*.rs jobs/*.rs
```

## Configure the two-tier Clippy policy

Slabs separates lint strictness between framework crates and application crates:

| Scope | Configured lints |
| --- | --- |
| Framework crates (`crates/*`) | `unsafe_code = "forbid"`, `missing_docs = "warn"`, `missing_debug_implementations = "warn"`, `unreachable_pub = "warn"`, `rust_2018_idioms = "warn"`, and `clippy::pedantic`. |
| Application crates (`slabs new app`) | `unsafe_code = "forbid"`, `dbg_macro = "warn"`, `todo = "warn"`, `unimplemented = "warn"`, `await_holding_lock = "deny"`, and `await_holding_refcell_ref = "deny"`. |

Generated applications put these lints directly in `Cargo.toml`:

```toml
[lints.rust]
unsafe_code = "forbid"

[lints.clippy]
dbg_macro = "warn"
todo = "warn"
unimplemented = "warn"
await_holding_lock = "deny"
await_holding_refcell_ref = "deny"
```

## Enforce permissive licenses and advisories with `deny.toml`

The Slabs workspace ships a root `deny.toml` for [`cargo-deny`](https://embarkstudios.github.io/cargo-deny/) that checks RustSec advisories, restricts crate sources to crates.io, and enforces MIT-compatible licenses:

```bash
cargo deny check
```

## Share rules with agents via `AGENTS.md` and `CLAUDE.md`

Put your formatting, security scan, Clippy, Tailwind, and `cargo nextest` commands in `AGENTS.md`, then add a one-line `CLAUDE.md` at the repo root:

```markdown
@AGENTS.md
```

See [Use Slabs agent skills in your workflow](agent-skills.md) to pair those always-on rules with the four Slabs skills.

## Run isolated tests with `cargo-nextest`

Every slab test boots an isolated in-memory SQLite database (`sqlite::memory:`) and a unique temporary storage directory through `crate::test_app().await`. Run the suite with per-test process isolation:

```bash
mise exec -- cargo nextest run
```

## Rebuild Tailwind CSS v4 before committing UI changes

Tailwind CSS v4 scans `slabs/` via `@source "../slabs";` in `assets/input.css`. Whenever you add new utility classes to a slab, recompile `assets/styles/app.css`:

```bash
slabs css
```

## GitHub Actions workflow template

`slabs new app` generates a least-privilege `.github/workflows/ci.yml` with `permissions: { contents: read }`:

```yaml
name: CI

on:
  push:
    branches: [main]
  pull_request:

permissions:
  contents: read

env:
  CARGO_TERM_COLOR: always

jobs:
  check:
    name: Format, Clippy, and Tests
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4

      - uses: dtolnay/rust-toolchain@stable
        with:
          components: rustfmt, clippy

      - uses: Swatinem/rust-cache@v2

      - uses: taiki-e/install-action@nextest

      - name: Check formatting
        run: |
          cargo fmt --all -- --check
          rustfmt --edition 2021 --check slabs/*/*.rs

      - name: Clippy
        run: cargo clippy --all-targets -- -D warnings

      - name: Tests
        run: cargo nextest run
```
