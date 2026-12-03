# Contributing to Slabs documentation

This guide explains how to edit pages, verify builds locally, publish a new documentation version, and follow the writing rules for this repository.

## Local setup

Install the pinned `mdBook` binary with [mise](https://mise.jdx.dev/):

```bash
mise install
```

Run the local preview server with live reload on `http://localhost:3000`:

```bash
mise exec -- mdbook serve --open
```

Run the full production build, including `llms.txt`, `llms-full.txt`, raw Markdown copies, and versioned snapshots:

```bash
mise exec -- mdbook build
sh scripts/build-llms.sh book
```

## Adding or updating pages

Documentation pages live in `docs/` under six topic directories:

- `docs/getting-started/` covers installation tutorials, principles, directory layout, local checks, CI, and deployment.
- `docs/basics/` covers server-rendered HTML, frontend libraries, SSE, and WebSockets.
- `docs/database/` covers SQLite WAL split pools, raw SQL, migrations, schema syncing, transactions, background jobs, and blobs.
- `docs/security/` covers authentication, CSRF protection, and rate limits.
- `docs/operations/` covers incident tracking, metrics, and agent skills.
- `docs/reference/` covers workspace crates, `AppCtx`, CLI commands, environment variables, system tables, built-in routes, and the glossary.

When you add, rename, or move a page, complete every step below:

1. Register the page in `docs/SUMMARY.md`.
2. Register the page in `scripts/build-llms.sh` so `llms.txt` and `llms-full.txt` include it.
3. Add a redirect entry under `[output.html.redirect]` in `book.toml` whenever you rename or move an existing URL.
4. Verify every crate name, CLI flag, SQLite table, and environment variable against `sogamoso/slabs`.
5. Run `mise exec -- mdbook build && sh scripts/build-llms.sh book` and check that no internal links are broken.

## Publishing a new documentation version

Versioned builds use `versions.json` and git tags on this repository:

1. Update the pages in `docs/`, the version string in `docs/introduction.md`, `scripts/build-llms.sh`, and `README.md`, and the default fallback version in `theme/theme-switcher.js`.
2. Add the new version to the top of `versions` and set `latest` in `versions.json`.
3. Commit the changes on `main`.
4. Tag the release commit with the matching semver tag, for example `git tag v0.7.3`, and push both `main` and the tag.

During CI and local builds, `scripts/build-llms.sh` builds the latest version at both the site root and `/<latest>/`, and checks out every older tag listed in `versions.json` via `git archive` with the current `theme/` directory overlaid so archived versions share the same navigation controls and version banner.

## Prose rules

Write direct technical documentation and avoid marketing copy:

- Use plain, concrete language and name exact commands, files, types, and numbers.
- Use active voice and keep one idea per sentence.
- Use sentence case for all headings.
- Use straight quotes.
- Do not use em dashes, en dashes, or hyphens as dashes. Use a comma or a period instead.
- Do not use filler openers, promotional adjectives, or decorative emojis.
