#!/usr/bin/env sh
set -eu

MODE="${1:---dry-run}"

# Topological dependency order for all 16 workspace crates.
CRATES="
slabs-assets
slabs-build
slabs-core
slabs-realtime
slabs-db
slabs-auth
slabs-cache
slabs-cli
slabs-jobs
slabs-mail
slabs-storage
slabs-html
slabs-webhooks
slabs-http
slabs-test
slabs-framework
"

workspace_version() {
  awk '
    /^\[workspace\.package\]/ { in_section = 1; next }
    /^\[/ { in_section = 0 }
    in_section && /^version[[:space:]]*=/ {
      gsub(/.*"|".*/, "")
      print
      exit
    }
  ' Cargo.toml
}

run_checks() {
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
  cargo test --doc --workspace
  cargo nextest run --workspace
}

publish_idempotent() {
  if [ -z "${CARGO_REGISTRY_TOKEN:-}" ]; then
    echo "error: set CARGO_REGISTRY_TOKEN before publishing" >&2
    exit 1
  fi

  VERSION="$(workspace_version)"
  if [ -z "$VERSION" ]; then
    echo "error: could not determine workspace.package.version from Cargo.toml" >&2
    exit 1
  fi

  echo "Publishing Slabs workspace crates v${VERSION} (skipping already-published versions)..."
  for pkg in $CRATES; do
    STATUS="$(curl -s -o /dev/null -w "%{http_code}" -A "slabs-release-script" "https://crates.io/api/v1/crates/${pkg}/${VERSION}")"
    if [ "$STATUS" = "200" ]; then
      echo "==> Skipping ${pkg}@${VERSION} (already published on crates.io)"
      continue
    fi

    echo "==> Publishing ${pkg}@${VERSION}..."
    cargo publish -p "$pkg"
    # Give crates.io sparse index a moment to settle before dependent crates verify.
    sleep 5
  done
}

case "$MODE" in
  --dry-run)
    echo "Running crates.io workspace publish dry-run..."
    run_checks
    cargo publish --workspace --dry-run
    ;;
  --publish)
    run_checks
    publish_idempotent
    ;;
  --publish-only)
    publish_idempotent
    ;;
  *)
    echo "Usage: $0 [--dry-run | --publish | --publish-only]" >&2
    exit 1
    ;;
esac
