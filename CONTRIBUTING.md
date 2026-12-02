# Contributing to Slabs

Read [`AGENTS.md`](AGENTS.md) before opening a pull request. It lists the architecture rules, database invariants, and lint policy for every crate in this workspace.

## Local setup

Install the pinned Rust toolchain, standalone Tailwind CSS v4 binary, and `cargo-nextest` with [mise](https://mise.jdx.dev/):

```bash
mise install
```

## Required checks before opening a pull request

Every pull request must pass all five checks with zero warnings. Run them all with one command:

```bash
mise exec -- cargo run -q -p slabs-cli -- check
```

Or individually:

```bash
mise exec -- cargo fmt --all -- --check
mise exec -- cargo clippy --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" mise exec -- cargo doc --workspace --no-deps
mise exec -- cargo test --doc --workspace
mise exec -- cargo nextest run --workspace
```

## Guidelines

- Keep core crates small, explicit, and free of `unsafe` code (`unsafe_code = "forbid"`).
- Document every public module, struct, enum, variant, field, and function (`missing_docs = "warn"`).
- Implement `Debug` on all public types (`missing_debug_implementations = "warn"`).
- Only add permissive open-source dependencies (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0). See [`deny.toml`](deny.toml).
- Follow default `rustfmt` with no custom `rustfmt.toml`.
