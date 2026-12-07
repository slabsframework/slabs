<p align="center">
  <a href="https://slabsframework.github.io/slabs/">
    <img src="assets/slabs-logo.svg" alt="Slabs" height="52" />
  </a>
</p>

<p align="center">
  <a href="https://github.com/slabsframework/slabs/actions/workflows/ci.yml"><img src="https://github.com/slabsframework/slabs/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://crates.io/crates/slabs-framework"><img src="https://img.shields.io/crates/v/slabs-framework.svg" alt="crates.io" /></a>
  <a href="https://docs.rs/slabs-framework/latest/slabs/"><img src="https://docs.rs/slabs-framework/badge.svg" alt="docs.rs" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/crates/l/slabs-framework.svg" alt="License: MIT" /></a>
</p>

## Welcome to Slabs

> One file per endpoint. Raw SQL, explicit transactions, server-rendered HTML, and compile-time discovery in Rust.

Slabs is a full-stack Rust web framework built around self-contained route files, raw SQL, and explicit transactions. Each HTTP endpoint lives in a single file under `slabs/<feature>/<action>.rs` and compiles into the router automatically. Multiple developers and coding agents can build endpoints in parallel without editing shared router or model files.

Slabs pairs Axum, SQLx, and a SQLite-first WAL engine behind a pluggable `DbAdapter` boundary (designed for future PostgreSQL, MySQL, and other SQL adapters) with built-in tools for common web application tasks:

- [Compile-time route, job, and schedule discovery](https://slabsframework.github.io/slabs/docs/architecture/directory-structure.html) under `slabs/` and `jobs/`.
- [Split SQLite WAL read and write pools](https://slabsframework.github.io/slabs/docs/database/sqlite-wal.html) with explicit `BEGIN IMMEDIATE` transactions, off-path background WAL checkpointing, and a `#[non_exhaustive]` `DbAdapter` seam for PostgreSQL, MySQL, and other engines.
- [Offline SQL schema validation and query-plan checks](https://slabsframework.github.io/slabs/docs/database/sql-and-migrations.html) inside `slabs check`.
- [Server-rendered HTML with Maud, Tailwind CSS, Basecoat, HTMX, Idiomorph, and Alpine](https://slabsframework.github.io/slabs/docs/basics/html-and-frontend.html) with no Node.js runtime.
- [Session cookies, magic links, Bearer tokens, key rotation, Fetch Metadata CSRF, and rate limits](https://slabsframework.github.io/slabs/docs/security/authentication.html) on `AppCtx`.
- [Transactional background jobs, streaming blob storage, SSE, and WebSockets](https://slabsframework.github.io/slabs/docs/digging-deeper/transactions-and-jobs.html).
- [Active incident tracking and per-route latency metrics](https://slabsframework.github.io/slabs/docs/digging-deeper/incidents-and-performance.html) stored in SQLite.

## Learning Slabs

Visit the [Slabs homepage](https://slabsframework.github.io/slabs/), read the [documentation](https://slabsframework.github.io/slabs/docs/), or browse the [Rustdoc API reference](https://docs.rs/slabs-framework/latest/slabs/) to get started. Read [anatomy of a Slabs app](https://slabsframework.github.io/slabs/docs/getting-started/anatomy.html) for the project layout, or follow the [create a store tutorial](https://slabsframework.github.io/slabs/docs/tutorials/create-a-store.html) to build a working application end to end.

Read [`PRINCIPLES.md`](PRINCIPLES.md) for the eight architectural choices behind the framework. Browse complete applications, including Beacon Probes, Campfire, Fizzy, and Writebook, in the [reference applications repository](https://github.com/slabsframework/reference-apps). Track version history and upgrade notes on [GitHub Releases](https://github.com/slabsframework/slabs/releases).

## Agentic development

Slabs isolates every endpoint into one file with co-located tests so coding agents such as Claude Code, Codex, Cursor, and GitHub Copilot can work in parallel without merge conflicts. Create a new project to install the five bundled agent skills and local verification tools:

```bash
cargo install slabs-cli
slabs new app my_app
cd my_app
slabs doctor
slabs check --no-docs
```

Every generated application writes canonical skills to `.agents/skills/`, links `.claude/skills`, and bundles version-matched offline documentation inside `slabs-framework`. Agents can read guides matching `Cargo.lock` directly with `slabs docs read <topic>`.

## Contributing

Read [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`AGENTS.md`](AGENTS.md) before opening a pull request. Maintainers follow [`RELEASING.md`](RELEASING.md) to publish new versions to crates.io.

## Security vulnerabilities

If you discover a security vulnerability in Slabs, report it privately by following [`SECURITY.md`](SECURITY.md).

## License

Slabs is open-source software licensed under the [MIT license](LICENSE).
