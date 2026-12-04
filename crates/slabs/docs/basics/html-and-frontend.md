# HTML over the wire with Maud, Tailwind v4, Basecoat, HTMX, and Alpine

Slabs renders HTML directly in Rust without Node.js, npm, webpack, Vite, or a separate client-side single-page application layer. Every browser library in the stack is MIT-licensed and embedded directly into the `slabs-http` binary.

## Why zero Node and zero JSON state duplication

Splitting a web app into a Rust JSON backend plus a React or TypeScript frontend doubles every change. You maintain duplicate types, duplicate validation, client-side routing, cache invalidation, and a Node build pipeline.

In Slabs, the server owns the database, validation, authorization, and HTML rendering in one file. When an agent writes a slab, `rustc` type-checks the SQL parameters, Rust variables, and Maud HTML markup in the same compilation unit.

## How the five frontend pieces fit together

1. Maud (`maud!` macro in `slabs-html`) compiles HTML templates directly into Rust code that appends to a `String`. Every interpolated value is HTML-escaped at compile time. `PreEscaped` is omitted from `slabs::prelude::*` on purpose so raw HTML requires an explicit `slabs::html::PreEscaped` import, and untrusted Markdown runs through `html::render_markdown(&text)`.
2. Tailwind CSS v4 runs as a single standalone native binary via `mise` with zero `node_modules`. `assets/input.css` contains `@import "tailwindcss";` and `@source "../slabs";`, so `slabs css` (and `slabs dev`) compiles minified `assets/styles/app.css` served at a content-hashed `/assets/{hash}/styles/app.css` URL with `Cache-Control: public, max-age=31536000, immutable`. Compiled `assets/styles/app.css` stays gitignored to eliminate CSS merge conflicts, and the generated `Dockerfile` compiles it during `docker build` using pinned standalone Tailwind CSS `v4.1.4`.
3. Basecoat UI (`/_slabs/vendor/basecoat.min.css` and `basecoat.min.js`) ships shadcn-style CSS tokens (`--background`, `--foreground`, `--card`, `--border`, `--muted`, `--primary`), semantic HTML classes (`.btn`, `.card`, `.input`, `.badge`), and `@view-transition { navigation: auto; }` inside `basecoat.min.css` so page transitions preserve a strict Content Security Policy without an inline `<style>` tag in `<head>`.
4. HTMX 2, SSE, and Idiomorph (`/_slabs/vendor/htmx.min.js`, `htmx-ext-sse.js`, `idiomorph-ext.min.js`) drive partial page updates (`hx-get`, `hx-post`, `hx-target`, `hx-push-url`), out-of-band updates (`htmx::oob`, `htmx::oob_replace`, `htmx::oob_delete`), live server pushes (`sse-connect`, `sse-swap`), and DOM diffing (`hx-swap="morph:innerHTML"`). `html::document` enables `hx-ext="morph"` on `<body>` and links `/_slabs/vendor/basecoat.min.css` in `<head>`.
5. Alpine.js 3 (`/_slabs/vendor/alpine.min.js`) and native HTML elements handle transient browser-only state such as keyboard shortcuts (`@keydown.window`), dropdown toggles, and copy buttons. Modals and popovers use native `<dialog>` and the HTML `popover` attribute instead of custom focus-trap libraries.

## Build pages with `html::Page`, `slabs new slab --html`, and `slabs/_layout.rs`

Scaffold a server-rendered HTML or HTMX fragment slab directly with `--html`:

```bash
slabs new slab products list_products --method get --path /products --html
slabs new slab products create_product --method post --path /products --html
```

Use `html::Page` when you need to customize `<html lang>`, theme (`html::Theme::Dark`, `html::Theme::Light`, or `html::Theme::System`), `<meta name="theme-color">`, `<meta name="description">`, or `<body>` classes while keeping strict CSP compliance and zero inline scripts or styles:

```rust
let page = html::Page::new("Store", body)
    .lang("en")
    .theme(html::Theme::Light)
    .theme_color("#D34516")
    .description("Handmade camp gear")
    .stylesheets(&ctx.assets.stylesheet_urls())
    .scripts(&ctx.assets.behavior_urls())
    .render();
```

`html::document(title, stylesheets, scripts, body)` remains available as shorthand for `html::Page::new(title, body)` with the default dark theme.

When several features share an application-wide shell (such as a navigation bar or footer), place that helper in `slabs/_layout.rs` instead of creating a `views/` directory. `slabs-build` declares top-level `_`-prefixed files in `slabs/` as `pub mod _layout;` inside `discovered_slabs` without registering any route, so any slab can call `crate::discovered_slabs::_layout::shell(...)`.

## Safe JSON embedding and guarded redirects

Two `slabs-html` helpers prevent common frontend injection and redirect bugs:

- `json_script("boot-data", &payload)?` serializes structured data into `<script type="application/json" id="boot-data">` and escapes `<`, `>`, `&`, U+2028, and U+2029 so user strings cannot break out of the script tag.
- `htmx::redirect(path)` and `htmx::flash_redirect(...)` verify that `path` is a safe relative path and fall back to `"/"` on open-redirect inputs such as `//evil.com`. Call `redirect_external(url)` when an endpoint intentionally redirects to another origin.

## Progressive rendering with `htmx::is_htmx`

A single slab can serve both full browser navigations and partial HTMX swaps by checking `htmx::is_htmx(&headers)`:

- On a normal browser request, return the full `html::Page` (or `html::document(...)`) shell with sidebar, navigation bar, and article content.
- On an HTMX click (`HX-Request: true` with `hx-target="#doc-article"` and `hx-push-url="true"`), return only the `<article>` fragment plus an `htmx::oob_replace` for the sidebar active link or document `<title>`.

Direct URLs, browser back/forward buttons, and search engine crawlers work cleanly because every link is a standard `<a href="...">` upgraded with `hx-get`.

## Serving AI agents alongside browsers

Choose the representation that matches the application type rather than duplicating routes under parallel `/raw/...` URLs:

- **Public content and documentation sites:** Serve `/llms.txt` as an index and use HTTP content negotiation on the same URL. When a client sends `Accept: text/markdown`, return `Content-Type: text/markdown; charset=utf-8` with `Vary: Accept` from the same slab so visibility checks and URLs never drift.
- **Authenticated interactive applications:** Expose typed JSON REST slabs authenticated with scoped Bearer tokens (`ctx.auth.require_auth` / `require_write_auth`) alongside an OpenAPI 3.1 contract (`/_slabs/openapi.json`) instead of asking agents to scrape HTML or Markdown.
