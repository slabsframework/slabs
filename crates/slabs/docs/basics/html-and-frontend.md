# HTML over the wire with Maud, Tailwind v4, Basecoat, HTMX, and Alpine

Slabs renders HTML on the server in Rust with zero Node.js, npm, or client bundler. Every browser library is MIT-licensed and embedded directly in `slabs-http`.

Splitting an app into a JSON backend plus a React frontend doubles every change: duplicate types, duplicate validation, client routing, and a JS build pipeline. In Slabs, `rustc` type-checks your SQL parameters, Rust variables, and Maud HTML in one file.

## The five frontend pieces

1. **Maud (`maud!`).** Compiles HTML templates into Rust code and escapes interpolated values at compile time. `PreEscaped` stays out of `slabs::prelude::*` on purpose so raw HTML requires an explicit `slabs::html::PreEscaped` import. Untrusted Markdown passes through `html::render_markdown(&text)` for HTML or `html::markdown_to_plain_text(&text)` and `html::markdown_excerpt(&text, max_chars)` for plain-text RSS feeds, meta descriptions, and search snippets.
2. **Standalone Tailwind CSS v4.** `assets/input.css` scans `../slabs` with `@source "../slabs";`. Wrap custom component rules in `@layer components { ... }` so they do not override Tailwind v4 `@layer utilities` classes. `slabs css` and `slabs dev` invoke the native `tailwindcss` binary with zero `node_modules` and write `assets/styles/app.css` (gitignored locally, compiled during `docker build`, and served content-hashed at `/assets/{hash}/styles/app.css`).
3. **Basecoat UI (`/_slabs/vendor/basecoat.min.css` and `basecoat.min.js`).** Provides shadcn-style CSS tokens (`--background`, `--foreground`, `--card`, `--border`, `--muted`, `--primary`), semantic HTML classes (`.btn`, `.card`, `.input`, `.badge`), `@view-transition { navigation: auto; }`, and pure-CSS `prefers-color-scheme: dark` support under `html[data-theme="system"]` with zero JS and zero FOUC.
4. **HTMX 2, SSE, and Idiomorph.** Drives partial swaps (`hx-get`, `hx-post`, `hx-target`), out-of-band updates (`htmx::oob`, `htmx::oob_replace`, `htmx::oob_delete`, `htmx::oob_upsert`), live streams (`sse-connect`, `sse-swap`), and DOM morphing (`hx-swap="morph:innerHTML"`). `html::Page` configures `<meta name="htmx-config">` so HTTP `422` validation fragments swap automatically.
5. **Alpine.js 3 and native HTML.** Handles transient client state such as keyboard shortcuts and copy buttons. Use `<dialog>` for modals and `popover` for menus.

The bundled HTMX SSE extension also manages streams across Back and Forward navigation. See [Restore live updates after Back or Forward](realtime.md#restore-live-updates-after-back-or-forward).

## Build pages with `html::Page` and `slabs/_layout.rs`

Scaffold an HTML or HTMX slab directly with `--html`:

```bash
slabs new slab products list_products --method get --path /products --html
slabs new slab products create_product --method post --path /products --html
```

`html::Page::new` renders CSP-compliant HTML5 with `Theme::System` by default (`SLABS_THEME=system|light|dark`, or `config.with_theme(...)` in `src/main.rs`):

- `Theme::System` (default) sets `data-theme="system"` so Basecoat tokens follow OS light and dark settings with zero JS.
- `Theme::Light` emits single-theme light HTML with no dark classes.
- `Theme::Dark` sets `class="dark"` to lock dark mode.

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

`html::document(title, stylesheets, scripts, body)` is shorthand for `html::Page::new` with `Theme::System`. Wrap HTML emails in `email_layout("Order confirmed", body)`.

### App icons

`.icon(url)` renders `<link rel="icon">` with `type` inferred from the extension; call it again for extra formats. `.apple_touch_icon(url)` renders `<link rel="apple-touch-icon">` (use a square opaque PNG at least 180x180). Generated pages link `assets/icon.svg` and `assets/icon-512.png`. Both methods work on `Page::bare`.

### Head metadata, sitemaps, and `robots.txt`

`html::Page` provides `.canonical(url)`, `.robots(Robots::Index | NoIndex | NoIndexNoFollow)`, and `.head(markup)` for Open Graph tags or `slabs::json_ld(&value)?`:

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

When `robots` is `NoIndex` or `NoIndexNoFollow`, `Page::render` omits `<link rel="canonical">` so directives never conflict. Built-in error pages and `redirect_external` also send `X-Robots-Tag: noindex, nofollow`.

Build `sitemap.xml` with `slabs::Sitemap` and `slabs::SitemapUrl` (up to 50,000 URLs and 50 MiB per file), and serve `robots.txt` as `text/plain` in its own slab:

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
```

List only canonical `200` pages in a sitemap. Do not `Disallow` pages in `robots.txt` that rely on a `noindex` meta tag, or crawlers cannot read the tag. Always set `SLABS_PUBLIC_URL` in staging and production; when unset, `ctx.cache_control_for_public_urls(max_age)` returns `no-store` so CDNs never cache a forged `Host` header.

### Opt out of Tailwind or vendor scripts (`html::Page::bare`)

Start from `html::Page::bare(title, body)` to emit zero vendor tags and enable only what a page needs (`.with_basecoat`, `.with_htmx`, `.with_sse`, `.with_idiomorph`, `.with_alpine`, `.with_service_worker`, `.with_manifest`):

```rust
let page = html::Page::bare("Campfire", body)
    .with_htmx(true)
    .with_sse(true)
    .stylesheets(&ctx.assets.stylesheet_urls())
    .scripts(&ctx.assets.behavior_urls())
    .render();
```

To skip Tailwind CSS from day one, run `slabs new app my_app --css plain`. It writes plain CSS to `assets/styles/app.css`, uses `Page::bare`, and skips Tailwind in `Dockerfile` and `slabs dev`.

For an opt-in user theme switcher, store `Theme::parse_theme(&input.theme).as_str()` in a signed cookie via `ctx.auth.sign_cookie("theme", ...)` and read it with `ctx.auth.verify_cookie(&jar, "theme")`.

### Explicit layouts in `slabs/_layout.rs`

Share an app-wide shell by placing plain Rust layout functions in `slabs/_layout.rs` instead of a `views/` directory:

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
```

Each slab calls its layout explicitly (`crate::discovered_slabs::_layout::app(...)`). HTMX fragment slabs return raw `Markup` directly, and `rustc` checks every layout argument.

## Progressive HTMX swaps, safe JSON, and redirects

- Check `htmx::is_htmx(&headers)` to return a fragment plus `htmx::oob_replace` for HTMX clicks and a full `html::Page` for direct browser loads. Use `htmx::oob_upsert(container_id, item_id, "afterbegin", item_markup)` when the same insert can arrive from both an HTTP response and an SSE broadcast so duplicate DOM nodes never appear.
- Return `htmx::form_error_response(&headers, partial, full_page)` or `htmx::form_error_retarget(&headers, "#form-errors", partial, full_page)` with `field_error` and `error_summary` so HTTP `422` validation errors work with or without JavaScript. Because HTMX 2 does not swap `401`, `403`, or `429` error responses by default, return `422` for form validation errors or opt in explicitly on auth forms via a `htmx:beforeSwap` listener when rendering inline auth errors.
- Check `htmx::wants_html(&headers)` when a browser form submission can fail with a user-actionable `403`, `409`, `422`, or `429` error (such as an unverified email, a membership conflict, or a rate limit) and return `htmx::flash_redirect(&ctx.auth, &headers, jar, path, &Flash::error(...))` or an HTML error response so the static error-page middleware does not replace the message with a generic `public/{status}.html` page.
- Embed data safely with `json_script("boot-data", &payload)?` and `slabs::json_ld(&value)?`, which escape `<`, `>`, `&`, U+2028, and U+2029.
- Guard redirects with `htmx::redirect(path)`, `htmx::flash_redirect(...)`, `safe_return_path(raw, fallback)`, and explicit `redirect_external(url)`.

## Static error pages

Browser requests preferring `text/html` receive self-contained error pages with inline CSS and automatic light and dark styles, so they still render if the database or asset pipeline is down.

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

`slabs new app` writes editable starter copies of `public/404.html`, `public/422.html`, and `public/500.html` (and copies `/app/public` read-only into `Dockerfile`):

- Replace any status by adding `public/{status}.html` (for example `public/403.html`). Delete a file to fall back to the built-in page.
- `public/500.html` also covers other 5xx codes unless they have their own file.
- In `development`, overrides reload from disk on each error without restarting. In `staging` and `production`, they load once at boot.
- API callers (`Accept: application/json` or no `Accept`), non-boosted HTMX fragment requests, and slabs that already return `text/html` keep their own response body.
- Because `TestApp::post_plain_form*` does not send `Accept: text/html`, test browser form error paths with an explicit `Accept: text/html` header when verifying that users see the real error message instead of `public/{status}.html`.

## Serving AI agents and browser support

- **Public content sites.** Serve `/llms.txt` as an index and negotiate `Accept: text/markdown` with `Vary: Accept` on the same URL instead of duplicating routes under `/raw/...`.
- **Authenticated apps.** Expose typed JSON REST slabs with scoped Bearer tokens and OpenAPI 3.1 (`/_slabs/openapi.json`).
- **Browser support.** Essential interactions target Baseline Widely Available features unless `AGENTS.md` sets another target. Newer APIs require feature detection and a working fallback. Load only the relevant recipe from `.agents/skills/build-ui/SKILL.md` when building dialogs, forms, menus, navigation, tables, or live regions, and verify keyboard focus, error associations (`aria-describedby` or `aria-errormessage`), and `prefers-reduced-motion` in a real browser.
