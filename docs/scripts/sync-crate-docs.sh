#!/usr/bin/env sh
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
DOCS_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$DOCS_ROOT/.." && pwd)"
SRC_DIR="$DOCS_ROOT/src"
CRATE_DOCS_DIR="$REPO_ROOT/crates/slabs/docs"

MODE="${1:---sync}"

SECTIONS="getting-started architecture basics database digging-deeper security tutorials reference"

if [ "$MODE" = "--check" ]; then
    diff -u "$SRC_DIR/introduction.md" "$CRATE_DOCS_DIR/introduction.md"
    for dir in $SECTIONS; do
        diff -ru "$SRC_DIR/$dir" "$CRATE_DOCS_DIR/$dir"
    done
    echo "OK: crates/slabs/docs/ matches docs/src/"
    exit 0
fi

if [ "$MODE" != "--sync" ]; then
    echo "Usage: $0 [--sync | --check]" >&2
    exit 1
fi

cp "$SRC_DIR/introduction.md" "$CRATE_DOCS_DIR/introduction.md"
for dir in $SECTIONS; do
    rm -rf "$CRATE_DOCS_DIR/$dir"
    cp -R "$SRC_DIR/$dir" "$CRATE_DOCS_DIR/$dir"
done
echo "Synced docs/src/ -> crates/slabs/docs/ (refresh crates/slabs/docs/INDEX.md if pages were added or renamed)."
