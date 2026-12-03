<p align="center">
  <a href="https://sogamoso.github.io/slabs-website/">
    <img src="assets/slabs-logo.svg" alt="Slabs" height="52" />
  </a>
</p>

<p align="center">
  <a href="https://github.com/sogamoso/slabs/actions/workflows/ci.yml"><img src="https://github.com/sogamoso/slabs/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://crates.io/crates/slabs-framework"><img src="https://img.shields.io/crates/v/slabs-framework.svg" alt="crates.io" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/crates/l/slabs-framework.svg" alt="License: MIT" /></a>
</p>

## Welcome to Slabs

> One file per endpoint. Raw SQL, explicit transactions, server-rendered HTML, and compile-time discovery in Rust.

This repository holds the core crates and CLI for the Slabs web framework (`slabs-framework`, imported in Rust as `use slabs::prelude::*;`). Slabs pairs Axum, SQLx, and SQLite WAL with self-contained Transaction Scripts so parallel contributors and coding agents can merge changes without editing shared router or model files:

- [Self-contained slabs with compile-time discovery](https://sogamoso.github.io/slabs-docs/getting-started/directory-structure.html) under `slabs/<feature>/<action>.rs` and `jobs/<name>.rs`.
- [Split SQLite WAL pools and explicit `BEGIN IMMEDIATE` transactions](https://sogamoso.github.io/slabs-docs/database/sqlite-wal.html) with offline SQL and query-plan checks.
- [Server-rendered HTML with Maud, Tailwind CSS, Basecoat, HTMX, Idiomorph, and Alpine](https://sogamoso.github.io/slabs-docs/basics/html-and-frontend.html) with zero Node.js.
- [Authentication, key rotation, Fetch Metadata CSRF, and rate limiting](https://sogamoso.github.io/slabs-docs/security/authentication.html) wired into `AppCtx`.
- [Background jobs, auto-discovered schedules, streaming blobs, SSE, and WebSockets](https://sogamoso.github.io/slabs-docs/database/transactions-and-jobs.html).
- [Active incident tracking, per-route metrics, bundled agent skills, and offline version-matched docs](https://sogamoso.github.io/slabs-docs/operations/agent-skills.html).

Read [`PRINCIPLES.md`](PRINCIPLES.md) for the eight architectural choices behind the framework.

## Getting started

Visit the homepage at [sogamoso.github.io/slabs-website](https://sogamoso.github.io/slabs-website/) or install the CLI and generate a standalone application:

```bash
cargo install slabs-cli
slabs new app my_app
cd my_app
slabs doctor
slabs dev
```

Follow [build your first app](https://sogamoso.github.io/slabs-docs/getting-started/first-app.html) for a complete walkthrough.

## Documentation and reference apps

- **Documentation:** [sogamoso.github.io/slabs-docs](https://sogamoso.github.io/slabs-docs/) (also bundled offline inside `slabs-framework` via `slabs docs read <topic>`).
- **Reference applications (Campfire, Fizzy, Writebook):** [`sogamoso/slabs-reference-apps`](https://github.com/sogamoso/slabs-reference-apps).
- **Changelog:** [`CHANGELOG.md`](CHANGELOG.md).

## Contributing

Read [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`AGENTS.md`](AGENTS.md) before opening a pull request. Install the pinned toolchain with [mise](https://mise.jdx.dev/) and run the workspace checks locally:

```bash
mise install
mise exec -- cargo fmt --all -- --check
mise exec -- cargo clippy --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" mise exec -- cargo doc --workspace --no-deps
mise exec -- cargo nextest run --workspace
mise exec -- cargo test --workspace --doc
```

Follow [`RELEASING.md`](RELEASING.md) to publish releases to crates.io.

## Security

Report security vulnerabilities privately following [`SECURITY.md`](SECURITY.md).

## License

Slabs is open-source software licensed under the [MIT license](LICENSE).
