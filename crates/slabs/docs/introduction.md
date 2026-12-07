# Introduction

Slabs is an MIT-licensed Rust web framework built around self-contained route files, raw SQL (SQLite-first behind a `#[non_exhaustive]` `DbAdapter` seam built for future PostgreSQL, MySQL, and other SQL adapters), explicit transactions, and server-rendered HTML. This site documents Slabs `v0.15.6`. For the project overview, visit the [Slabs homepage](https://slabsframework.github.io/slabs/).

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

## Version and source

This documentation covers Slabs `v0.15.6`. Use the version selector in the top bar to switch to `main` or archived releases such as `v0.15.5`, `v0.15.4`, `v0.15.3`, `v0.15.2`, `v0.15.1`, `v0.15.0`, `v0.14.1`, `v0.14.0`, `v0.13.0`, `v0.12.0`, `v0.11.0`, `v0.10.0`, `v0.9.0`, `v0.8.0`, `v0.7.2`, `v0.7.1`, `v0.7.0`, or `v0.6.0`.

- Rustdoc API reference for every crate, struct, trait, and method lives on [docs.rs/slabs-framework](https://docs.rs/slabs-framework/latest/slabs/).
- Offline version-matched Markdown guides ship inside the `slabs-framework` crate. Run `slabs docs path`, `slabs docs list`, or `slabs docs read <topic>` inside any Slabs app to read the exact documentation pinned in `Cargo.lock`.
- Framework source lives at [slabsframework/slabs](https://github.com/slabsframework/slabs).
- Reference applications live at [slabsframework/reference-apps](https://github.com/slabsframework/reference-apps).
- Documentation source lives under [`docs/`](https://github.com/slabsframework/slabs/tree/main/docs) in `slabsframework/slabs`.

## Machine-readable exports for AI agents

Every build publishes plain-text Markdown exports alongside the HTML site:

- [llms.txt](llms.txt) lists every documentation page with its raw Markdown URL.
- [llms-full.txt](llms-full.txt) concatenates the full documentation handbook into one Markdown file.
- Individual raw Markdown files live under `raw/<section>/<slug>.md`, such as [raw/architecture/principles.md](https://slabsframework.github.io/slabs/docs/raw/architecture/principles.md).
