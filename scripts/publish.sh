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
  sed -n '/^\[workspace\.package\]/,/^\[/{
    s/^version[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p
  }' Cargo.toml | head -n 1
}

# crates.io limits how fast existing crates can take new versions and answers HTTP 429 until the
# limit resets, so a 16-crate release can hit it partway through.
PUBLISH_MAX_ATTEMPTS="${PUBLISH_MAX_ATTEMPTS:-10}"
PUBLISH_RETRY_DELAY_SECS="${PUBLISH_RETRY_DELAY_SECS:-60}"

is_published() {
  STATUS="$(curl -s -o /dev/null -w "%{http_code}" -A "slabs-release-script" "https://crates.io/api/v1/crates/$1/$2")"
  [ "$STATUS" = "200" ]
}

publish_with_retry() {
  pkg="$1"
  version="$2"
  attempt=1
  while :; do
    if OUTPUT="$(cargo publish -p "$pkg" 2>&1)"; then
      printf '%s\n' "$OUTPUT"
      return 0
    fi
    printf '%s\n' "$OUTPUT" >&2
    if is_published "$pkg" "$version"; then
      echo "==> ${pkg}@${version} is on crates.io despite the error above; continuing"
      return 0
    fi
    if ! printf '%s' "$OUTPUT" | grep -q 'status 429'; then
      return 1
    fi
    if [ "$attempt" -ge "$PUBLISH_MAX_ATTEMPTS" ]; then
      echo "error: crates.io still rate limited ${pkg} after ${attempt} attempts" >&2
      return 1
    fi
    echo "==> crates.io rate limited ${pkg}; retrying in ${PUBLISH_RETRY_DELAY_SECS}s (attempt ${attempt} of ${PUBLISH_MAX_ATTEMPTS})"
    sleep "$PUBLISH_RETRY_DELAY_SECS"
    attempt=$((attempt + 1))
  done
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
    if is_published "$pkg" "$VERSION"; then
      echo "==> Skipping ${pkg}@${VERSION} (already published on crates.io)"
      continue
    fi

    echo "==> Publishing ${pkg}@${VERSION}..."
    publish_with_retry "$pkg" "$VERSION"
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
