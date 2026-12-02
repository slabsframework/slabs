#!/usr/bin/env sh
set -eu

MODE="${1:---dry-run}"

case "$MODE" in
  --dry-run)
    echo "Running crates.io workspace publish dry-run..."
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
    cargo test --doc --workspace
    cargo nextest run --workspace
    cargo publish --workspace --dry-run
    ;;
  --publish)
    if [ -z "${CARGO_REGISTRY_TOKEN:-}" ]; then
      echo "error: set CARGO_REGISTRY_TOKEN before running --publish" >&2
      exit 1
    fi
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
    cargo test --doc --workspace
    cargo nextest run --workspace
    cargo publish --workspace
    ;;
  *)
    echo "Usage: $0 [--dry-run | --publish]" >&2
    exit 1
    ;;
esac
