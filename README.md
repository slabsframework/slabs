<p align="left">
  <a href="https://sogamoso.github.io/slabs-website/">
    <img src="docs/assets/slabs-logo.svg" alt="Slabs" height="48" />
  </a>
</p>

# Documentation

Static documentation site for the [Slabs](https://github.com/sogamoso/slabs) Rust web framework, version `v0.9.0`, built with [mdBook](https://rust-lang.github.io/mdBook/) and deployed to GitHub Pages.

- Documentation site lives at [sogamoso.github.io/slabs-docs](https://sogamoso.github.io/slabs-docs/).
- Project homepage lives at [sogamoso.github.io/slabs-website](https://sogamoso.github.io/slabs-website/).
- Agent exports live at [llms.txt](https://sogamoso.github.io/slabs-docs/llms.txt) and [llms-full.txt](https://sogamoso.github.io/slabs-docs/llms-full.txt).
- Framework source lives at [sogamoso/slabs](https://github.com/sogamoso/slabs).
- Reference applications live at [sogamoso/slabs-reference-apps](https://github.com/sogamoso/slabs-reference-apps).

## Quickstart

Install the pinned `mdBook` binary with [mise](https://mise.jdx.dev/), then build or serve the site locally:

```bash
mise install

# Serve locally with live reload at http://localhost:3000
mise exec -- mdbook serve --open

# Build production static output, agent exports, and versioned snapshots
mise exec -- mdbook build
sh scripts/build-llms.sh book
```

## Documentation layout

Pages in `docs/` are grouped into six topic sections:

| Section | Directory | Topics |
| --- | --- | --- |
| Getting Started | `docs/getting-started/` | First app walkthrough, eight Slabs principles, directory structure, local checks and CI, and production deployment. |
| The Basics | `docs/basics/` | Server HTML with Maud, Tailwind v4, Basecoat, HTMX, Idiomorph, Alpine, and live SSE and WebSocket updates. |
| Database | `docs/database/` | SQLite WAL split pools, raw SQL verification, migrations, domain `schema.sql`, atomic transactions, jobs, and streaming blobs. |
| Security | `docs/security/` | Sessions, magic links, Bearer tokens, key rotation, Fetch Metadata CSRF, and rate limits. |
| Operations and AI Agents | `docs/operations/` | Runtime incidents, user bug reports, per-route metrics, offline docs CLI, and bundled agent skills. |
| Reference | `docs/reference/` | All 16 workspace crates and `AppCtx`, CLI subcommands, environment variables, SQLite system tables, error codes, and glossary. |

## Versioned snapshots and agent exports

`scripts/build-llms.sh` writes plain-text exports and versioned snapshots into `book/`:

- `/llms.txt` lists every documentation page with its raw Markdown URL.
- `/llms-full.txt` concatenates the full documentation into one file.
- `/raw/<section>/<slug>.md` contains the raw Markdown source for every page.
- `/versions.json` and `/<version>/` serve archived snapshots (`v0.9.0`, `v0.8.0`, `v0.7.2`, `v0.7.1`, `v0.7.0`, `v0.6.0`), `/main/` reflects the `main` branch, and `/` serves the latest release.

## Deployment and contributing

Pushes to `main` run [`.github/workflows/deploy.yml`](.github/workflows/deploy.yml), which builds the site with `mdBook` 0.5.4, runs `scripts/build-llms.sh`, and deploys `book/` via `actions/deploy-pages`. Read [`CONTRIBUTING.md`](CONTRIBUTING.md) before opening a pull request.
