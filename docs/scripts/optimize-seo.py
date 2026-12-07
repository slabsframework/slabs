#!/usr/bin/env python3
"""Post-process built mdBook documentation HTML for technical SEO and AEO/GEO.

Injects static, initial-HTML metadata (no JS dependency):
- Branded per-page <title>
- Unique per-page <meta name="description"> extracted from <main> prose
- Self-referencing <link rel="canonical"> on latest docs; deduplicates index.html/introduction.html
- <meta name="robots" content="noindex, follow"> + canonical to latest on archived snapshots,
  main/, print.html, 404.html, and mdBook redirect stubs
- OpenGraph and Twitter Card meta tags with 1200x630 social preview image
- <link rel="alternate" type="text/markdown"> pointing to each page's raw Markdown export
- Static Schema.org JSON-LD (@graph: TechArticle + BreadcrumbList) on canonical pages
- Canonical-only XML sitemaps (docs/sitemap.xml and optional combined _site/sitemap.xml)
"""

from __future__ import annotations

import argparse
import html
import json
import re
import sys
from datetime import datetime, timezone
from html.parser import HTMLParser
from pathlib import Path
from typing import Dict, List, Optional, Tuple


DEFAULT_SITE_BASE = "https://slabsframework.github.io/slabs"
DEFAULT_DOCS_BASE = "https://slabsframework.github.io/slabs/docs"
OG_IMAGE_URL = "https://slabsframework.github.io/slabs/assets/og-card.png"
LOGO_URL = "https://slabsframework.github.io/slabs/assets/slabs-logo.svg"

SECTION_LABELS: Dict[str, str] = {
    "getting-started": "Getting Started",
    "architecture": "Architectural Principles",
    "basics": "The Basics",
    "database": "Database",
    "digging-deeper": "Digging Deeper",
    "security": "Security",
    "tutorials": "Tutorials",
    "reference": "Reference",
}

SEO_BLOCK_START = "<!-- slabs-seo:start -->"
SEO_BLOCK_END = "<!-- slabs-seo:end -->"

VERSION_PREFIX_RE = re.compile(r"^(main|v\d+\.\d+\.\d+(?:-[^/]+)?)/(.+)$")
TITLE_TAG_RE = re.compile(r"<title>.*?</title>", re.DOTALL | re.IGNORECASE)
META_DESC_RE = re.compile(
    r'<meta\s+name="description"\s+content="[^"]*"\s*/?>',
    re.IGNORECASE,
)
META_ROBOTS_RE = re.compile(
    r'<meta\s+name="robots"\s+content="[^"]*"\s*/?>\s*',
    re.IGNORECASE,
)
UTILITY_PAGES = ("print.html", "404.html", "toc.html")
EXISTING_SEO_BLOCK_RE = re.compile(
    re.escape(SEO_BLOCK_START) + r".*?" + re.escape(SEO_BLOCK_END) + r"\n?",
    re.DOTALL,
)
META_REFRESH_RE = re.compile(r'http-equiv=["\']refresh["\']', re.IGNORECASE)


class MainContentExtractor(HTMLParser):
    """Extract the first <h1> and first clean prose <p> inside <main>."""

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.in_main = False
        self.main_depth = 0
        self.in_h1 = False
        self.in_p = False
        self.skip_depth = 0
        self.h1_parts: List[str] = []
        self.current_p: List[str] = []
        self.paragraphs: List[str] = []

    def handle_starttag(self, tag: str, attrs: List[Tuple[str, Optional[str]]]) -> None:
        t = tag.lower()
        if t == "main":
            self.in_main = True
            self.main_depth += 1
            return
        if not self.in_main:
            return
        if t in ("pre", "table", "nav", "script", "style", "svg", "footer"):
            self.skip_depth += 1
            return
        if self.skip_depth > 0:
            return
        if t == "h1" and not self.h1_parts:
            self.in_h1 = True
        elif t == "p" and not self.in_p:
            self.in_p = True
            self.current_p = []

    def handle_endtag(self, tag: str) -> None:
        t = tag.lower()
        if t == "main" and self.in_main:
            self.main_depth -= 1
            if self.main_depth <= 0:
                self.in_main = False
            return
        if not self.in_main:
            return
        if t in ("pre", "table", "nav", "script", "style", "svg", "footer"):
            if self.skip_depth > 0:
                self.skip_depth -= 1
            return
        if t == "h1" and self.in_h1:
            self.in_h1 = False
        elif t == "p" and self.in_p:
            self.in_p = False
            text = normalize_ws("".join(self.current_p))
            if len(text) >= 40:
                self.paragraphs.append(text)
            self.current_p = []

    def handle_data(self, data: str) -> None:
        if not self.in_main or self.skip_depth > 0:
            return
        if self.in_h1:
            self.h1_parts.append(data)
        elif self.in_p:
            self.current_p.append(data)

    @property
    def h1(self) -> str:
        return normalize_ws("".join(self.h1_parts))

    @property
    def summary(self) -> str:
        return self.paragraphs[0] if self.paragraphs else ""


def normalize_ws(text: str) -> str:
    return re.sub(r"\s+", " ", text).strip()


def trim_description(text: str, max_len: int = 158) -> str:
    clean = normalize_ws(text)
    if not clean:
        return (
            "Documentation for Slabs, an MIT-licensed full-stack Rust web framework "
            "built on Axum, SQLx, SQLite WAL, Maud, and HTMX with zero Node.js."
        )
    if len(clean) <= max_len:
        return clean
    clipped = clean[: max_len - 1]
    # Prefer ending at a sentence boundary if reasonably long.
    sentence_end = max(clipped.rfind(". "), clipped.rfind("! "), clipped.rfind("? "))
    if sentence_end >= 95:
        return clipped[: sentence_end + 1].strip()
    word_end = clipped.rfind(" ")
    if word_end >= 80:
        clipped = clipped[:word_end]
    return clipped.rstrip(" ,;:-") + "…"


def classify_page(rel_posix: str, raw_html: str) -> Tuple[Optional[str], str, bool]:
    """Return (snapshot_version_or_None, page_subpath, is_redirect_stub)."""
    is_redirect = bool(META_REFRESH_RE.search(raw_html))
    m = VERSION_PREFIX_RE.match(rel_posix)
    if m:
        return m.group(1), m.group(2), is_redirect
    return None, rel_posix, is_redirect


def canonical_url_for(
    docs_base: str,
    page_subpath: str,
    latest_pages: set[str],
) -> str:
    if page_subpath in ("index.html", "introduction.html"):
        return f"{docs_base}/"
    if page_subpath in latest_pages:
        return f"{docs_base}/{page_subpath}"
    return f"{docs_base}/"


def raw_markdown_url_for(docs_base: str, book_dir: Path, page_subpath: str) -> Optional[str]:
    if page_subpath in ("index.html", "introduction.html"):
        md_rel = "introduction.md"
    elif page_subpath.endswith(".html"):
        md_rel = page_subpath[:-5] + ".md"
    else:
        return None
    if (book_dir / "raw" / md_rel).is_file():
        return f"{docs_base}/raw/{md_rel}"
    return None


def build_jsonld(
    site_base: str,
    docs_base: str,
    page_subpath: str,
    headline: str,
    description: str,
    canonical_url: str,
) -> str:
    breadcrumbs = [
        {
            "@type": "ListItem",
            "position": 1,
            "name": "Slabs",
            "item": f"{site_base}/",
        },
        {
            "@type": "ListItem",
            "position": 2,
            "name": "Documentation",
            "item": f"{docs_base}/",
        },
    ]

    pos = 3
    if "/" in page_subpath:
        section_slug = page_subpath.split("/", 1)[0]
        section_name = SECTION_LABELS.get(
            section_slug, section_slug.replace("-", " ").title()
        )
        breadcrumbs.append(
            {
                "@type": "ListItem",
                "position": pos,
                "name": section_name,
            }
        )
        pos += 1

    if page_subpath not in ("index.html", "introduction.html"):
        breadcrumbs.append(
            {
                "@type": "ListItem",
                "position": pos,
                "name": headline,
                "item": canonical_url,
            }
        )

    article_type = "WebPage" if page_subpath in ("index.html", "introduction.html") else "TechArticle"
    graph = [
        {
            "@type": article_type,
            "@id": f"{canonical_url}#article",
            "url": canonical_url,
            "headline": headline,
            "name": headline,
            "description": description,
            "inLanguage": "en",
            "image": OG_IMAGE_URL,
            "author": {
                "@type": "Person",
                "name": "Sebastian Sogamoso",
                "url": "https://github.com/sogamoso",
            },
            "publisher": {
                "@type": "Organization",
                "@id": f"{site_base}/#organization",
                "name": "Slabs",
                "url": f"{site_base}/",
                "logo": {
                    "@type": "ImageObject",
                    "url": LOGO_URL,
                },
            },
            "isPartOf": {
                "@type": "WebSite",
                "@id": f"{site_base}/#website",
                "name": "Slabs",
                "url": f"{site_base}/",
            },
            "about": {
                "@type": "SoftwareApplication",
                "@id": f"{site_base}/#software",
                "name": "Slabs",
                "alternateName": "slabs-framework",
                "applicationCategory": "DeveloperApplication",
                "operatingSystem": "Linux, macOS, Windows",
                "url": f"{site_base}/",
            },
        },
        {
            "@type": "BreadcrumbList",
            "@id": f"{canonical_url}#breadcrumb",
            "itemListElement": breadcrumbs,
        },
    ]

    payload = json.dumps(
        {"@context": "https://schema.org", "@graph": graph},
        ensure_ascii=False,
        separators=(",", ":"),
    )
    # Prevent accidental </script> termination inside JSON-LD.
    return payload.replace("</", "<\\/")


def optimize_html_file(
    html_path: Path,
    book_dir: Path,
    site_base: str,
    docs_base: str,
    latest_pages: set[str],
) -> Optional[str]:
    """Rewrite one HTML file in place; return its canonical URL if indexable for sitemap."""
    rel_posix = html_path.relative_to(book_dir).as_posix()
    original = html_path.read_text(encoding="utf-8")

    # Strip any prior injected block so script is idempotent.
    content = EXISTING_SEO_BLOCK_RE.sub("", original)
    snapshot_ver, page_subpath, is_redirect = classify_page(rel_posix, content)

    if is_redirect:
        head_close = content.lower().find("</head>")
        if head_close != -1:
            block = (
                f"{SEO_BLOCK_START}\n"
                '<meta name="robots" content="noindex, follow">\n'
                f"{SEO_BLOCK_END}\n"
            )
            updated = content[:head_close] + block + content[head_close:]
            if updated != original:
                html_path.write_text(updated, encoding="utf-8")
        return None

    is_utility = page_subpath in UTILITY_PAGES
    is_archived = snapshot_ver is not None
    is_duplicate_intro = (not is_archived) and (page_subpath == "introduction.html")
    is_indexable = (not is_archived) and (not is_utility) and (not is_duplicate_intro)

    parser = MainContentExtractor()
    parser.feed(content)

    page_h1 = parser.h1
    if not page_h1:
        title_match = TITLE_TAG_RE.search(content)
        raw_title = re.sub(r"<[^>]+>", "", title_match.group(0)) if title_match else "Slabs Documentation"
        page_h1 = normalize_ws(html.unescape(raw_title.split(" - ")[0].split(" — ")[0]))

    if page_subpath in ("index.html", "introduction.html"):
        full_title = "Slabs Documentation — Full-Stack Rust Web Framework"
        headline = "Slabs Documentation"
        og_type = "website"
    else:
        full_title = f"{page_h1} — Slabs Documentation"
        headline = page_h1
        og_type = "article"

    if is_archived:
        full_title = f"{page_h1} ({snapshot_ver}) — Slabs Documentation"

    description = trim_description(parser.summary)
    canonical = canonical_url_for(docs_base, page_subpath, latest_pages)
    robots_value = (
        "index, follow, max-image-preview:large, max-snippet:-1"
        if (not is_archived and not is_utility)
        else "noindex, follow"
    )

    esc_title = html.escape(full_title, quote=True)
    esc_desc = html.escape(description, quote=True)
    esc_canonical = html.escape(canonical, quote=True)

    # Update <title> and <meta name="description">.
    if TITLE_TAG_RE.search(content):
        content = TITLE_TAG_RE.sub(f"<title>{esc_title}</title>", content, count=1)

    if META_DESC_RE.search(content):
        content = META_DESC_RE.sub(
            f'<meta name="description" content="{esc_desc}">', content, count=1
        )

    # Remove any pre-existing robots meta tag (e.g. mdBook's print.html tag) to avoid duplicates.
    content = META_ROBOTS_RE.sub("", content)

    lines = [
        SEO_BLOCK_START,
        f'<meta name="robots" content="{robots_value}">',
        f'<link rel="canonical" href="{esc_canonical}">',
        f'<link rel="alternate" type="text/markdown" title="Slabs llms.txt" href="{html.escape(docs_base + "/llms.txt", quote=True)}">',
    ]

    if not is_archived and not is_utility:
        raw_md_url = raw_markdown_url_for(docs_base, book_dir, page_subpath)
        if raw_md_url:
            lines.append(
                f'<link rel="alternate" type="text/markdown" title="Raw Markdown" href="{html.escape(raw_md_url, quote=True)}">'
            )

    if not is_utility:
        lines.extend(
            [
                '<meta property="og:site_name" content="Slabs Documentation">',
                '<meta property="og:locale" content="en_US">',
                f'<meta property="og:type" content="{og_type}">',
                f'<meta property="og:title" content="{esc_title}">',
                f'<meta property="og:description" content="{esc_desc}">',
                f'<meta property="og:url" content="{esc_canonical}">',
                f'<meta property="og:image" content="{OG_IMAGE_URL}">',
                '<meta property="og:image:width" content="1200">',
                '<meta property="og:image:height" content="630">',
                '<meta name="twitter:card" content="summary_large_image">',
                f'<meta name="twitter:title" content="{esc_title}">',
                f'<meta name="twitter:description" content="{esc_desc}">',
                f'<meta name="twitter:image" content="{OG_IMAGE_URL}">',
            ]
        )

    if is_indexable:
        jsonld = build_jsonld(
            site_base=site_base,
            docs_base=docs_base,
            page_subpath=page_subpath,
            headline=headline,
            description=description,
            canonical_url=canonical,
        )
        lines.append(f'<script type="application/ld+json">{jsonld}</script>')

    lines.append(SEO_BLOCK_END)
    seo_block = "\n".join(lines) + "\n"

    head_close = content.lower().find("</head>")
    if head_close != -1:
        content = content[:head_close] + seo_block + content[head_close:]

    if content != original:
        html_path.write_text(content, encoding="utf-8")

    return canonical if is_indexable else None


def write_sitemap(path: Path, urls: List[Tuple[str, str, str]]) -> None:
    """Write a clean XML sitemap with (loc, changefreq, priority)."""
    today = datetime.now(timezone.utc).strftime("%Y-%m-%d")
    entries = []
    seen = set()
    for loc, changefreq, priority in urls:
        if loc in seen:
            continue
        seen.add(loc)
        entries.append(
            "  <url>\n"
            f"    <loc>{html.escape(loc)}</loc>\n"
            f"    <lastmod>{today}</lastmod>\n"
            f"    <changefreq>{changefreq}</changefreq>\n"
            f"    <priority>{priority}</priority>\n"
            "  </url>"
        )
    xml = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n'
        + "\n".join(entries)
        + "\n</urlset>\n"
    )
    path.write_text(xml, encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description="Optimize built Slabs docs for SEO/AEO.")
    parser.add_argument("--book-dir", required=True, help="Path to built mdBook HTML directory.")
    parser.add_argument(
        "--site-root",
        default="",
        help="Optional site root directory (e.g. _site) where combined sitemap.xml is written.",
    )
    parser.add_argument(
        "--site-base",
        default=DEFAULT_SITE_BASE,
        help="Canonical site base URL without trailing slash.",
    )
    parser.add_argument(
        "--docs-base",
        default=DEFAULT_DOCS_BASE,
        help="Canonical docs base URL without trailing slash.",
    )
    args = parser.parse_args()

    book_dir = Path(args.book_dir).resolve()
    if not book_dir.is_dir():
        print(f"Error: book directory not found: {book_dir}", file=sys.stderr)
        return 1

    site_base = args.site_base.rstrip("/")
    docs_base = args.docs_base.rstrip("/")

    html_files = sorted(book_dir.rglob("*.html"))

    # Collect canonical latest HTML paths first so archived snapshots can point to them.
    latest_pages: set[str] = set()
    for html_path in html_files:
        rel_posix = html_path.relative_to(book_dir).as_posix()
        if VERSION_PREFIX_RE.match(rel_posix):
            continue
        if rel_posix in UTILITY_PAGES:
            continue
        raw = html_path.read_text(encoding="utf-8")
        if META_REFRESH_RE.search(raw):
            continue
        latest_pages.add(rel_posix)

    canonical_doc_urls: List[str] = []
    processed = 0
    for html_path in html_files:
        url = optimize_html_file(
            html_path=html_path,
            book_dir=book_dir,
            site_base=site_base,
            docs_base=docs_base,
            latest_pages=latest_pages,
        )
        processed += 1
        if url:
            canonical_doc_urls.append(url)

    # Sort deterministically with docs root first.
    canonical_doc_urls = sorted(
        set(canonical_doc_urls),
        key=lambda u: (0 if u == f"{docs_base}/" else 1, u),
    )

    docs_sitemap_entries: List[Tuple[str, str, str]] = []
    for url in canonical_doc_urls:
        prio = "0.9" if url == f"{docs_base}/" else "0.8"
        docs_sitemap_entries.append((url, "weekly", prio))

    write_sitemap(book_dir / "sitemap.xml", docs_sitemap_entries)

    if args.site_root:
        site_root = Path(args.site_root).resolve()
        combined = [(f"{site_base}/", "weekly", "1.0")] + docs_sitemap_entries
        write_sitemap(site_root / "sitemap.xml", combined)
        print(
            f"Optimized {processed} HTML files; wrote {book_dir / 'sitemap.xml'} "
            f"and {site_root / 'sitemap.xml'} ({len(combined)} canonical URLs)."
        )
    else:
        print(
            f"Optimized {processed} HTML files; wrote {book_dir / 'sitemap.xml'} "
            f"({len(docs_sitemap_entries)} canonical URLs)."
        )

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
