# AGENTS.md

This repository builds the static documentation site for the [Slabs](https://github.com/sogamoso/slabs) Rust web framework with [mdBook](https://rust-lang.github.io/mdBook/) and deploys it to GitHub Pages.

## Structure

- `book.toml` configures mdBook (`hash-files = false`), URL redirects, and custom theme assets.
- `versions.json` lists the latest release and every archived version built under `book/<version>/`.
- `docs/SUMMARY.md` defines the collapsible sidebar across `introduction.md` and eight sections: `getting-started/`, `architecture/`, `basics/`, `database/`, `digging-deeper/`, `security/`, `tutorials/`, and `reference/`.
- `theme/head.hbs`, `theme/custom.css`, and `theme/theme-switcher.js` implement pre-paint theme sync, the 3-state System/Light/Dark toggle, collapsible sidebar sections, Homepage link, version selector, outdated-version banner, and page footer.
- `scripts/build-llms.sh` copies raw Markdown to `book/raw/`, generates `book/llms.txt` and `book/llms-full.txt`, runs `scripts/build-pdf.sh` for `book/slabs-docs.pdf`, and builds versioned snapshots from git tags.
- `.github/workflows/deploy.yml` builds and deploys `book/` to GitHub Pages on every push to `main`.

## Authoring rules

1. Update docs to fix mistakes, add missing coverage or better examples, or reflect a new `sogamoso/slabs` release.
2. Place each page in its matching topic section (`getting-started/`, `architecture/`, `basics/`, `database/`, `digging-deeper/`, `security/`, `tutorials/`, or `reference/`).
3. Register every new or reordered Markdown file in both `docs/SUMMARY.md` and `scripts/build-llms.sh`.
4. Add a redirect in `book.toml` whenever you rename or move an existing page.
5. Verify every API signature, CLI command, table name, and environment variable against `sogamoso/slabs`.
6. Follow [`CONTRIBUTING.md`](CONTRIBUTING.md): sentence-case headings, active voice, straight quotes, no em or en dashes, and no marketing filler.

## Commands

```bash
# Install pinned mdBook binary
mise install

# Build static site, agent files, PDF, and versioned snapshots
mise exec -- mdbook build
sh scripts/build-llms.sh book

# Preview locally with live reload
mise exec -- mdbook serve --open
```
