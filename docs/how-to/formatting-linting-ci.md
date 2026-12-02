# Format, lint, and test Slabs apps in CI

Use this guide to run formatting, Clippy, Rustdoc, and parallel test checks locally and in GitHub Actions without missing auto-discovered slab files.

## Format both `src/` and auto-discovered `slabs/` and `jobs/`

`slabs-build` writes `$OUT_DIR/discovered_slabs.rs` with `#[path = "..."]` attributes pointing to files under `slabs/` and `jobs/`. Because `cargo fmt` does not expand `include!` from `OUT_DIR`, running `cargo fmt` alone skips every file in `slabs/` and `jobs/`.

Always run `slabs fmt`:

```bash
# Format in place
slabs fmt

# Check in CI without modifying files
slabs fmt --check
```

If you are in a standalone app without the `slabs` binary installed on `PATH`, run `cargo fmt` followed by `rustfmt` directly:

```bash
mise exec -- cargo fmt --all
mise exec -- rustfmt --edition 2021 slabs/*/*.rs
```

To verify formatting in CI without modifying files:

```bash
mise exec -- cargo fmt --all -- --check
mise exec -- rustfmt --edition 2021 --check slabs/*/*.rs
```

If your app also defines background jobs in `jobs/`, include `jobs/*.rs` in the `rustfmt` command.

## Configure the two-tier Clippy and idiomatic Rust policy

Slabs separates lint strictness between framework crates and application crates:

- **Framework crates (`crates/*`):** inherit `[workspace.lints]` with `unsafe_code = "forbid"`, `missing_docs = "warn"`, `missing_debug_implementations = "warn"`, `unreachable_pub = "warn"`, `rust_2018_idioms = "warn"`, and `clippy::pedantic`. Every public item requires Rustdocs, every public type implements `Debug` (redacting secrets), and `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` must pass.
- **Application crates (`examples/*` and `slabs new app`):** enforce targeted safety lints in `Cargo.toml` without noisy pedantic warnings inside business logic slabs:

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

Run Clippy across all targets including `#[cfg(test)]` modules:

```bash
mise exec -- cargo clippy --all-targets -- -D warnings
```

## Enforce permissive licenses and advisories with `deny.toml`

The Slabs workspace ships a root `deny.toml` for [`cargo-deny`](https://embarkstudios.github.io/cargo-deny/) that checks security advisories, restricts crate sources to crates.io, and enforces MIT-compatible licenses (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Unicode-3.0`, `Zlib`, `CC0-1.0`, `OpenSSL`, `CDLA-Permissive-2.0`):

```bash
cargo deny check
```

Copy `deny.toml` into standalone applications and add `cargo deny check` to CI when you want automated license and advisory checks on every pull request.

## Share formatting and lint rules with agents via `AGENTS.md` and `CLAUDE.md`

Put your repository's formatting, Clippy, Tailwind, and `cargo nextest` commands in `AGENTS.md`, then add a one-line `CLAUDE.md` at the repository root:

```markdown
@AGENTS.md
```

This lets Claude Code and other coding agents read the exact same verification commands without keeping two instruction files in sync. See [Use Slabs Agent Skills with `AGENTS.md` and `CLAUDE.md`](/docs/how-to/agent-skills) for pairing static rules with focused procedural skills.

## Run isolated tests with `cargo-nextest`

Every slab test boots an isolated in-memory SQLite database (`sqlite::memory:`) and a unique temporary storage directory through `crate::test_app().await`. Run the full suite with per-test process isolation:

```bash
mise exec -- cargo nextest run
```

When working in the Slabs workspace itself, pass `--workspace`:

```bash
mise exec -- cargo nextest run --workspace
```

## Rebuild Tailwind CSS v4 before committing UI changes

Tailwind CSS v4 scans `slabs/` via `@source "../slabs";` in `assets/input.css`. Whenever you add new Tailwind utility classes to a slab, recompile `assets/styles/app.css`:

```bash
slabs css
# Or directly with the standalone binary:
mise exec -- tailwindcss -i assets/input.css -o assets/styles/app.css --minify
```

## GitHub Actions workflow template

Save this workflow at `.github/workflows/ci.yml` in a standalone Slabs app:

```yaml
name: CI

on:
  push:
    branches: [main]
  pull_request:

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
