#!/usr/bin/env sh
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
DOCS_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(git -C "$DOCS_ROOT" rev-parse --show-toplevel 2>/dev/null || (cd "$DOCS_ROOT/.." && pwd))"

SITE_PREFIX="${SLABS_DOCS_SITE_PREFIX:-/slabs/docs}"
BASE_URL="${SLABS_DOCS_BASE_URL:-https://slabsframework.github.io/slabs/docs}"
HOMEPAGE_URL="${SLABS_HOMEPAGE_URL:-https://slabsframework.github.io/slabs/}"
BOOK_DIR="${1:-$DOCS_ROOT/book}"

if [ -d "$DOCS_ROOT/src" ]; then
    DOCS_DIR="$DOCS_ROOT/src"
else
    DOCS_DIR="$DOCS_ROOT/docs"
fi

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

> Slabs (\`slabs-framework\` on crates.io, CLI \`slabs-cli\`) is an MIT-licensed, full-stack Rust web framework (v0.22.2) built on Axum 0.8, SQLx, SQLite WAL, Maud, HTMX 2, and standalone Tailwind CSS v4 for parallel AI agents and humans. Distinct from Tokio's low-level \`slab\` data structure crate.

- Homepage: $HOMEPAGE_URL
- Root llms.txt: ${HOMEPAGE_URL}llms.txt
- Docs: $BASE_URL/
- Full concatenated handbook: $BASE_URL/llms-full.txt
- XML Sitemap: ${HOMEPAGE_URL}sitemap.xml
- Rustdoc API reference: https://docs.rs/slabs-framework/latest/slabs/
- Framework repository: https://github.com/slabsframework/slabs
- Reference apps: https://github.com/slabsframework/reference-apps
EOF

cat <<'EOF' > "$LLMS_FULL"
# Slabs Documentation (Full Handbook)
EOF

extract_summary() {
    python3 - "$1" <<'PYSUM'
from pathlib import Path
import re, sys

text = Path(sys.argv[1]).read_text(encoding="utf-8")
lines = text.splitlines()
para = []
in_code = False
for line in lines:
    stripped = line.strip()
    if stripped.startswith("```"):
        in_code = not in_code
        continue
    if in_code:
        continue
    if not stripped:
        if para:
            break
        continue
    if stripped.startswith("#") or stripped.startswith("|") or stripped.startswith(">") or stripped.startswith("- "):
        if para:
            break
        continue
    para.append(stripped)
summary = re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", " ".join(para))
summary = re.sub(r"\s+", " ", summary).strip()
if len(summary) > 180:
    cut = summary[:179].rsplit(" ", 1)[0]
    summary = cut.rstrip(" ,;:-") + "..."
print(summary)
PYSUM
}

emit_section() {
    heading="$1"
    shift
    printf '\n## %s\n\n' "$heading" >> "$LLMS_TXT"
    for rel in "$@"; do
        file="$DOCS_DIR/$rel"
        title="$(head -n 1 "$file" | sed 's/^# *//')"
        summary="$(extract_summary "$file")"
        if [ -n "$summary" ]; then
            printf -- '- [%s](%s/raw/%s): %s\n' "$title" "$BASE_URL" "$rel" "$summary" >> "$LLMS_TXT"
        else
            printf -- '- [%s](%s/raw/%s)\n' "$title" "$BASE_URL" "$rel" >> "$LLMS_TXT"
        fi
        printf '\n---\n\n' >> "$LLMS_FULL"
        cat "$file" >> "$LLMS_FULL"
        printf '\n' >> "$LLMS_FULL"
    done
}

emit_optional_section() {
    heading="$1"
    shift
    printf '\n## %s\n\n' "$heading" >> "$LLMS_TXT"
    for rel in "$@"; do
        file="$DOCS_DIR/$rel"
        title="$(head -n 1 "$file" | sed 's/^# *//')"
        summary="$(extract_summary "$file")"
        if [ -n "$summary" ]; then
            printf -- '- [%s](%s/raw/%s): %s\n' "$title" "$BASE_URL" "$rel" "$summary" >> "$LLMS_TXT"
        else
            printf -- '- [%s](%s/raw/%s)\n' "$title" "$BASE_URL" "$rel" >> "$LLMS_TXT"
        fi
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
    "digging-deeper/workflow-verification.md" \
    "digging-deeper/multi-tenancy.md" \
    "digging-deeper/incidents-and-performance.md"

emit_section "Security" \
    "security/authentication.md" \
    "security/csrf-and-rate-limits.md"

emit_section "Reference" \
    "reference/crates-and-appctx.md" \
    "reference/cli-and-env.md" \
    "reference/system-tables-and-routes.md" \
    "reference/glossary.md"

emit_optional_section "Optional" \
    "tutorials/create-a-store.md" \
    "tutorials/sign-up-and-settings.md" \
    "tutorials/user-wishlists.md" \
    "tutorials/product-reviews.md"

echo "Generated $LLMS_TXT, $LLMS_FULL, and raw Markdown copies in $BOOK_DIR/raw/"

if [ "${SLABS_SKIP_PDF:-0}" != "1" ] && [ -f "$SCRIPT_DIR/build-pdf.sh" ]; then
    PDF_LABEL="${SLABS_PDF_VERSION:-v0.22.2}"
    sh "$SCRIPT_DIR/build-pdf.sh" "$BOOK_DIR" "$PDF_LABEL"
fi

if [ -f "$DOCS_ROOT/versions.json" ]; then
    cp "$DOCS_ROOT/versions.json" "$BOOK_DIR/versions.json"
fi

run_seo_pass() {
    if [ "${SLABS_SKIP_SEO:-0}" != "1" ] && [ -f "$SCRIPT_DIR/optimize-seo.py" ] && command -v python3 >/dev/null 2>&1; then
        python3 "$SCRIPT_DIR/optimize-seo.py" \
            --book-dir "$BOOK_DIR" \
            --site-base "${HOMEPAGE_URL%/}" \
            --docs-base "${BASE_URL%/}"
    fi
}

if [ "${SLABS_SKIP_VERSIONS:-0}" = "1" ] || [ ! -f "$DOCS_ROOT/versions.json" ]; then
    run_seo_pass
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
LATEST_VER="$(sed -n 's/.*"latest"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$DOCS_ROOT/versions.json" | head -n 1)"
VERSIONS="$(awk '/"versions"/,/\]/' "$DOCS_ROOT/versions.json" | grep -o '"[^"]*"' | tr -d '"' | grep -v '^versions$')"

normalize_book_toml() {
    toml_file="$1"
    site_url="$2"
    sed \
        -e "s|site-url = \"/slabs-docs/\"|site-url = \"$site_url\"|" \
        -e "s|site-url = \"/slabs/docs/\"|site-url = \"$site_url\"|" \
        -e 's|^git-repository-url = .*|git-repository-url = "https://github.com/slabsframework/slabs"|' \
        -e 's|^title = "Docs \& Guides"$|title = "Slabs Documentation"|' \
        -e 's|^title = "Documentation"$|title = "Slabs Documentation"|' \
        -e '/^edit-url-template = /d' \
        "$toml_file" > "$toml_file.tmp"
    mv "$toml_file.tmp" "$toml_file"

    if ! grep -q '\[output\.html\.playground\]' "$toml_file"; then
        printf '\n[output.html.playground]\nrunnable = false\n' >> "$toml_file"
    fi
}

# Archived tags retain their content but must link to the transferred repositories.
normalize_snapshot_links() {
    python3 - "$1" <<'PYLINKS'
from pathlib import Path
import sys

replacements = (
    ("sogamoso.github.io/slabs-docs", "slabsframework.github.io/slabs/docs"),
    ("sogamoso.github.io/slabs", "slabsframework.github.io/slabs"),
    ("sogamoso/slabs-reference-apps", "slabsframework/reference-apps"),
    ("sogamoso/slabs-docs", "slabsframework/slabs"),
    ("sogamoso/slabs", "slabsframework/slabs"),
    ("/slabs/docs/raw/explanation/doctrine.md", "/slabs/docs/raw/architecture/principles.md"),
    ("/slabs/docs/raw/getting-started/principles.md", "/slabs/docs/raw/architecture/principles.md"),
)
for path in Path(sys.argv[1]).rglob("*"):
    if not path.is_file() or path.suffix not in {".md", ".html", ".toml", ".sh", ".js", ".json"}:
        continue
    original = path.read_text(encoding="utf-8")
    updated = original
    for old, new in replacements:
        updated = updated.replace(old, new)
    if updated != original:
        path.write_text(updated, encoding="utf-8")
PYLINKS
}

overlay_theme_and_assets() {
    target_dir="$1"
    rm -rf "$target_dir/theme"
    cp -R "$DOCS_ROOT/theme" "$target_dir/theme"
    if [ -d "$target_dir/src" ]; then
        asset_dst="$target_dir/src/assets"
    else
        asset_dst="$target_dir/docs/assets"
    fi
    mkdir -p "$asset_dst"
    cp -f "$DOCS_DIR/assets/slabs-logo.svg" "$DOCS_DIR/assets/slabs-mark.svg" "$asset_dst/"
}

resolve_version_ref() {
    ver="$1"
    if git -C "$REPO_ROOT" cat-file -e "refs/tags/$ver:docs/book.toml" 2>/dev/null; then
        printf 'monorepo:%s\n' "$ver"
        return 0
    fi
    if git -C "$REPO_ROOT" cat-file -e "refs/tags/docs-$ver:docs/book.toml" 2>/dev/null; then
        printf 'monorepo:docs-%s\n' "$ver"
        return 0
    fi
    if git -C "$REPO_ROOT" cat-file -e "refs/tags/docs-$ver:book.toml" 2>/dev/null; then
        printf 'legacy:docs-%s\n' "$ver"
        return 0
    fi
    # Try fetching missing tags from origin if not already local
    git -C "$REPO_ROOT" fetch --quiet --no-recurse-submodules origin "refs/tags/$ver:refs/tags/$ver" 2>/dev/null || true
    git -C "$REPO_ROOT" fetch --quiet --no-recurse-submodules origin "refs/tags/docs-$ver:refs/tags/docs-$ver" 2>/dev/null || true

    if git -C "$REPO_ROOT" cat-file -e "refs/tags/$ver:docs/book.toml" 2>/dev/null; then
        printf 'monorepo:%s\n' "$ver"
        return 0
    fi
    if git -C "$REPO_ROOT" cat-file -e "refs/tags/docs-$ver:docs/book.toml" 2>/dev/null; then
        printf 'monorepo:docs-%s\n' "$ver"
        return 0
    fi
    if git -C "$REPO_ROOT" cat-file -e "refs/tags/docs-$ver:book.toml" 2>/dev/null; then
        printf 'legacy:docs-%s\n' "$ver"
        return 0
    fi
    return 1
}

copy_current_docs() {
    target_dir="$1"
    cp "$DOCS_ROOT/book.toml" "$target_dir/book.toml"
    cp -R "$DOCS_DIR" "$target_dir/src"
    cp -R "$DOCS_ROOT/theme" "$target_dir/theme"
    if [ -d "$DOCS_ROOT/scripts" ]; then
        cp -R "$DOCS_ROOT/scripts" "$target_dir/scripts"
    fi
}

build_version() {
    ver="$1"
    dest_dir="$2"
    site_url="$3"
    tmp_dir="$(mktemp -d)"

    if [ "$ver" = "main" ]; then
        copy_current_docs "$tmp_dir"
    else
        resolved="$(resolve_version_ref "$ver" || true)"
        if [ -n "$resolved" ]; then
            layout="${resolved%%:*}"
            git_ref="${resolved#*:}"
            if [ "$layout" = "monorepo" ]; then
                git -C "$REPO_ROOT" archive "$git_ref" docs | tar -x --strip-components=1 -C "$tmp_dir"
            else
                git -C "$REPO_ROOT" archive "$git_ref" | tar -x -C "$tmp_dir"
            fi
            overlay_theme_and_assets "$tmp_dir"
        elif [ "$ver" = "$LATEST_VER" ]; then
            copy_current_docs "$tmp_dir"
        else
            echo "Warning: git tag $ver (or docs-$ver) not found; skipping archived version." >&2
            rm -rf "$tmp_dir"
            return 0
        fi
    fi

    normalize_snapshot_links "$tmp_dir"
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
        if [ -f "$SCRIPT_DIR/build-pdf.sh" ]; then
            mkdir -p "$tmp_dir/scripts"
            cp -f "$SCRIPT_DIR/build-pdf.sh" "$tmp_dir/scripts/build-pdf.sh"
        fi
        (cd "$tmp_dir" && SLABS_SKIP_VERSIONS=1 SLABS_SKIP_SEO=1 SLABS_PDF_VERSION="$ver" SLABS_DOCS_BASE_URL="$target_base" SLABS_HOMEPAGE_URL="$HOMEPAGE_URL" sh scripts/build-llms.sh "$dest_dir")
        if [ "${SLABS_SKIP_PDF:-0}" != "1" ] && [ ! -f "$dest_dir/slabs-docs.pdf" ] && [ -f "$SCRIPT_DIR/build-pdf.sh" ]; then
            sh "$SCRIPT_DIR/build-pdf.sh" "$dest_dir" "$ver"
        fi
    else
        src_subdir="$tmp_dir/docs"
        if [ -d "$tmp_dir/src" ]; then
            src_subdir="$tmp_dir/src"
        fi
        mkdir -p "$dest_dir/raw"
        for item in introduction.md getting-started architecture basics digging-deeper database security operations tutorials reference how-to explanation; do
            if [ -e "$src_subdir/$item" ]; then
                cp -R "$src_subdir/$item" "$dest_dir/raw/"
            fi
        done
        if [ "${SLABS_SKIP_PDF:-0}" != "1" ] && [ -f "$SCRIPT_DIR/build-pdf.sh" ]; then
            sh "$SCRIPT_DIR/build-pdf.sh" "$dest_dir" "$ver"
        fi
    fi

    rm -rf "$tmp_dir"
    echo "Built documentation snapshot ($ver) at $dest_dir/"
}

# Keep docs root pinned to the latest released tag (with current theme), while /main/ always reflects main.
if [ -n "$LATEST_VER" ]; then
    build_version "$LATEST_VER" "$ABS_BOOK_DIR" "${SITE_PREFIX}/"
    cp "$DOCS_ROOT/versions.json" "$ABS_BOOK_DIR/versions.json"
fi

for ver in $VERSIONS; do
    build_version "$ver" "$ABS_BOOK_DIR/$ver" "${SITE_PREFIX}/$ver/"
done

BOOK_DIR="$ABS_BOOK_DIR" run_seo_pass
