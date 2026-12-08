//! Builder for `sitemap.xml` discovery files.

use std::fmt::Write as _;
use std::time::Duration;

use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use slabs_core::{SlabError, SlabResult};
use time::{OffsetDateTime, UtcOffset};

use crate::AppCtx;

/// One `<url>` entry in a [`Sitemap`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SitemapUrl {
    loc: String,
    lastmod: Option<OffsetDateTime>,
}

impl SitemapUrl {
    /// Creates an entry for an app path such as `/incidents/inc_1`, or for an absolute
    /// `http://` or `https://` URL.
    ///
    /// Paths resolve against [`AppCtx::public_url`] when the sitemap renders.
    #[must_use]
    pub fn new(path_or_url: impl Into<String>) -> Self {
        Self {
            loc: path_or_url.into(),
            lastmod: None,
        }
    }

    /// Sets `<lastmod>`. It renders in UTC as a W3C Datetime with whole seconds, such as
    /// `2026-01-31T12:00:00Z`, whatever the offset of `modified_at`.
    ///
    /// Pass a [`time::OffsetDateTime`], such as one sqlx decodes from a timestamp column or
    /// `ctx.clock.now()`, or a [`time::UtcDateTime`].
    #[must_use]
    pub fn lastmod(mut self, modified_at: impl Into<OffsetDateTime>) -> Self {
        let modified_at = modified_at.into();
        self.lastmod = Some(
            modified_at
                .checked_to_offset(UtcOffset::UTC)
                .unwrap_or(modified_at),
        );
        self
    }
}

impl From<&str> for SitemapUrl {
    fn from(path_or_url: &str) -> Self {
        Self::new(path_or_url)
    }
}

impl From<String> for SitemapUrl {
    fn from(path_or_url: String) -> Self {
        Self::new(path_or_url)
    }
}

/// Builder for an XML sitemap that follows the [sitemaps.org protocol](https://www.sitemaps.org/protocol.html).
///
/// List only canonical pages that return `200` and that search engines may index. Leave out
/// redirects, pages behind a login, and pages with a `noindex` robots directive.
///
/// ```rust,no_run
/// use axum::{extract::State, http::HeaderMap, response::Response};
/// use slabs_core::SlabResult;
/// use slabs_http::{AppCtx, Sitemap, SitemapUrl};
///
/// async fn handle(State(ctx): State<AppCtx>, headers: HeaderMap) -> SlabResult<Response> {
///     let updated_at = time::macros::datetime!(2026-01-31 12:00 UTC);
///     Sitemap::new()
///         .url("/")
///         .url(SitemapUrl::new("/incidents/inc_1").lastmod(updated_at))
///         .respond(&ctx, &headers)
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sitemap {
    urls: Vec<SitemapUrl>,
    max_age: Duration,
}

impl Default for Sitemap {
    fn default() -> Self {
        Self::new()
    }
}

impl Sitemap {
    /// Most URLs that one sitemap file may list.
    pub const MAX_URLS: usize = 50_000;

    /// Largest uncompressed sitemap file, in bytes (50 MiB).
    pub const MAX_BYTES: usize = 52_428_800;

    /// Creates an empty sitemap. [`Sitemap::respond`] allows shared caches to keep it for five
    /// minutes when the public URL is pinned; change that with [`Sitemap::max_age`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            urls: Vec::new(),
            max_age: Duration::from_secs(300),
        }
    }

    /// Adds one entry.
    #[must_use]
    pub fn url(mut self, url: impl Into<SitemapUrl>) -> Self {
        self.urls.push(url.into());
        self
    }

    /// Adds every entry from an iterator.
    #[must_use]
    pub fn urls<I>(mut self, urls: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<SitemapUrl>,
    {
        self.urls.extend(urls.into_iter().map(Into::into));
        self
    }

    /// Adds one entry in place, for building the sitemap inside a loop.
    pub fn push(&mut self, url: impl Into<SitemapUrl>) {
        self.urls.push(url.into());
    }

    /// Number of entries added so far.
    #[must_use]
    pub fn len(&self) -> usize {
        self.urls.len()
    }

    /// Returns `true` when the sitemap has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.urls.is_empty()
    }

    /// Sets how long shared caches may keep the response when the public URL is pinned.
    #[must_use]
    pub const fn max_age(mut self, max_age: Duration) -> Self {
        self.max_age = max_age;
        self
    }

    /// Renders the sitemap XML, resolving paths with [`AppCtx::public_url`].
    ///
    /// # Errors
    ///
    /// Returns [`SlabError::Internal`] when the sitemap lists more than [`Sitemap::MAX_URLS`]
    /// entries or renders to more than [`Sitemap::MAX_BYTES`] bytes. Split a larger set across
    /// several sitemaps and list each one in `robots.txt`.
    pub fn render(&self, ctx: &AppCtx, headers: Option<&HeaderMap>) -> SlabResult<String> {
        self.render_with(|path_or_url| ctx.public_url(headers, path_or_url))
    }

    /// Renders the sitemap as a `200 OK` response with `Content-Type: application/xml` and the
    /// `Cache-Control` value from [`AppCtx::cache_control_for_public_urls`].
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Sitemap::render`].
    pub fn respond(&self, ctx: &AppCtx, headers: &HeaderMap) -> SlabResult<Response> {
        let body = self.render(ctx, Some(headers))?;
        Ok(discovery_response(
            "application/xml; charset=utf-8",
            ctx.cache_control_for_public_urls(self.max_age),
            body,
        ))
    }

    fn render_with(&self, resolve: impl Fn(&str) -> String) -> SlabResult<String> {
        if self.urls.len() > Self::MAX_URLS {
            return Err(SlabError::internal(format!(
                "sitemap lists {} URLs, more than the {} that one sitemap file allows; split it into several sitemaps",
                self.urls.len(),
                Self::MAX_URLS
            )));
        }

        let mut xml = String::with_capacity(128 + self.urls.len() * 96);
        xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        xml.push_str("<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
        for url in &self.urls {
            xml.push_str("  <url>\n    <loc>");
            push_xml_escaped(&mut xml, &resolve(&url.loc));
            xml.push_str("</loc>\n");
            if let Some(at) = url.lastmod {
                let _ = writeln!(
                    xml,
                    "    <lastmod>{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z</lastmod>",
                    at.year(),
                    u8::from(at.month()),
                    at.day(),
                    at.hour(),
                    at.minute(),
                    at.second()
                );
            }
            xml.push_str("  </url>\n");
        }
        xml.push_str("</urlset>\n");

        if xml.len() > Self::MAX_BYTES {
            return Err(SlabError::internal(format!(
                "sitemap renders to {} bytes, more than the {} that one sitemap file allows; split it into several sitemaps",
                xml.len(),
                Self::MAX_BYTES
            )));
        }
        Ok(xml)
    }
}

fn discovery_response(
    content_type: &'static str,
    cache_control: HeaderValue,
    body: String,
) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (header::CACHE_CONTROL, cache_control),
        ],
        body,
    )
        .into_response()
}

fn push_xml_escaped(out: &mut String, raw: &str) {
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(path_or_url: &str) -> String {
        if path_or_url.starts_with("http://") || path_or_url.starts_with("https://") {
            path_or_url.to_owned()
        } else {
            format!("https://example.com{path_or_url}")
        }
    }

    #[test]
    fn sitemap_renders_escaped_absolute_urls_with_w3c_lastmod() {
        let modified = time::macros::datetime!(2026-01-31 14:30:15.123 +02:00);
        let xml = Sitemap::new()
            .url("/")
            .url(SitemapUrl::new("/search?q=a&page=2").lastmod(modified))
            .urls(["https://cdn.example.com/<x>"])
            .render_with(resolve)
            .unwrap();

        assert_eq!(
            xml,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n\
             \x20 <url>\n    <loc>https://example.com/</loc>\n  </url>\n\
             \x20 <url>\n    <loc>https://example.com/search?q=a&amp;page=2</loc>\n    <lastmod>2026-01-31T12:30:15Z</lastmod>\n  </url>\n\
             \x20 <url>\n    <loc>https://cdn.example.com/&lt;x&gt;</loc>\n  </url>\n\
             </urlset>\n"
        );
    }

    #[test]
    fn sitemap_lastmod_accepts_utc_date_times_and_drops_fractions() {
        let from_utc =
            SitemapUrl::new("/a").lastmod(time::macros::utc_datetime!(2026-01-31 12:30:15));
        let from_offset =
            SitemapUrl::new("/a").lastmod(time::macros::datetime!(2026-01-31 08:30:15 -04:00));
        assert_eq!(from_utc, from_offset);

        let with_fraction =
            SitemapUrl::new("/b").lastmod(time::macros::datetime!(2026-01-31 08:30:15.999 -04:00));
        let xml = Sitemap::new()
            .url(from_utc)
            .url(with_fraction)
            .render_with(resolve)
            .unwrap();
        assert_eq!(
            xml.matches("<lastmod>2026-01-31T12:30:15Z</lastmod>")
                .count(),
            2
        );
    }

    #[test]
    fn sitemap_rejects_more_urls_than_one_file_allows() {
        let mut sitemap = Sitemap::new();
        for i in 0..=Sitemap::MAX_URLS {
            sitemap.push(format!("/p/{i}"));
        }
        assert_eq!(sitemap.len(), Sitemap::MAX_URLS + 1);
        let err = sitemap.render_with(resolve).unwrap_err();
        assert!(err.to_string().contains("50000"), "{err}");
    }
}
