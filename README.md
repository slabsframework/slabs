# Slabs documentation

Static documentation site for the [Slabs](https://github.com/sogamoso/slabs) Rust web framework, version `v0.7.2`, built with [mdBook](https://rust-lang.github.io/mdBook/) and deployed to GitHub Pages.

- Documentation site lives at [sogamoso.github.io/slabs-docs](https://sogamoso.github.io/slabs-docs/).
- Project homepage lives at [sogamoso.github.io/slabs-website](https://sogamoso.github.io/slabs-website/).
- Agent exports live at [llms.txt](https://sogamoso.github.io/slabs-docs/llms.txt) and [llms-full.txt](https://sogamoso.github.io/slabs-docs/llms-full.txt).
- Framework source lives at [sogamoso/slabs](https://github.com/sogamoso/slabs).
- Example applications live at [sogamoso/slabs-examples](https://github.com/sogamoso/slabs-examples).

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
| Getting Started | `docs/getting-started/` | First app tutorial, Slabs principles, directory structure and Transaction Scripts, development checks and CI, deployment and PWA. |
| The Basics | `docs/basics/` | Server-rendered HTML with Maud, Tailwind v4, Basecoat, HTMX, Idiomorph, and Alpine; real-time SSE and WebSockets. |
| Database | `docs/database/` | SQLite WAL split pools and `BEGIN IMMEDIATE`, raw SQL verification and migrations, atomic transactions, background jobs, and streaming blobs. |
| Security | `docs/security/` | Argon2id sessions, magic links, Bearer tokens, Fetch Metadata CSRF checks, and rate limits. |
| Operations and AI Agents | `docs/operations/` | Incident tracking, bug reports, `/_slabs/metrics`, and bundled agent skills. |
| Reference | `docs/reference/` | Workspace crates and `AppCtx`, CLI commands and environment variables, system tables and built-in routes, and Glossary. |

## Versioned builds and theming

`versions.json` defines the latest release and archived versions (`v0.7.2`, `v0.7.1`, `v0.7.0`, and `v0.6.0`). After `mdbook build`, `scripts/build-llms.sh` writes `book/versions.json`, builds versioned snapshots under `book/<version>/` from git tags with the current `theme/` overlaid, and generates `llms.txt`, `llms-full.txt`, and `raw/` Markdown copies.

The theme follows the Rust Foundation palette (`#1E2650`, `#D34516`, `#28607F`, `#67737A`, and `#61784D`) in `theme/custom.css`. An inline script in `theme/head.hbs` selects Light or Dark mode from `localStorage` or `prefers-color-scheme` before first paint, and `theme/theme-switcher.js` mounts the top-bar Homepage link, version selector, Light/Dark toggle, and outdated-version notice banner.

## Deployment

Pushes to `main` run [`.github/workflows/deploy.yml`](.github/workflows/deploy.yml), which builds the site with `mdBook` 0.5.4, runs `sh scripts/build-llms.sh book`, and deploys `book/` via `actions/deploy-pages`.

## Contributing

Read [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`AGENTS.md`](AGENTS.md) before opening a pull request.

## License

MIT. See [`LICENSE`](LICENSE).
