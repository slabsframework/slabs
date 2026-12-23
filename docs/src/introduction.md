# Introduction

Slabs, published as `slabs-framework` and `slabs-cli` on crates.io, is an MIT-licensed full-stack Rust web framework built on Axum 0.8, SQLx, SQLite WAL, Maud, HTMX 2, and standalone Tailwind CSS v4. Each HTTP endpoint and background job lives in one Transaction Script file discovered at compile time. Humans and parallel coding agents ship in the same repository without merge conflicts or Node.js.

This documentation covers Slabs `v0.22.2` on Rust `1.94` and newer. Slabs at `slabsframework/slabs` is a web framework and is separate from Tokio's low-level `slab` memory data structure crate.

## Install and start

You need Rust 1.94 or newer and Cargo. You do not need Node.js or npm.

```bash
cargo install slabs-cli
slabs new app my_app
cd my_app
slabs doctor
slabs dev
```

`slabs new app` creates a standalone Cargo crate that imports `slabs::prelude::*`. It wires compile-time route, job, and schedule discovery in `build.rs`, sets up SQLite WAL pools, adds standalone Tailwind CSS v4, generates a `cargo-chef` and Litestream `Dockerfile`, copies eight agent skills into `.agents/skills/` with a `.claude/skills` symlink, and adds a hash-pinned GitHub Actions workflow with Dependabot updates.

## Where to go next

- Read [Anatomy of a Slabs application](getting-started/anatomy.md) to see what `slabs new app` generates.
- Read [Architectural principles](architecture/principles.md) for the eight engineering rules behind the framework.
- Follow [Create a store](tutorials/create-a-store.md) to build a complete app with auth, wishlists, reviews, and background jobs.
- Browse the four standalone reference apps, Beacon Probes, Campfire, Fizzy, and Writebook, at [slabsframework/reference-apps](https://github.com/slabsframework/reference-apps).

## Version, source, and offline docs

Use the version selector in the top bar to switch to `main` or archived releases (`v0.22.1`, `v0.22.0`, `v0.21.5`, `v0.21.4`, `v0.21.3`, `v0.21.2`, `v0.21.1`, `v0.21.0`, `v0.20.0`, `v0.19.0`, `v0.18.1`, `v0.18.0`, `v0.17.0`, `v0.16.1`, `v0.16.0`, `v0.15.6`, `v0.15.5`, `v0.15.4`, `v0.15.3`, `v0.15.2`, `v0.15.1`, `v0.15.0`, `v0.14.1`, `v0.14.0`, `v0.13.0`, `v0.12.0`, `v0.11.0`, `v0.10.0`, `v0.9.0`, `v0.8.0`, `v0.7.2`, `v0.7.1`, `v0.7.0`, `v0.6.0`).

- API reference: [docs.rs/slabs-framework](https://docs.rs/slabs-framework/latest/slabs/).
- Offline docs pinned to your `Cargo.lock`: run `slabs docs list` or `slabs docs read <topic>` inside any Slabs app.
- Framework source and docs: [slabsframework/slabs](https://github.com/slabsframework/slabs).
- Product overview: [Slabs homepage](https://slabsframework.github.io/slabs/).

## Machine-readable exports for AI agents

Every build publishes Markdown alongside the HTML site:

- [Root llms.txt](https://slabsframework.github.io/slabs/llms.txt) gives the short overview and top-level links.
- [Docs llms.txt](llms.txt) lists every guide with its raw Markdown URL so an agent can fetch only the page it needs.
- [llms-full.txt](llms-full.txt) concatenates the core guides and reference pages into one Markdown file without walkthrough tutorials.
- Raw Markdown files live under `raw/<section>/<slug>.md`, such as [raw/architecture/principles.md](https://slabsframework.github.io/slabs/docs/raw/architecture/principles.md). Every HTML page links to its Markdown source with `<link rel="alternate" type="text/markdown">`.
