#!/usr/bin/env sh
set -eu

BOOK_DIR="${1:?usage: build-pdf.sh <book_dir> [version_label]}"
VERSION_LABEL="${2:-latest}"

if [ ! -f "$BOOK_DIR/print.html" ]; then
    echo "Warning: $BOOK_DIR/print.html not found; skipping PDF generation." >&2
    exit 0
fi

CHROME_BIN="${SLABS_CHROME_BIN:-}"
if [ -z "$CHROME_BIN" ]; then
    for candidate in \
        google-chrome \
        google-chrome-stable \
        chromium \
        chromium-browser \
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" \
        "/Applications/Chromium.app/Contents/MacOS/Chromium"
    do
        if command -v "$candidate" >/dev/null 2>&1; then
            CHROME_BIN="$(command -v "$candidate")"
            break
        elif [ -x "$candidate" ]; then
            CHROME_BIN="$candidate"
            break
        fi
    done
fi

if [ -z "$CHROME_BIN" ]; then
    echo "Warning: Chrome/Chromium not found; skipping PDF generation for $BOOK_DIR." >&2
    exit 0
fi

ABS_BOOK_DIR="$(cd "$BOOK_DIR" && pwd)"
TMP_HTML="$ABS_BOOK_DIR/.slabs-pdf-render.html"
OUT_PDF="$ABS_BOOK_DIR/slabs-docs.pdf"

python3 - "$ABS_BOOK_DIR/print.html" "$TMP_HTML" "$VERSION_LABEL" <<'PY'
import pathlib, re, sys

src_path = pathlib.Path(sys.argv[1])
dst_path = pathlib.Path(sys.argv[2])
version_label = sys.argv[3]

html = src_path.read_text(encoding="utf-8")

# Force pure light theme on <html> and set PDF document title metadata
html = re.sub(
    r'<html([^>]*)>',
    '<html lang="en" class="light" data-theme="light">',
    html,
    count=1,
)
html = re.sub(
    r'<title>.*?</title>',
    '<title>Slabs - Docs &amp; Guides</title>',
    html,
    count=1,
    flags=re.DOTALL | re.IGNORECASE,
)

# Remove scripts that trigger window.print(), dark theme overrides, or interactive widgets
html = re.sub(r'<script[^>]*>.*?</script>', '', html, flags=re.DOTALL | re.IGNORECASE)

# Strip mdBook's inline chapter page-break divs so we never double-break before <h1>
html = re.sub(
    r'<div\s+style="[^"]*page-break-before[^"]*"[^>]*>\s*</div>',
    '',
    html,
    flags=re.IGNORECASE,
)

# Disable dark highlight stylesheets if any remain
html = html.replace('id="mdbook-tomorrow-night-css"', 'id="mdbook-tomorrow-night-css" media="not all"')
html = html.replace('id="mdbook-ayu-highlight-css"', 'id="mdbook-ayu-highlight-css" media="not all"')

print_css = """
<style id="slabs-pdf-stylesheet">
  @page {
    size: letter;
    margin: 0.72in 0.68in 0.78in 0.68in;
    @bottom-left {
      content: "Slabs Documentation (" attr(data-ver) ")";
      font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
      font-size: 8.5pt;
      color: #67737A;
    }
    @bottom-right {
      content: "Page " counter(page) " of " counter(pages);
      font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
      font-size: 8.5pt;
      color: #67737A;
    }
  }
  @page :first {
    @bottom-left { content: none; }
    @bottom-right { content: none; }
  }

  html, body {
    background: #FFFFFF !important;
    color: #182038 !important;
    font-family: "Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif !important;
    font-size: 10pt !important;
    line-height: 1.56 !important;
    margin: 0 !important;
    padding: 0 !important;
    -webkit-print-color-adjust: exact !important;
    print-color-adjust: exact !important;
  }

  /* Hide all web chrome */
  #mdbook-sidebar,
  #mdbook-menu-bar,
  #mdbook-menu-bar-hover-placeholder,
  #mdbook-search-wrapper,
  .sidebar,
  .menu-bar,
  .nav-wrapper,
  .nav-wide-wrapper,
  .buttons,
  .slabs-page-nav,
  .slabs-doc-footer,
  .slabs-version-banner,
  button {
    display: none !important;
  }

  .page-wrapper,
  .page,
  .content,
  .content main {
    margin: 0 !important;
    padding: 0 !important;
    max-width: none !important;
    width: 100% !important;
    background: #FFFFFF !important;
    overflow: visible !important;
  }

  /* Editorial light-theme cover page */
  .slabs-pdf-cover {
    display: flex;
    flex-direction: column;
    justify-content: center;
    min-height: 8.4in;
    padding: 0.4in 0.2in;
    box-sizing: border-box;
    border-top: 4px solid #D34516;
    border-bottom: 1px solid #DCE0E8;
  }

  .slabs-pdf-cover-logo {
    height: 44px !important;
    width: auto !important;
    max-width: none !important;
    align-self: flex-start;
    margin-bottom: 28px;
  }

  .slabs-pdf-cover-title {
    font-size: 30pt !important;
    font-weight: 700 !important;
    letter-spacing: -0.03em !important;
    color: #151B3A !important;
    margin: 0 0 12px 0 !important;
    padding: 0 !important;
    border: none !important;
    line-height: 1.15 !important;
  }

  .slabs-pdf-cover-badge {
    display: inline-block;
    align-self: flex-start;
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    font-size: 10pt;
    font-weight: 600;
    color: #D34516;
    background: #FFF3EE;
    border: 1px solid #F2C4B3;
    border-radius: 6px;
    padding: 4px 10px;
    margin-bottom: 24px;
  }

  .slabs-pdf-cover-lead {
    font-size: 12pt !important;
    line-height: 1.6 !important;
    color: #3A445E !important;
    max-width: 5.8in;
    margin: 0 0 36px 0 !important;
  }

  .slabs-pdf-cover-meta {
    font-size: 9.5pt !important;
    color: #67737A !important;
    line-height: 1.7 !important;
    margin: 0 !important;
  }

  /* Chapter & section hierarchy */
  .content main h1 {
    font-size: 20pt !important;
    font-weight: 700 !important;
    color: #151B3A !important;
    letter-spacing: -0.02em !important;
    line-height: 1.25 !important;
    margin: 0 0 12pt 0 !important;
    padding-bottom: 6pt !important;
    border-bottom: 2px solid #D34516 !important;
    break-before: page;
    page-break-before: always;
    break-after: avoid;
    page-break-after: avoid;
  }

  .content main h2 {
    font-size: 13.5pt !important;
    font-weight: 650 !important;
    color: #151B3A !important;
    margin: 18pt 0 7pt 0 !important;
    padding-bottom: 4pt !important;
    border-bottom: 1px solid #DCE0E8 !important;
    break-after: avoid;
    page-break-after: avoid;
  }

  .content main h3 {
    font-size: 11pt !important;
    font-weight: 650 !important;
    color: #1E2650 !important;
    margin: 14pt 0 5pt 0 !important;
    break-after: avoid;
    page-break-after: avoid;
  }

  .content main h4 {
    font-size: 10pt !important;
    font-weight: 650 !important;
    color: #1E2650 !important;
    margin: 10pt 0 4pt 0 !important;
    break-after: avoid;
    page-break-after: avoid;
  }

  .content main p,
  .content main li {
    font-size: 9.8pt !important;
    line-height: 1.56 !important;
    color: #1E2650 !important;
    orphans: 3;
    widows: 3;
  }

  .content main p {
    margin: 0 0 8pt 0 !important;
  }

  .content main ul,
  .content main ol {
    margin: 0 0 10pt 0 !important;
    padding-left: 18pt !important;
  }

  .content main li {
    margin-bottom: 3pt !important;
  }

  .content main a,
  .content main a:visited {
    color: #B8380F !important;
    text-decoration: none !important;
  }

  .content main a.header {
    color: inherit !important;
  }

  /* Inline code */
  :not(pre) > code {
    font-family: "JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace !important;
    font-size: 0.875em !important;
    color: #151B3A !important;
    background: #F3F5F9 !important;
    border: 1px solid #E1E5EE !important;
    border-radius: 3px !important;
    padding: 0.1em 0.32em !important;
    word-break: break-word !important;
  }

  :is(h1, h2, h3, h4, h5, h6) :not(pre) > code,
  :is(h1, h2, h3, h4, h5, h6) > code {
    font-size: 0.9em !important;
    font-weight: inherit !important;
    padding: 0.06em 0.26em !important;
  }

  /* Fenced code blocks: light tint, zero horizontal clipping, allow clean flow for long slabs */
  pre {
    background: #F7F8FB !important;
    border: 1px solid #DCE0E8 !important;
    border-left: 3px solid #D34516 !important;
    border-radius: 5px !important;
    margin: 10pt 0 12pt 0 !important;
    padding: 0 !important;
    overflow: visible !important;
  }

  pre > code {
    display: block !important;
    background: transparent !important;
    color: #182038 !important;
    font-family: "JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace !important;
    font-size: 8.2pt !important;
    line-height: 1.46 !important;
    padding: 9pt 11pt !important;
    white-space: pre-wrap !important;
    word-break: break-word !important;
    overflow-wrap: anywhere !important;
  }

  /* Print-safe light syntax highlighting */
  .hljs-comment, .hljs-quote { color: #67737A !important; font-style: italic; }
  .hljs-keyword, .hljs-selector-tag { color: #C23C12 !important; font-weight: 600; }
  .hljs-string, .hljs-addition { color: #3D5A2C !important; }
  .hljs-title, .hljs-section { color: #1E2650 !important; font-weight: 600; }
  .hljs-type, .hljs-built_in { color: #225470 !important; }
  .hljs-number, .hljs-literal { color: #9E300B !important; }
  .hljs-attr, .hljs-attribute, .hljs-meta { color: #225470 !important; }

  /* Tables: crisp light styling, repeating headers, no clipping */
  table {
    width: 100% !important;
    border-collapse: collapse !important;
    border: 1px solid #D5DBE6 !important;
    border-radius: 0 !important;
    margin: 10pt 0 14pt 0 !important;
    font-size: 8.8pt !important;
    line-height: 1.44 !important;
    overflow: visible !important;
    table-layout: auto !important;
  }

  thead {
    display: table-header-group;
  }

  tr {
    break-inside: avoid;
    page-break-inside: avoid;
  }

  table thead th {
    background: #F4F6FA !important;
    color: #151B3A !important;
    font-size: 8pt !important;
    font-weight: 700 !important;
    text-transform: uppercase !important;
    letter-spacing: 0.04em !important;
    text-align: left !important;
    padding: 6pt 8pt !important;
    border: 1px solid #D5DBE6 !important;
  }

  table tbody td {
    background: #FFFFFF !important;
    color: #1E2650 !important;
    padding: 6pt 8pt !important;
    border: 1px solid #E2E6EF !important;
    vertical-align: top !important;
    word-break: break-word !important;
    overflow-wrap: anywhere !important;
  }

  table tbody tr:nth-child(even) td {
    background: #FAFBFD !important;
  }

  blockquote {
    background: #FAFBFD !important;
    border-left: 3px solid #D34516 !important;
    border-top: 1px solid #E2E6EF !important;
    border-right: 1px solid #E2E6EF !important;
    border-bottom: 1px solid #E2E6EF !important;
    border-radius: 4px !important;
    padding: 8pt 12pt !important;
    margin: 10pt 0 !important;
    break-inside: avoid;
    page-break-inside: avoid;
  }

  img, svg {
    max-width: 100% !important;
    height: auto !important;
    break-inside: avoid;
  }

  hr {
    border: none !important;
    border-top: 1px solid #DCE0E8 !important;
    margin: 14pt 0 !important;
  }
</style>
""".replace('attr(data-ver)', f'"{version_label}"')

cover_html = f"""
<section class="slabs-pdf-cover">
  <img src="assets/slabs-logo.svg" alt="Slabs" class="slabs-pdf-cover-logo" />
  <div class="slabs-pdf-cover-title">Docs &amp; Guides</div>
  <div class="slabs-pdf-cover-badge">{version_label}</div>
  <p class="slabs-pdf-cover-lead">
    MIT-licensed, batteries-included Rust web framework built around self-contained
    route files, raw SQLite queries, explicit transactions, and server-rendered HTML.
  </p>
  <p class="slabs-pdf-cover-meta">
    Online docs: https://slabsframework.github.io/slabs/docs/<br />
    Homepage: https://slabsframework.github.io/slabs/<br />
    Source: https://github.com/slabsframework/slabs
  </p>
</section>
"""

html = html.replace("</head>", print_css + "\n</head>", 1)
html = re.sub(r'(<main[^>]*>)', r'\1' + cover_html, html, count=1)

dst_path.write_text(html, encoding="utf-8")
PY

"$CHROME_BIN" \
    --headless=new \
    --disable-gpu \
    --no-sandbox \
    --disable-dev-shm-usage \
    --print-to-pdf="$OUT_PDF" \
    --no-pdf-header-footer \
    "file://$TMP_HTML" 2>/dev/null

rm -f "$TMP_HTML"
echo "Generated light-theme PDF ($VERSION_LABEL) at $OUT_PDF"
