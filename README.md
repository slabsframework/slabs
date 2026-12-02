# Slabs documentation

Static documentation site for the [Slabs](https://github.com/sogamoso/slabs) Rust web framework, built with [`mdBook`](https://rust-lang.github.io/mdBook/) and hosted on GitHub Pages.

- **Live website:** [sogamoso.github.io/slabs-docs](https://sogamoso.github.io/slabs-docs/)
- **Agent endpoints:** [`llms.txt`](https://sogamoso.github.io/slabs-docs/llms.txt) and [`llms-full.txt`](https://sogamoso.github.io/slabs-docs/llms-full.txt)
- **Framework repository:** [`sogamoso/slabs`](https://github.com/sogamoso/slabs)
- **Example apps (Campfire, Fizzy, Writebook):** [`sogamoso/slabs-examples`](https://github.com/sogamoso/slabs-examples)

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

All 14 pages in `docs/` follow the [Diataxis](https://diataxis.fr/) framework:

| Quadrant | Directory | Topics |
| --- | --- | --- |
| Tutorials | `docs/tutorials/` | Building your first Slabs app; live SSE updates with HTMX and Idiomorph. |
| How-to guides | `docs/how-to/` | Atomic transactions and jobs, authentication and rate limits, compile-time SQL and PostgreSQL, Slabs agent skills, formatting and linting in CI. |
| Reference | `docs/reference/` | Workspace crates and `AppCtx`, CLI commands and environment variables, SQLite system tables, built-in routes, middleware, and error codes. |
| Explanation | `docs/explanation/` | Why Transaction Scripts fit parallel AI agents, SQLite WAL split pools, HTML over the wire, Glossary, and Architecture Decision Records. |

## Agent-friendly static exports

After `mdbook build`, `scripts/build-llms.sh` writes plain-text files into the static GitHub Pages output:

- `/llms.txt`: structured index linking every page's raw Markdown URL.
- `/llms-full.txt`: single concatenated Markdown handbook for one-shot context loading.
- `/raw/<section>/<slug>.md`: raw Markdown source for every page.

## Deployment

Pushes to `main` run [`.github/workflows/deploy.yml`](.github/workflows/deploy.yml), which builds the site with `mdBook` 0.5.4, runs `scripts/build-llms.sh`, and deploys `book/` via `actions/deploy-pages`.

## Contributing

Read [`AGENTS.md`](AGENTS.md) before editing docs. Run `mise exec -- mdbook build && sh scripts/build-llms.sh book` before opening a pull request.

## License

MIT. See [`LICENSE`](LICENSE).
