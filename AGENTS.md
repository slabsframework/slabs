# AGENTS.md

This repository builds the static documentation site for the [Slabs](https://github.com/sogamoso/slabs) Rust web framework with [`mdBook`](https://rust-lang.github.io/mdBook/) and deploys it to GitHub Pages.

## Structure

- `book.toml`: mdBook configuration (`src = "docs"`, output directory `book/`).
- `docs/SUMMARY.md`: Sidebar table of contents organized into the four Diataxis quadrants (`tutorials/`, `how-to/`, `reference/`, `explanation/`).
- `scripts/build-llms.sh`: Post-build script that copies raw Markdown to `book/raw/` and generates `book/llms.txt` and `book/llms-full.txt` for AI coding agents.
- `.github/workflows/deploy.yml`: Builds and deploys `book/` to GitHub Pages on every push to `main`.

## Authoring rules

1. Follow the Diataxis quadrant of the target file (Tutorial, How-to, Reference, or Explanation).
2. Register every new Markdown file in both `docs/SUMMARY.md` and `scripts/build-llms.sh`.
3. Verify every API signature, CLI command, table name, and environment variable against `sogamoso/slabs`.
4. Keep prose direct and concrete: sentence-case headings, active voice, no em or en dashes, no filler vocabulary.

## Commands

```bash
# Install pinned mdBook binary
mise install

# Build static site and static agent files (book/llms.txt, book/llms-full.txt, book/raw/)
mise exec -- mdbook build
sh scripts/build-llms.sh book

# Preview locally with live reload
mise exec -- mdbook serve --open
```
