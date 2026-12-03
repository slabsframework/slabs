#!/usr/bin/env sh
set -eu

BASE_URL="${SLABS_DOCS_BASE_URL:-https://sogamoso.github.io/slabs-docs}"
BOOK_DIR="${1:-book}"
DOCS_DIR="docs"

mkdir -p "$BOOK_DIR/raw"
cp -R "$DOCS_DIR/tutorials" "$DOCS_DIR/how-to" "$DOCS_DIR/reference" "$DOCS_DIR/explanation" "$BOOK_DIR/raw/"

LLMS_TXT="$BOOK_DIR/llms.txt"
LLMS_FULL="$BOOK_DIR/llms-full.txt"

cat <<EOF > "$LLMS_TXT"
# Slabs Documentation

> MIT-licensed, batteries-included Rust web framework (v0.7.2) built for parallel AI agents and humans.

- Site: $BASE_URL/
- Full concatenated handbook: $BASE_URL/llms-full.txt
- Framework repository: https://github.com/sogamoso/slabs
- Example apps: https://github.com/sogamoso/slabs-examples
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

emit_section "Tutorials" \
    "tutorials/first-slabs-app.md" \
    "tutorials/realtime-htmx-sse.md"

emit_section "How-to guides" \
    "how-to/atomic-transactions-and-jobs.md" \
    "how-to/authentication-and-rate-limits.md" \
    "how-to/compile-time-sql-and-postgres.md" \
    "how-to/agent-skills.md" \
    "how-to/incidents-and-performance.md" \
    "how-to/formatting-linting-ci.md" \
    "how-to/pwa-and-production-deploy.md"

emit_section "Reference" \
    "reference/crates-and-appctx.md" \
    "reference/cli-and-env.md" \
    "reference/system-tables-and-routes.md"

emit_section "Explanation" \
    "explanation/principles.md" \
    "explanation/transaction-scripts-for-agents.md" \
    "explanation/sqlite-wal-split-pools.md" \
    "explanation/html-over-the-wire.md" \
    "explanation/glossary-and-adrs.md"

echo "Generated $LLMS_TXT, $LLMS_FULL, and raw Markdown copies in $BOOK_DIR/raw/"
