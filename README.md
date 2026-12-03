# Slabs documentation

Static documentation site for the [Slabs](https://github.com/sogamoso/slabs) Rust web framework (`v0.7.0`), built with [`mdBook`](https://rust-lang.github.io/mdBook/) and hosted on GitHub Pages.

- Live website: [sogamoso.github.io/slabs-docs](https://sogamoso.github.io/slabs-docs/)
- Agent endpoints: [`llms.txt`](https://sogamoso.github.io/slabs-docs/llms.txt) and [`llms-full.txt`](https://sogamoso.github.io/slabs-docs/llms-full.txt)
- Framework repository: [`sogamoso/slabs`](https://github.com/sogamoso/slabs)
- Reference apps (Campfire, Fizzy, Writebook): [`sogamoso/slabs-examples`](https://github.com/sogamoso/slabs-examples)

## Quickstart

Install the pinned `mdBook` binary with [mise](https://mise.jdx.dev/), then build or serve the site locally:

```bash
mise install

# Serve locally with live reload at http://localhost:3000
mise exec -- mdbook serve --open

# Build production static output + llms.txt + llms-full.txt + raw Markdown
mise exec -- mdbook build
sh scripts/build-llms.sh book
```

## Documentation layout

All 16 Diataxis pages in `docs/` follow the [Diataxis](https://diataxis.fr/) layout:

| Quadrant | Directory | Topics |
| --- | --- | --- |
| Tutorials | `docs/tutorials/` | Building your first Slabs app; live SSE updates with HTMX, Idiomorph, and online presence. |
| How-to guides | `docs/how-to/` | Atomic transactions, Optimistic Offline Lock, auto-discovered job schedules, per-slab body limits, and streaming blobs; auth/CSRF/rate limits; offline `[sql]` schema and `?`/`.bind` validation, clean domain-only `schema.sql`, compile-time `sqlx::query!`, FTS5 escaping, and the SQLite `DbAdapter` boundary; five Slabs agent skills; incident tracking and performance; `slabs check` (`--changed`, `--slab`, `--explain`, `--verbose`, `possible-idor`, fail-on-zero-tests), `slabs manifest --diff`, and `slabs dev --ephemeral`; and production deployment with `slabs deploy init`, container-built Tailwind v4, Litestream, and automatic housekeeping. |
| Reference | `docs/reference/` | All 16 workspace crates and `AppCtx`, CLI subcommands and environment variables, SQLite system tables, built-in routes, middleware stack, and error codes. |
| Explanation | `docs/explanation/` | The Slabs doctrine, why Transaction Scripts work for parallel AI agents, SQLite WAL split pools, HTML over the wire, Glossary, and Architecture Decision Records. |

## Theme and branding

The site uses two themes (Light and Dark, plus System default) styled strictly from the Rust Foundation Brand Guide (`#1E2650`, `#D34516`, `#28607F`, `#67737A`, `#61784D`) in `theme/custom.css`, paired with the carved-stencil `SLABS` wordmark and responsive monochrome Rust Orange favicon (`theme/favicon.svg`).

## Agent-friendly static exports

After `mdbook build`, `scripts/build-llms.sh` writes plain-text files into the static GitHub Pages output:

- `/llms.txt` lists every page with its raw Markdown URL.
- `/llms-full.txt` concatenates the full documentation handbook for one-shot context loading.
- `/raw/<section>/<slug>.md` contains the raw Markdown source for every page.

## Deployment

Pushes to `main` run [`.github/workflows/deploy.yml`](.github/workflows/deploy.yml), which builds the site with `mdBook` 0.5.4, runs `scripts/build-llms.sh`, and deploys `book/` via `actions/deploy-pages`.

## Contributing

Read [`AGENTS.md`](AGENTS.md) before editing docs. Run `mise exec -- mdbook build && sh scripts/build-llms.sh book` before opening a pull request.

## License

MIT. See [`LICENSE`](LICENSE).
