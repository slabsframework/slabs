#!/usr/bin/env sh
# Package UI guidance with the CLI; skills/ remains the authoring source.
set -eu
ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
MODE="${1:---sync}"
case "$MODE" in --sync|--check) ;; *) echo "Usage: $0 [--sync | --check]" >&2; exit 1 ;; esac
for skill in build-ui verify-ui verify-workflow; do
    source_dir="$ROOT/skills/$skill"
    target_dir="$ROOT/crates/slabs-cli/skills/$skill"
    if [ "$MODE" = --check ]; then
        diff -ru "$source_dir" "$target_dir"
    else
        test -d "$source_dir"
        rm -rf "$target_dir"
        mkdir -p "$target_dir"
        cp -R "$source_dir/." "$target_dir/"
    fi
done
