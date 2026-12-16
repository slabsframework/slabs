<p align="center">
  <a href="https://slabsframework.github.io/slabs/">
    <img src="assets/slabs-logo.svg" alt="Slabs: Full-stack Rust web framework" height="52" />
  </a>
</p>

<p align="center">
  <a href="https://github.com/slabsframework/slabs/actions/workflows/ci.yml"><img src="https://github.com/slabsframework/slabs/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://crates.io/crates/slabs-framework"><img src="https://img.shields.io/crates/v/slabs-framework.svg" alt="crates.io" /></a>
  <a href="https://docs.rs/slabs-framework/latest/slabs/"><img src="https://docs.rs/slabs-framework/badge.svg" alt="docs.rs" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/crates/l/slabs-framework.svg" alt="License: MIT" /></a>
</p>

<p align="center">
  <a href="https://slabsframework.github.io/slabs/">Homepage</a> &middot;
  <a href="https://slabsframework.github.io/slabs/docs/">Documentation</a> &middot;
  <a href="https://docs.rs/slabs-framework/latest/slabs/">API Reference</a> &middot;
  <a href="https://github.com/slabsframework/reference-apps">Reference Apps</a> &middot;
  <a href="https://slabsframework.github.io/slabs/llms.txt">llms.txt</a>
</p>

# Slabs: Full-stack Rust web framework

> One file per endpoint. Raw SQL, explicit transactions, server-rendered HTML, and compile-time discovery in a single Rust binary with zero Node.js.

Slabs, published as `slabs-framework` and `slabs-cli` on crates.io, is an MIT-licensed full-stack Rust web framework built on Axum 0.8, SQLx, SQLite WAL, Maud, HTMX 2, and standalone Tailwind CSS v4. Each HTTP endpoint lives in one self-contained Transaction Script file under `slabs/<feature>/<action>.rs` and compiles into the router with zero boilerplate. Developers and AI coding agents ship features in parallel without editing shared `routes.rs` or MVC model files.

*Slabs is a full-stack web framework and is separate from Tokio's low-level `slab` memory data structure crate.*

## Quickstart

Requires Rust 1.94+ and Cargo. No Node.js or npm required.

```bash
cargo install slabs-cli
slabs new app my_app
cd my_app
slabs doctor
slabs dev
```

## Slabs at a glance

| Layer | What Slabs ships |
| --- | --- |
| **Architecture** | [One file per endpoint and job](https://slabsframework.github.io/slabs/docs/architecture/directory-structure.html) under `slabs/` and `jobs/` with compile-time discovery via `slabs-build`, zero `routes.rs`, and zero `models/` or `controllers/` layers |
| **Database and SQL** | [Split SQLite WAL read and write pools](https://slabsframework.github.io/slabs/docs/database/sqlite-wal.html) with 16 readers, 1 `BEGIN IMMEDIATE` writer, and an off-path checkpointer behind a `#[non_exhaustive]` `DbAdapter` boundary for future PostgreSQL and MySQL adapters, plus [offline SQL and `--strict-explain` checks](https://slabsframework.github.io/slabs/docs/database/sql-and-migrations.html) |
| **Frontend with zero Node.js** | [Server-rendered HTML](https://slabsframework.github.io/slabs/docs/basics/html-and-frontend.html) with compile-time Maud templates, standalone Tailwind CSS v4, Basecoat UI, HTMX 2, Idiomorph, Alpine.js 3, and safe `html::render_markdown` |
| **Auth and security** | [Argon2id hashing, `__Host-slabs_session` cookies, 6-digit magic links, Bearer tokens, Fetch Metadata CSRF, and rate limits](https://slabsframework.github.io/slabs/docs/security/authentication.html) on `AppCtx`, with `unsafe_code = "forbid"` |
| **Jobs and real time** | [Stateright-verified SQLite background jobs](https://slabsframework.github.io/slabs/docs/digging-deeper/transactions-and-jobs.html) with `enqueue_in_tx`, auto-discovered schedules, streaming blob storage, HMAC webhooks, [SSE, and WebSockets with presence](https://slabsframework.github.io/slabs/docs/basics/realtime.html) |
| **Operations** | [Active incident tracking in `slabs_incidents` and per-route latency histograms](https://slabsframework.github.io/slabs/docs/digging-deeper/incidents-and-performance.html), hourly housekeeping, graceful `SIGTERM` WAL checkpoints, and Kamal 2, Fly.io, and VPS templates |
| **AI agent tooling** | Bundled `AGENTS.md`, eight [Agent Skills](https://slabsframework.github.io/slabs/docs/getting-started/agent-skills.html) in `.agents/skills/` with a `.claude/skills` symlink, offline version-matched `slabs docs read`, Bombadil UI verification via `slabs verify ui`, and [Stateright workflow verification](https://slabsframework.github.io/slabs/docs/digging-deeper/workflow-verification.html) |

## Agentic development

Slabs isolates every endpoint into one file with co-located `#[cfg(test)]` tests so coding agents such as Claude Code, Codex, Antigravity, Cursor, and GitHub Copilot can work in parallel without merge conflicts.

Every generated application writes canonical copies of all eight skills (`add-slab`, `add-migration`, `review-slab`, `deploy-app`, `fix-incident`, `build-ui`, `verify-ui`, `verify-workflow`) to `.agents/skills/`, links `.claude/skills`, and bundles version-matched offline documentation inside `slabs-framework`. Agents read guides matching `Cargo.lock` with `slabs docs read <topic>` and verify changes with `slabs check --changed --strict-explain`.

For web-connected agents and LLMs, plain-text documentation exports are published at:
- Root index: [slabsframework.github.io/slabs/llms.txt](https://slabsframework.github.io/slabs/llms.txt)
- Docs index: [slabsframework.github.io/slabs/docs/llms.txt](https://slabsframework.github.io/slabs/docs/llms.txt)
- Full handbook: [slabsframework.github.io/slabs/docs/llms-full.txt](https://slabsframework.github.io/slabs/docs/llms-full.txt)

## Learning Slabs and reference apps

- Visit the [Slabs homepage](https://slabsframework.github.io/slabs/), read the [documentation](https://slabsframework.github.io/slabs/docs/), or browse the [Rustdoc API reference](https://docs.rs/slabs-framework/latest/slabs/).
- Read [`PRINCIPLES.md`](PRINCIPLES.md) for the eight architectural choices behind the framework.
- Follow the [anatomy of a Slabs app](https://slabsframework.github.io/slabs/docs/getting-started/anatomy.html) or the [create a store tutorial](https://slabsframework.github.io/slabs/docs/tutorials/create-a-store.html) to build an app end to end.
- Explore four full-stack reference apps running on Fly.io in [slabsframework/reference-apps](https://github.com/slabsframework/reference-apps): [Beacon Probes](https://beaconprobes.com/), [Campfire](https://slabs-campfire.fly.dev/), [Fizzy](https://slabs-fizzy.fly.dev/), and [Writebook](https://slabs-writebook.fly.dev/).
- Track releases and upgrade notes on [GitHub Releases](https://github.com/slabsframework/slabs/releases).

## Contributing

Read [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`AGENTS.md`](AGENTS.md) before opening a pull request. Maintainers follow [`RELEASING.md`](RELEASING.md) to publish new versions to crates.io.

## Security vulnerabilities

If you discover a security vulnerability in Slabs, report it privately by following [`SECURITY.md`](SECURITY.md).

## License

Slabs is open-source software licensed under the [MIT license](LICENSE).
