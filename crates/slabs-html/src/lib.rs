//! Compile-time HTML rendering, document layout, HTMX helpers, and CSRF tokens for Slabs.
//!
//! This crate re-exports [`html!`] (aliased as `maud!` in `slabs::prelude`) so handlers build
//! auto-escaped HTML at compile time with zero runtime template engine.
//!
//! # Document layout
//!
//! [`document`] renders a complete, CSP-friendly HTML5 page with zero inline `<style>` or inline
//! `<script>` elements. Native view transitions (`@view-transition { navigation: auto; }`) ship
//! inside `/_slabs/vendor/basecoat.min.css`, and service-worker registration loads externally via
//! `/_slabs/vendor/sw-register.js` alongside Basecoat UI, HTMX 2 (with SSE and Idiomorph
//! `hx-ext="morph"` on `<body>`), and Alpine.js 3.
//! Pass app-compiled Tailwind CSS v4 stylesheets (for example `&ctx.assets.stylesheet_urls()`) and
//! module scripts via the `stylesheets` and `scripts` arguments.
//! All frontend assets are self-hosted with zero CDN or Node runtime requirement.
//!
//! # HTMX helpers
//!
//! The [`htmx`] module emits standard `HX-*` headers and `hx-swap-oob` fragments:
//!
//! - [`htmx::redirect`] triggers a full same-origin navigation via `HX-Redirect` (sanitized against open redirects).
//! - [`htmx::flash_redirect_for`] sets a signed flash cookie and redirects with `HX-Redirect` for HTMX requests and `303 See Other` for plain form posts.
//! - [`redirect_external`] emits an explicit `303 See Other` redirect to an `http://` or `https://` URL.
//! - [`htmx::with_trigger`] attaches an `HX-Trigger` client event header to a fragment.
//! - [`htmx::oob`], [`htmx::oob_replace`], and [`htmx::oob_delete`] wrap sanitized out-of-band DOM swaps.
//! - [`htmx::is_htmx`] and [`htmx::wants_json`] inspect `HX-Request` and `Accept` headers.
//!
//! # CSRF protection
//!
//! `slabs-http` already blocks cross-site, cookie-authenticated mutations with Fetch Metadata and
//! `Origin` checks. For actions that delete data or change permissions, also require a token:
//! [`action_token`] mints an expiring HMAC-signed token bound to the session, HTTP method, and
//! action path, and [`verify_action_token`] checks it in the handling slab. [`csrf_token`] and
//! [`verify_csrf`] mint and verify tokens bound to an arbitrary scope, such as a session id.
//!
//! # Usage
//!
//! ```rust,no_run
//! use axum::http::HeaderMap;
//! use axum::response::IntoResponse;
//! use slabs_html::{document, html, htmx};
//!
//! fn render_notice(headers: &HeaderMap, styles: &[String]) -> axum::response::Response {
//!     let fragment = html! {
//!         p id="notice" { "Saved." }
//!     };
//!
//!     if htmx::is_htmx(headers) {
//!         return htmx::oob_replace("notice", fragment).into_response();
//!     }
//!
//!     document("Notice", styles, &[], fragment).into_response()
//! }
//! ```

use axum::response::{IntoResponse, Response};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http::{header, HeaderMap, HeaderValue, StatusCode};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use slabs_auth::Auth;
use slabs_core::{SlabError, SlabResult};
use time::OffsetDateTime;

pub use maud::{html, Markup, PreEscaped, Render, DOCTYPE};
pub use slabs_core::Theme;

/// Cookie name used to store one-shot signed flash messages.
pub const FLASH_COOKIE_NAME: &str = "slabs_flash";

/// Cookie name used by [`read_theme_cookie`] and [`set_theme_cookie`] to persist an opt-in
/// signed user [`Theme`] preference (`system`, `light`, or `dark`).
pub const THEME_COOKIE_NAME: &str = "slabs_theme";

/// Read and verify the signed [`THEME_COOKIE_NAME`] preference cookie from `jar`, falling back
/// to `default` (typically `ctx.config.default_theme`) when absent, malformed, or tampered.
#[must_use]
pub fn read_theme_cookie(auth: &Auth, jar: &CookieJar, default: Theme) -> Theme {
    auth.verify_cookie(jar, THEME_COOKIE_NAME)
        .map_or(default, |raw| Theme::parse_theme(&raw))
}

/// Sign and store a user's [`Theme`] preference in the [`THEME_COOKIE_NAME`] cookie (1-year TTL,
/// `HttpOnly`, `SameSite=Lax`, `Path=/`).
pub fn set_theme_cookie(auth: &Auth, jar: CookieJar, theme: Theme) -> SlabResult<CookieJar> {
    let cookie = auth.sign_cookie(
        THEME_COOKIE_NAME,
        theme.as_str(),
        std::time::Duration::from_hours(365 * 24),
    )?;
    Ok(jar.add(cookie))
}

/// External service-worker registration script served at `/_slabs/vendor/sw-register.js`.
///
/// Referenced via `<script src="/_slabs/vendor/sw-register.js" defer></script>` from [`document`]
/// so pages emit zero inline scripts under strict Content Security Policies.
pub const SW_REGISTER_JS: &str = r#"if ("serviceWorker" in navigator) { window.addEventListener("load", function() { navigator.serviceWorker.register("/sw.js").catch(function() {}); }); }"#;

/// Severity level for a one-shot [`Flash`] banner message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FlashKind {
    /// Confirmation that an action succeeded.
    Success,
    /// Neutral informational notice.
    Info,
    /// Non-fatal cautionary notice.
    Warning,
    /// Error or failure notice.
    Error,
}

/// One-shot feedback message carried across a redirect in a signed cookie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flash {
    /// Severity level determining how the banner is styled.
    pub kind: FlashKind,
    /// Human-readable feedback text displayed to the user.
    pub message: String,
}

impl Flash {
    /// Create a [`FlashKind::Success`] flash message.
    #[must_use]
    pub fn success(message: impl Into<String>) -> Self {
        Self {
            kind: FlashKind::Success,
            message: message.into(),
        }
    }

    /// Create a [`FlashKind::Info`] flash message.
    #[must_use]
    pub fn info(message: impl Into<String>) -> Self {
        Self {
            kind: FlashKind::Info,
            message: message.into(),
        }
    }

    /// Create a [`FlashKind::Warning`] flash message.
    #[must_use]
    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            kind: FlashKind::Warning,
            message: message.into(),
        }
    }

    /// Create a [`FlashKind::Error`] flash message.
    #[must_use]
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            kind: FlashKind::Error,
            message: message.into(),
        }
    }
}

/// Returns `true` iff `path` is a safe relative application path that cannot trigger open redirects
/// or HTTP header injection.
fn is_safe_relative_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && !path.starts_with("/\\")
        && !path.contains('\\')
        && !path.bytes().any(|b| b < 0x20 || b == 0x7f)
}

/// Sanitize a user-supplied post-action return target (such as a `next` or `return_to` query/form
/// field) against open redirects and header injection.
///
/// Returns the trimmed `raw` slice when it starts with a single `/`, contains no backslashes,
/// whitespace, or ASCII control characters; otherwise returns `fallback`.
#[must_use]
pub fn safe_return_path<'a>(raw: &'a str, fallback: &'a str) -> &'a str {
    let trimmed = raw.trim();
    if is_safe_relative_path(trimmed) && !trimmed.chars().any(char::is_whitespace) {
        trimmed
    } else {
        fallback
    }
}

/// Emit an explicit `303 See Other` redirect to an external `http://` or `https://` URL.
///
/// Rejects non-HTTP(S) schemes (such as `javascript:`, `data:`, or relative paths) and any URL
/// containing ASCII control characters (`< 0x20` or `0x7F`).
pub fn redirect_external(url: &str) -> SlabResult<Response> {
    let trimmed = url.trim();
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(SlabError::bad_request(
            "redirect URL must not contain control characters",
        ));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| SlabError::bad_request("external redirect URL must be a valid URL"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host().is_none() {
        return Err(SlabError::bad_request(
            "external redirect URL must start with http:// or https:// and include a host",
        ));
    }
    let target = HeaderValue::from_str(trimmed)
        .map_err(|_| SlabError::bad_request("invalid redirect URL header value"))?;
    let mut headers = HeaderMap::new();
    headers.insert(header::LOCATION, target.clone());
    headers.insert("hx-redirect", target);
    Ok((StatusCode::SEE_OTHER, headers).into_response())
}

/// Escape `&`, `<`, `>`, `"`, and `'` into HTML entities for manually assembled strings.
///
/// Prefer [`html!`] (`maud!` in `slabs::prelude`), which auto-escapes interpolated values at
/// compile time.
pub fn escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Serialize `value` to JSON that is safe to place inside a `<script>` data block.
///
/// `helper` names the public caller in the error message.
fn script_safe_json<T: Serialize>(helper: &str, value: &T) -> SlabResult<String> {
    let raw = serde_json::to_string(value)
        .map_err(|e| SlabError::internal(format!("{helper} serialize failed: {e}")))?;
    let mut safe = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '<' => safe.push_str("\\u003c"),
            '>' => safe.push_str("\\u003e"),
            '&' => safe.push_str("\\u0026"),
            '\u{2028}' => safe.push_str("\\u2028"),
            '\u{2029}' => safe.push_str("\\u2029"),
            _ => safe.push(ch),
        }
    }
    Ok(safe)
}

/// Serialize `value` as JSON safely embedded inside `<script type="application/json" id="...">`.
///
/// Escapes `<`, `>`, `&`, U+2028, and U+2029 so untrusted strings cannot break out of the
/// `<script>` tag or smuggle executable HTML/JavaScript.
pub fn json_script<T: Serialize>(id: &str, value: &T) -> SlabResult<Markup> {
    let safe = script_safe_json("json_script", value)?;
    Ok(html! {
        script type="application/json" id=(id) { (PreEscaped(safe)) }
    })
}

/// Serialize `value` as a JSON-LD structured data block: `<script type="application/ld+json">`.
///
/// Search engines and answer engines read these blocks for schema.org data such as
/// `Organization`, `Article`, `BreadcrumbList`, or `FAQPage`. Pass the result to
/// [`Page::head`].
///
/// Escapes `<`, `>`, `&`, U+2028, and U+2029 as `\uXXXX` sequences, the same way [`json_script`]
/// does, so user-supplied titles and excerpts cannot close the tag. JSON parsers decode the
/// sequences back to the original characters. Browsers never execute the block, so it needs no
/// `script-src` Content Security Policy exception.
///
/// # Example
///
/// ```rust
/// use slabs_html::{html, json_ld, Page};
///
/// let data = serde_json::json!({
///     "@context": "https://schema.org",
///     "@type": "Article",
///     "headline": "Postmortem: </script> in a title",
/// });
/// let page = Page::new("Postmortem", html! { main { h1 { "Postmortem" } } })
///     .head(json_ld(&data)?)
///     .render()
///     .into_string();
/// assert!(page.contains(r#"<script type="application/ld+json">"#));
/// assert!(page.contains(r"Postmortem: \u003c/script\u003e in a title"));
/// assert!(!page.contains("Postmortem: </script>"));
/// # Ok::<(), slabs_core::SlabError>(())
/// ```
///
/// # Errors
///
/// Returns an internal [`SlabError`] when `value` cannot be serialized to JSON.
pub fn json_ld<T: Serialize>(value: &T) -> SlabResult<Markup> {
    let safe = script_safe_json("json_ld", value)?;
    Ok(html! {
        script type="application/ld+json" { (PreEscaped(safe)) }
    })
}

/// Standard HTMX 2 helpers for `HX-*` headers, `hx-swap-oob` fragments, and signed flash cookies.
pub mod htmx {
    use super::{
        header, html, is_safe_relative_path, Auth, Cookie, CookieJar, Deserialize, Flash,
        FlashKind, HeaderMap, HeaderValue, IntoResponse, Markup, OffsetDateTime, PreEscaped,
        Response, SameSite, Serialize, StatusCode, FLASH_COOKIE_NAME, URL_SAFE_NO_PAD,
    };
    use base64::Engine as _;

    #[derive(Serialize, Deserialize)]
    struct FlashEnvelope {
        kind: FlashKind,
        message: String,
        exp: i64,
    }

    fn sanitize_dom_id(target_id: &str) -> String {
        let clean: String = target_id
            .trim_start_matches('#')
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if clean.is_empty() {
            "oob".to_string()
        } else {
            clean
        }
    }

    fn sanitize_swap(swap: &str) -> &'static str {
        match swap {
            "innerHTML" => "innerHTML",
            "beforebegin" => "beforebegin",
            "afterbegin" => "afterbegin",
            "beforeend" => "beforeend",
            "afterend" => "afterend",
            "delete" => "delete",
            "none" => "none",
            _ => "outerHTML",
        }
    }

    /// Store a signed, 60-second expiring one-shot [`Flash`] message in the `slabs_flash` cookie
    /// (`HttpOnly`, `SameSite=Lax`, `Path=/`, `Max-Age=60`).
    #[must_use = "return the updated CookieJar in your response so the flash cookie is sent"]
    pub fn set_flash(auth: &Auth, jar: CookieJar, flash: &Flash) -> CookieJar {
        let envelope = FlashEnvelope {
            kind: flash.kind,
            message: flash.message.clone(),
            exp: OffsetDateTime::now_utc().unix_timestamp() + 60,
        };
        let Ok(json) = serde_json::to_vec(&envelope) else {
            return jar;
        };
        let encoded = URL_SAFE_NO_PAD.encode(json);
        let sig = auth.sign_with_domain("flash:v1", &encoded);
        let cookie = Cookie::build((FLASH_COOKIE_NAME, format!("{encoded}.{sig}")))
            .path("/")
            .http_only(true)
            .same_site(SameSite::Lax)
            .secure(auth.cookie_secure())
            .max_age(time::Duration::seconds(60))
            .build();
        jar.add(cookie)
    }

    /// Read and verify the signed `slabs_flash` cookie, removing it from `jar` if present.
    ///
    /// Returns `(jar, None)` when the cookie is absent, malformed, expired, or fails domain-separated
    /// HMAC verification.
    #[must_use = "return the updated CookieJar in your response so the flash cookie is cleared"]
    pub fn take_flash(auth: &Auth, jar: CookieJar) -> (CookieJar, Option<Flash>) {
        let Some(raw) = jar.get(FLASH_COOKIE_NAME).map(|c| c.value().to_string()) else {
            return (jar, None);
        };

        let removal = Cookie::build((FLASH_COOKIE_NAME, ""))
            .path("/")
            .http_only(true)
            .same_site(SameSite::Lax)
            .secure(auth.cookie_secure())
            .build();
        let jar = jar.remove(removal);

        let flash = decode_flash(auth, &raw);
        (jar, flash)
    }

    /// Set a signed [`Flash`] cookie and return `303 See Other` with both `Location` and `HX-Redirect`.
    ///
    /// Use this for forms that submit without HTMX. For a slab that HTMX forms submit to, use
    /// [`flash_redirect_for`]: the browser follows a `303` inside HTMX's request before HTMX reads
    /// `HX-Redirect`, so HTMX swaps the whole destination page into the form's target. Falls back
    /// to `"/"` if `location` is not a safe relative path (blocking open redirects such as
    /// `//evil.com`).
    pub fn flash_redirect(auth: &Auth, jar: CookieJar, location: &str, flash: &Flash) -> Response {
        let jar = set_flash(auth, jar, flash);
        let safe_location = if is_safe_relative_path(location) {
            location
        } else {
            "/"
        };
        let target =
            HeaderValue::from_str(safe_location).unwrap_or_else(|_| HeaderValue::from_static("/"));
        let mut headers = HeaderMap::new();
        headers.insert(header::LOCATION, target.clone());
        headers.insert("hx-redirect", target);
        (StatusCode::SEE_OTHER, jar, headers).into_response()
    }

    /// Set a signed [`Flash`] cookie and redirect to `location` in the form the request expects.
    ///
    /// For an HTMX request (`HX-Request: true`), returns `200 OK` with `HX-Redirect` and no
    /// `Location`, so HTMX loads the destination as a full page instead of swapping it into the
    /// form's target. Every other request gets the `303 See Other` with `Location` that
    /// [`flash_redirect`] returns, so the same slab still works when JavaScript is off. Both
    /// responses carry the flash cookie. Falls back to `"/"` if `location` is not a safe relative
    /// path (blocking open redirects such as `//evil.com`).
    pub fn flash_redirect_for(
        auth: &Auth,
        headers: &HeaderMap,
        jar: CookieJar,
        location: &str,
        flash: &Flash,
    ) -> Response {
        if is_htmx(headers) {
            (set_flash(auth, jar, flash), redirect(location)).into_response()
        } else {
            flash_redirect(auth, jar, location, flash)
        }
    }

    fn decode_flash(auth: &Auth, raw: &str) -> Option<Flash> {
        let (encoded, sig) = raw.split_once('.')?;
        if encoded.is_empty() || sig.is_empty() || sig.contains('.') {
            return None;
        }
        if !auth.verify_with_domain("flash:v1", encoded, sig) {
            return None;
        }
        let bytes = URL_SAFE_NO_PAD.decode(encoded).ok()?;
        let envelope: FlashEnvelope = serde_json::from_slice(&bytes).ok()?;
        if envelope.exp < OffsetDateTime::now_utc().unix_timestamp() {
            return None;
        }
        Some(Flash {
            kind: envelope.kind,
            message: envelope.message,
        })
    }

    /// Return a `200 OK` response with `HX-Redirect` so HTMX performs a full navigation.
    ///
    /// Return this only to HTMX requests. A form submitted without HTMX receives an empty page,
    /// so a slab that serves both checks [`is_htmx`] and redirects other requests with
    /// `axum::response::Redirect::to`, or uses [`flash_redirect_for`] when it sets a flash
    /// message. Falls back to `"/"` if `path` is not a safe relative path (blocking open
    /// redirects).
    pub fn redirect(path: &str) -> Response {
        let safe_path = if is_safe_relative_path(path) {
            path
        } else {
            "/"
        };
        let mut headers = HeaderMap::new();
        headers.insert(
            "hx-redirect",
            HeaderValue::from_str(safe_path).unwrap_or_else(|_| HeaderValue::from_static("/")),
        );
        (StatusCode::OK, headers).into_response()
    }

    /// Return a `200 OK` HTML fragment with an `HX-Trigger` client event header.
    pub fn with_trigger(markup: Markup, event: &str) -> Response {
        let mut headers = HeaderMap::new();
        if let Ok(val) = HeaderValue::from_str(event) {
            headers.insert("hx-trigger", val);
        }
        (StatusCode::OK, headers, markup).into_response()
    }

    /// Wrap `inner` in an HTMX out-of-band swap container (`hx-swap-oob`).
    ///
    /// Sanitizes `target_id` to `[A-Za-z0-9_-]` (falling back to `"oob"`) and validates `swap`
    /// against the HTMX swap allowlist (`innerHTML`, `outerHTML`, `beforebegin`, `afterbegin`,
    /// `beforeend`, `afterend`, `delete`, `none`; defaulting to `"outerHTML"`).
    pub fn oob(target_id: &str, swap: &str, inner: Markup) -> Markup {
        let clean_id = sanitize_dom_id(target_id);
        let safe_swap = sanitize_swap(swap);
        let attr = format!("{safe_swap}:#{clean_id}");
        html! {
            div hx-swap-oob=(attr) { (PreEscaped(inner.into_string())) }
        }
    }

    /// Emit an HTMX out-of-band delete instruction (`hx-swap-oob="delete"`) for `target_id`.
    ///
    /// Sanitizes `target_id` to `[A-Za-z0-9_-]` (falling back to `"oob"`).
    pub fn oob_delete(target_id: &str) -> Markup {
        let clean_id = sanitize_dom_id(target_id);
        html! {
            div id=(clean_id) hx-swap-oob="delete" {}
        }
    }

    /// Emit an HTMX out-of-band `outerHTML` swap targeting `target_id`.
    ///
    /// Sanitizes `target_id` to `[A-Za-z0-9_-]` (falling back to `"oob"`).
    pub fn oob_replace(target_id: &str, inner: Markup) -> Markup {
        let clean_id = sanitize_dom_id(target_id);
        html! {
            div hx-swap-oob=(format!("outerHTML:#{clean_id}")) { (PreEscaped(inner.into_string())) }
        }
    }

    /// Return `true` when the request carries `HX-Request: true` (case-insensitive).
    pub fn is_htmx(headers: &HeaderMap) -> bool {
        headers
            .get("hx-request")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
    }

    fn parse_q_value(params: &str) -> f32 {
        for param in params.split(';') {
            let trimmed = param.trim();
            if let Some(val) = trimmed
                .strip_prefix("q=")
                .or_else(|| trimmed.strip_prefix("Q="))
            {
                if let Ok(parsed) = val.trim().parse::<f32>() {
                    if parsed.is_finite() {
                        return parsed.clamp(0.0, 1.0);
                    }
                }
                return 0.0;
            }
        }
        1.0
    }

    /// Return `true` when the `Accept` header prefers `application/json` over HTML (honoring
    /// RFC 9110 `q=` quality weights, and returning `false` for HTMX requests).
    pub fn wants_json(headers: &HeaderMap) -> bool {
        if is_htmx(headers) {
            return false;
        }
        let Some(accept) = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()) else {
            return false;
        };

        let mut best_json: Option<(f32, usize)> = None;
        let mut best_html: Option<(f32, usize)> = None;

        for (idx, raw_range) in accept.split(',').enumerate() {
            let trimmed = raw_range.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (media, params) = trimmed.split_once(';').unwrap_or((trimmed, ""));
            let media_lower = media.trim().to_ascii_lowercase();
            let q = parse_q_value(params);

            if (media_lower == "application/json"
                || (media_lower.starts_with("application/") && media_lower.ends_with("+json")))
                && best_json.is_none_or(|(prev_q, _)| q > prev_q)
            {
                best_json = Some((q, idx));
            } else if media_lower == "text/html" && best_html.is_none_or(|(prev_q, _)| q > prev_q) {
                best_html = Some((q, idx));
            }
        }

        let Some((json_q, json_idx)) = best_json else {
            return false;
        };
        if json_q <= 0.0 {
            return false;
        }
        match best_html {
            Some((html_q, html_idx)) => {
                if (json_q - html_q).abs() < f32::EPSILON {
                    json_idx < html_idx
                } else {
                    json_q > html_q
                }
            }
            None => true,
        }
    }

    /// Progressive-enhancement `422 Unprocessable Entity` form validation response.
    ///
    /// Returns `partial` for HTMX requests (`HX-Request: true`) and `full_page` for standard
    /// browser form submissions with JavaScript disabled.
    #[must_use]
    pub fn form_error_response(
        headers: &HeaderMap,
        partial: Markup,
        full_page: Markup,
    ) -> Response {
        if is_htmx(headers) {
            (StatusCode::UNPROCESSABLE_ENTITY, partial).into_response()
        } else {
            (StatusCode::UNPROCESSABLE_ENTITY, full_page).into_response()
        }
    }

    /// Progressive-enhancement `422 Unprocessable Entity` response that retargets HTMX swaps.
    ///
    /// For HTMX requests, attaches `HX-Retarget: <target>` and `HX-Reswap: innerHTML` alongside
    /// `partial`; for standard browser submissions, renders `full_page` with `422`.
    #[must_use]
    pub fn form_error_retarget(
        headers: &HeaderMap,
        target: &str,
        partial: Markup,
        full_page: Markup,
    ) -> Response {
        if !is_htmx(headers) {
            return (StatusCode::UNPROCESSABLE_ENTITY, full_page).into_response();
        }
        let mut resp = (StatusCode::UNPROCESSABLE_ENTITY, partial).into_response();
        if let Ok(val) = HeaderValue::from_str(target) {
            resp.headers_mut()
                .insert(header::HeaderName::from_static("hx-retarget"), val);
        }
        resp.headers_mut().insert(
            header::HeaderName::from_static("hx-reswap"),
            HeaderValue::from_static("innerHTML"),
        );
        resp
    }
}

/// Render an accessible inline validation message for `field` from [`slabs_core::Validate::errors`].
///
/// Renders empty [`Markup`] when `field` has no recorded errors.
#[must_use]
pub fn field_error(
    errors: &std::collections::BTreeMap<String, Vec<String>>,
    field: &str,
) -> Markup {
    let Some(messages) = errors.get(field) else {
        return html! {};
    };
    if messages.is_empty() {
        return html! {};
    }
    let joined = messages.join("; ");
    html! {
        p class="text-sm text-destructive mt-1" role="alert" data-field-error=(field) {
            (joined)
        }
    }
}

/// Render a Basecoat destructive alert summarizing all accumulated form validation errors.
///
/// Renders empty [`Markup`] when `errors` is empty.
#[must_use]
pub fn error_summary(errors: &std::collections::BTreeMap<String, Vec<String>>) -> Markup {
    if errors.is_empty() {
        return html! {};
    }
    html! {
        div class="alert" role="alert" data-variant="destructive" data-form-errors="true" {
            section {
                ul class="list-disc pl-4 space-y-1 text-sm" {
                    @for (field, messages) in errors {
                        @for msg in messages {
                            li {
                                strong { (field) }
                                ": "
                                (msg)
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Render a Basecoat alert banner for an optional [`Flash`] message.
///
/// Renders a `<div class="alert" role="status">` when `flash` is `Some`, applying
/// `data-variant="destructive"` for [`FlashKind::Error`], or empty [`Markup`] when `None`.
#[must_use]
pub fn flash_banner(flash: Option<&Flash>) -> Markup {
    let Some(flash) = flash else {
        return html! {};
    };
    let (kind_str, variant) = match flash.kind {
        FlashKind::Success => ("success", None),
        FlashKind::Info => ("info", None),
        FlashKind::Warning => ("warning", None),
        FlashKind::Error => ("error", Some("destructive")),
    };
    html! {
        div class="alert" role="status" data-flash-kind=(kind_str) data-variant=[variant] {
            section {
                p { (flash.message) }
            }
        }
    }
}

const VENDOR_BASECOAT: u8 = 1 << 0;
const VENDOR_HTMX: u8 = 1 << 1;
const VENDOR_SSE: u8 = 1 << 2;
const VENDOR_IDIOMORPH: u8 = 1 << 3;
const VENDOR_ALPINE: u8 = 1 << 4;
const VENDOR_SERVICE_WORKER: u8 = 1 << 5;
const VENDOR_MANIFEST: u8 = 1 << 6;
const VENDOR_ALL: u8 = VENDOR_BASECOAT
    | VENDOR_HTMX
    | VENDOR_SSE
    | VENDOR_IDIOMORPH
    | VENDOR_ALPINE
    | VENDOR_SERVICE_WORKER
    | VENDOR_MANIFEST;

/// Search engine indexing directives that [`Page::robots`] renders as
/// `<meta name="robots" content="...">`.
///
/// Without a robots tag, crawlers index a page and follow its links. Set one on every public page
/// so each slab states its intent. [`Robots::as_str`] returns the same directives for an
/// `X-Robots-Tag` response header on redirects, files, and other non-HTML responses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Robots {
    /// Index the page, follow its links, and allow full-length text, image, and video previews in
    /// results: `index, follow, max-image-preview:large, max-snippet:-1, max-video-preview:-1`.
    Index,
    /// Keep the page out of results but follow its links: `noindex, follow`. Use it on sign-in
    /// pages and on filtered or searched listings whose links lead to indexable pages.
    NoIndex,
    /// Keep the page out of results and ignore its links: `noindex, nofollow`. Use it on private,
    /// per-user, and token-bearing pages such as invitations.
    NoIndexNoFollow,
}

impl Robots {
    /// Return the directive list for a `<meta name="robots">` tag or an `X-Robots-Tag` header.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Index => {
                "index, follow, max-image-preview:large, max-snippet:-1, max-video-preview:-1"
            }
            Self::NoIndex => "noindex, follow",
            Self::NoIndexNoFollow => "noindex, nofollow",
        }
    }
}

/// Typed builder for CSP-friendly HTML5 pages rendered with compile-time [`Markup`].
///
/// Emits zero inline `<style>` or inline `<script>` elements. Defaults to [`Theme::System`]
/// (follows OS `prefers-color-scheme` automatically with no UI toggle; override at the app level
/// with `SLABS_THEME=light` or `.theme(Theme::Light)` to emit pure single-theme HTML with zero
/// dark theme classes or attributes). [`Page::new`] loads batteries-included vendored primitives
/// (Basecoat UI, HTMX 2, SSE, Idiomorph, Alpine.js 3, PWA manifest, and service worker); use
/// [`Page::bare`] or individual `.with_*` toggles to opt out of unused CSS/JS.
///
/// # Example
///
/// ```rust,no_run
/// use slabs_html::{html, Page, Theme};
///
/// let styles = vec!["/assets/abc123/styles/app.css".to_string()];
/// let page = Page::new("Store", html! { main { h1 { "Store" } } })
///     .theme(Theme::Light)
///     .theme_color("#D34516")
///     .description("Handmade camp gear")
///     .stylesheets(&styles)
///     .render();
/// ```
#[derive(Debug)]
pub struct Page<'a> {
    title: String,
    body: Markup,
    lang: String,
    theme: Theme,
    theme_color: Option<String>,
    description: Option<String>,
    canonical: Option<String>,
    robots: Option<Robots>,
    icons: Vec<String>,
    apple_touch_icon: Option<String>,
    head: Vec<Markup>,
    body_class: String,
    stylesheets: &'a [String],
    scripts: &'a [String],
    vendor_flags: u8,
}

impl<'a> Page<'a> {
    /// Create a new HTML5 page defaulting to [`Theme::System`] (automatic light and dark themes
    /// matching OS preferences, with zero JS and no UI toggle) and batteries-included vendored
    /// assets (Basecoat, HTMX, SSE, Idiomorph, Alpine, PWA manifest, and service worker).
    #[must_use]
    pub fn new(title: impl Into<String>, body: Markup) -> Self {
        Self {
            title: title.into(),
            body,
            lang: "en".to_string(),
            theme: Theme::System,
            theme_color: None,
            description: None,
            canonical: None,
            robots: None,
            icons: Vec::new(),
            apple_touch_icon: None,
            head: Vec::new(),
            body_class: "min-h-screen bg-background text-foreground antialiased".to_string(),
            stylesheets: &[],
            scripts: &[],
            vendor_flags: VENDOR_ALL,
        }
    }

    /// Create a minimal HTML5 page with **zero** vendored CSS or JavaScript and an empty `<body>`
    /// class list.
    ///
    /// Preserves `<!DOCTYPE html>`, `lang`, [`Theme`], `color-scheme`, `theme-color`, `description`,
    /// `canonical`, `robots`, icons, [`Page::head`] markup, app `stylesheets`, and app `scripts`. Opt back
    /// into individual vendored primitives with [`Page::with_htmx`], [`Page::with_sse`],
    /// [`Page::with_idiomorph`], [`Page::with_alpine`], [`Page::with_basecoat`],
    /// [`Page::with_manifest`], and [`Page::with_service_worker`].
    #[must_use]
    pub fn bare(title: impl Into<String>, body: Markup) -> Self {
        Self {
            title: title.into(),
            body,
            lang: "en".to_string(),
            theme: Theme::System,
            theme_color: None,
            description: None,
            canonical: None,
            robots: None,
            icons: Vec::new(),
            apple_touch_icon: None,
            head: Vec::new(),
            body_class: String::new(),
            stylesheets: &[],
            scripts: &[],
            vendor_flags: 0,
        }
    }

    const fn set_vendor_flag(mut self, flag: u8, enabled: bool) -> Self {
        if enabled {
            self.vendor_flags |= flag;
        } else {
            self.vendor_flags &= !flag;
        }
        self
    }

    const fn has_vendor_flag(&self, flag: u8) -> bool {
        (self.vendor_flags & flag) != 0
    }

    /// Toggle vendored Basecoat CSS and JS (`/_slabs/vendor/basecoat.min.{css,js}`).
    #[must_use]
    pub const fn with_basecoat(self, enabled: bool) -> Self {
        self.set_vendor_flag(VENDOR_BASECOAT, enabled)
    }

    /// Toggle vendored HTMX 2 (`/_slabs/vendor/htmx.min.js`) and its `<meta name="htmx-config">`.
    #[must_use]
    pub const fn with_htmx(self, enabled: bool) -> Self {
        self.set_vendor_flag(VENDOR_HTMX, enabled)
    }

    /// Toggle the vendored HTMX SSE extension (`/_slabs/vendor/htmx-ext-sse.js`).
    #[must_use]
    pub const fn with_sse(self, enabled: bool) -> Self {
        self.set_vendor_flag(VENDOR_SSE, enabled)
    }

    /// Toggle vendored Idiomorph (`/_slabs/vendor/idiomorph-ext.min.js` and `hx-ext="morph"`).
    #[must_use]
    pub const fn with_idiomorph(self, enabled: bool) -> Self {
        self.set_vendor_flag(VENDOR_IDIOMORPH, enabled)
    }

    /// Toggle vendored Alpine.js 3 (`/_slabs/vendor/alpine.min.js`).
    #[must_use]
    pub const fn with_alpine(self, enabled: bool) -> Self {
        self.set_vendor_flag(VENDOR_ALPINE, enabled)
    }

    /// Toggle automatic service-worker registration (`/_slabs/vendor/sw-register.js`).
    #[must_use]
    pub const fn with_service_worker(self, enabled: bool) -> Self {
        self.set_vendor_flag(VENDOR_SERVICE_WORKER, enabled)
    }

    /// Toggle the `<link rel="manifest" href="/manifest.webmanifest">` tag.
    #[must_use]
    pub const fn with_manifest(self, enabled: bool) -> Self {
        self.set_vendor_flag(VENDOR_MANIFEST, enabled)
    }

    /// Set the `<html lang="...">` attribute (defaults to `"en"`).
    #[must_use]
    pub fn lang(mut self, lang: impl Into<String>) -> Self {
        self.lang = lang.into();
        self
    }

    /// Set the color scheme applied to `<html>` (defaults to [`Theme::System`]).
    ///
    /// Pass `ctx.config.default_theme` to honor the app-level `SLABS_THEME` setting. Selecting
    /// [`Theme::Light`] omits all dark theme classes and `data-theme` attributes from the HTML.
    #[must_use]
    pub const fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    /// Set an explicit `<meta name="theme-color" content="...">` value, overriding the default
    /// light/dark adaptive browser chrome color.
    #[must_use]
    pub fn theme_color(mut self, color: impl Into<String>) -> Self {
        self.theme_color = Some(color.into());
        self
    }

    /// Add a `<meta name="description" content="...">` tag in `<head>`.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Add a `<link rel="canonical" href="...">` tag in `<head>`.
    ///
    /// Pass the absolute URL of the preferred version of this page, for example
    /// `format!("{}/books/{id}", ctx.public_base_url(None))`. Leave it unset on pages marked
    /// [`Robots::NoIndex`] or [`Robots::NoIndexNoFollow`]: a canonical link asks search engines to
    /// index a URL, and the robots tag asks them not to.
    #[must_use]
    pub fn canonical(mut self, url: impl Into<String>) -> Self {
        self.canonical = Some(url.into());
        self
    }

    /// Add a `<meta name="robots" content="...">` tag in `<head>`. See [`Robots`] for the
    /// directives each variant emits.
    #[must_use]
    pub const fn robots(mut self, robots: Robots) -> Self {
        self.robots = Some(robots);
        self
    }

    /// Add a `<link rel="icon">` tag in `<head>` for the browser tab and bookmarks.
    ///
    /// Pass a hashed asset URL, for example `ctx.assets.url("icon.svg")`. `Page` sets the `type`
    /// attribute from the file extension (`.svg`, `.png`, `.ico`, `.webp`, `.gif`, `.jpg`, or
    /// `.avif`), so a browser that cannot display the format skips the link. Each call adds
    /// another link in call order. Without an icon link, browsers request `/favicon.ico`, which a
    /// Slabs app does not serve unless it defines that route.
    ///
    /// # Example
    ///
    /// ```rust
    /// use slabs_html::{html, Page};
    ///
    /// let page = Page::new("Store", html! { main { h1 { "Store" } } })
    ///     .icon("/assets/3f9a/icon.svg")
    ///     .apple_touch_icon("/assets/b71c/icon-512.png")
    ///     .render()
    ///     .into_string();
    /// assert!(page.contains(r#"<link rel="icon" type="image/svg+xml" href="/assets/3f9a/icon.svg">"#));
    /// assert!(page.contains(r#"<link rel="apple-touch-icon" href="/assets/b71c/icon-512.png">"#));
    /// ```
    #[must_use]
    pub fn icon(mut self, href: impl Into<String>) -> Self {
        self.icons.push(href.into());
        self
    }

    /// Add a `<link rel="apple-touch-icon">` tag in `<head>`.
    ///
    /// Safari on iPhone and iPad uses this image when someone adds the page to the Home Screen.
    /// Pass a square PNG with an opaque background, at least 180 by 180 pixels, for example
    /// `ctx.assets.url("icon-512.png")`. A later call replaces the earlier URL.
    #[must_use]
    pub fn apple_touch_icon(mut self, href: impl Into<String>) -> Self {
        self.apple_touch_icon = Some(href.into());
        self
    }

    /// Append markup inside `<head>`, after `<title>` and the canonical link, and before
    /// stylesheets and scripts.
    ///
    /// Use it for page metadata that the builder does not model, such as Open Graph and Twitter
    /// Card tags, `hreflang` alternates, preload hints, and [`json_ld`] structured data. Use
    /// [`Page::canonical`] and [`Page::robots`] for those two tags. Each call appends in order, so
    /// a layout can add site-wide tags and a slab can add its own.
    ///
    /// `Page` inserts the markup as is. Build it with [`html!`] so attribute values stay escaped.
    /// Keep executable `<script>` and `<style>` elements out of it so the page stays free of inline
    /// code.
    ///
    /// # Example
    ///
    /// ```rust
    /// use slabs_html::{html, Page, Robots};
    ///
    /// let url = "https://status.example.com/incidents/42";
    /// let page = Page::new("Incident 42", html! { main { h1 { "Incident 42" } } })
    ///     .description("Database failover on 4 December.")
    ///     .canonical(url)
    ///     .robots(Robots::Index)
    ///     .head(html! {
    ///         meta property="og:type" content="article";
    ///         meta property="og:title" content="Incident 42";
    ///         meta property="og:url" content=(url);
    ///     })
    ///     .render()
    ///     .into_string();
    /// assert!(page.contains(
    ///     r#"<link rel="canonical" href="https://status.example.com/incidents/42">"#
    /// ));
    /// assert!(page.contains(r#"<meta property="og:type" content="article">"#));
    /// ```
    #[must_use]
    pub fn head(mut self, markup: Markup) -> Self {
        self.head.push(markup);
        self
    }

    /// Override the `class` attribute on `<body>`.
    #[must_use]
    pub fn body_class(mut self, class: impl Into<String>) -> Self {
        self.body_class = class.into();
        self
    }

    /// Attach app-compiled stylesheet URLs (for example `&ctx.assets.stylesheet_urls()`).
    #[must_use]
    pub const fn stylesheets(mut self, stylesheets: &'a [String]) -> Self {
        self.stylesheets = stylesheets;
        self
    }

    /// Attach ES module script URLs (for example `&ctx.assets.behavior_urls()`).
    #[must_use]
    pub const fn scripts(mut self, scripts: &'a [String]) -> Self {
        self.scripts = scripts;
        self
    }

    /// Render the complete HTML5 document into compile-time [`Markup`].
    #[must_use]
    pub fn render(self) -> Markup {
        const HTMX_CONFIG: &str = r#"{"responseHandling":[{"code":"204","swap":false},{"code":"[23]..","swap":true},{"code":"422","swap":true},{"code":"[45]..","swap":false,"error":true}]}"#;

        let html_class = match self.theme {
            Theme::Dark => Some("dark"),
            Theme::Light | Theme::System => None,
        };
        let data_theme = match self.theme {
            Theme::System => Some("system"),
            Theme::Dark | Theme::Light => None,
        };
        let color_scheme = match self.theme {
            Theme::System => "light dark",
            Theme::Light => "light",
            Theme::Dark => "dark",
        };

        let include_basecoat = self.has_vendor_flag(VENDOR_BASECOAT);
        let include_htmx = self.has_vendor_flag(VENDOR_HTMX);
        let include_sse = self.has_vendor_flag(VENDOR_SSE);
        let include_idiomorph = self.has_vendor_flag(VENDOR_IDIOMORPH);
        let include_alpine = self.has_vendor_flag(VENDOR_ALPINE);
        let include_sw = self.has_vendor_flag(VENDOR_SERVICE_WORKER);
        let include_manifest = self.has_vendor_flag(VENDOR_MANIFEST);
        let body_class_attr = (!self.body_class.is_empty()).then_some(self.body_class.as_str());
        let hx_ext_attr = include_idiomorph.then_some("morph");

        html! {
            (DOCTYPE)
            html lang=(self.lang) class=[html_class] data-theme=[data_theme] {
                head {
                    meta charset="utf-8";
                    meta name="viewport" content="width=device-width, initial-scale=1";
                    meta name="color-scheme" content=(color_scheme);
                    @if include_htmx {
                        meta name="htmx-config" content=(HTMX_CONFIG);
                    }
                    @if let Some(ref desc) = self.description {
                        meta name="description" content=(desc);
                    }
                    @if let Some(robots) = self.robots {
                        meta name="robots" content=(robots.as_str());
                    }
                    @if include_manifest {
                        link rel="manifest" href="/manifest.webmanifest";
                    }
                    @for href in &self.icons {
                        link rel="icon" type=[icon_media_type(href)] href=(href);
                    }
                    @if let Some(ref href) = self.apple_touch_icon {
                        link rel="apple-touch-icon" href=(href);
                    }
                    @if let Some(ref color) = self.theme_color {
                        meta name="theme-color" content=(color);
                    } @else {
                        @match self.theme {
                            Theme::System => {
                                meta name="theme-color" media="(prefers-color-scheme: light)" content="#ffffff";
                                meta name="theme-color" media="(prefers-color-scheme: dark)" content="#0a0a0a";
                            }
                            Theme::Light => {
                                meta name="theme-color" content="#ffffff";
                            }
                            Theme::Dark => {
                                meta name="theme-color" content="#0a0a0a";
                            }
                        }
                    }
                    @if include_manifest {
                        meta name="apple-mobile-web-app-capable" content="yes";
                    }
                    title { (self.title) }
                    @if let Some(ref url) = self.canonical {
                        link rel="canonical" href=(url);
                    }
                    @for markup in &self.head {
                        (markup)
                    }
                    @if include_basecoat {
                        link rel="stylesheet" href="/_slabs/vendor/basecoat.min.css";
                    }
                    @for href in self.stylesheets {
                        link rel="stylesheet" href=(href);
                    }
                    @if include_htmx {
                        script src="/_slabs/vendor/htmx.min.js" defer {}
                    }
                    @if include_sse {
                        script src="/_slabs/vendor/htmx-ext-sse.js" defer {}
                    }
                    @if include_idiomorph {
                        script src="/_slabs/vendor/idiomorph-ext.min.js" defer {}
                    }
                    @if include_basecoat {
                        script src="/_slabs/vendor/basecoat.min.js" defer {}
                    }
                    @if include_alpine {
                        script src="/_slabs/vendor/alpine.min.js" defer {}
                    }
                    @for src in self.scripts {
                        script type="module" src=(src) defer {}
                    }
                }
                body class=[body_class_attr] hx-ext=[hx_ext_attr] {
                    (PreEscaped(self.body.into_string()))
                    @if include_sw {
                        script src="/_slabs/vendor/sw-register.js" defer {}
                    }
                }
            }
        }
    }
}

impl From<Page<'_>> for Markup {
    fn from(page: Page<'_>) -> Self {
        page.render()
    }
}

impl IntoResponse for Page<'_> {
    fn into_response(self) -> Response {
        self.render().into_response()
    }
}

/// Media type for an icon URL, read from the extension of its last path segment.
fn icon_media_type(href: &str) -> Option<&'static str> {
    let path = href.split(['?', '#']).next().unwrap_or(href);
    let file = path.rsplit('/').next().unwrap_or(path);
    let (_, extension) = file.rsplit_once('.')?;
    [
        ("svg", "image/svg+xml"),
        ("png", "image/png"),
        ("ico", "image/x-icon"),
        ("webp", "image/webp"),
        ("gif", "image/gif"),
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("avif", "image/avif"),
    ]
    .into_iter()
    .find(|(known, _)| extension.eq_ignore_ascii_case(known))
    .map(|(_, media_type)| media_type)
}

/// Render a complete, CSP-friendly HTML5 page around `body` using compile-time [`Markup`].
///
/// Shorthand for [`Page::new`] with [`Theme::System`] (automatic system light/dark theme). Use
/// [`Page`] directly when customizing `lang`, [`Theme`] (for example
/// `.theme(ctx.config.default_theme)`), `theme_color`, `description`, `canonical`, `robots`,
/// icons, `head`, or `body_class`.
pub fn document(title: &str, stylesheets: &[String], scripts: &[String], body: Markup) -> Markup {
    Page::new(title, body)
        .stylesheets(stylesheets)
        .scripts(scripts)
        .render()
}

/// Render a clean, responsive, inline-styled HTML email document wrapping `body`.
///
/// Uses a centered 600px card with system fonts, zero external stylesheets, and zero JavaScript
/// so transactional emails render reliably across Apple Mail, Gmail, Outlook, and mobile clients.
#[must_use]
pub fn email_layout(title: &str, body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="color-scheme" content="light dark";
                title { (title) }
            }
            body style="margin:0;padding:24px 16px;background-color:#f4f4f5;color:#18181b;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;font-size:15px;line-height:1.6;" {
                table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" {
                    tr {
                        td align="center" {
                            table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="max-width:600px;background-color:#ffffff;border:1px solid #e4e4e7;border-radius:10px;padding:28px 24px;text-align:left;" {
                                tr {
                                    td {
                                        (PreEscaped(body.into_string()))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Validate that `url` is a clickable absolute `http://` or `https://` URL safe for outbound
/// emails.
///
/// Rejects relative paths (`/foo`), protocol-relative URLs (`//evil.example`), non-HTTP schemes
/// (`javascript:`, `data:`), empty hosts, whitespace, and control characters.
#[must_use]
pub fn safe_email_url(url: &str) -> Option<&str> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    Some(trimmed)
}

/// Resolve `url` into a full clickable `http://` or `https://` email URL.
///
/// Passes through valid absolute URLs unchanged, upgrades single-leading-`/` relative paths
/// against `base_url`, and returns `None` for unsafe schemes (`javascript:`, `data:`),
/// protocol-relative URLs (`//...`), or an invalid `base_url`.
#[must_use]
pub fn resolve_email_url(base_url: &str, url: &str) -> Option<String> {
    if let Some(abs) = safe_email_url(url) {
        return Some(abs.to_owned());
    }
    let trimmed = url.trim();
    if is_safe_relative_path(trimmed) && !trimmed.chars().any(char::is_whitespace) {
        let base = safe_email_url(base_url.trim().trim_end_matches('/'))?;
        return Some(format!("{base}{trimmed}"));
    }
    None
}

/// Render an inline-styled primary button and copy-paste fallback URL for HTML emails wrapped in
/// [`email_layout`].
///
/// Returns empty markup when `label` is blank or `url` is not a valid absolute `http://` /
/// `https://` URL (preventing broken relative links or unsafe schemes in email clients).
#[must_use]
pub fn email_cta(label: &str, url: &str) -> Markup {
    let label = label.trim();
    let Some(href) = safe_email_url(url).filter(|_| !label.is_empty()) else {
        return html! {};
    };
    html! {
        p style="margin:20px 0;" {
            a
                href=(href)
                style="display:inline-block;padding:10px 18px;background:#18181b;color:#ffffff;text-decoration:none;border-radius:6px;font-weight:600;font-size:14px;"
            {
                (label)
            }
        }
        p style="margin:0 0 12px;font-size:12px;color:#71717a;word-break:break-all;" {
            "Or copy and paste this link: "
            a href=(href) style="color:#3f3f46;" { (href) }
        }
    }
}

/// Render a subtle underlined footer or secondary link for HTML emails wrapped in
/// [`email_layout`].
///
/// Returns empty markup when `label` is blank or `url` is not a valid absolute `http://` /
/// `https://` URL.
#[must_use]
pub fn email_link(label: &str, url: &str) -> Markup {
    let label = label.trim();
    let Some(href) = safe_email_url(url).filter(|_| !label.is_empty()) else {
        return html! {};
    };
    html! {
        a href=(href) style="color:#71717a;text-decoration:underline;" { (label) }
    }
}

/// Generate a domain-separated, expiring HMAC-signed CSRF token bound to `scope`.
///
/// Uses 16 cryptographically random bytes (`OsRng`, 32 lowercase hex chars), embeds a 4-hour
/// Unix timestamp expiration, and signs `"{scope}\0{exp}\0{nonce}"` under domain `"csrf:v1"`.
/// Returns `"{exp}.{nonce}.{sig}"`.
pub fn csrf_token(auth: &Auth, scope: &str) -> String {
    sign_csrf(auth, CSRF_DOMAIN, scope)
}

/// Verify a submitted CSRF token against `scope`.
///
/// Returns a `403 Forbidden` [`SlabError`] if the token format, nonce, expiration, or
/// domain-separated HMAC signature is invalid.
pub fn verify_csrf(auth: &Auth, scope: &str, token: &str) -> SlabResult<()> {
    verify_signed_csrf(auth, CSRF_DOMAIN, scope, token)
}

/// Generate an expiring CSRF token that authorizes one action: `method` on `path` for the
/// session `session_id`.
///
/// Render it as a hidden `csrf_token` field in the form that confirms a destructive or
/// permission-changing action, and check it with [`verify_action_token`] in the slab that handles
/// the submission. Pass the concrete action path, such as `/organizations/org_1/delete`, so a
/// token minted for one action or resource cannot authorize another. A query string or fragment
/// and a trailing slash are ignored. Tokens expire after four hours, so render them on the page
/// that confirms the action rather than on long-lived pages.
///
/// Action tokens are signed under their own domain (`"csrf-action:v1"`), so a [`csrf_token`]
/// never verifies as an action token and an action token never verifies as a [`csrf_token`].
#[must_use]
pub fn action_token(auth: &Auth, session_id: &str, method: &http::Method, path: &str) -> String {
    sign_csrf(
        auth,
        ACTION_CSRF_DOMAIN,
        &action_scope(session_id, method, path),
    )
}

/// Verify a submitted [`action_token`] for `method` on `path` in the session `session_id`.
///
/// Call it on line 1 of the handler, after the session guard, with the request path (for example
/// from an `axum::http::Uri` extractor). Returns a `403 Forbidden` [`SlabError`] if the token is
/// malformed, expired, tampered with, or minted for another session, method, or path.
pub fn verify_action_token(
    auth: &Auth,
    session_id: &str,
    method: &http::Method,
    path: &str,
    token: &str,
) -> SlabResult<()> {
    verify_signed_csrf(
        auth,
        ACTION_CSRF_DOMAIN,
        &action_scope(session_id, method, path),
        token,
    )
}

const CSRF_DOMAIN: &str = "csrf:v1";
const ACTION_CSRF_DOMAIN: &str = "csrf-action:v1";

fn action_scope(session_id: &str, method: &http::Method, path: &str) -> String {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let path = match path.trim_end_matches('/') {
        "" => "/",
        trimmed => trimmed,
    };
    format!("{session_id}\0{method}\0{path}")
}

fn sign_csrf(auth: &Auth, domain: &str, scope: &str) -> String {
    let mut nonce_bytes = [0u8; 16];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = hex::encode(nonce_bytes);
    let exp = OffsetDateTime::now_utc().unix_timestamp() + 4 * 3600;
    let payload = format!("{scope}\0{exp}\0{nonce}");
    let sig = auth.sign_with_domain(domain, &payload);
    format!("{exp}.{nonce}.{sig}")
}

fn verify_signed_csrf(auth: &Auth, domain: &str, scope: &str, token: &str) -> SlabResult<()> {
    let mut parts = token.split('.');
    let (Some(exp_str), Some(nonce), Some(sig), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(SlabError::forbidden("invalid csrf token format"));
    };
    if nonce.len() != 32 || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(SlabError::forbidden("invalid csrf token format"));
    }
    let exp: i64 = exp_str
        .parse()
        .map_err(|_| SlabError::forbidden("invalid csrf token format"))?;
    if OffsetDateTime::now_utc().unix_timestamp() > exp {
        return Err(SlabError::forbidden("csrf token expired"));
    }
    let payload = format!("{scope}\0{exp}\0{nonce}");
    if auth.verify_with_domain(domain, &payload, sig) {
        Ok(())
    } else {
        Err(SlabError::forbidden("csrf token verification failed"))
    }
}

/// Render untrusted `CommonMark` and GitHub-flavored Markdown into safe [`Markup`].
///
/// Enables tables, strikethrough, and task lists. Heading attributes are explicitly disabled to
/// prevent Alpine/HTMX attribute injection (`x-init`, `x-data`, `hx-*`). Drops raw HTML blocks
/// and inline HTML tags so untrusted authors cannot inject `<script>` or event handlers. Rewrites
/// unsafe link or image URLs (disallowed schemes such as `javascript:`, `vbscript:`, `data:`,
/// protocol-relative `//` or `/\`, or URLs with ASCII control characters) to `"#"`, and adds
/// `rel="noopener noreferrer ugc"` to every rendered `<a>` link.
pub fn render_markdown(input: &str) -> Markup {
    use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};

    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(input, options).filter_map(|event| match event {
        Event::Html(_) | Event::InlineHtml(_) => None,
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            ..
        }) => {
            let candidate = if link_type == LinkType::Email
                && !dest_url.trim().to_ascii_lowercase().starts_with("mailto:")
            {
                format!("mailto:{}", dest_url.trim())
            } else {
                dest_url.to_string()
            };
            let href = escape(&sanitize_url(&candidate));
            let open_tag = if title.is_empty() {
                format!("<a href=\"{href}\" rel=\"noopener noreferrer ugc\">")
            } else {
                format!(
                    "<a href=\"{href}\" title=\"{}\" rel=\"noopener noreferrer ugc\">",
                    escape(&title)
                )
            };
            Some(Event::Html(open_tag.into()))
        }
        Event::End(TagEnd::Link) => Some(Event::Html("</a>".into())),
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) => Some(Event::Start(Tag::Image {
            link_type,
            dest_url: sanitize_url(&dest_url).into(),
            title,
            id,
        })),
        other => Some(other),
    });

    let mut html_out = String::with_capacity(input.len() + 64);
    pulldown_cmark::html::push_html(&mut html_out, parser);
    PreEscaped(html_out)
}

fn sanitize_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.bytes().any(|b| b <= 0x1f || b == 0x7f)
        || trimmed.starts_with("//")
        || trimmed.starts_with("/\\")
        || trimmed.starts_with('\\')
    {
        return "#".to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || lower.starts_with('/')
        || lower.starts_with('#')
        || !lower.contains(':')
    {
        trimmed.to_string()
    } else {
        "#".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_markdown_renders_gfm_adds_rel_and_blocks_xss_and_heading_attrs() {
        let md = "# Title\n\n# Hi {x-init=alert(1)}\n\n<script>alert(1)</script>\n<div hx-get=\"/evil\" x-init=\"pwn()\">bad</div>\n\n[ok](https://example.com) and [bad](javascript:alert(1)) and [proto](//evil.com) and [slash](/\\evil.com) and [ctrl](java&#x09;script:alert(1))\n\n| A | B |\n| - | - |\n| 1 | 2 |\n";
        let rendered = render_markdown(md).into_string();
        assert!(rendered.contains("<h1>Title</h1>"));
        assert!(rendered.contains("<h1>Hi {x-init=alert(1)}</h1>"));
        assert!(!rendered.contains("<h1 "));
        assert!(rendered.contains("<table>"));
        assert!(rendered
            .contains("<a href=\"https://example.com\" rel=\"noopener noreferrer ugc\">ok</a>"));
        assert!(!rendered.contains("<script>"));
        assert!(!rendered.contains("hx-get"));
        assert!(!rendered.contains("x-init=\"pwn()\""));
        assert!(!rendered.contains("javascript:"));
        assert!(!rendered.contains("href=\"//evil.com\""));
        assert!(!rendered.contains("href=\"/\\evil.com\""));
        assert!(!rendered.contains("java\tscript:"));
        assert_eq!(sanitize_url("https://example.com/\x01bad"), "#");
        assert_eq!(sanitize_url("https://example.com/\x7fbad"), "#");
    }

    #[test]
    fn render_markdown_heading_attributes_disabled_no_x_init_attr() {
        let rendered = render_markdown("# Hi {x-init=alert(1)}").into_string();
        assert!(rendered.contains("<h1>Hi {x-init=alert(1)}</h1>"));
        assert!(!rendered.contains("<h1 "));
    }

    #[test]
    fn safe_redirects_block_open_redirects_and_allow_relative_paths() {
        let auth = Auth::for_signing("test-redirect-secret-key", false);
        for unsafe_target in [
            "https://evil.com",
            "//evil.com",
            "/\\evil.com",
            "/foo\\bar",
            "/ok\r\nSet-Cookie: a=b",
            "relative/path",
        ] {
            let r1 = htmx::redirect(unsafe_target);
            assert_eq!(
                r1.headers()
                    .get("hx-redirect")
                    .and_then(|v| v.to_str().ok()),
                Some("/"),
                "redirect should reject {unsafe_target:?}"
            );

            let r2 =
                htmx::flash_redirect(&auth, CookieJar::new(), unsafe_target, &Flash::info("hi"));
            assert_eq!(
                r2.headers()
                    .get(header::LOCATION)
                    .and_then(|v| v.to_str().ok()),
                Some("/"),
                "flash_redirect should reject {unsafe_target:?}"
            );
        }

        let ok = htmx::redirect("/rooms/42?tab=chat");
        assert_eq!(
            ok.headers()
                .get("hx-redirect")
                .and_then(|v| v.to_str().ok()),
            Some("/rooms/42?tab=chat")
        );
    }

    #[test]
    fn redirect_external_allows_http_https_only() {
        let ok = redirect_external("https://example.com/callback?ok=1").unwrap();
        assert_eq!(ok.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            ok.headers()
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok()),
            Some("https://example.com/callback?ok=1")
        );

        assert!(redirect_external("javascript:alert(1)").is_err());
        assert!(redirect_external("/relative").is_err());
        assert!(redirect_external("https://example.com/\r\nbad").is_err());
        assert!(redirect_external("https://").is_err());
    }

    #[test]
    fn csrf_token_roundtrip_and_expiration_and_tamper_rejection() {
        let auth = Auth::for_signing("test-csrf-secret-key", false);
        let token = csrf_token(&auth, "ses_123");
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[1].len(), 32);

        verify_csrf(&auth, "ses_123", &token).expect("valid csrf token");
        assert!(verify_csrf(&auth, "ses_other", &token).is_err());
        assert!(verify_csrf(&auth, "ses_123", "not-a-valid-token").is_err());

        // Expired token signed with valid domain key must be rejected
        let expired_exp = OffsetDateTime::now_utc().unix_timestamp() - 10;
        let nonce = "0123456789abcdef0123456789abcdef";
        let sig = auth.sign_with_domain("csrf:v1", &format!("ses_123\0{expired_exp}\0{nonce}"));
        let expired = format!("{expired_exp}.{nonce}.{sig}");
        assert!(verify_csrf(&auth, "ses_123", &expired).is_err());
    }

    #[test]
    fn action_token_binds_session_method_and_path_and_stays_apart_from_csrf_token() {
        use http::Method;

        let auth = Auth::for_signing("test-csrf-secret-key", false);
        let path = "/organizations/org_1/delete";
        let token = action_token(&auth, "ses_123", &Method::POST, path);

        verify_action_token(&auth, "ses_123", &Method::POST, path, &token)
            .expect("valid action token");
        // Query strings, fragments, and a trailing slash do not change the action.
        for variant in [
            "/organizations/org_1/delete?next=/",
            "/organizations/org_1/delete#confirm",
            "/organizations/org_1/delete/",
        ] {
            verify_action_token(&auth, "ses_123", &Method::POST, variant, &token)
                .expect("same action");
        }

        // Another session, method, action, or resource is rejected.
        assert!(verify_action_token(&auth, "ses_other", &Method::POST, path, &token).is_err());
        assert!(verify_action_token(&auth, "ses_123", &Method::DELETE, path, &token).is_err());
        assert!(verify_action_token(
            &auth,
            "ses_123",
            &Method::POST,
            "/settings/account/delete",
            &token
        )
        .is_err());
        assert!(verify_action_token(
            &auth,
            "ses_123",
            &Method::POST,
            "/organizations/org_2/delete",
            &token
        )
        .is_err());

        // Session-scoped CSRF tokens and action tokens never verify as each other.
        let session_token = csrf_token(&auth, "ses_123");
        assert!(
            verify_action_token(&auth, "ses_123", &Method::POST, path, &session_token).is_err()
        );
        assert!(verify_csrf(&auth, "ses_123", &token).is_err());

        // A key rotated into SLABS_PREVIOUS_SECRET_KEYS still verifies outstanding tokens.
        let rotated = Auth::for_signing("rotated-csrf-secret-key", false)
            .with_previous_secret_keys(vec!["test-csrf-secret-key".to_string()]);
        verify_action_token(&rotated, "ses_123", &Method::POST, path, &token)
            .expect("previous key verifies");

        // Root path keeps its slash.
        let root = action_token(&auth, "ses_123", &Method::POST, "/");
        verify_action_token(&auth, "ses_123", &Method::POST, "/?q=1", &root).expect("root action");
    }

    #[test]
    fn flash_roundtrip_max_age_and_expiration() {
        use base64::Engine as _;

        let auth = Auth::for_signing("test-flash-secret-key", false);
        let flash = Flash::success("Saved changes.");

        let jar = htmx::set_flash(&auth, CookieJar::new(), &flash);
        let cookie = jar.get(FLASH_COOKIE_NAME).expect("flash cookie set");
        assert_eq!(cookie.path(), Some("/"));
        assert_eq!(cookie.http_only(), Some(true));
        assert_eq!(cookie.same_site(), Some(SameSite::Lax));
        assert_eq!(cookie.max_age(), Some(time::Duration::seconds(60)));

        let (jar, taken) = htmx::take_flash(&auth, jar);
        assert_eq!(taken, Some(flash));
        assert!(jar.get(FLASH_COOKIE_NAME).is_none());

        let (_jar, second) = htmx::take_flash(&auth, jar);
        assert_eq!(second, None);

        // Expired flash cookie must be rejected
        let expired_json = serde_json::json!({
            "kind": "info",
            "message": "stale",
            "exp": OffsetDateTime::now_utc().unix_timestamp() - 5,
        });
        let encoded = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&expired_json).unwrap());
        let sig = auth.sign_with_domain("flash:v1", &encoded);
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!("{FLASH_COOKIE_NAME}={encoded}.{sig}")).unwrap(),
        );
        let expired_jar = CookieJar::from_headers(&headers);
        let (_cleared, result) = htmx::take_flash(&auth, expired_jar);
        assert_eq!(result, None);
    }

    #[test]
    fn flash_rejects_tampered_cookie_and_clears_it() {
        let auth = Auth::for_signing("test-flash-secret-key", false);
        let jar = htmx::set_flash(&auth, CookieJar::new(), &Flash::info("Hello"));
        let raw = jar.get(FLASH_COOKIE_NAME).unwrap().value().to_string();
        let (encoded, sig) = raw.split_once('.').unwrap();
        let flipped = if sig.starts_with('0') { '1' } else { '0' };
        let tampered = format!("{encoded}.{flipped}{}", &sig[1..]);

        let mut tampered_headers = HeaderMap::new();
        tampered_headers.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!("{FLASH_COOKIE_NAME}={tampered}")).unwrap(),
        );
        let tampered_jar = CookieJar::from_headers(&tampered_headers);

        let (cleared_jar, taken) = htmx::take_flash(&auth, tampered_jar);
        assert_eq!(taken, None);
        assert!(cleared_jar.get(FLASH_COOKIE_NAME).is_none());
    }

    #[test]
    fn flash_redirect_sets_see_other_location_hx_redirect_and_cookie() {
        let auth = Auth::for_signing("test-flash-secret-key", false);
        let resp = htmx::flash_redirect(
            &auth,
            CookieJar::new(),
            "/rooms",
            &Flash::warning("Room archived"),
        );

        assert_eq!(resp.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            resp.headers()
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok()),
            Some("/rooms")
        );
        assert_eq!(
            resp.headers()
                .get("hx-redirect")
                .and_then(|v| v.to_str().ok()),
            Some("/rooms")
        );
        let set_cookie = resp
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .expect("Set-Cookie header present");
        assert!(set_cookie.contains("slabs_flash="));
        assert!(set_cookie.contains("HttpOnly"));
        assert!(set_cookie.contains("SameSite=Lax"));
        assert!(set_cookie.contains("Path=/"));
        assert!(set_cookie.contains("Max-Age=60"));
    }

    fn flash_from_response(auth: &Auth, resp: &Response) -> Option<Flash> {
        let set_cookie = resp.headers().get(header::SET_COOKIE)?.to_str().ok()?;
        let pair = set_cookie.split(';').next()?;
        let mut request_headers = HeaderMap::new();
        request_headers.insert(header::COOKIE, HeaderValue::from_str(pair).ok()?);
        htmx::take_flash(auth, CookieJar::from_headers(&request_headers)).1
    }

    #[test]
    fn flash_redirect_for_htmx_request_returns_ok_with_hx_redirect_and_no_location() {
        let auth = Auth::for_signing("test-flash-for-secret-key", false);
        let mut request_headers = HeaderMap::new();
        request_headers.insert("hx-request", HeaderValue::from_static("true"));

        let resp = htmx::flash_redirect_for(
            &auth,
            &request_headers,
            CookieJar::new(),
            "/rooms",
            &Flash::success("Room created"),
        );

        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp.headers().get(header::LOCATION).is_none());
        assert_eq!(
            resp.headers()
                .get("hx-redirect")
                .and_then(|v| v.to_str().ok()),
            Some("/rooms")
        );
        assert_eq!(
            flash_from_response(&auth, &resp),
            Some(Flash::success("Room created"))
        );
    }

    #[test]
    fn flash_redirect_for_plain_request_returns_see_other_with_location() {
        let auth = Auth::for_signing("test-flash-for-secret-key", false);
        let mut not_htmx = HeaderMap::new();
        not_htmx.insert("hx-request", HeaderValue::from_static("false"));

        for request_headers in [HeaderMap::new(), not_htmx] {
            let resp = htmx::flash_redirect_for(
                &auth,
                &request_headers,
                CookieJar::new(),
                "/rooms",
                &Flash::success("Room created"),
            );

            assert_eq!(resp.status(), StatusCode::SEE_OTHER);
            assert_eq!(
                resp.headers()
                    .get(header::LOCATION)
                    .and_then(|v| v.to_str().ok()),
                Some("/rooms")
            );
            assert_eq!(
                flash_from_response(&auth, &resp),
                Some(Flash::success("Room created"))
            );
        }
    }

    #[test]
    fn flash_redirect_for_rejects_open_redirects_for_both_request_kinds() {
        let auth = Auth::for_signing("test-flash-for-secret-key", false);
        let mut htmx_headers = HeaderMap::new();
        htmx_headers.insert("hx-request", HeaderValue::from_static("true"));

        let htmx_resp = htmx::flash_redirect_for(
            &auth,
            &htmx_headers,
            CookieJar::new(),
            "//evil.com",
            &Flash::info("hi"),
        );
        assert_eq!(
            htmx_resp
                .headers()
                .get("hx-redirect")
                .and_then(|v| v.to_str().ok()),
            Some("/")
        );

        let plain_resp = htmx::flash_redirect_for(
            &auth,
            &HeaderMap::new(),
            CookieJar::new(),
            "//evil.com",
            &Flash::info("hi"),
        );
        assert_eq!(
            plain_resp
                .headers()
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok()),
            Some("/")
        );
    }

    #[test]
    fn oob_sanitizes_id_and_swap_strategy() {
        let rendered =
            htmx::oob("#list\" onclick=\"x", "evilSwap", html! { p { "ok" } }).into_string();
        assert!(rendered.contains("hx-swap-oob=\"outerHTML:#listonclickx\""));

        let empty_id = htmx::oob_replace("!!!", html! { p { "ok" } }).into_string();
        assert!(empty_id.contains("hx-swap-oob=\"outerHTML:#oob\""));

        let valid_swap =
            htmx::oob("messages_1-a", "beforeend", html! { li { "hi" } }).into_string();
        assert!(valid_swap.contains("hx-swap-oob=\"beforeend:#messages_1-a\""));
    }

    #[test]
    fn flash_banner_renders_accessible_alert_or_empty() {
        assert_eq!(flash_banner(None).into_string(), "");

        let ok_html = flash_banner(Some(&Flash::success("Item <saved>"))).into_string();
        assert!(ok_html.contains("class=\"alert\""));
        assert!(ok_html.contains("role=\"status\""));
        assert!(ok_html.contains("data-flash-kind=\"success\""));
        assert!(ok_html.contains("Item &lt;saved&gt;"));
        assert!(!ok_html.contains("data-variant=\"destructive\""));

        let err_html = flash_banner(Some(&Flash::error("Failed"))).into_string();
        assert!(err_html.contains("role=\"status\""));
        assert!(err_html.contains("data-flash-kind=\"error\""));
        assert!(err_html.contains("data-variant=\"destructive\""));
        assert!(err_html.contains("Failed"));
    }

    #[test]
    fn document_is_csp_friendly_with_zero_inline_scripts_or_styles() {
        let rendered = document("Campfire", &[], &[], html! { main { "Hi" } }).into_string();
        assert!(rendered.contains("<html lang=\"en\" data-theme=\"system\">"));
        assert!(!rendered.contains("class=\"dark\""));
        assert!(rendered.contains("<meta name=\"color-scheme\" content=\"light dark\">"));
        assert!(rendered.contains("<meta name=\"htmx-config\""));
        assert!(rendered.contains("<link rel=\"manifest\" href=\"/manifest.webmanifest\">"));
        assert!(rendered.contains(
            "<meta name=\"theme-color\" media=\"(prefers-color-scheme: light)\" content=\"#ffffff\">"
        ));
        assert!(rendered.contains(
            "<meta name=\"theme-color\" media=\"(prefers-color-scheme: dark)\" content=\"#0a0a0a\">"
        ));
        assert!(rendered.contains("<meta name=\"apple-mobile-web-app-capable\" content=\"yes\">"));
        assert!(rendered.contains("<script src=\"/_slabs/vendor/sw-register.js\" defer></script>"));
        assert!(!rendered.contains("<style"));
        assert!(!rendered.contains("<script>"));
    }

    #[test]
    fn page_builder_supports_themes_metadata_and_custom_body_class() {
        let styles = vec!["/assets/abc/styles/app.css".to_string()];
        let scripts = vec!["/assets/abc/behaviors/app.js".to_string()];

        let light = Page::new("Store", html! { main { "Hello" } })
            .lang("es")
            .theme(Theme::Light)
            .theme_color("#D34516")
            .description("Handmade camp gear")
            .body_class("min-h-screen bg-white text-slate-900")
            .stylesheets(&styles)
            .scripts(&scripts)
            .render()
            .into_string();
        assert!(light.contains("<html lang=\"es\">"));
        assert!(!light.contains("class=\"dark\""));
        assert!(!light.contains("data-theme"));
        assert!(light.contains("<meta name=\"color-scheme\" content=\"light\">"));
        assert!(light.contains("<meta name=\"description\" content=\"Handmade camp gear\">"));
        assert!(light.contains("<meta name=\"theme-color\" content=\"#D34516\">"));
        assert!(light.contains("class=\"min-h-screen bg-white text-slate-900\""));
        assert!(light.contains("href=\"/assets/abc/styles/app.css\""));
        assert!(light.contains("src=\"/assets/abc/behaviors/app.js\""));

        let dark = Page::new("Admin", html! { main { "Hi" } })
            .theme(Theme::Dark)
            .render()
            .into_string();
        assert!(dark.contains("<html lang=\"en\" class=\"dark\">"));
        assert!(!dark.contains("data-theme"));
        assert!(dark.contains("<meta name=\"color-scheme\" content=\"dark\">"));
        assert!(dark.contains("<meta name=\"theme-color\" content=\"#0a0a0a\">"));

        let system = Page::new("Docs", html! { main { "Hi" } })
            .theme(Theme::System)
            .render()
            .into_string();
        assert!(system.contains("<html lang=\"en\" data-theme=\"system\">"));
        assert!(!system.contains("class=\"dark\""));
    }

    #[test]
    fn wants_json_honors_q_weights_and_email_layout_escapes_title() {
        let mut h = HeaderMap::new();
        h.insert(
            header::ACCEPT,
            HeaderValue::from_static("text/html;q=0.5, application/json;q=0.9"),
        );
        assert!(htmx::wants_json(&h));

        h.insert(
            header::ACCEPT,
            HeaderValue::from_static("application/json;q=0, text/html"),
        );
        assert!(!htmx::wants_json(&h));

        h.insert(header::ACCEPT, HeaderValue::from_static("application/json"));
        h.insert("hx-request", HeaderValue::from_static("TRUE"));
        assert!(!htmx::wants_json(&h));

        let mail = email_layout("Reset <pw>", html! { p { "Click below" } }).into_string();
        assert!(mail.contains("<title>Reset &lt;pw&gt;</title>"));
        assert!(mail.contains("max-width:600px"));
        assert!(mail.contains("Click below"));
        assert_eq!(sanitize_url("\\\\evil.com"), "#");
        assert_eq!(sanitize_url("\\/evil.com"), "#");
    }

    #[test]
    fn json_script_escapes_script_breakout_and_line_separators() {
        let payload = serde_json::json!({
            "html": "</script><img src=x>&",
            "sep": "a\u{2028}b\u{2029}c",
        });
        let rendered = json_script("boot-data", &payload).unwrap().into_string();
        assert!(rendered.starts_with("<script type=\"application/json\" id=\"boot-data\">"));
        assert!(rendered.ends_with("</script>"));
        assert!(!rendered.contains("</script><img"));
        assert!(rendered.contains("\\u003c/script\\u003e\\u003cimg src=x\\u003e\\u0026"));
        assert!(rendered.contains("\\u2028"));
        assert!(rendered.contains("\\u2029"));
    }

    #[test]
    fn json_ld_emits_ld_json_block_with_script_breakout_escaped() {
        let payload = serde_json::json!({
            "@context": "https://schema.org",
            "@type": "Article",
            "headline": "</script><script>alert(1)</script> & more",
            "sep": "a\u{2028}b\u{2029}c",
        });
        let rendered = json_ld(&payload).unwrap().into_string();
        assert!(rendered.starts_with(r#"<script type="application/ld+json">"#));
        assert!(rendered.ends_with("</script>"));
        assert_eq!(rendered.matches("</script>").count(), 1);
        assert!(rendered.contains(r"\u003c/script\u003e\u003cscript\u003ealert(1)"));
        assert!(rendered.contains(r"\u0026 more"));
        assert!(rendered.contains(r"\u2028"));
        assert!(rendered.contains(r"\u2029"));

        let json = rendered
            .strip_prefix(r#"<script type="application/ld+json">"#)
            .and_then(|rest| rest.strip_suffix("</script>"))
            .unwrap();
        let decoded: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(decoded, payload);
    }

    #[test]
    fn page_head_appends_markup_inside_head_in_call_order() {
        let canonical = "https://example.com/a?b=1&c=\"2\"";
        let page = Page::new("Docs", html! { main { "Body" } })
            .head(html! { meta property="og:url" content=(canonical); })
            .head(json_ld(&serde_json::json!({ "@type": "WebPage" })).unwrap())
            .render()
            .into_string();

        let head_end = page.find("</head>").unwrap();
        let title = page.find("<title>Docs</title>").unwrap();
        let og_url = page
            .find(r#"<meta property="og:url" content="https://example.com/a?b=1&amp;c=&quot;2&quot;">"#)
            .unwrap();
        let ld = page.find(r#"<script type="application/ld+json">"#).unwrap();
        let first_stylesheet = page.find(r#"<link rel="stylesheet""#).unwrap();
        assert!(title < og_url && og_url < ld && ld < first_stylesheet && ld < head_end);

        let bare = Page::bare("Plain", html! { main { "Hi" } })
            .head(html! { link rel="alternate" hreflang="es" href="https://example.com/es"; })
            .render()
            .into_string();
        let alternate = bare
            .find(r#"<link rel="alternate" hreflang="es" href="https://example.com/es">"#)
            .unwrap();
        assert!(alternate < bare.find("</head>").unwrap());

        let without_head = Page::new("Docs", html! { main { "Body" } })
            .render()
            .into_string();
        assert!(!without_head.contains("og:url"));
        assert!(!without_head.contains("ld+json"));
    }

    #[test]
    fn page_canonical_and_robots_render_once_inside_head() {
        let page = Page::new("Book", html! { main { "Body" } })
            .description("A field guide")
            .canonical("https://example.com/books/7?ref=a&b=\"c\"")
            .robots(Robots::Index)
            .head(html! { meta property="og:type" content="book"; })
            .render()
            .into_string();

        let head_end = page.find("</head>").unwrap();
        let description = page.find(r#"<meta name="description""#).unwrap();
        let robots = page
            .find(concat!(
                r#"<meta name="robots" content="index, follow, max-image-preview:large, "#,
                r#"max-snippet:-1, max-video-preview:-1">"#
            ))
            .unwrap();
        let title = page.find("<title>Book</title>").unwrap();
        let canonical = page
            .find(r#"<link rel="canonical" href="https://example.com/books/7?ref=a&amp;b=&quot;c&quot;">"#)
            .unwrap();
        let og_type = page.find(r#"<meta property="og:type""#).unwrap();
        assert!(description < robots && robots < title);
        assert!(title < canonical && canonical < og_type && og_type < head_end);
        assert_eq!(page.matches(r#"rel="canonical""#).count(), 1);
        assert_eq!(page.matches(r#"name="robots""#).count(), 1);

        let sign_in = Page::bare("Sign in", html! { main { "Form" } })
            .robots(Robots::NoIndex)
            .render()
            .into_string();
        assert!(sign_in.contains(r#"<meta name="robots" content="noindex, follow">"#));
        assert!(!sign_in.contains("canonical"));

        let invitation = Page::new("Join", html! { main { "Invite" } })
            .robots(Robots::NoIndexNoFollow)
            .render()
            .into_string();
        assert!(invitation.contains(r#"<meta name="robots" content="noindex, nofollow">"#));

        let plain = Page::new("Plain", html! { main { "Hi" } })
            .render()
            .into_string();
        assert!(!plain.contains("canonical"));
        assert!(!plain.contains(r#"name="robots""#));

        assert_eq!(Robots::NoIndex.as_str(), "noindex, follow");
        assert_eq!(Robots::NoIndexNoFollow.as_str(), "noindex, nofollow");
    }

    #[test]
    fn page_icons_render_typed_links_inside_head_for_new_and_bare_pages() {
        let page = Page::new("Store", html! { main { "Body" } })
            .icon("/assets/abc/icon.svg")
            .icon("https://cdn.example.com/favicon.ICO?v=2")
            .apple_touch_icon("/assets/old/icon.png")
            .apple_touch_icon("/assets/def/icon-512.png")
            .render()
            .into_string();

        let manifest = page.find(r#"<link rel="manifest""#).unwrap();
        let svg = page
            .find(r#"<link rel="icon" type="image/svg+xml" href="/assets/abc/icon.svg">"#)
            .unwrap();
        let ico = page
            .find(concat!(
                r#"<link rel="icon" type="image/x-icon" "#,
                r#"href="https://cdn.example.com/favicon.ICO?v=2">"#
            ))
            .unwrap();
        let touch = page
            .find(r#"<link rel="apple-touch-icon" href="/assets/def/icon-512.png">"#)
            .unwrap();
        let head_end = page.find("</head>").unwrap();
        assert!(manifest < svg && svg < ico && ico < touch && touch < head_end);
        assert_eq!(page.matches("apple-touch-icon").count(), 1);

        let bare = Page::bare("Plain", html! { main { "Hi" } })
            .icon("/assets/abc/icon")
            .icon("/assets/abc/icon.png#light")
            .apple_touch_icon("/assets/def/icon-512.png")
            .render()
            .into_string();
        assert!(bare.contains(r#"<link rel="icon" href="/assets/abc/icon">"#));
        assert!(bare
            .contains(r#"<link rel="icon" type="image/png" href="/assets/abc/icon.png#light">"#));
        assert!(bare.contains(r#"<link rel="apple-touch-icon" href="/assets/def/icon-512.png">"#));
        assert!(!bare.contains("manifest"));

        let plain = Page::new("Plain", html! { main { "Hi" } })
            .render()
            .into_string();
        assert!(!plain.contains(r#"rel="icon""#));
        assert!(!plain.contains("apple-touch-icon"));
        assert_eq!(icon_media_type("https://example.com.svg/icon"), None);
        assert_eq!(icon_media_type("/a/b.jpeg"), Some("image/jpeg"));
    }

    #[test]
    fn field_error_error_summary_and_progressive_form_error_responses_work() {
        let mut errors = std::collections::BTreeMap::new();
        assert_eq!(field_error(&errors, "email").into_string(), "");
        assert_eq!(error_summary(&errors).into_string(), "");

        errors.insert(
            "email".to_string(),
            vec!["must be a valid email address".to_string()],
        );
        let inline = field_error(&errors, "email").into_string();
        assert!(inline.contains("role=\"alert\""));
        assert!(inline.contains("must be a valid email address"));

        let summary = error_summary(&errors).into_string();
        assert!(summary.contains("data-variant=\"destructive\""));
        assert!(summary.contains("<strong>email</strong>: must be a valid email address"));

        let plain_headers = HeaderMap::new();
        let plain_resp = htmx::form_error_response(
            &plain_headers,
            html! { p { "partial" } },
            html! { main { "full" } },
        );
        assert_eq!(plain_resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

        let mut hx_headers = HeaderMap::new();
        hx_headers.insert("hx-request", HeaderValue::from_static("true"));
        let hx_resp = htmx::form_error_retarget(
            &hx_headers,
            "#form-errors",
            html! { p { "partial" } },
            html! { main { "full" } },
        );
        assert_eq!(hx_resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            hx_resp
                .headers()
                .get("hx-retarget")
                .and_then(|v| v.to_str().ok()),
            Some("#form-errors")
        );
        assert_eq!(
            hx_resp
                .headers()
                .get("hx-reswap")
                .and_then(|v| v.to_str().ok()),
            Some("innerHTML")
        );
    }

    #[test]
    fn page_bare_and_granular_vendor_toggles_emit_only_opted_in_assets() {
        let styles = vec!["/assets/abc/styles/app.css".to_string()];
        let scripts = vec!["/assets/abc/behaviors/app.js".to_string()];

        let bare = Page::bare("Plain", html! { main { "Hello" } })
            .stylesheets(&styles)
            .scripts(&scripts)
            .render()
            .into_string();

        assert!(bare.contains("<!DOCTYPE html>"));
        assert!(bare.contains("<title>Plain</title>"));
        assert!(bare.contains("/assets/abc/styles/app.css"));
        assert!(bare.contains("/assets/abc/behaviors/app.js"));
        assert!(!bare.contains("basecoat.min.css"));
        assert!(!bare.contains("basecoat.min.js"));
        assert!(!bare.contains("htmx.min.js"));
        assert!(!bare.contains("htmx-config"));
        assert!(!bare.contains("htmx-ext-sse.js"));
        assert!(!bare.contains("idiomorph-ext.min.js"));
        assert!(!bare.contains("alpine.min.js"));
        assert!(!bare.contains("sw-register.js"));
        assert!(!bare.contains("manifest.webmanifest"));
        assert!(!bare.contains("hx-ext=\"morph\""));
        assert!(bare.contains("<body><main>Hello</main></body>"));

        let selective = Page::bare("Hybrid", html! { main { "Live" } })
            .with_htmx(true)
            .with_sse(true)
            .with_manifest(true)
            .render()
            .into_string();

        assert!(selective.contains("htmx.min.js"));
        assert!(selective.contains("htmx-config"));
        assert!(selective.contains("htmx-ext-sse.js"));
        assert!(selective.contains("manifest.webmanifest"));
        assert!(!selective.contains("basecoat.min.css"));
        assert!(!selective.contains("alpine.min.js"));
        assert!(!selective.contains("idiomorph-ext.min.js"));

        let without_basecoat = Page::new("Custom CSS", html! { main { "Hi" } })
            .with_basecoat(false)
            .with_alpine(false)
            .render()
            .into_string();
        assert!(!without_basecoat.contains("basecoat.min.css"));
        assert!(!without_basecoat.contains("basecoat.min.js"));
        assert!(!without_basecoat.contains("alpine.min.js"));
        assert!(without_basecoat.contains("htmx.min.js"));
        assert!(without_basecoat.contains("sw-register.js"));
    }

    #[test]
    fn signed_theme_cookie_roundtrips_and_rejects_tampering() {
        let auth = Auth::for_signing("a-very-strong-test-secret-key-at-least-32-bytes", false);

        let empty = CookieJar::new();
        assert_eq!(
            read_theme_cookie(&auth, &empty, Theme::System),
            Theme::System
        );
        assert_eq!(read_theme_cookie(&auth, &empty, Theme::Light), Theme::Light);

        let dark_jar = set_theme_cookie(&auth, CookieJar::new(), Theme::Dark).unwrap();
        assert_eq!(
            read_theme_cookie(&auth, &dark_jar, Theme::Light),
            Theme::Dark
        );

        let light_jar = set_theme_cookie(&auth, dark_jar, Theme::Light).unwrap();
        assert_eq!(
            read_theme_cookie(&auth, &light_jar, Theme::Dark),
            Theme::Light
        );

        let tampered = CookieJar::new().add(Cookie::new(THEME_COOKIE_NAME, "dark.bad-sig"));
        assert_eq!(
            read_theme_cookie(&auth, &tampered, Theme::System),
            Theme::System
        );
    }

    #[test]
    fn safe_return_path_allows_local_paths_and_blocks_open_redirects() {
        assert_eq!(
            safe_return_path("/monitors?page=2", "/"),
            "/monitors?page=2"
        );
        assert_eq!(safe_return_path("  /dashboard  ", "/"), "/dashboard");
        assert_eq!(safe_return_path("https://evil.example/phish", "/"), "/");
        assert_eq!(safe_return_path("//evil.example/phish", "/"), "/");
        assert_eq!(safe_return_path("/\\evil.example", "/"), "/");
        assert_eq!(safe_return_path("/foo\r\nSet-Cookie: a=b", "/"), "/");
        assert_eq!(safe_return_path("/foo bar", "/"), "/");
        assert_eq!(safe_return_path("", "/dashboard"), "/dashboard");
    }

    #[test]
    fn email_url_helpers_require_absolute_http_urls_and_upgrade_relative_paths() {
        assert_eq!(
            safe_email_url("https://beaconprobes.com/confirm?id=1"),
            Some("https://beaconprobes.com/confirm?id=1")
        );
        assert_eq!(safe_email_url("/confirm?id=1"), None);
        assert_eq!(safe_email_url("//evil.example/confirm"), None);
        assert_eq!(safe_email_url("javascript:alert(1)"), None);
        assert_eq!(safe_email_url("https://"), None);

        assert_eq!(
            resolve_email_url("https://beaconprobes.com/", "/incidents/inc_1").as_deref(),
            Some("https://beaconprobes.com/incidents/inc_1")
        );
        assert_eq!(
            resolve_email_url("https://beaconprobes.com", "https://other.example/x").as_deref(),
            Some("https://other.example/x")
        );
        assert_eq!(
            resolve_email_url("https://beaconprobes.com", "//evil.example"),
            None
        );
        assert_eq!(
            resolve_email_url("https://beaconprobes.com", "javascript:alert(1)"),
            None
        );

        let cta =
            email_cta("View incident", "https://beaconprobes.com/incidents/inc_1").into_string();
        assert!(cta.contains("href=\"https://beaconprobes.com/incidents/inc_1\""));
        assert!(cta.contains("View incident"));
        assert_eq!(email_cta("Relative", "/incidents/inc_1").into_string(), "");

        let link = email_link("Unsubscribe", "https://beaconprobes.com/unsub?id=1").into_string();
        assert!(link.contains("href=\"https://beaconprobes.com/unsub?id=1\""));
        assert_eq!(email_link("Bad", "javascript:alert(1)").into_string(), "");
    }
}
