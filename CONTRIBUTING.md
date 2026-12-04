# Contributing to Slabs documentation

This guide explains when to update the documentation, how pages are organized, how to verify builds and tutorial code locally, how to publish a new documentation version, and the writing rules for this repository.

## When to contribute

Agent-written contributions are welcome and encouraged. Pull requests are welcome whenever they improve accuracy or clarity:

- **Fix mistakes:** Correct inaccurate API signatures, wrong CLI flags, outdated environment variables, broken links, or mismatched SQL and HTML snippets.
- **Add missing documentation:** Document existing framework capabilities, configuration options, error codes, or operational workflows that are not yet covered.
- **Write better examples:** Replace incomplete snippets with clear, runnable examples and co-located tests, especially in `docs/tutorials/`.
- **Update for a new release:** Update affected guides, version metadata, and release tags when a new [`sogamoso/slabs`](https://github.com/sogamoso/slabs) version warrants documentation changes.

Ground every change in the real framework source code and keep all examples aligned with the [architectural principles](docs/architecture/principles.md). Verify every crate name, function signature, CLI flag, SQLite table, and environment variable against `sogamoso/slabs`, and do not document unimplemented APIs.

## Local setup and builds

Install the pinned `mdBook` binary with [mise](https://mise.jdx.dev/):

```bash
mise install
```

Run the local preview server with live reload on `http://localhost:3000`:

```bash
mise exec -- mdbook serve --open
```

Build the static HTML book quickly while editing:

```bash
mise exec -- mdbook build
```

Run the full production build, including `llms.txt`, `llms-full.txt`, raw Markdown copies in `book/raw/`, the light-theme PDF (`book/slabs-docs.pdf` via `scripts/build-pdf.sh`), and archived version snapshots:

```bash
mise exec -- mdbook build
sh scripts/build-llms.sh book
```

Pass `SLABS_SKIP_PDF=1 sh scripts/build-llms.sh book` when testing locally without headless Chrome installed.

## Documentation layout

Documentation pages live in `docs/` across `docs/introduction.md` and eight topic directories matching the collapsible sidebar in `docs/SUMMARY.md`:

- `docs/introduction.md` covers prerequisites, CLI installation, version and source links, and machine-readable exports (`llms.txt` and `llms-full.txt`).
- `docs/getting-started/` covers anatomy of a Slabs application, configuration, agent skills, development and CI, and deployment.
- `docs/architecture/` covers the eight architectural principles, directory structure and Transaction Scripts, and the request lifecycle.
- `docs/basics/` covers routing and slabs, server-rendered HTML and frontend libraries, and real-time SSE and WebSockets.
- `docs/database/` covers raw SQL, migrations, `schema.sql`, and SQLite WAL split pools.
- `docs/digging-deeper/` covers atomic transactions, background jobs, blobs, webhooks, incident tracking, and performance.
- `docs/security/` covers authentication, sessions, magic links, Bearer tokens, CSRF protection, signed tokens, flash banners, and rate limits.
- `docs/tutorials/` contains the four progressive Store tutorials (`create-a-store.md`, `sign-up-and-settings.md`, `user-wishlists.md`, and `product-reviews.md`).
- `docs/reference/` covers workspace crates and `AppCtx`, CLI commands and environment variables, system tables, built-in routes, middleware, error codes, and the glossary.

## Adding, moving, or updating pages

Complete every step below before opening a pull request:

1. Register any new or reordered page in both `docs/SUMMARY.md` and `scripts/build-llms.sh` so the sidebar, `llms.txt`, and `llms-full.txt` stay in sync.
2. Add a redirect entry under `[output.html.redirect]` in `book.toml` whenever you rename or move an existing URL so external links do not break.
3. Keep `hash-files = false` under `[output.html]` in `book.toml` so cached HTML pages on GitHub Pages do not 404 on CSS or JavaScript across deploys.
4. Verify every crate name, Rust API call, CLI flag, SQLite table, and environment variable against `sogamoso/slabs`.
5. When editing any tutorial in `docs/tutorials/`, run the affected tutorial steps in a clean `slabs new app store` directory and verify `slabs fmt`, `slabs doctor`, and `slabs check --no-docs --strict-explain` pass with zero errors and zero warnings.
6. Run `mise exec -- mdbook build` (and `sh scripts/build-llms.sh book` for structural or release changes) and confirm no internal links are broken.

## Publishing a new documentation version

Versioned builds use `versions.json` and git tags on this repository. Cut a new documentation version whenever a new `sogamoso/slabs` release introduces new features, API changes, or behavior changes that warrant a versioned snapshot:

1. Update the changed guides in `docs/`, update the version string in `docs/introduction.md`, `docs/reference/crates-and-appctx.md`, `scripts/build-llms.sh`, and `README.md`, and update `DEFAULT_VERSIONS` in `theme/theme-switcher.js`.
2. Add the new semver tag to the top of `versions` and set `latest` in `versions.json`.
3. Commit the changes on `main` and tag the release commit with the matching semver tag (for example `git tag v0.10.0`).
4. Push the tag **before** pushing `main` (`git push origin v0.10.0 && git push origin main`) so the GitHub Actions deploy triggered by `main` checks out the updated tag when building the root site and `/<latest>/`.
5. Sync the updated Markdown files from `docs/` into `crates/slabs/docs/` (and regenerate `crates/slabs/docs/INDEX.md`) in `sogamoso/slabs` before publishing `slabs-framework` to crates.io so `slabs docs read <topic>` ships matching offline guides.

During CI and local builds, `scripts/build-llms.sh` builds the latest tag at both the site root and `/<latest>/`, builds `main` at `/main/`, checks out every older tag listed in `versions.json` via `git archive` with the current `theme/` directory overlaid so archived versions share the same navigation controls and version banner, and generates `slabs-docs.pdf` via `scripts/build-pdf.sh`.

## Prose rules

Write direct technical documentation and avoid marketing copy:

- Use plain, concrete language and name exact commands, files, types, and numbers.
- Use active voice and keep one idea per sentence.
- Use sentence case for all headings.
- Use straight quotes.
- Do not use em dashes, en dashes, or hyphens as dashes. Use a comma or a period instead.
- Do not use filler openers, promotional adjectives, or decorative emojis.
