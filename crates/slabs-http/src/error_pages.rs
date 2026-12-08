//! Static HTML error pages for browser responses.
//!
//! Built-in pages ship inside the binary and use inline CSS, so a 404 or 500 still renders
//! when the database, asset pipeline, or the handler itself is unavailable. A file named
//! `public/{status}.html` replaces that status. A `public/500.html` file also covers other
//! 5xx statuses that do not have their own file.

use axum::{
    body::Body,
    extract::State,
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::Response,
};
use slabs_core::AppEnv;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const ERROR_CSS: &str = include_str!("../assets/errors/error.css");
const MAX_ERROR_PAGE_BYTES: u64 = 256 * 1024;

struct ErrorCopy {
    title: &'static str,
    heading: &'static str,
    message: &'static str,
}

/// Built-in and on-disk HTML error pages.
///
/// Loaded once at router build time in staging, production, and tests. In [`AppEnv::Development`],
/// overrides are read from disk on error responses so edits to `public/{status}.html` show up
/// without restarting the server.
#[derive(Clone, Debug)]
pub(crate) struct ErrorPages {
    dir: Arc<PathBuf>,
    live_reload: bool,
    overrides: Arc<HashMap<u16, String>>,
}

impl ErrorPages {
    /// Read `public/{status}.html` overrides from `dir`.
    ///
    /// A missing directory is normal and uses the built-in pages. An unreadable, empty, or
    /// oversized file is skipped with a warning so boot still succeeds.
    pub(crate) fn load(dir: &Path, env: AppEnv) -> Self {
        let dir_buf = Arc::new(dir.to_path_buf());
        if env == AppEnv::Development {
            return Self {
                dir: dir_buf,
                live_reload: true,
                overrides: Arc::new(HashMap::new()),
            };
        }

        let mut overrides = HashMap::new();
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Self {
                    dir: dir_buf,
                    live_reload: false,
                    overrides: Arc::new(overrides),
                };
            }
            Err(err) => {
                tracing::warn!(
                    path = %dir.display(),
                    error = %err,
                    "static error page directory could not be read; using built-in pages"
                );
                return Self {
                    dir: dir_buf,
                    live_reload: false,
                    overrides: Arc::new(overrides),
                };
            }
        };

        for entry in entries.flatten() {
            let os_name = entry.file_name();
            let Some(name) = os_name.to_str() else {
                continue;
            };
            let Some(code) = status_from_filename(name) else {
                continue;
            };
            match read_override(&entry.path()) {
                Ok(body) => {
                    overrides.insert(code, body);
                }
                Err(err) => {
                    tracing::warn!(
                        path = %entry.path().display(),
                        error = %err,
                        "skipping static error page"
                    );
                }
            }
        }

        Self {
            dir: dir_buf,
            live_reload: false,
            overrides: Arc::new(overrides),
        }
    }

    async fn resolve_html(&self, status: StatusCode) -> Cow<'_, str> {
        if self.live_reload {
            let code = status.as_u16();
            if let Some(page) = read_live_override(&self.dir, code).await {
                return Cow::Owned(page);
            }
            if (500..600).contains(&code) && code != 500 {
                if let Some(page) = read_live_override(&self.dir, 500).await {
                    return Cow::Owned(page);
                }
            }
            return Cow::Owned(render(status));
        }
        self.html_for(status)
    }

    fn html_for(&self, status: StatusCode) -> Cow<'_, str> {
        let code = status.as_u16();
        if let Some(page) = self.overrides.get(&code) {
            return Cow::Borrowed(page);
        }
        if (500..600).contains(&code) {
            if let Some(page) = self.overrides.get(&500) {
                return Cow::Borrowed(page);
            }
        }
        Cow::Owned(render(status))
    }
}

fn status_from_filename(name: &str) -> Option<u16> {
    let stem = name.strip_suffix(".html")?;
    if stem.len() != 3 || !stem.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let code = stem.parse().ok()?;
    if (400..600).contains(&code) {
        Some(code)
    } else {
        None
    }
}

async fn read_live_override(dir: &Path, code: u16) -> Option<String> {
    let path = dir.join(format!("{code}.html"));
    let meta = match tokio::fs::metadata(&path).await {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            tracing::warn!(
                path = %path.display(),
                error = %err,
                "skipping static error page"
            );
            return None;
        }
    };
    if !meta.is_file() {
        tracing::warn!(
            path = %path.display(),
            error = "not a file",
            "skipping static error page"
        );
        return None;
    }
    if meta.len() > MAX_ERROR_PAGE_BYTES {
        tracing::warn!(
            path = %path.display(),
            error = format!("larger than {MAX_ERROR_PAGE_BYTES} bytes"),
            "skipping static error page"
        );
        return None;
    }
    match tokio::fs::read_to_string(&path).await {
        Ok(body) if body.trim().is_empty() => {
            tracing::warn!(
                path = %path.display(),
                error = "empty file",
                "skipping static error page"
            );
            None
        }
        Ok(body) => Some(body),
        Err(err) => {
            tracing::warn!(
                path = %path.display(),
                error = %err,
                "skipping static error page"
            );
            None
        }
    }
}

fn read_override(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|err| err.to_string())?;
    if !meta.is_file() {
        return Err("not a file".to_owned());
    }
    if meta.len() > MAX_ERROR_PAGE_BYTES {
        return Err(format!("larger than {MAX_ERROR_PAGE_BYTES} bytes"));
    }
    let body = std::fs::read_to_string(path).map_err(|err| err.to_string())?;
    if body.trim().is_empty() {
        return Err("empty file".to_owned());
    }
    Ok(body)
}

fn copy_for(status: StatusCode) -> ErrorCopy {
    match status.as_u16() {
        400 => ErrorCopy {
            title: "Bad request",
            heading: "This request isn't valid",
            message: "The server couldn't understand what was sent.",
        },
        401 => ErrorCopy {
            title: "Sign in required",
            heading: "Sign in required",
            message: "You need to sign in before opening this page.",
        },
        403 => ErrorCopy {
            title: "Access denied",
            heading: "You don't have access",
            message: "Your account can't open this page.",
        },
        404 => ErrorCopy {
            title: "Page not found",
            heading: "Page not found",
            message: "This address isn't part of the site.",
        },
        405 => ErrorCopy {
            title: "Action not available",
            heading: "That action isn't available",
            message: "This address doesn't accept that kind of request.",
        },
        409 => ErrorCopy {
            title: "Conflict",
            heading: "This conflicts with a newer change",
            message: "Reload the page and try again.",
        },
        413 => ErrorCopy {
            title: "Upload too large",
            heading: "That upload is too large",
            message: "The file is bigger than this site accepts.",
        },
        415 => ErrorCopy {
            title: "Unsupported type",
            heading: "That file type isn't supported",
            message: "Send the request in a format this site accepts.",
        },
        422 => ErrorCopy {
            title: "Can't process this",
            heading: "This couldn't be processed",
            message: "Go back, check the information, and try again.",
        },
        429 => ErrorCopy {
            title: "Too many requests",
            heading: "Too many requests",
            message: "Wait a moment, then try again.",
        },
        500..=599 => ErrorCopy {
            title: "Something went wrong",
            heading: "Something went wrong on our side",
            message: "The request didn't finish. Try again in a moment.",
        },
        _ => ErrorCopy {
            title: "Request failed",
            heading: "This request couldn't be completed",
            message: "Go back and try again.",
        },
    }
}

fn render(status: StatusCode) -> String {
    let code = status.as_u16();
    let ErrorCopy {
        title,
        heading,
        message,
    } = copy_for(status);
    let css = ERROR_CSS.trim_end();
    format!(
        "<!DOCTYPE html>\n\
         <html lang=\"en\">\n\
         <head>\n\
         <meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"robots\" content=\"noindex, nofollow\">\n\
         <title>{title}</title>\n\
         <style>\n\
         {css}\n\
         </style>\n\
         </head>\n\
         <body>\n\
         <!-- Replace public/{code}.html to customize this page. Delete the file to use the built-in page. -->\n\
         <main>\n\
         <p class=\"code\">{code}</p>\n\
         <h1>{heading}</h1>\n\
         <p class=\"message\">{message}</p>\n\
         <p class=\"next\"><a href=\"/\">Go to the homepage</a></p>\n\
         </main>\n\
         </body>\n\
         </html>\n"
    )
}

/// Serve a static HTML page when a browser receives a framework or slab error.
///
/// JSON clients, requests with no `Accept` header, non-boosted HTMX fragment requests, and
/// responses that are already `text/html` keep their original body. A slab that renders its own
/// validation page is left untouched.
pub(crate) async fn error_page_middleware(
    State(pages): State<ErrorPages>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let is_head = request.method() == Method::HEAD;
    let prefers_html = prefers_html_error_page(request.headers());
    let response = next.run(request).await;
    if !prefers_html {
        return response;
    }
    let status = response.status();
    if !status.is_client_error() && !status.is_server_error() {
        return response;
    }
    if !error_body_is_replaceable(response.headers()) {
        return response;
    }

    let (mut parts, _) = response.into_parts();
    parts.headers.remove(header::CONTENT_TYPE);
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.remove(header::CONTENT_ENCODING);
    parts.headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    parts
        .headers
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    parts.headers.insert(
        "x-robots-tag",
        HeaderValue::from_static("noindex, nofollow"),
    );
    insert_vary_accept(&mut parts.headers);
    let body = if is_head {
        Body::empty()
    } else {
        Body::from(pages.resolve_html(status).await.into_owned())
    };
    Response::from_parts(parts, body)
}

fn is_non_boosted_htmx(headers: &HeaderMap) -> bool {
    let is_htmx = headers
        .get("hx-request")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"));
    if !is_htmx {
        return false;
    }
    let is_boosted = headers
        .get("hx-boosted")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"));
    !is_boosted
}

fn prefers_html_error_page(headers: &HeaderMap) -> bool {
    if is_non_boosted_htmx(headers) {
        return false;
    }
    let Some(accept) = headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };

    let mut best_html: Option<(f32, usize)> = None;
    let mut best_json: Option<(f32, usize)> = None;

    for (idx, raw_range) in accept.split(',').enumerate() {
        let trimmed = raw_range.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (media, params) = trimmed.split_once(';').unwrap_or((trimmed, ""));
        let media = media.trim().to_ascii_lowercase();
        let quality = parse_q_value(params);
        if (media == "text/html" || media == "application/xhtml+xml")
            && best_html.is_none_or(|(prev, _)| quality > prev)
        {
            best_html = Some((quality, idx));
        } else if (media == "application/json"
            || (media.starts_with("application/") && media.ends_with("+json")))
            && best_json.is_none_or(|(prev, _)| quality > prev)
        {
            best_json = Some((quality, idx));
        }
    }

    let Some((html_q, html_idx)) = best_html else {
        return false;
    };
    if html_q <= 0.0 {
        return false;
    }
    match best_json {
        None => true,
        Some((json_q, json_idx)) => {
            if json_q <= 0.0 {
                return true;
            }
            if (html_q - json_q).abs() < f32::EPSILON {
                html_idx < json_idx
            } else {
                html_q > json_q
            }
        }
    }
}

fn parse_q_value(params: &str) -> f32 {
    for param in params.split(';') {
        let trimmed = param.trim();
        if let Some(value) = trimmed
            .strip_prefix("q=")
            .or_else(|| trimmed.strip_prefix("Q="))
        {
            return value
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|parsed| parsed.is_finite())
                .map_or(0.0, |parsed| parsed.clamp(0.0, 1.0));
        }
    }
    1.0
}

fn error_body_is_replaceable(headers: &HeaderMap) -> bool {
    let Some(content_type) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
    else {
        return true;
    };
    let essence = content_type
        .split(';')
        .next()
        .unwrap_or(content_type)
        .trim()
        .to_ascii_lowercase();
    essence == "application/json" || essence.ends_with("+json") || essence == "text/plain"
}

fn insert_vary_accept(headers: &mut HeaderMap) {
    if let Some(existing) = headers
        .get(header::VARY)
        .and_then(|value| value.to_str().ok())
    {
        if existing
            .split(',')
            .any(|part| part.trim().eq_ignore_ascii_case("accept"))
        {
            return;
        }
        if let Ok(joined) = HeaderValue::from_str(&format!("{existing}, Accept")) {
            headers.insert(header::VARY, joined);
        }
        return;
    }
    headers.insert(header::VARY, HeaderValue::from_static("Accept"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accept(value: &'static str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT, HeaderValue::from_static(value));
        headers
    }

    #[test]
    fn html_is_preferred_only_when_accept_says_so() {
        assert!(!prefers_html_error_page(&HeaderMap::new()));
        assert!(!prefers_html_error_page(&accept("*/*")));
        assert!(!prefers_html_error_page(&accept("application/json")));
        assert!(prefers_html_error_page(&accept("text/html")));
        assert!(prefers_html_error_page(&accept(
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"
        )));
        assert!(!prefers_html_error_page(&accept(
            "application/json, text/html;q=0.5"
        )));
        assert!(prefers_html_error_page(&accept(
            "text/html, application/json;q=0.9"
        )));
        assert!(!prefers_html_error_page(&accept("text/html;q=0")));

        let mut htmx_fragment = accept("text/html");
        htmx_fragment.insert("hx-request", HeaderValue::from_static("true"));
        assert!(!prefers_html_error_page(&htmx_fragment));

        let mut htmx_boosted = htmx_fragment.clone();
        htmx_boosted.insert("hx-boosted", HeaderValue::from_static("true"));
        assert!(prefers_html_error_page(&htmx_boosted));
    }

    #[test]
    fn filenames_are_three_digit_error_codes() {
        assert_eq!(status_from_filename("404.html"), Some(404));
        assert_eq!(status_from_filename("500.HTML"), None);
        assert_eq!(status_from_filename("404.html.bak"), None);
        assert_eq!(status_from_filename("../404.html"), None);
        assert_eq!(status_from_filename("200.html"), None);
        assert_eq!(status_from_filename("0500.html"), None);
    }

    #[test]
    fn starter_templates_match_builtin_pages() {
        let root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../slabs-cli/templates/errors");
        if std::env::var_os("SLABS_EXPORT_ERROR_PAGES").is_some() {
            std::fs::create_dir_all(&root).unwrap();
            for code in [404_u16, 422, 500] {
                let status = StatusCode::from_u16(code).unwrap();
                std::fs::write(root.join(format!("{code}.html")), render(status)).unwrap();
            }
        }
        if !root.is_dir() {
            // Packaged outside the workspace (for example `cargo publish --verify`).
            return;
        }
        for code in [404_u16, 422, 500] {
            let status = StatusCode::from_u16(code).unwrap();
            let file = std::fs::read_to_string(root.join(format!("{code}.html")))
                .unwrap_or_else(|err| panic!("missing starter page {code}.html: {err}"));
            assert_eq!(
                file,
                render(status),
                "{code}.html drifted from the built-in page"
            );
        }
    }

    #[test]
    fn builtin_pages_hide_internals_and_name_the_status() {
        let not_found = render(StatusCode::NOT_FOUND);
        assert!(not_found.contains("<p class=\"code\">404</p>"));
        assert!(not_found.contains("Page not found"));
        assert!(not_found.contains("This address isn't part of the site."));
        assert!(not_found.contains("public/404.html"));
        assert!(!not_found.contains("SlabError"));
        assert!(not_found.contains("color-scheme"));

        let failure = render(StatusCode::INTERNAL_SERVER_ERROR);
        assert!(failure.contains("<p class=\"code\">500</p>"));
        assert!(!failure.contains("database"));
        assert!(failure.contains("<meta name=\"robots\" content=\"noindex, nofollow\">"));

        let bad_gateway = render(StatusCode::BAD_GATEWAY);
        assert!(bad_gateway.contains("<p class=\"code\">502</p>"));
        assert!(bad_gateway.contains("Something went wrong on our side"));
    }

    #[test]
    fn custom_file_replaces_one_status_and_five_hundred_covers_other_server_errors() {
        let dir =
            std::env::temp_dir().join(format!("slabs-error-pages-{}", slabs_core::id::new("err")));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("404.html"), "<p>Custom missing</p>").unwrap();
        std::fs::write(dir.join("500.html"), "<p>Custom failure</p>").unwrap();
        std::fs::write(dir.join("notes.html"), "<p>ignore</p>").unwrap();
        std::fs::write(dir.join("empty.html"), "   ").unwrap();

        let pages = ErrorPages::load(&dir, AppEnv::Production);
        assert_eq!(
            pages.html_for(StatusCode::NOT_FOUND).as_ref(),
            "<p>Custom missing</p>"
        );
        assert_eq!(
            pages.html_for(StatusCode::INTERNAL_SERVER_ERROR).as_ref(),
            "<p>Custom failure</p>"
        );
        assert_eq!(
            pages.html_for(StatusCode::BAD_GATEWAY).as_ref(),
            "<p>Custom failure</p>"
        );
        assert!(pages
            .html_for(StatusCode::UNPROCESSABLE_ENTITY)
            .contains("This couldn't be processed"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_directory_uses_builtin_pages() {
        let pages = ErrorPages::load(
            Path::new("/this/slabs/public/does/not/exist"),
            AppEnv::Production,
        );
        assert!(pages.overrides.is_empty());
        assert!(pages
            .html_for(StatusCode::NOT_FOUND)
            .contains("Page not found"));
    }

    #[test]
    fn oversized_override_is_ignored() {
        let dir = std::env::temp_dir().join(format!(
            "slabs-error-pages-big-{}",
            slabs_core::id::new("err")
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let huge_len =
            usize::try_from(MAX_ERROR_PAGE_BYTES).expect("error page cap fits in usize") + 1;
        let huge = "x".repeat(huge_len);
        std::fs::write(dir.join("404.html"), huge).unwrap();
        let pages = ErrorPages::load(&dir, AppEnv::Production);
        assert!(pages
            .html_for(StatusCode::NOT_FOUND)
            .contains("Page not found"));
        assert!(!pages.html_for(StatusCode::NOT_FOUND).contains("xxxx"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn development_mode_reads_public_overrides_live() {
        let dir = std::env::temp_dir().join(format!(
            "slabs-error-pages-dev-{}",
            slabs_core::id::new("err")
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let pages = ErrorPages::load(&dir, AppEnv::Development);

        assert!(pages
            .resolve_html(StatusCode::NOT_FOUND)
            .await
            .contains("Page not found"));

        std::fs::write(dir.join("404.html"), "<p>Live v1</p>").unwrap();
        assert_eq!(
            pages.resolve_html(StatusCode::NOT_FOUND).await.as_ref(),
            "<p>Live v1</p>"
        );

        std::fs::write(dir.join("404.html"), "<p>Live v2</p>").unwrap();
        assert_eq!(
            pages.resolve_html(StatusCode::NOT_FOUND).await.as_ref(),
            "<p>Live v2</p>"
        );

        std::fs::remove_file(dir.join("404.html")).unwrap();
        assert!(pages
            .resolve_html(StatusCode::NOT_FOUND)
            .await
            .contains("Page not found"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
