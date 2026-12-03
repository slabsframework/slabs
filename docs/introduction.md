# Slabs documentation

Slabs is an MIT-licensed Rust web framework built around self-contained route files, raw SQLite queries, explicit transactions, and server-rendered HTML. This site documents Slabs `v0.9.0` across six sections: Getting Started, The Basics, Database, Security, Operations and AI Agents, and Reference. For the project overview, visit the [Slabs homepage](https://sogamoso.github.io/slabs-website/).

## Prerequisites

Slabs requires Rust 1.85 or newer and Cargo. You do not need Node.js or npm to compile styles or client assets.

## Installation

Install `slabs-cli` from crates.io:

```bash
cargo install slabs-cli
```

Generate a new application, verify the local toolchain, and start the development server:

```bash
slabs new app my_app
cd my_app
slabs doctor
slabs dev
```

`slabs new app` creates a standalone Cargo package that depends on `slabs-framework` and imports its symbols as `slabs::prelude::*`. The generated project includes compile-time route, job, and schedule discovery in `build.rs`, a SQLite WAL database setup, a `Dockerfile` with `cargo-chef` and Litestream, Tailwind CSS v4 compilation without Node.js, agent skills in `.agents/skills/` with a `.claude/skills` symlink, and a GitHub Actions CI workflow.

## Navigating the documentation

- [Build your first app](getting-started/first-app.md) creates a project, adds a SQLite migration and two route slabs with co-located tests, and starts `slabs dev`.
- [Architectural principles](getting-started/principles.md) explains the eight engineering choices behind Slabs.
- [Directory structure](getting-started/directory-structure.md) explains how route files, background jobs, migrations, and `schema.sql` fit together.
- [Development and CI](getting-started/development.md) documents `slabs check`, static security scanning, offline SQL checks, and parallel tests.
- [Deployment](getting-started/deployment.md) covers `SLABS_ENV=production`, health probes, Litestream backups, and rollbacks.
- [Server HTML and frontend](basics/html-and-frontend.md) and [Real-time SSE and WebSockets](basics/realtime.md) cover Maud templates, Tailwind v4, Basecoat, HTMX, Idiomorph, Alpine, and live updates.
- [SQLite WAL split pools](database/sqlite-wal.md), [Raw SQL, migrations, and schema](database/sql-and-migrations.md), and [Transactions, jobs, and blobs](database/transactions-and-jobs.md) cover SQLite pools, `BEGIN IMMEDIATE` transactions, background jobs, and blob streaming.
- [Authentication, CSRF, and rate limits](security/authentication.md) covers session cookies, magic links, Bearer tokens, Fetch Metadata CSRF checks, and per-IP rate limits.
- [Incidents, bug reports, and metrics](operations/incidents-and-performance.md) and [Agent skills and workflows](operations/agent-skills.md) cover `slabs_incidents`, `/_slabs/metrics`, and bundled agent skills.
- [Workspace crates and AppCtx](reference/crates-and-appctx.md), [CLI commands and environment](reference/cli-and-env.md), [System tables, routes, and errors](reference/system-tables-and-routes.md), and [Glossary](reference/glossary.md) document crate APIs, CLI flags, environment variables, and SQLite system tables.

## Version and source

This documentation covers Slabs `v0.9.0`. Use the version selector in the top bar to switch to `main` or archived releases such as `v0.8.0`, `v0.7.2`, `v0.7.1`, `v0.7.0`, or `v0.6.0`.

- Offline version-matched Markdown guides ship inside the `slabs-framework` crate. Run `slabs docs path`, `slabs docs list`, or `slabs docs read <topic>` inside any Slabs app to read the exact documentation pinned in `Cargo.lock`.
- Framework source lives at [sogamoso/slabs](https://github.com/sogamoso/slabs).
- Reference applications live at [sogamoso/slabs-reference-apps](https://github.com/sogamoso/slabs-reference-apps).
- Documentation source lives at [sogamoso/slabs-docs](https://github.com/sogamoso/slabs-docs).

## Machine-readable exports for AI agents

Every build publishes plain-text Markdown exports alongside the HTML site:

- [llms.txt](llms.txt) lists every documentation page with its raw Markdown URL.
- [llms-full.txt](llms-full.txt) concatenates the full documentation handbook into one Markdown file.
- Individual raw Markdown files live under `raw/<section>/<slug>.md`, such as [raw/getting-started/principles.md](https://sogamoso.github.io/slabs-docs/raw/getting-started/principles.md).
