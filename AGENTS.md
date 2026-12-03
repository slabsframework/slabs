# AGENTS.md

This repository builds the static documentation site for the [Slabs](https://github.com/sogamoso/slabs) Rust web framework with [mdBook](https://rust-lang.github.io/mdBook/) and deploys it to GitHub Pages.

## Structure

- `book.toml` configures mdBook, redirects, and custom theme assets.
- `versions.json` lists the latest release and every archived version built under `book/<version>/`.
- `docs/SUMMARY.md` defines the sidebar across six sections: `getting-started/`, `basics/`, `database/`, `security/`, `operations/`, and `reference/`.
- `theme/head.hbs`, `theme/custom.css`, and `theme/theme-switcher.js` implement the pre-paint theme sync, single Light/Dark toggle, Homepage link, version selector, and outdated-version notice banner.
- `scripts/build-llms.sh` copies raw Markdown to `book/raw/`, generates `book/llms.txt` and `book/llms-full.txt`, and builds archived version snapshots from git tags.
- `.github/workflows/deploy.yml` builds and deploys `book/` to GitHub Pages on every push to `main`.

## Authoring rules

1. Place each page in its matching topic section (`getting-started/`, `basics/`, `database/`, `security/`, `operations/`, or `reference/`).
2. Register every new Markdown file in both `docs/SUMMARY.md` and `scripts/build-llms.sh`.
3. Add a redirect in `book.toml` whenever you rename or move an existing page.
4. Verify every API signature, CLI command, table name, and environment variable against `sogamoso/slabs`.
5. Follow [`CONTRIBUTING.md`](CONTRIBUTING.md): sentence-case headings, active voice, straight quotes, no em or en dashes, and no marketing filler.

## Commands

```bash
# Install pinned mdBook binary
mise install

# Build static site, agent files, and versioned snapshots
mise exec -- mdbook build
sh scripts/build-llms.sh book

# Preview locally with live reload
mise exec -- mdbook serve --open
```
