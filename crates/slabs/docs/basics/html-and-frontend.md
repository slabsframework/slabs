# HTML over the wire with Maud, Tailwind v4, Basecoat, HTMX, and Alpine

Slabs renders HTML directly in Rust without Node.js, npm, webpack, Vite, or a separate client-side single-page application layer. Every browser library in the stack is MIT-licensed and embedded directly into the `slabs-http` binary.

## Why zero Node and zero JSON state duplication

Splitting a web app into a Rust JSON backend plus a React or TypeScript frontend doubles every change. You maintain duplicate types, duplicate validation, client-side routing, cache invalidation, and a Node build pipeline.

In Slabs, the server owns the database, validation, authorization, and HTML rendering in one file. When an agent writes a slab, `rustc` type-checks the SQL parameters, Rust variables, and Maud HTML markup in the same compilation unit.

## How the five frontend pieces fit together

1. Maud (`maud!` macro in `slabs-html`) compiles HTML templates directly into Rust code that appends to a `String`. Every interpolated value is HTML-escaped at compile time. `PreEscaped` is omitted from `slabs::prelude::*` on purpose so raw HTML requires an explicit `slabs::html::PreEscaped` import, and untrusted Markdown runs through `html::render_markdown(&text)`.
2. Tailwind CSS v4 runs as a single standalone native binary via `mise` with zero `node_modules`. `assets/input.css` contains `@import "tailwindcss";` and `@source "../slabs";`, so `slabs css` (and `slabs dev`) compiles minified `assets/styles/app.css` served at a content-hashed `/assets/{hash}/styles/app.css` URL with `Cache-Control: public, max-age=31536000, immutable`. Compiled `assets/styles/app.css` stays gitignored to eliminate CSS merge conflicts, and the generated `Dockerfile` compiles it during `docker build` using pinned standalone Tailwind CSS `v4.1.4`.
3. Basecoat UI (`/_slabs/vendor/basecoat.min.css` and `basecoat.min.js`) ships shadcn-style CSS tokens (`--background`, `--foreground`, `--card`, `--border`, `--muted`, `--primary`), semantic HTML classes (`.btn`, `.card`, `.input`, `.badge`), `@view-transition { navigation: auto; }` (disabled for reduced-motion preferences), and a pure-CSS `@media (prefers-color-scheme: dark)` mirror scoped to `html[data-theme="system"]` so pages follow OS light/dark settings automatically with zero JavaScript, zero FOUC, and strict CSP compliance.
4. HTMX 2, SSE, and Idiomorph (`/_slabs/vendor/htmx.min.js`, `htmx-ext-sse.js`, `idiomorph-ext.min.js`) drive partial page updates (`hx-get`, `hx-post`, `hx-target`, `hx-push-url`), out-of-band updates (`htmx::oob`, `htmx::oob_replace`, `htmx::oob_delete`), live server pushes (`sse-connect`, `sse-swap`), and DOM diffing (`hx-swap="morph:innerHTML"`). `html::Page` emits `<meta name="htmx-config">` so HTTP `422 Unprocessable Entity` validation fragments swap automatically, enables `hx-ext="morph"` on `<body>`, and links `/_slabs/vendor/basecoat.min.css` in `<head>`.
5. Alpine.js 3 (`/_slabs/vendor/alpine.min.js`) and native HTML elements handle transient browser-only state such as keyboard shortcuts (`@keydown.window`), dropdown toggles, and copy buttons. Modals and popovers use native `<dialog>` and the HTML `popover` attribute instead of custom focus-trap libraries.

The bundled HTMX SSE extension manages streams across full-page navigation. See [Restore live updates after Back or Forward](realtime.md#restore-live-updates-after-back-or-forward) for refreshing data missed while the page was away.

## Build pages with `html::Page`, `slabs new slab --html`, and `slabs/_layout.rs`

Scaffold a server-rendered HTML or HTMX fragment slab directly with `--html`:

```bash
slabs new slab products list_products --method get --path /products --html
slabs new slab products create_product --method post --path /products --html
```

Use `html::Page` to render responsive, CSP-compliant HTML5 pages with zero inline scripts or styles. By default, `html::Page` uses `Theme::System` (`data-theme="system"`, `<meta name="color-scheme" content="light dark">`, and adaptive light/dark `<meta name="theme-color">` tags), following the user's OS light/dark preference automatically with no forced UI toggle.

Configure the app-level theme in `src/main.rs` (`config.with_theme(Theme::Light)`) or via `SLABS_THEME=system|light|dark`, and forward `.theme(ctx.config.default_theme)` in your pages and layout helpers:

- **`Theme::System` (default):** Emits `data-theme="system"` on `<html>`. Basecoat semantic tokens (`bg-background`, `text-foreground`, `bg-card`, `border-border`, `text-muted-foreground`) switch automatically via `@media (prefers-color-scheme: dark)` with zero JavaScript and zero `dark:` HTML classes.
- **`Theme::Light`:** Emits neither `class="dark"` nor `data-theme` on `<html>`, producing pure single-theme light HTML with zero dark theme classes or dark styles active.
- **`Theme::Dark`:** Emits `class="dark"` on `<html>` to lock the app to dark mode.
- **Custom toggle:** If your app wants a user-controlled light/dark toggle in the UI, keep `Theme::System` and add a small Alpine.js control that toggles `class="dark"` or `data-theme` on `document.documentElement`.

```rust
let page = html::Page::new("Store", body)
    .lang("en")
    .theme(ctx.config.default_theme)
    .description("Handmade camp gear")
    .icon(ctx.assets.url("icon.svg"))
    .apple_touch_icon(ctx.assets.url("icon-512.png"))
    .stylesheets(&ctx.assets.stylesheet_urls())
    .scripts(&ctx.assets.behavior_urls())
    .render();
```

`html::document(title, stylesheets, scripts, body)` remains available as shorthand for `html::Page::new(title, body)` using `Theme::System`. For transactional HTML emails, wrap Maud markup in `email_layout("Order confirmed", body)`.

### App icons

`.icon(url)` renders `<link rel="icon">` for the browser tab and bookmarks. `Page` sets its `type` attribute from the file extension, so a browser that cannot display the format skips the link. Call it again to add another format. `.apple_touch_icon(url)` renders `<link rel="apple-touch-icon">`, the image Safari on iPhone and iPad uses when someone adds the page to the Home Screen. Pass a square PNG with an opaque background, at least 180 by 180 pixels.

Without an icon link, browsers request `/favicon.ico`, and a Slabs app answers `404` unless it defines that route. Pages generated by `slabs new app`, `slabs new slab --html`, and `slabs new bug-report` link `assets/icon.svg` and `assets/icon-512.png`. Both builders also work on `Page::bare`.

### Head metadata for search and answer engines

`html::Page` has typed builders for the two tags every public page needs:

- `.canonical(url)` renders `<link rel="canonical" href="...">`. Pass the absolute URL of the preferred version of the page.
- `.robots(Robots::Index)` renders `<meta name="robots" content="...">`. `Robots::Index` emits `index, follow, max-image-preview:large, max-snippet:-1, max-video-preview:-1`. `Robots::NoIndex` emits `noindex, follow` for sign-in pages and filtered listings. `Robots::NoIndexNoFollow` emits `noindex, nofollow` for private and token-bearing pages.

`.head(markup)` appends any other Maud markup inside `<head>`, such as Open Graph tags, `hreflang` alternates, and structured data. `slabs::json_ld(&value)?` renders a `<script type="application/ld+json">` block with the same escaping as `json_script`.

```rust
let canonical = format!("{}/incidents/{}", ctx.public_base_url(None), incident.id);
let structured_data = serde_json::json!({
    "@context": "https://schema.org",
    "@type": "Article",
    "headline": incident.title,
    "url": canonical,
});

let page = html::Page::new(&incident.title, body)
    .theme(ctx.config.default_theme)
    .description(&excerpt)
    .canonical(&canonical)
    .robots(Robots::Index)
    .head(maud! {
        meta property="og:title" content=(incident.title);
        meta property="og:url" content=(canonical);
    })
    .head(slabs::json_ld(&structured_data)?)
    .stylesheets(&ctx.assets.stylesheet_urls())
    .render();
```

Each `.head(...)` call appends in order, so a layout can add site-wide tags and a slab can add page tags. Maud escapes attribute values, so a user-supplied title cannot break out of `content="..."`. Browsers never execute JSON-LD blocks, so they need no `script-src` Content Security Policy exception.

When `robots` is `Robots::NoIndex` or `Robots::NoIndexNoFollow`, `Page::render` automatically suppresses `<link rel="canonical">` so a page never emits contradictory indexing directives. Built-in error pages and `redirect_external` also send `X-Robots-Tag: noindex, nofollow`. For other non-HTML responses, attach `HeaderValue::from_static(Robots::NoIndexNoFollow.as_str())` as `X-Robots-Tag`.

### Sitemaps and robots.txt

`slabs::Sitemap` and `slabs::SitemapUrl` build `sitemap.xml` from app paths resolved with `ctx.public_url`. `.respond(&ctx, &headers)` returns a `200` `application/xml` response with a `Cache-Control` header from `ctx.cache_control_for_public_urls`. Serve `robots.txt` directly as plain `text/plain` in its own slab.

```rust
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::IntoResponse;
use slabs::prelude::*;
use slabs::time::OffsetDateTime;
use slabs::{Sitemap, SitemapUrl};

// slabs/seo/sitemap_xml.rs
async fn handle(State(ctx): State<AppCtx>, headers: HeaderMap) -> SlabResult<Response> {
    let incidents: Vec<(String, OffsetDateTime)> = sqlx::query_as(
        "SELECT id, updated_at FROM incidents WHERE published = 1 ORDER BY updated_at DESC LIMIT 5000",
    )
    .fetch_all(ctx.db.reader())
    .await?;

    Sitemap::new()
        .url("/")
        .url("/incidents")
        .urls(incidents.into_iter().map(|(id, updated_at)| {
            SitemapUrl::new(format!("/incidents/{id}")).lastmod(updated_at)
        }))
        .respond(&ctx, &headers)
}

// slabs/seo/robots_txt.rs
async fn handle_robots(State(ctx): State<AppCtx>, headers: HeaderMap) -> SlabResult<Response> {
    let sitemap_url = ctx.public_url(Some(&headers), "/sitemap.xml");
    let body = format!("User-agent: *\nAllow: /\nDisallow: /admin/\n\nSitemap: {sitemap_url}\n");
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, ctx.cache_control_for_public_urls(3600)),
        ],
        body,
    )
        .into_response())
}
```

`SitemapUrl::lastmod` takes a `time::OffsetDateTime`, such as one sqlx decodes from a timestamp column or `ctx.clock.now()`, or a `time::UtcDateTime`. `Sitemap` writes `<lastmod>` in UTC as a W3C Datetime with whole seconds and escapes `&`, `<`, `>`, and quotes in URLs. One sitemap file holds at most 50,000 URLs and 50 MiB, so `render` and `respond` return an error past either limit. Split a larger set across several sitemap slabs and list each in `robots.txt`.

List only canonical pages that return `200` in a sitemap. Leave out redirects, pages behind a login, and noindex pages.

Do not add a `Disallow` rule for a page that relies on a noindex tag, such as a sign-in page. A crawler that obeys robots.txt never fetches a blocked page, so it never reads the tag and can still list the bare URL when other sites link to it.

Set `SLABS_PUBLIC_URL` in staging and production. Without it, `ctx.public_url` takes the host from each request's `Host` header, which any client can forge. `ctx.has_pinned_public_url()` reports which case applies, and `ctx.cache_control_for_public_urls(max_age)` returns `no-store` when the host is not pinned, so a CDN never stores a sitemap that points at another site. Use it on any response that embeds absolute URLs. `slabs doctor` warns, and `SlabsApp::boot` logs a warning, when `SLABS_ENV` is `staging` or `production` and `SLABS_PUBLIC_URL` is unset.

### Opt out of Tailwind, Basecoat, or vendor scripts with `html::Page::bare`

If you want to write your own native CSS design system (without Tailwind CSS v4 or Basecoat) or strip unused vendor JavaScript, start with `html::Page::bare(title, body)` and opt into only the pieces you need:

```rust
let page = html::Page::bare("Campfire", body)
    .with_htmx(true)
    .with_sse(true)
    .stylesheets(&ctx.assets.stylesheet_urls())
    .scripts(&ctx.assets.behavior_urls())
    .render();
```

`html::Page::bare` emits zero vendor `<link>` or `<script>` tags and leaves `<body>` unclassed. Granular opt-in/opt-out builders are available on both `Page::new` and `Page::bare`: `.with_basecoat(bool)`, `.with_htmx(bool)`, `.with_sse(bool)`, `.with_idiomorph(bool)`, `.with_alpine(bool)`, `.with_service_worker(bool)`, and `.with_manifest(bool)`.

To scaffold a new application without Tailwind CSS from day one, pass `--css plain`:

```bash
slabs new app my_app --css plain
```

This writes authored CSS directly to `assets/styles/app.css`, uses `html::Page::bare`, omits the Tailwind download from `Dockerfile`, and tells `slabs dev` to skip the Tailwind watcher automatically whenever `assets/input.css` is absent.

### Opt-in signed theme preference cookies

By default `html::Page` follows `ctx.config.default_theme` (`SLABS_THEME=system`, zero UI toggle required). Apps that opt into a user-controlled Light / Dark / System switcher can persist `Theme::parse_theme(&input.theme).as_str()` in a signed cookie via `ctx.auth.sign_cookie` and read it back with `ctx.auth.verify_cookie`:

```rust
let theme = ctx
    .auth
    .verify_cookie(&jar, "theme")
    .map(|value| Theme::parse_theme(&value))
    .unwrap_or(ctx.config.default_theme);
// In your theme-preference POST slab:
let chosen = Theme::parse_theme(&input.theme);
let cookie = ctx.auth.sign_cookie("theme", chosen.as_str(), std::time::Duration::from_secs(86_400 * 365))?;
let jar = jar.add(cookie);
```

### Multiple explicit layouts with `slabs/_layout.rs`

When several features share an application-wide shell (such as a navigation bar, flash banner slot, or footer), place those layout functions in `slabs/_layout.rs` instead of creating a `views/` directory. `slabs-build` declares every top-level `_`-prefixed file in `slabs/` as a module inside `discovered_slabs` without registering any route, so you can define multiple layouts as plain Rust functions in `slabs/_layout.rs` (or split them across files such as `slabs/_layout.rs` and `slabs/_auth_layout.rs`):

```rust
// slabs/_layout.rs
use slabs::prelude::*;

pub fn app(ctx: &AppCtx, title: &str, flash: Option<&Flash>, body: Markup) -> Markup {
    html::Page::new(
        title,
        maud! {
            header class="border-b px-4 sm:px-6 py-3 flex flex-wrap items-center justify-between gap-3" {
                a href=(crate::routes::pages::show_home()) class="font-semibold" { "Store" }
                nav class="flex gap-4 text-sm" {
                    a href="/products" { "Products" }
                    a href="/settings" { "Settings" }
                }
            }
            main class="mx-auto w-full max-w-4xl px-4 sm:px-6 py-6 sm:py-8 space-y-6" {
                (html::flash_banner(flash))
                (body)
            }
        },
    )
    .theme(ctx.config.default_theme)
    .stylesheets(&ctx.assets.stylesheet_urls())
    .scripts(&ctx.assets.behavior_urls())
    .render()
}

pub fn auth(ctx: &AppCtx, title: &str, body: Markup) -> Markup {
    html::Page::new(
        title,
        maud! {
            main class="mx-auto w-full max-w-md px-4 sm:px-6 py-10 sm:py-16 space-y-6" {
                (body)
            }
        },
    )
    .theme(ctx.config.default_theme)
    .stylesheets(&ctx.assets.stylesheet_urls())
    .scripts(&ctx.assets.behavior_urls())
    .render()
}
```

Any slab then chooses its layout explicitly on the return line:

```rust
Ok(crate::discovered_slabs::_layout::app(&ctx, "Products", flash.as_ref(), body))
// Or for a sign-in page:
Ok(crate::discovered_slabs::_layout::auth(&ctx, "Sign in", body))
```

Slabs intentionally avoids an implicit default layout that wraps HTML responses automatically:

- HTMX fragment slabs return raw `Markup` directly without opting out of a page wrapper.
- Request-scoped layout inputs (the active user, flash message, page title, or description) are checked by `rustc` as normal function arguments instead of being hidden in middleware or request extensions.
- Any engineer or coding agent reading one slab sees the exact layout function that wraps the response.

## Safe JSON embedding and guarded redirects

Two `slabs-html` helpers prevent common frontend injection and redirect bugs:

- `json_script("boot-data", &payload)?` serializes structured data into `<script type="application/json" id="boot-data">` and escapes `<`, `>`, `&`, U+2028, and U+2029 so user strings cannot break out of the script tag.
- `slabs::json_ld(&value)?` applies the same escaping to `<script type="application/ld+json">` structured data blocks for search and answer engines.
- `htmx::redirect(path)` and `htmx::flash_redirect(&ctx.auth, &headers, jar, path, &flash)` verify that `path` is a safe relative path and fall back to `"/"` on open-redirect inputs such as `//evil.com`. Call `safe_return_path(raw, fallback)` to sanitize user-supplied `next` parameters, and `redirect_external(url)` when an endpoint intentionally redirects to another origin (automatically sending `X-Robots-Tag: noindex, nofollow`).

## Progressive rendering with `htmx::is_htmx`

A single slab can serve both full browser navigations and partial HTMX swaps by checking `htmx::is_htmx(&headers)`:

- On a normal browser request, return the full `html::Page` (or `html::document(...)`) shell with sidebar, navigation bar, and article content.
- On an HTMX click (`HX-Request: true` with `hx-target="#doc-article"` and `hx-push-url="true"`), return only the `<article>` fragment plus an `htmx::oob_replace` for the sidebar active link or document `<title>`.

Direct URLs, browser back/forward buttons, and search engine crawlers work cleanly because every link is a standard `<a href="...">` upgraded with `hx-get`.

For form validation errors that work identically with or without JavaScript, render `field_error(v.errors(), "email")` or `error_summary(v.errors())` inside Maud and return `htmx::form_error_response(&headers, partial, full_page)` (or `htmx::form_error_retarget(&headers, "#form-errors", partial, full_page)`). Both return HTTP `422 Unprocessable Entity` with the fragment for HTMX requests or the complete page for standard browser form submits.

## Static error pages

Every Slabs application ships with built-in, self-contained HTML error pages for browser requests that prefer `text/html` over JSON. Styles are inlined directly in each page with automatic light and dark color schemes (`prefers-color-scheme`), so error pages still render when the database, asset pipeline, or handler itself is unavailable.

<div class="slabs-screenshot-grid">
  <figure>
    <img src="../assets/error-404-light.png" alt="Default Slabs 404 error page in light mode">
    <figcaption>Default 404 page (light mode)</figcaption>
  </figure>
  <figure>
    <img src="../assets/error-404-dark.png" alt="Default Slabs 404 error page in dark mode">
    <figcaption>Default 404 page (dark mode)</figcaption>
  </figure>
</div>

### Built-in status pages

`slabs-http` embeds default copy for common HTTP error codes and a fallback for any other 4xx status:

| Status | Default heading | Default message | Scaffolded in `slabs new app` |
| --- | --- | --- | --- |
| `400` | This request isn't valid | The server couldn't understand what was sent. | Built-in |
| `401` | Sign in required | You need to sign in before opening this page. | Built-in |
| `403` | You don't have access | Your account can't open this page. | Built-in |
| `404` | Page not found | This address isn't part of the site. | `public/404.html` |
| `405` | That action isn't available | This address doesn't accept that kind of request. | Built-in |
| `409` | This conflicts with a newer change | Reload the page and try again. | Built-in |
| `413` | That upload is too large | The file is bigger than this site accepts. | Built-in |
| `415` | That file type isn't supported | Send the request in a format this site accepts. | Built-in |
| `422` | This couldn't be processed | Go back, check the information, and try again. | `public/422.html` |
| `429` | Too many requests | Wait a moment, then try again. | Built-in |
| `500`–`599` | Something went wrong on our side | The request didn't finish. Try again in a moment. | `public/500.html` |
| Other `4xx` | This request couldn't be completed | Go back and try again. | Built-in |

### Customizing error pages

`slabs new app` writes editable starter copies of `public/404.html`, `public/422.html`, and `public/500.html` (and copies `/app/public` read-only into the generated `Dockerfile`):

- **Replace any status:** Edit an existing file or add `public/{status}.html` (for example `public/403.html` or `public/503.html`). Delete a file to fall back to the built-in page.
- **5xx fallback:** `public/500.html` also covers other `5xx` statuses (`502`, `503`, `504`, etc.) unless they have their own `public/{status}.html` file.
- **Live reload in development:** Under `SLABS_ENV=development`, files in `SLABS_PUBLIC_DIR` (default `./public`, configurable with `AppConfig::with_public_dir`) are read from disk on each error response so edits appear without restarting. In `staging` and `production`, overrides are loaded once at boot.
- **API and HTMX pass-through:** Requests that send `Accept: application/json`, omit `Accept`, or send non-boosted HTMX fragment requests (`HX-Request: true` without `HX-Boosted: true`) keep the original JSON `SlabError` or fragment body. Any slab that already returns `text/html` (including `form_error_response`) is left untouched.

## Serving AI agents alongside browsers

Choose the representation that matches the application type rather than duplicating routes under parallel `/raw/...` URLs:

- **Public content and documentation sites:** Serve `/llms.txt` as an index and use HTTP content negotiation on the same URL. When a client sends `Accept: text/markdown`, return `Content-Type: text/markdown; charset=utf-8` with `Vary: Accept` from the same slab so visibility checks and URLs never drift.
- **Authenticated interactive applications:** Expose typed JSON REST slabs authenticated with scoped Bearer tokens (`ctx.auth.require_auth` / `require_write_auth`) alongside an OpenAPI 3.1 contract (`/_slabs/openapi.json`) instead of asking agents to scrape HTML or Markdown.

## Browser support and UI recipes

Slabs defaults to **Baseline Widely Available** features for essential interactions. An application may document a different browser target in `AGENTS.md`. Newer capabilities must use feature detection (`@supports` or JavaScript capability checks) and retain a usable fallback. Browser versions and compatibility data change; review the dated support notes when adopting or updating a recipe.

The bundled `.agents/skills/build-ui/SKILL.md` provides focused recipes for dialogs, accessible form validation, disclosure popover menus, responsive navigation, responsive tables, and HTMX/SSE live updates. Read only the relevant recipe. Examples use Maud and app-owned external CSS/JavaScript, with no npm tooling or mandatory new runtime dependencies. Start from `Page::bare` or disable unused vendor libraries when a page needs less JavaScript.

Native elements provide a foundation, but the application still owns accessible labels, focus restoration, error associations, and announcements after partial updates. Keep ordinary form submission and navigation usable when enhancement is unavailable. Render server validation errors with stable IDs and associate the input using `aria-describedby` or `aria-errormessage`; an alert alone does not establish that relationship.

The bundled Basecoat stylesheet opts out of cross-document view transitions when `prefers-reduced-motion: reduce` is active. Application animations need their own reduced-motion rules. Verify keyboard interaction, HTMX replacement, enlarged text, and unsupported-feature behavior with the `verify-ui` skill and targeted browser scenarios; passing a DOM audit alone does not establish complete accessibility.
