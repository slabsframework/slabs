# Introduction

Slabs is an MIT-licensed Rust web framework built around self-contained route files, raw SQLite queries, explicit transactions, and server-rendered HTML. This site documents Slabs `v0.9.0`, starting with Getting Started, Architectural Principles, The Basics, and Digging Deeper, followed by Database, Security, Tutorials, and Reference. For the project overview, visit the [Slabs homepage](https://sogamoso.github.io/slabs-website/).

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

`slabs new app` creates a standalone Cargo package that depends on `slabs-framework` and imports its symbols as `slabs::prelude::*`. The generated project includes compile-time route, job, and schedule discovery in `build.rs`, a SQLite WAL database setup, a `Dockerfile` with `cargo-chef` and Litestream, Tailwind CSS compilation without Node.js, agent skills in `.agents/skills/` with a `.claude/skills` symlink, and a GitHub Actions CI workflow.

## Navigating the documentation

- **Getting Started:** [Anatomy of a Slabs application](getting-started/anatomy.md), [Configuration](getting-started/configuration.md), [Agentic development](getting-started/agent-skills.md), [Development and CI](getting-started/development.md), and [Deployment](getting-started/deployment.md).
- **Architectural Principles:** [The eight principles](architecture/principles.md), [Directory structure](architecture/directory-structure.md), and [Request lifecycle](architecture/request-lifecycle.md).
- **The Basics:** [Routing and slabs](basics/routing-and-slabs.md), [Server HTML and frontend](basics/html-and-frontend.md), and [Real-time SSE and WebSockets](basics/realtime.md).
- **Digging Deeper:** [Transactions, jobs, and blobs](digging-deeper/transactions-and-jobs.md) and [Incidents and performance](digging-deeper/incidents-and-performance.md).
- **Database and Security:** [SQLite WAL split pools](database/sqlite-wal.md), [Raw SQL, migrations, and schema](database/sql-and-migrations.md), and [Authentication, CSRF, and rate limits](security/authentication.md).
- **Tutorials:** Build a complete Store application step by step across [Create a store](tutorials/create-a-store.md), [Sign up and settings](tutorials/sign-up-and-settings.md), [User wishlists](tutorials/user-wishlists.md), and [Product reviews](tutorials/product-reviews.md).
- **Reference:** [Workspace crates and AppCtx](reference/crates-and-appctx.md), [CLI commands and environment](reference/cli-and-env.md), [System tables, routes, and errors](reference/system-tables-and-routes.md), and [Glossary](reference/glossary.md).

## Version and source

This documentation covers Slabs `v0.9.0`. Use the version selector in the top bar to switch to `main` or archived releases such as `v0.8.0`, `v0.7.2`, `v0.7.1`, `v0.7.0`, or `v0.6.0`.

- Rustdoc API reference for every crate, struct, trait, and method lives on [docs.rs/slabs-framework](https://docs.rs/slabs-framework/latest/slabs/).
- Offline version-matched Markdown guides ship inside the `slabs-framework` crate. Run `slabs docs path`, `slabs docs list`, or `slabs docs read <topic>` inside any Slabs app to read the exact documentation pinned in `Cargo.lock`.
- Framework source lives at [sogamoso/slabs](https://github.com/sogamoso/slabs).
- Reference applications live at [sogamoso/slabs-reference-apps](https://github.com/sogamoso/slabs-reference-apps).
- Documentation source lives at [sogamoso/slabs-docs](https://github.com/sogamoso/slabs-docs).

## Machine-readable exports for AI agents

Every build publishes plain-text Markdown exports alongside the HTML site:

- [llms.txt](llms.txt) lists every documentation page with its raw Markdown URL.
- [llms-full.txt](llms-full.txt) concatenates the full documentation handbook into one Markdown file.
- Individual raw Markdown files live under `raw/<section>/<slug>.md`, such as [raw/architecture/principles.md](https://sogamoso.github.io/slabs-docs/raw/architecture/principles.md).
