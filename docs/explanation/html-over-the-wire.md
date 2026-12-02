# HTML over the wire with Maud, Tailwind v4, Basecoat, HTMX, and Alpine

Slabs renders HTML directly in Rust without Node.js, npm, webpack, Vite, or a separate single-page application API layer. Every library in the browser stack is MIT-licensed and embedded directly into the `slabs-http` binary.

## Why zero Node and zero JSON state duplication

Splitting a small or medium web app into a Rust JSON backend plus a React or TypeScript frontend doubles every feature: you maintain duplicate types, duplicate validation, client-side routing, cache invalidation, and a Node build pipeline.

In Slabs, the server owns the database, validation, authorization, and HTML rendering in one file. When an agent writes a slab, `rustc` type-checks the SQL parameters, Rust variables, and Maud HTML markup in the same compilation unit.

## How the five frontend pieces fit together

1. **Maud (`maud!` macro in `slabs-html`).** Compiles HTML templates directly into Rust code that appends to a `String`. Every interpolated value is HTML-escaped automatically at compile time unless explicitly wrapped in `PreEscaped(...)` (used for trusted Markdown output or sanitized HTML).
2. **Tailwind CSS v4 (standalone binary via `mise`).** Runs as a single native executable with no `node_modules`. `assets/input.css` contains `@import "tailwindcss";` and `@source "../slabs";`, so `slabs css` scans every slab file and outputs a minified `assets/styles/app.css` served at a content-hashed `/assets/{hash}/styles/app.css` URL with `Cache-Control: public, max-age=31536000, immutable`.
3. **Basecoat UI (`/_slabs/vendor/basecoat.min.css` and `basecoat.min.js`).** Provides shadcn-style design tokens (`--background`, `--foreground`, `--card`, `--border`, `--muted`, `--primary`) and semantic HTML classes (`.btn`, `.card`, `.input`, `.badge`) without requiring React or Radix.
4. **HTMX 2, SSE, and Idiomorph (`/_slabs/vendor/htmx.min.js`, `htmx-ext-sse.js`, `idiomorph-ext.min.js`).** Handles partial page updates (`hx-get`, `hx-post`, `hx-target`, `hx-push-url`), out-of-band updates (`htmx::oob`, `htmx::oob_replace`, `htmx::oob_delete`), live server pushes (`sse-connect`, `sse-swap`), and DOM diffing (`hx-swap="morph:innerHTML"`). `html::document` enables `hx-ext="morph"` on `<body>` and `@view-transition { navigation: auto; }` in `<head>`.
5. **Alpine.js 3 (`/_slabs/vendor/alpine.min.js`) and native HTML elements.** Handles transient browser-only UI state such as keyboard shortcuts (`@keydown.window`), dropdown toggles, and copy buttons. Modals and popovers use native `<dialog>` and the HTML `popover` attribute instead of custom focus-trap libraries.

## Progressive enhancement with `htmx::is_htmx`

A single slab can serve both normal browser navigation and partial HTMX swaps by inspecting `htmx::is_htmx(&headers)`:

- On a normal browser request (`GET /docs/tutorials/first-slabs-app`), return the full `html::document(...)` shell with sidebar, navigation bar, and article content.
- On an HTMX click (`HX-Request: true` with `hx-target="#doc-article"` and `hx-push-url="true"`), return only the `<article>` fragment plus an `htmx::oob_replace` for the sidebar active state or document `<title>`.

Direct URLs, browser back/forward buttons, and search engine crawlers work cleanly because every link is a standard `<a href="...">` enhanced with `hx-get`.

## Serving AI agents alongside browsers

Because your routes return typed responses from self-contained slabs, exposing plain Markdown (`/raw/{section}/{slug}`) or `/llms.txt` alongside HTML pages requires adding small sibling slabs reading the same SQLite tables with zero client-side JavaScript overhead.
