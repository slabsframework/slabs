# Introduction

Slabs (`slabs-framework` on crates.io, CLI `slabs-cli`) is an MIT-licensed, full-stack Rust web framework built on Axum 0.8, SQLx, SQLite WAL, Maud, HTMX 2, and standalone Tailwind CSS v4. Each HTTP endpoint and background job lives in one self-contained Transaction Script file discovered at compile time, enabling humans and dozens of parallel AI coding agents to ship without merge conflicts or Node.js.

This site documents Slabs `v0.21.2`. Slabs (`slabsframework/slabs`) is a full-stack web framework and is separate from Tokio's low-level `slab` memory data structure crate. For the high-level overview, visit the [Slabs homepage](https://slabsframework.github.io/slabs/).

## Slabs at a glance

| Capability | Slabs implementation |
| --- | --- |
| License & release | MIT License, `v0.21.2`, Rust MSRV `1.94` |
| Architecture | One file per HTTP endpoint (`slabs/<feature>/<action>.rs`) and background job (`jobs/<name>.rs`) with compile-time discovery via `slabs-build` (no `routes.rs`, `models/`, `controllers/`, or `services/`) |
| HTTP & routing | Axum 0.8 (`{param}` syntax), typed `routes::*` URL builders, `SlabJson`/`SlabForm`/`SlabQuery`, `HtmlOrJson`, gzip/brotli, ULID `X-Request-Id`, graceful `SIGTERM` drain |
| Database & SQL | Parameterized SQLx raw SQL on SQLite WAL split pools (16 readers, 1 `BEGIN IMMEDIATE` writer, off-path checkpointer) behind a `#[non_exhaustive]` `DbAdapter` seam built for future PostgreSQL and MySQL adapters |
| Frontend (zero Node.js) | Compile-time `maud!` HTML templates, standalone Tailwind CSS v4, vendored Basecoat UI, HTMX 2, HTMX SSE, Idiomorph, Alpine.js 3, and safe `html::render_markdown` |
| Auth & security | Async Argon2id, `__Host-slabs_session` cookies, 6-char magic links, Bearer tokens, Fetch Metadata CSRF, rate limiting, AES-256-GCM, signed URLs, and `unsafe_code = "forbid"` |
| Jobs, real-time & ops | Stateright-verified SQLite job queue (`enqueue_in_tx`), auto-discovered schedules, SSE & WebSockets with `Presence`, HMAC webhooks, streaming blobs, `slabs_incidents`, latency histograms, and Kamal/Fly/VPS templates |
| Agent & quality tooling | Root `AGENTS.md`, 8 Agent Skills in `.agents/skills/`, offline `slabs docs read`, offline SQL & `--strict-explain` checks, `slabs verify ui` (Bombadil), and Stateright app workflow verification |

## Prerequisites

Slabs requires Rust 1.94 or newer and Cargo. You do not need Node.js or npm to compile styles or client assets.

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

`slabs new app` creates a standalone Cargo package that depends on `slabs-framework` and imports its symbols as `slabs::prelude::*`. The generated project includes compile-time route, job, and schedule discovery in `build.rs`, a SQLite WAL database setup, a `Dockerfile` with `cargo-chef` and Litestream, standalone Tailwind CSS v4 compilation without Node.js, eight agent skills in `.agents/skills/` with a `.claude/skills` symlink, a GitHub Actions CI workflow that pins every action to a commit hash, and a Dependabot config that proposes new hashes.

## Version and source

This documentation covers Slabs `v0.21.2`. Use the version selector in the top bar to switch to `main` or archived releases such as `v0.21.1`, `v0.21.0`, `v0.20.0`, `v0.19.0`, `v0.18.1`, `v0.18.0`, `v0.17.0`, `v0.16.1`, `v0.16.0`, `v0.15.6`, `v0.15.5`, `v0.15.4`, `v0.15.3`, `v0.15.2`, `v0.15.1`, `v0.15.0`, `v0.14.1`, `v0.14.0`, `v0.13.0`, `v0.12.0`, `v0.11.0`, `v0.10.0`, `v0.9.0`, `v0.8.0`, `v0.7.2`, `v0.7.1`, `v0.7.0`, or `v0.6.0`.

- Rustdoc API reference for every crate, struct, trait, and method lives on [docs.rs/slabs-framework](https://docs.rs/slabs-framework/latest/slabs/).
- Offline version-matched Markdown guides ship inside the `slabs-framework` crate. Run `slabs docs path`, `slabs docs list`, or `slabs docs read <topic>` inside any Slabs app to read the exact documentation pinned in `Cargo.lock`.
- Framework source lives at [slabsframework/slabs](https://github.com/slabsframework/slabs).
- Four complete reference applications (Beacon Probes, Campfire, Fizzy, and Writebook) live at [slabsframework/reference-apps](https://github.com/slabsframework/reference-apps).
- Documentation source lives under [`docs/`](https://github.com/slabsframework/slabs/tree/main/docs) in `slabsframework/slabs`.

## Machine-readable exports for AI agents

Every build publishes plain-text Markdown exports alongside the HTML site:

- [Root llms.txt](https://slabsframework.github.io/slabs/llms.txt) provides a concise overview of Slabs, key facts, and top-level links.
- [Docs llms.txt](llms.txt) lists every documentation page with its summary and raw Markdown URL.
- [llms-full.txt](llms-full.txt) concatenates the full documentation handbook into one Markdown file.
- Individual raw Markdown files live under `raw/<section>/<slug>.md`, such as [raw/architecture/principles.md](https://slabsframework.github.io/slabs/docs/raw/architecture/principles.md), and every HTML documentation page links to its Markdown counterpart via `<link rel="alternate" type="text/markdown">`.
