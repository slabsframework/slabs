#!/usr/bin/env sh
set -eu

BASE_URL="${SLABS_DOCS_BASE_URL:-https://sogamoso.github.io/slabs-docs}"
BOOK_DIR="${1:-book}"
DOCS_DIR="docs"

mkdir -p "$BOOK_DIR/raw"
cp -R \
    "$DOCS_DIR/introduction.md" \
    "$DOCS_DIR/getting-started" \
    "$DOCS_DIR/architecture" \
    "$DOCS_DIR/basics" \
    "$DOCS_DIR/digging-deeper" \
    "$DOCS_DIR/database" \
    "$DOCS_DIR/security" \
    "$DOCS_DIR/tutorials" \
    "$DOCS_DIR/reference" \
    "$BOOK_DIR/raw/"

LLMS_TXT="$BOOK_DIR/llms.txt"
LLMS_FULL="$BOOK_DIR/llms-full.txt"

cat <<EOF > "$LLMS_TXT"
# Slabs Documentation

> MIT-licensed, batteries-included Rust web framework (v0.10.0) built for parallel AI agents and humans.

- Site: $BASE_URL/
- Homepage: https://sogamoso.github.io/slabs-website/
- Full concatenated handbook: $BASE_URL/llms-full.txt
- Framework repository: https://github.com/sogamoso/slabs
- Reference apps: https://github.com/sogamoso/slabs-reference-apps
EOF

cat <<'EOF' > "$LLMS_FULL"
# Slabs Documentation (Full Handbook)
EOF

emit_section() {
    heading="$1"
    shift
    printf '\n## %s\n\n' "$heading" >> "$LLMS_TXT"
    for rel in "$@"; do
        file="$DOCS_DIR/$rel"
        title="$(head -n 1 "$file" | sed 's/^# *//')"
        printf -- '- [%s](%s/raw/%s)\n' "$title" "$BASE_URL" "$rel" >> "$LLMS_TXT"
        printf '\n---\n\n' >> "$LLMS_FULL"
        cat "$file" >> "$LLMS_FULL"
        printf '\n' >> "$LLMS_FULL"
    done
}

emit_section "Getting Started" \
    "introduction.md" \
    "getting-started/anatomy.md" \
    "getting-started/configuration.md" \
    "getting-started/agent-skills.md" \
    "getting-started/development.md" \
    "getting-started/deployment.md"

emit_section "Architectural Principles" \
    "architecture/principles.md" \
    "architecture/directory-structure.md" \
    "architecture/request-lifecycle.md"

emit_section "The Basics" \
    "basics/routing-and-slabs.md" \
    "basics/html-and-frontend.md" \
    "basics/realtime.md"

emit_section "Database" \
    "database/sql-and-migrations.md" \
    "database/sqlite-wal.md"

emit_section "Digging Deeper" \
    "digging-deeper/transactions-and-jobs.md" \
    "digging-deeper/incidents-and-performance.md"

emit_section "Security" \
    "security/authentication.md"

emit_section "Tutorials" \
    "tutorials/create-a-store.md" \
    "tutorials/sign-up-and-settings.md" \
    "tutorials/user-wishlists.md" \
    "tutorials/product-reviews.md"

emit_section "Reference" \
    "reference/crates-and-appctx.md" \
    "reference/cli-and-env.md" \
    "reference/system-tables-and-routes.md" \
    "reference/glossary.md"

echo "Generated $LLMS_TXT, $LLMS_FULL, and raw Markdown copies in $BOOK_DIR/raw/"

if [ "${SLABS_SKIP_PDF:-0}" != "1" ] && [ -f "scripts/build-pdf.sh" ]; then
    PDF_LABEL="${SLABS_PDF_VERSION:-v0.10.0}"
    sh scripts/build-pdf.sh "$BOOK_DIR" "$PDF_LABEL"
fi

if [ -f "versions.json" ]; then
    cp "versions.json" "$BOOK_DIR/versions.json"
fi

if [ "${SLABS_SKIP_VERSIONS:-0}" = "1" ] || [ ! -f "versions.json" ]; then
    exit 0
fi

MDBOOK_BIN="${MDBOOK_BIN:-mdbook}"
if ! command -v "$MDBOOK_BIN" >/dev/null 2>&1; then
    if command -v mise >/dev/null 2>&1; then
        MDBOOK_BIN="$(mise which mdbook 2>/dev/null || true)"
    fi
fi

if [ -z "$MDBOOK_BIN" ] || ! command -v "$MDBOOK_BIN" >/dev/null 2>&1; then
    echo "Warning: mdbook not found in PATH; skipping versioned builds." >&2
    exit 0
fi

ABS_BOOK_DIR="$(cd "$BOOK_DIR" && pwd)"
LATEST_VER="$(sed -n 's/.*"latest"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' versions.json | head -n 1)"
VERSIONS="$(awk '/"versions"/,/\]/' versions.json | grep -o '"[^"]*"' | tr -d '"' | grep -v '^versions$')"

normalize_book_toml() {
    toml_file="$1"
    site_url="$2"
    sed \
        -e "s|site-url = \"/slabs-docs/\"|site-url = \"$site_url\"|" \
        -e 's|^title = "Slabs Documentation"$|title = "Docs \& Guides"|' \
        -e 's|^title = "Documentation"$|title = "Docs \& Guides"|' \
        -e '/^edit-url-template = /d' \
        "$toml_file" > "$toml_file.tmp"
    mv "$toml_file.tmp" "$toml_file"

    if ! grep -q '\[output\.html\.playground\]' "$toml_file"; then
        printf '\n[output.html.playground]\nrunnable = false\n' >> "$toml_file"
    fi
}

build_version() {
    ver="$1"
    dest_dir="$2"
    site_url="$3"
    tmp_dir="$(mktemp -d)"

    if [ "$ver" = "main" ]; then
        cp book.toml "$tmp_dir/book.toml"
        cp -R docs "$tmp_dir/docs"
        cp -R theme "$tmp_dir/theme"
        if [ -d scripts ]; then
            cp -R scripts "$tmp_dir/scripts"
        fi
    else
        if ! git rev-parse -q --verify "refs/tags/$ver" >/dev/null 2>&1; then
            git fetch --quiet --no-recurse-submodules origin "refs/tags/$ver:refs/tags/$ver" 2>/dev/null || true
        fi
        if git rev-parse -q --verify "refs/tags/$ver" >/dev/null 2>&1; then
            git archive "$ver" | tar -x -C "$tmp_dir"
            rm -rf "$tmp_dir/theme"
            cp -R theme "$tmp_dir/theme"
            mkdir -p "$tmp_dir/docs/assets"
            cp -f docs/assets/slabs-logo.svg docs/assets/slabs-mark.svg "$tmp_dir/docs/assets/"
        elif [ "$ver" = "$LATEST_VER" ]; then
            cp book.toml "$tmp_dir/book.toml"
            cp -R docs "$tmp_dir/docs"
            cp -R theme "$tmp_dir/theme"
            if [ -d scripts ]; then
                cp -R scripts "$tmp_dir/scripts"
            fi
        else
            echo "Warning: git tag $ver not found; skipping archived version." >&2
            rm -rf "$tmp_dir"
            return 0
        fi
    fi

    normalize_book_toml "$tmp_dir/book.toml" "$site_url"

    if [ "$dest_dir" != "$ABS_BOOK_DIR" ]; then
        rm -rf "$dest_dir"
    fi
    "$MDBOOK_BIN" build "$tmp_dir" -d "$dest_dir"

    if [ -f "$tmp_dir/scripts/build-llms.sh" ]; then
        target_base="$BASE_URL"
        if [ "$dest_dir" != "$ABS_BOOK_DIR" ]; then
            target_base="$BASE_URL/$ver"
        fi
        # Ensure current build-pdf.sh is available even for archived tags
        if [ -f "scripts/build-pdf.sh" ]; then
            mkdir -p "$tmp_dir/scripts"
            cp -f "scripts/build-pdf.sh" "$tmp_dir/scripts/build-pdf.sh"
        fi
        (cd "$tmp_dir" && SLABS_SKIP_VERSIONS=1 SLABS_PDF_VERSION="$ver" SLABS_DOCS_BASE_URL="$target_base" sh scripts/build-llms.sh "$dest_dir")
        if [ ! -f "$dest_dir/slabs-docs.pdf" ] && [ -f "scripts/build-pdf.sh" ]; then
            sh scripts/build-pdf.sh "$dest_dir" "$ver"
        fi
    else
        mkdir -p "$dest_dir/raw"
        for item in introduction.md getting-started architecture basics digging-deeper database security operations tutorials reference how-to explanation; do
            if [ -e "$tmp_dir/docs/$item" ]; then
                cp -R "$tmp_dir/docs/$item" "$dest_dir/raw/"
            fi
        done
        if [ -f "scripts/build-pdf.sh" ]; then
            sh scripts/build-pdf.sh "$dest_dir" "$ver"
        fi
    fi

    rm -rf "$tmp_dir"
    echo "Built documentation snapshot ($ver) at $dest_dir/"
}

# Keep root `/` pinned to the latest released tag (with current theme), while `/main/` always reflects main.
if [ -n "$LATEST_VER" ]; then
    if ! git rev-parse -q --verify "refs/tags/$LATEST_VER" >/dev/null 2>&1; then
        git fetch --quiet --no-recurse-submodules origin "refs/tags/$LATEST_VER:refs/tags/$LATEST_VER" 2>/dev/null || true
    fi
    if git rev-parse -q --verify "refs/tags/$LATEST_VER" >/dev/null 2>&1; then
        build_version "$LATEST_VER" "$ABS_BOOK_DIR" "/slabs-docs/"
        cp "versions.json" "$ABS_BOOK_DIR/versions.json"
    fi
fi

for ver in $VERSIONS; do
    build_version "$ver" "$ABS_BOOK_DIR/$ver" "/slabs-docs/$ver/"
done
