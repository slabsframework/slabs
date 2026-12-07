//! Isolated, parallel test helper for Slabs Transaction Script tests.
//!
//! [`TestApp::boot`] creates an ephemeral in-memory `SQLite` database, runs migrations, allocates a
//! temporary blob directory removed on drop, and builds the Axum router in-process so every
//! `#[tokio::test]` runs in parallel with zero shared state.
//!
//! # HTTP requests and session cookies
//!
//! Issue in-process requests with [`TestApp::get`], [`TestApp::post_json`],
//! [`TestApp::post_form`], [`TestApp::post_form_with_cookie`],
//! [`TestApp::patch_json_with_cookie`], [`TestApp::delete_with_cookie`], and [`TestApp::request`].
//! Extract the `slabs_session=...` cookie from a sign-in response with
//! [`TestResponse::session_cookie`] and pass it into subsequent `*_with_cookie` calls to persist
//! an authenticated session across requests.
//!
//! Requests behave like same-origin browser requests: [`TestApp::request`] and every helper built
//! on it add `Sec-Fetch-Site: same-origin` unless the request already sets `Sec-Fetch-Site` or
//! `Origin`. Send a request without either header through [`TestApp::request_raw`].
//!
//! # Background jobs and mail
//!
//! Run queued background jobs synchronously with [`TestApp::drain_jobs`], invoke a named job
//! directly with [`TestApp::run_job_now`], and inspect captured emails with
//! [`TestApp::sent_emails`].
//!
//! # Usage
//!
//! ```rust,no_run
//! use axum::http::StatusCode;
//! use serde_json::json;
//! use slabs_test::TestApp;
//! use sqlx::migrate::Migrator;
//!
//! async fn test_flow(migrator: &Migrator) {
//!     let app = TestApp::boot("demo", migrator, vec![], vec![]).await;
//!
//!     let login = app
//!         .post_json(
//!             "/api/auth/login",
//!             &json!({ "email": "a@example.com", "password": "secret" }),
//!         )
//!         .await;
//!     assert_eq!(login.status, StatusCode::OK);
//!     let cookie = login.session_cookie().expect("missing session cookie");
//!
//!     let page = app.get_with_cookie("/dashboard", &cookie).await;
//!     assert_eq!(page.status, StatusCode::OK);
//!
//!     app.run_job_now("send_digest", json!({ "user_id": "usr_1" }))
//!         .await;
//! }
//! ```

use axum::{
    body::Body,
    http::{header, HeaderName, HeaderValue, Method, Request, StatusCode},
    Router,
};
use bytes::Bytes;
use http_body_util::BodyExt;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use slabs_core::{id, AppConfig};
use slabs_db::AuditEntry;
use slabs_http::{build_router, AppCtx, JobDef, JobRegistry, SlabDef};
use slabs_jobs::JobRecord;
use slabs_mail::SentEmail;
use sqlx::migrate::Migrator;
use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;
use tower::ServiceExt;

const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

/// Isolated in-process application instance for parallel Transaction Script tests.
///
/// Dropping `TestApp` deletes its temporary blob storage directory.
#[derive(Debug)]
pub struct TestApp {
    /// Application context backed by an ephemeral in-memory `SQLite` database and temp blob directory.
    pub ctx: AppCtx,
    /// Assembled Axum router for in-process HTTP requests.
    pub router: Router,
    /// Registered background jobs for synchronous execution in tests.
    pub jobs: JobRegistry,
    temp_dir: PathBuf,
}

impl TestApp {
    /// Boot an isolated test app with a fresh in-memory `SQLite` database, migrations, and temp storage directory.
    pub async fn boot(
        app_name: &str,
        migrator: &Migrator,
        slabs: Vec<SlabDef>,
        job_defs: Vec<JobDef>,
    ) -> Self {
        Self::boot_with_config(app_name, migrator, slabs, job_defs, |cfg| cfg).await
    }

    /// Boot an isolated test app while customizing its [`AppConfig`] without mutating process-wide
    /// environment variables (for example, `.with_public_url(...)` or `.with_trust_proxy(true)`).
    pub async fn boot_with_config(
        app_name: &str,
        migrator: &Migrator,
        slabs: Vec<SlabDef>,
        job_defs: Vec<JobDef>,
        configure: impl FnOnce(AppConfig) -> AppConfig,
    ) -> Self {
        let temp_dir = std::env::temp_dir().join(format!("slabs_test_{}", id::new("dir")));
        std::fs::create_dir_all(&temp_dir).expect("failed to create test storage dir");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&temp_dir, std::fs::Permissions::from_mode(0o700))
                .expect("failed to set test storage dir permissions");
        }

        let config = configure(AppConfig::for_test(app_name, temp_dir.clone()));
        let ctx = AppCtx::connect(config)
            .await
            .expect("failed to connect test AppCtx");
        ctx.db
            .migrate(migrator)
            .await
            .expect("failed to migrate test DB");

        let router = build_router(ctx.clone(), slabs, &job_defs);
        let jobs = JobRegistry::new(job_defs);

        Self {
            ctx,
            router,
            jobs,
            temp_dir,
        }
    }

    /// Create a stateful [`TestClient`] that carries `Set-Cookie` updates (including removals)
    /// and optional default headers (such as `Host`) across requests.
    #[must_use]
    pub fn client(&self) -> TestClient<'_> {
        TestClient {
            app: self,
            cookies: BTreeMap::new(),
            default_headers: Vec::new(),
        }
    }

    /// Send an HTTP [`Request`] through the router as a same-origin browser would, and collect the
    /// full [`TestResponse`].
    ///
    /// Adds `Sec-Fetch-Site: same-origin` when the request carries neither `Sec-Fetch-Site` nor
    /// `Origin`, so cookie-authenticated mutations pass the Fetch Metadata CSRF check. Set either
    /// header yourself to test cross-site requests, or use [`TestApp::request_raw`] to send a
    /// request with neither.
    pub async fn request(&self, mut req: Request<Body>) -> TestResponse {
        let headers = req.headers_mut();
        if !headers.contains_key(SEC_FETCH_SITE) && !headers.contains_key(header::ORIGIN) {
            headers.insert(SEC_FETCH_SITE, HeaderValue::from_static("same-origin"));
        }
        self.request_raw(req).await
    }

    /// Send an HTTP [`Request`] exactly as built, without the `Sec-Fetch-Site: same-origin` header
    /// that [`TestApp::request`] adds, and collect the full [`TestResponse`].
    ///
    /// Use it to assert how a slab treats clients that send no Fetch Metadata or `Origin` header.
    pub async fn request_raw(&self, req: Request<Body>) -> TestResponse {
        let response = self
            .router
            .clone()
            .oneshot(req)
            .await
            .expect("router oneshot failed");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("failed to collect response body")
            .to_bytes();

        TestResponse {
            status,
            headers,
            bytes,
        }
    }

    /// Send an unauthenticated `GET` request to `uri`.
    pub async fn get(&self, uri: &str) -> TestResponse {
        let req = Request::builder()
            .method(Method::GET)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        self.request(req).await
    }

    /// Send a `GET` request to `uri` with a `Cookie` header.
    pub async fn get_with_cookie(&self, uri: &str, cookie: &str) -> TestResponse {
        let req = Request::builder()
            .method(Method::GET)
            .uri(uri)
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap();
        self.request(req).await
    }

    /// Send a `GET` request to `uri` with an `Authorization: Bearer <token>` header.
    pub async fn get_with_bearer(&self, uri: &str, token: &str) -> TestResponse {
        let req = Request::builder()
            .method(Method::GET)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        self.request(req).await
    }

    /// Send an unauthenticated `POST` request with a JSON body.
    pub async fn post_json<T: Serialize>(&self, uri: &str, body: &T) -> TestResponse {
        let payload = serde_json::to_vec(body).unwrap();
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload))
            .unwrap();
        self.request(req).await
    }

    /// Send a `POST` request with a `Cookie` header and JSON body.
    pub async fn post_json_with_cookie<T: Serialize>(
        &self,
        uri: &str,
        cookie: &str,
        body: &T,
    ) -> TestResponse {
        let payload = serde_json::to_vec(body).unwrap();
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, cookie)
            .body(Body::from(payload))
            .unwrap();
        self.request(req).await
    }

    /// Send a `POST` request with a `Bearer` token and JSON body.
    pub async fn post_json_with_bearer<T: Serialize>(
        &self,
        uri: &str,
        token: &str,
        body: &T,
    ) -> TestResponse {
        let payload = serde_json::to_vec(body).unwrap();
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(payload))
            .unwrap();
        self.request(req).await
    }

    /// Send a `PATCH` request with a `Cookie` header and JSON body.
    pub async fn patch_json_with_cookie<T: Serialize>(
        &self,
        uri: &str,
        cookie: &str,
        body: &T,
    ) -> TestResponse {
        let payload = serde_json::to_vec(body).unwrap();
        let req = Request::builder()
            .method(Method::PATCH)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, cookie)
            .body(Body::from(payload))
            .unwrap();
        self.request(req).await
    }

    /// Send a `DELETE` request to `uri` with a `Cookie` header.
    pub async fn delete_with_cookie(&self, uri: &str, cookie: &str) -> TestResponse {
        let req = Request::builder()
            .method(Method::DELETE)
            .uri(uri)
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap();
        self.request(req).await
    }

    /// Send a `POST` request with an empty body and a `Cookie` header.
    pub async fn post_empty_with_cookie(&self, uri: &str, cookie: &str) -> TestResponse {
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap();
        self.request(req).await
    }

    /// Send an unauthenticated HTMX `POST` request (`HX-Request: true`) with a URL-encoded form body.
    pub async fn post_form(&self, uri: &str, form_body: &str) -> TestResponse {
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header("hx-request", "true")
            .body(Body::from(form_body.to_string()))
            .unwrap();
        self.request(req).await
    }

    /// Send an HTMX `POST` request (`HX-Request: true`) with a URL-encoded form body and a `Cookie` header.
    pub async fn post_form_with_cookie(
        &self,
        uri: &str,
        cookie: &str,
        form_body: &str,
    ) -> TestResponse {
        let mut builder = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header("hx-request", "true");
        if !cookie.is_empty() {
            builder = builder.header(header::COOKIE, cookie);
        }
        let req = builder.body(Body::from(form_body.to_string())).unwrap();
        self.request(req).await
    }

    /// Send an unauthenticated plain browser `POST` request (no `HX-Request` header) with a
    /// URL-encoded form body, for testing progressive enhancement when JavaScript is disabled.
    pub async fn post_plain_form(&self, uri: &str, form_body: &str) -> TestResponse {
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(form_body.to_string()))
            .unwrap();
        self.request(req).await
    }

    /// Send a plain browser `POST` request (no `HX-Request` header) with a URL-encoded form body
    /// and a `Cookie` header.
    pub async fn post_plain_form_with_cookie(
        &self,
        uri: &str,
        cookie: &str,
        form_body: &str,
    ) -> TestResponse {
        let mut builder = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        if !cookie.is_empty() {
            builder = builder.header(header::COOKIE, cookie);
        }
        let req = builder.body(Body::from(form_body.to_string())).unwrap();
        self.request(req).await
    }

    /// Create a test session for `user_id` with `role` and return the formatted `Cookie` header value.
    ///
    /// Pass the returned cookie string directly to [`TestApp::get_with_cookie`],
    /// [`TestApp::post_json_with_cookie`], or [`TestApp::post_form_with_cookie`].
    pub async fn acting_as(&self, user_id: &str, role: &str) -> String {
        let (_session, cookie) = self
            .ctx
            .auth
            .create_session(user_id, role, 7)
            .await
            .expect("failed to create test session");
        format!("{}={}", cookie.name(), cookie.value())
    }

    /// Issue a test Bearer personal access token for `user_id` with `role` and `permission` (`"read"` or `"write"`).
    ///
    /// Pass the returned raw token directly to [`TestApp::get_with_bearer`] or
    /// [`TestApp::post_json_with_bearer`].
    pub async fn acting_as_bearer(&self, user_id: &str, role: &str, permission: &str) -> String {
        let issued = self
            .ctx
            .auth
            .issue_access_token(user_id, role, "test", permission)
            .await
            .expect("failed to issue test bearer token");
        issued.token
    }

    /// Run all ready queued background jobs and return the number completed.
    pub async fn drain_jobs(&self) -> usize {
        self.jobs
            .drain_ready(&self.ctx)
            .await
            .expect("failed to drain jobs")
    }

    /// Run a registered background job immediately with the given JSON payload.
    pub async fn run_job_now(&self, job_name: &str, payload: Value) {
        self.jobs
            .run_now(&self.ctx, job_name, payload)
            .await
            .expect("failed to run job");
    }

    /// Return up to 100 emails captured by the in-process test mailer, ordered newest-first.
    pub async fn sent_emails(&self) -> Vec<SentEmail> {
        self.ctx
            .mail
            .list_sent(100)
            .await
            .expect("failed to list sent emails")
    }

    /// Return the most recently captured email from the in-process test mailer, if any.
    pub async fn last_sent_email(&self) -> Option<SentEmail> {
        self.ctx
            .mail
            .list_sent(1)
            .await
            .expect("failed to list sent emails")
            .into_iter()
            .next()
    }

    /// Advance this test app's injectable [`slabs_core::Clock`] by `delta`.
    ///
    /// Affects session expiration, cache TTLs, and delayed job readiness across `self.ctx`.
    pub fn advance_time(&self, delta: Duration) {
        self.ctx.clock.advance(delta);
    }

    /// Return up to 100 recently enqueued background jobs from `slabs_jobs`.
    pub async fn enqueued_jobs(&self) -> Vec<JobRecord> {
        self.ctx
            .jobs
            .list_recent(100)
            .await
            .expect("failed to list enqueued jobs")
    }

    /// Return up to `limit` (clamped to `1..=500`) recent audit entries from `slabs_audit_log`.
    pub async fn audit_entries(&self, limit: i64) -> Vec<AuditEntry> {
        self.ctx
            .audit
            .list_recent(limit)
            .await
            .expect("failed to list audit entries")
    }
}

/// Poll an async `condition` every 10ms until it returns `true`, or panic once `timeout` elapses.
///
/// Prefer this over fixed `tokio::time::sleep` delays in tests that observe asynchronous side effects.
pub async fn eventually<F, Fut>(timeout: Duration, mut condition: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if condition().await {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition did not become true within {timeout:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Scrub dynamic non-secret values from test output for deterministic assertions and snapshots.
///
/// Replaces Slabs prefixed ULIDs (`<prefix>_<26 Crockford Base32 chars>` -> `<prefix>_<ULID>`),
/// RFC 3339 timestamps (`<TIMESTAMP>`), and content-hashed asset prefixes (`/assets/<HASH>/`).
/// Test-only: production logs and incidents keep real IDs and timestamps and use `slabs::redact`
/// for credential scrubbing instead.
#[must_use]
pub fn redact_dynamic(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        // 1. Content-hashed asset prefix: /assets/<8..64 lowercase hex>/
        if let Some(next_i) = match_hashed_asset_prefix(input, i) {
            out.push_str("/assets/<HASH>/");
            i = next_i;
            continue;
        }

        // 2. RFC 3339 UTC/offset timestamp: YYYY-MM-DDTHH:MM:SS(.frac)?(Z|[+-]HH:MM)
        if let Some(next_i) = match_rfc3339_timestamp(bytes, i) {
            out.push_str("<TIMESTAMP>");
            i = next_i;
            continue;
        }

        // 3. Slabs prefixed ULID: <lowercase_prefix>_<26 Crockford Base32 chars starting with 0..=7>
        if let Some((prefix_end, next_i)) = match_prefixed_ulid(bytes, i) {
            out.push_str(&input[i..prefix_end]);
            out.push_str("<ULID>");
            i = next_i;
            continue;
        }

        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    out
}

fn match_hashed_asset_prefix(input: &str, i: usize) -> Option<usize> {
    const PREFIX: &str = "/assets/";
    if !input[i..].starts_with(PREFIX) {
        return None;
    }
    let bytes = input.as_bytes();
    let hash_start = i + PREFIX.len();
    let mut j = hash_start;
    while j < bytes.len() && bytes[j].is_ascii_hexdigit() {
        j += 1;
    }
    let hash_len = j - hash_start;
    if (8..=64).contains(&hash_len) && j < bytes.len() && bytes[j] == b'/' {
        Some(j + 1)
    } else {
        None
    }
}

fn match_rfc3339_timestamp(bytes: &[u8], i: usize) -> Option<usize> {
    // Minimum length: YYYY-MM-DDTHH:MM:SSZ (20 bytes)
    if i + 20 > bytes.len() {
        return None;
    }
    if i > 0 && bytes[i - 1].is_ascii_digit() {
        return None;
    }
    let is_digits =
        |start: usize, count: usize| bytes[start..start + count].iter().all(u8::is_ascii_digit);
    if !is_digits(i, 4)
        || bytes[i + 4] != b'-'
        || !is_digits(i + 5, 2)
        || bytes[i + 7] != b'-'
        || !is_digits(i + 8, 2)
        || !matches!(bytes[i + 10], b'T' | b't')
        || !is_digits(i + 11, 2)
        || bytes[i + 13] != b':'
        || !is_digits(i + 14, 2)
        || bytes[i + 16] != b':'
        || !is_digits(i + 17, 2)
    {
        return None;
    }
    let mut j = i + 19;
    if j < bytes.len() && bytes[j] == b'.' {
        let frac_start = j + 1;
        let mut k = frac_start;
        while k < bytes.len() && bytes[k].is_ascii_digit() {
            k += 1;
        }
        if k == frac_start {
            return None;
        }
        j = k;
    }
    if j >= bytes.len() {
        return None;
    }
    if matches!(bytes[j], b'Z' | b'z') {
        Some(j + 1)
    } else if matches!(bytes[j], b'+' | b'-')
        && j + 6 <= bytes.len()
        && is_digits(j + 1, 2)
        && bytes[j + 3] == b':'
        && is_digits(j + 4, 2)
    {
        Some(j + 6)
    } else {
        None
    }
}

fn is_crockford_ulid_char(b: u8) -> bool {
    matches!(
        b,
        b'0'..=b'9'
            | b'A'..=b'H'
            | b'J'..=b'K'
            | b'M'..=b'N'
            | b'P'..=b'T'
            | b'V'..=b'Z'
            | b'a'..=b'h'
            | b'j'..=b'k'
            | b'm'..=b'n'
            | b'p'..=b't'
            | b'v'..=b'z'
    )
}

fn match_prefixed_ulid(bytes: &[u8], i: usize) -> Option<(usize, usize)> {
    if i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
        return None;
    }
    if !bytes[i].is_ascii_lowercase() {
        return None;
    }
    let mut j = i + 1;
    while j < bytes.len()
        && j - i < 16
        && (bytes[j].is_ascii_lowercase() || bytes[j].is_ascii_digit())
    {
        j += 1;
    }
    if j >= bytes.len() || bytes[j] != b'_' {
        return None;
    }
    let ulid_start = j + 1;
    let ulid_end = ulid_start + 26;
    if ulid_end > bytes.len() {
        return None;
    }
    // Valid ULID timestamps always begin with '0'..='7'
    if !(b'0'..=b'7').contains(&bytes[ulid_start]) {
        return None;
    }
    if !bytes[ulid_start..ulid_end]
        .iter()
        .copied()
        .all(is_crockford_ulid_char)
    {
        return None;
    }
    if ulid_end < bytes.len()
        && (bytes[ulid_end].is_ascii_alphanumeric() || bytes[ulid_end] == b'_')
    {
        return None;
    }
    Some((ulid_start, ulid_end))
}

impl Drop for TestApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.temp_dir);
    }
}

fn parse_set_cookie(raw: &str) -> Option<(String, Option<String>)> {
    let mut parts = raw.split(';');
    let pair = parts.next()?.trim();
    let (name, value) = pair.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let value = value.trim();
    let expired = parts.any(|attr| {
        attr.trim().split_once('=').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("max-age")
                && v.trim().parse::<i64>().is_ok_and(|secs| secs <= 0)
        })
    });
    if value.is_empty() || expired {
        Some((name.to_owned(), None))
    } else {
        Some((name.to_owned(), Some(value.to_owned())))
    }
}

/// Stateful browser-like HTTP client over [`TestApp`] that tracks cookies and optional default
/// headers across requests.
///
/// Created via [`TestApp::client`]. Automatically persists `Set-Cookie` headers and removes
/// cookies cleared with an empty value or `Max-Age=0`.
#[derive(Debug)]
pub struct TestClient<'a> {
    app: &'a TestApp,
    cookies: BTreeMap<String, String>,
    default_headers: Vec<(HeaderName, HeaderValue)>,
}

impl TestClient<'_> {
    /// Seed a cookie on this client before issuing requests (builder style).
    #[must_use]
    pub fn with_cookie(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.cookies.insert(name.into(), value.into());
        self
    }

    /// Insert or overwrite a cookie on this client.
    pub fn set_cookie(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.cookies.insert(name.into(), value.into());
    }

    /// Attach a default request header sent on every request from this client (for example
    /// `"host"` when testing subdomain-scoped tenants).
    ///
    /// # Panics
    ///
    /// Panics if `name` or `value` is not a valid HTTP header name/value.
    #[must_use]
    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        let header_name = HeaderName::from_bytes(name.as_bytes()).expect("invalid header name");
        let header_value = HeaderValue::from_str(value).expect("invalid header value");
        self.default_headers.push((header_name, header_value));
        self
    }

    /// Read the current stored value of cookie `name`, if present.
    #[must_use]
    pub fn cookie(&self, name: &str) -> Option<&str> {
        self.cookies.get(name).map(String::as_str)
    }

    /// Format all stored cookies as an HTTP `Cookie` header value (`"a=1; b=2"`).
    #[must_use]
    pub fn cookie_header(&self) -> String {
        self.cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Remove all stored cookies from this client.
    pub fn clear_cookies(&mut self) {
        self.cookies.clear();
    }

    fn apply_response_cookies(&mut self, headers: &http::HeaderMap) {
        for value in headers.get_all(header::SET_COOKIE) {
            if let Ok(raw) = value.to_str() {
                if let Some((name, val)) = parse_set_cookie(raw) {
                    match val {
                        Some(v) => {
                            self.cookies.insert(name, v);
                        }
                        None => {
                            self.cookies.remove(&name);
                        }
                    }
                }
            }
        }
    }

    /// Send a raw HTTP [`Request`] with this client's default headers and cookie jar, then merge
    /// any returned `Set-Cookie` headers back into the jar.
    pub async fn request(&mut self, mut req: Request<Body>) -> TestResponse {
        for (name, value) in &self.default_headers {
            if !req.headers().contains_key(name) {
                req.headers_mut().insert(name.clone(), value.clone());
            }
        }
        if !self.cookies.is_empty() && !req.headers().contains_key(header::COOKIE) {
            let hdr = self.cookie_header();
            req.headers_mut().insert(
                header::COOKIE,
                HeaderValue::from_str(&hdr).expect("valid cookie header"),
            );
        }
        let response = self.app.request(req).await;
        self.apply_response_cookies(&response.headers);
        response
    }

    /// Send a `GET` request to `uri`.
    pub async fn get(&mut self, uri: &str) -> TestResponse {
        let req = Request::builder()
            .method(Method::GET)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        self.request(req).await
    }

    /// Send a `POST` request with a JSON body to `uri`.
    pub async fn post_json<T: Serialize>(&mut self, uri: &str, body: &T) -> TestResponse {
        let payload = serde_json::to_vec(body).unwrap();
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload))
            .unwrap();
        self.request(req).await
    }

    /// Send a `PATCH` request with a JSON body to `uri`.
    pub async fn patch_json<T: Serialize>(&mut self, uri: &str, body: &T) -> TestResponse {
        let payload = serde_json::to_vec(body).unwrap();
        let req = Request::builder()
            .method(Method::PATCH)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload))
            .unwrap();
        self.request(req).await
    }

    /// Send a `DELETE` request to `uri`.
    pub async fn delete(&mut self, uri: &str) -> TestResponse {
        let req = Request::builder()
            .method(Method::DELETE)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        self.request(req).await
    }

    /// Send a `POST` request with an empty body to `uri`.
    pub async fn post_empty(&mut self, uri: &str) -> TestResponse {
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        self.request(req).await
    }

    /// Send an HTMX `POST` request (`HX-Request: true`) with a URL-encoded form body.
    pub async fn post_form(&mut self, uri: &str, form_body: &str) -> TestResponse {
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header("hx-request", "true")
            .body(Body::from(form_body.to_string()))
            .unwrap();
        self.request(req).await
    }

    /// Send a plain browser `POST` request (no `HX-Request` header) with a URL-encoded form body.
    pub async fn post_plain_form(&mut self, uri: &str, form_body: &str) -> TestResponse {
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(form_body.to_string()))
            .unwrap();
        self.request(req).await
    }
}

/// Captured HTTP response returned by [`TestApp`] request methods.
#[derive(Debug)]
pub struct TestResponse {
    /// HTTP status code returned by the handler.
    pub status: StatusCode,
    /// HTTP response headers.
    pub headers: http::HeaderMap,
    /// Raw response body bytes.
    pub bytes: Bytes,
}

impl TestResponse {
    /// Decode the response body as lossy UTF-8 text.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).to_string()
    }

    /// Deserialize the response body as JSON, panicking with the status and raw body on failure.
    pub fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.bytes).unwrap_or_else(|e| {
            panic!(
                "failed to parse JSON response (status {}): {e}\nbody: {}",
                self.status,
                self.text()
            )
        })
    }

    /// Extract the last non-empty `slabs_session=...` (or `__Host-slabs_session=...`) cookie pair
    /// from `Set-Cookie` headers, if present.
    ///
    /// Pass the returned string to [`TestApp`] `*_with_cookie` methods to keep the session active.
    #[must_use]
    pub fn session_cookie(&self) -> Option<String> {
        let mut found: Option<String> = None;
        for value in self.headers.get_all(header::SET_COOKIE) {
            if let Ok(s) = value.to_str() {
                if let Some((name, val)) = parse_set_cookie(s) {
                    if name == "slabs_session" || name == "__Host-slabs_session" {
                        found = val.map(|v| format!("{name}={v}"));
                    }
                }
            }
        }
        found
    }

    /// Extract the last non-empty `{name}=...` cookie pair from `Set-Cookie` headers, if present.
    ///
    /// Returns `None` if `name` was not set or was cleared (empty value or `Max-Age=0`).
    #[must_use]
    pub fn cookie(&self, name: &str) -> Option<String> {
        self.cookie_value(name).map(|v| format!("{name}={v}"))
    }

    /// Extract the last non-empty value for cookie `name` from `Set-Cookie` headers, if present.
    #[must_use]
    pub fn cookie_value(&self, name: &str) -> Option<String> {
        let mut found: Option<String> = None;
        for value in self.headers.get_all(header::SET_COOKIE) {
            if let Ok(s) = value.to_str() {
                if let Some((cookie_name, val)) = parse_set_cookie(s) {
                    if cookie_name == name {
                        found = val;
                    }
                }
            }
        }
        found
    }

    /// Combine all active (non-removed) cookies from this response's `Set-Cookie` headers into a
    /// single HTTP `Cookie` header string (`"a=1; b=2"`).
    #[must_use]
    pub fn cookies(&self) -> String {
        let mut jar = BTreeMap::new();
        for value in self.headers.get_all(header::SET_COOKIE) {
            if let Ok(s) = value.to_str() {
                if let Some((name, val)) = parse_set_cookie(s) {
                    match val {
                        Some(v) => {
                            jar.insert(name, v);
                        }
                        None => {
                            jar.remove(&name);
                        }
                    }
                }
            }
        }
        jar.into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Assert that the response status equals `expected`, returning `&self` for chaining.
    pub fn assert_status(&self, expected: StatusCode) -> &Self {
        assert_eq!(
            self.status,
            expected,
            "expected HTTP status {expected}, got {}\nbody: {}",
            self.status,
            self.text()
        );
        self
    }

    /// Assert `200 OK`, returning `&self` for chaining.
    pub fn assert_ok(&self) -> &Self {
        self.assert_status(StatusCode::OK)
    }

    /// Assert `201 Created`, returning `&self` for chaining.
    pub fn assert_created(&self) -> &Self {
        self.assert_status(StatusCode::CREATED)
    }

    /// Assert `204 No Content`, returning `&self` for chaining.
    pub fn assert_no_content(&self) -> &Self {
        self.assert_status(StatusCode::NO_CONTENT)
    }

    /// Assert `401 Unauthorized`, returning `&self` for chaining.
    pub fn assert_unauthorized(&self) -> &Self {
        self.assert_status(StatusCode::UNAUTHORIZED)
    }

    /// Assert `403 Forbidden`, returning `&self` for chaining.
    pub fn assert_forbidden(&self) -> &Self {
        self.assert_status(StatusCode::FORBIDDEN)
    }

    /// Assert `404 Not Found`, returning `&self` for chaining.
    pub fn assert_not_found(&self) -> &Self {
        self.assert_status(StatusCode::NOT_FOUND)
    }

    /// Assert `422 Unprocessable Entity`, returning `&self` for chaining.
    pub fn assert_unprocessable(&self) -> &Self {
        self.assert_status(StatusCode::UNPROCESSABLE_ENTITY)
    }

    /// Assert that the response redirects (3xx `Location` or HTMX `HX-Redirect`) to `expected_location`.
    pub fn assert_redirect(&self, expected_location: &str) -> &Self {
        let actual = self
            .headers
            .get(header::LOCATION)
            .or_else(|| self.headers.get("hx-redirect"))
            .and_then(|v| v.to_str().ok());
        assert!(
            self.status.is_redirection() || self.headers.contains_key("hx-redirect"),
            "expected redirect status or HX-Redirect header, got status {}\nbody: {}",
            self.status,
            self.text()
        );
        assert_eq!(
            actual,
            Some(expected_location),
            "expected redirect target {expected_location:?}, got {actual:?}"
        );
        self
    }

    /// Assert that the UTF-8 response body contains `needle`, returning `&self` for chaining.
    pub fn assert_contains(&self, needle: &str) -> &Self {
        let body = self.text();
        assert!(
            body.contains(needle),
            "expected response body (status {}) to contain {needle:?}\nbody: {body}",
            self.status
        );
        self
    }

    /// Assert that header `name` equals `expected`, returning `&self` for chaining.
    pub fn assert_header(&self, name: &str, expected: &str) -> &Self {
        let actual = self.headers.get(name).and_then(|v| v.to_str().ok());
        assert_eq!(
            actual,
            Some(expected),
            "expected header {name:?} = {expected:?}, got {actual:?}"
        );
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::State, http::HeaderMap};
    use axum_extra::extract::CookieJar;
    use slabs_core::SlabResult;

    fn empty_migrator() -> Migrator {
        Migrator {
            migrations: std::borrow::Cow::Borrowed(&[]),
            ignore_missing: true,
            locking: true,
            no_tx: false,
        }
    }

    async fn whoami(
        State(ctx): State<AppCtx>,
        jar: CookieJar,
        headers: HeaderMap,
    ) -> SlabResult<String> {
        let principal = ctx.auth.require_auth(&jar, &headers).await?;
        Ok(format!("{}:{}", principal.user_id, principal.role))
    }

    #[tokio::test]
    async fn acting_as_and_response_assertions_work_end_to_end() {
        let migrator = empty_migrator();
        let app = TestApp::boot(
            "test-helpers",
            &migrator,
            vec![SlabDef::get("/whoami", whoami).name("auth.whoami")],
            vec![],
        )
        .await;

        app.get("/whoami").await.assert_unauthorized();

        let cookie = app.acting_as("usr_alice", "admin").await;
        app.get_with_cookie("/whoami", &cookie)
            .await
            .assert_ok()
            .assert_contains("usr_alice:admin");

        let token = app.acting_as_bearer("usr_bob", "member", "read").await;
        app.get_with_bearer("/whoami", &token)
            .await
            .assert_ok()
            .assert_contains("usr_bob:member");
    }

    #[derive(serde::Deserialize)]
    struct EchoForm {
        name: String,
    }

    async fn echo_form(
        headers: HeaderMap,
        axum::Form(form): axum::Form<EchoForm>,
    ) -> SlabResult<String> {
        let hx = headers
            .get("hx-request")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("missing");
        Ok(format!("{hx}:{}", form.name))
    }

    #[tokio::test]
    async fn post_form_sends_urlencoded_htmx_request() {
        let migrator = empty_migrator();
        let app = TestApp::boot(
            "test-post-form",
            &migrator,
            vec![SlabDef::post("/echo", echo_form).name("test.echo").public()],
            vec![],
        )
        .await;

        app.post_form("/echo", "name=slabs")
            .await
            .assert_ok()
            .assert_contains("true:slabs");
    }

    #[tokio::test]
    async fn requests_send_same_origin_fetch_metadata_unless_raw_or_overridden() {
        let migrator = empty_migrator();
        let app = TestApp::boot(
            "test-fetch-metadata",
            &migrator,
            vec![SlabDef::post("/echo", echo_form).name("test.echo").public()],
            vec![],
        )
        .await;
        let cookie = app.acting_as("usr_alice", "member").await;

        app.post_form_with_cookie("/echo", &cookie, "name=slabs")
            .await
            .assert_ok();
        app.client()
            .with_cookie("slabs_session", "abc")
            .post_form("/echo", "name=slabs")
            .await
            .assert_ok();

        let cross_site = Request::builder()
            .method(Method::POST)
            .uri("/echo")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, &cookie)
            .header("sec-fetch-site", "cross-site")
            .body(Body::from("name=slabs"))
            .unwrap();
        app.request(cross_site).await.assert_forbidden();

        let bare = Request::builder()
            .method(Method::POST)
            .uri("/echo")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, &cookie)
            .body(Body::from("name=slabs"))
            .unwrap();
        app.request_raw(bare)
            .await
            .assert_forbidden()
            .assert_contains("without Sec-Fetch-Site or Origin");
    }

    #[tokio::test]
    async fn advance_time_enqueued_jobs_audit_entries_and_eventually_work() {
        let migrator = empty_migrator();
        let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ran_job = ran.clone();

        let app = TestApp::boot(
            "test-clock-and-assertions",
            &migrator,
            vec![SlabDef::get("/whoami", whoami).name("auth.whoami")],
            vec![JobDef::new("delayed_ping", move |_ctx, _payload| {
                let ran_job = ran_job.clone();
                async move {
                    ran_job.store(true, std::sync::atomic::Ordering::SeqCst);
                    Ok(())
                }
            })],
        )
        .await;

        let cookie = app.acting_as("usr_clock", "member").await;
        app.get_with_cookie("/whoami", &cookie).await.assert_ok();

        app.ctx.cache.set("greeting", "hello", 60).await.unwrap();
        assert_eq!(
            app.ctx.cache.get("greeting").await.unwrap(),
            Some("hello".to_owned())
        );

        let mut tx = app.ctx.db.begin().await.unwrap();
        app.ctx
            .jobs
            .enqueue_with_options_in_tx(
                &mut tx,
                "delayed_ping",
                "default",
                serde_json::json!({ "ok": true }),
                3,
                300,
            )
            .await
            .unwrap();
        app.ctx
            .audit
            .record_in_tx(
                &mut tx,
                Some("usr_clock"),
                "ping.scheduled",
                "job",
                "delayed_ping",
                &serde_json::json!({ "delay": 300 }),
            )
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let jobs = app.enqueued_jobs().await;
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].job_name, "delayed_ping");

        let audits = app.audit_entries(10).await;
        assert_eq!(audits.len(), 1);
        assert_eq!(audits[0].action, "ping.scheduled");

        // Job is not ready yet before advancing time.
        assert_eq!(app.drain_jobs().await, 0);
        assert!(!ran.load(std::sync::atomic::Ordering::SeqCst));

        // Advance 10 minutes: cache expires and delayed job becomes ready, while 7-day session stays valid.
        app.advance_time(Duration::from_secs(600));
        assert_eq!(app.ctx.cache.get("greeting").await.unwrap(), None);
        assert_eq!(app.drain_jobs().await, 1);
        assert!(ran.load(std::sync::atomic::Ordering::SeqCst));
        app.get_with_cookie("/whoami", &cookie).await.assert_ok();

        // Advance 8 days: 7-day session expires.
        app.advance_time(Duration::from_secs(8 * 24 * 3600));
        app.get_with_cookie("/whoami", &cookie)
            .await
            .assert_unauthorized();

        // eventually() waits for an async signal to flip.
        let ready = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ready_task = ready.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(25)).await;
            ready_task.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        eventually(Duration::from_millis(500), || {
            let ready = ready.clone();
            async move { ready.load(std::sync::atomic::Ordering::SeqCst) }
        })
        .await;
    }

    #[test]
    fn redact_dynamic_normalizes_ulids_timestamps_and_asset_hashes() {
        let id = slabs_core::id::new("usr");
        let sample = format!(
            r#"<link href="/assets/deadbeef01234567/styles/app.css"><div data-user="{id}" data-at="2026-12-04T22:15:30.123456Z">HELLO_WORLD_KEEP_ME</div>"#
        );
        let redacted = redact_dynamic(&sample);
        assert_eq!(
            redacted,
            r#"<link href="/assets/<HASH>/styles/app.css"><div data-user="usr_<ULID>" data-at="<TIMESTAMP>">HELLO_WORLD_KEEP_ME</div>"#
        );
    }

    #[tokio::test]
    async fn boot_with_config_and_last_sent_email_isolate_custom_settings() {
        let app = TestApp::boot_with_config("cfg_test", &empty_migrator(), vec![], vec![], |cfg| {
            cfg.with_public_url("https://beaconprobes.com/")
        })
        .await;

        assert_eq!(
            app.ctx.public_url(None, "/confirm?id=sub_1"),
            "https://beaconprobes.com/confirm?id=sub_1"
        );
        assert!(app.last_sent_email().await.is_none());

        app.ctx
            .mail
            .send(slabs_mail::Email {
                from: String::new(),
                to: "first@example.com".into(),
                subject: "First".into(),
                text_body: "one".into(),
                html_body: None,
            })
            .await
            .unwrap();
        app.ctx
            .mail
            .send(slabs_mail::Email {
                from: String::new(),
                to: "second@example.com".into(),
                subject: "Second".into(),
                text_body: "two".into(),
                html_body: None,
            })
            .await
            .unwrap();

        let last = app.last_sent_email().await.expect("last sent email");
        assert_eq!(last.subject, "Second");
        assert_eq!(last.to_addr, "second@example.com");
    }

    async fn set_tenant_cookies(
        State(ctx): State<AppCtx>,
        jar: CookieJar,
    ) -> SlabResult<(CookieJar, String)> {
        let (_, session_cookie) = ctx.auth.create_session("usr_1", "admin", 7).await?;
        let tenant_cookie =
            ctx.auth
                .sign_cookie("active_org", "org_alpha", Duration::from_secs(3600))?;
        Ok((jar.add(session_cookie).add(tenant_cookie), "ok".to_string()))
    }

    async fn clear_tenant_cookie(
        State(ctx): State<AppCtx>,
        jar: CookieJar,
    ) -> SlabResult<(CookieJar, String)> {
        Ok((
            jar.add(ctx.auth.clear_cookie("active_org")),
            "cleared".to_string(),
        ))
    }

    async fn inspect_tenant(
        State(ctx): State<AppCtx>,
        headers: HeaderMap,
        jar: CookieJar,
    ) -> SlabResult<String> {
        let session = ctx.auth.require_session(&jar).await?;
        let org = ctx
            .auth
            .verify_cookie(&jar, "active_org")
            .unwrap_or_else(|| "none".to_string());
        let host = headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("none");
        Ok(format!("{}:{org}:{host}", session.user_id))
    }

    #[tokio::test]
    async fn test_client_tracks_multi_cookie_updates_removals_and_default_headers() {
        let app = TestApp::boot(
            "client_test",
            &empty_migrator(),
            vec![
                SlabDef::post("/enter", set_tenant_cookies)
                    .name("tenant.enter")
                    .public(),
                SlabDef::post("/leave", clear_tenant_cookie)
                    .name("tenant.leave")
                    .public(),
                SlabDef::get("/inspect", inspect_tenant).name("tenant.inspect"),
            ],
            vec![],
        )
        .await;

        let mut client = app.client().with_header("host", "alpha.example.test");
        let entered = client.post_empty("/enter").await;
        entered.assert_ok();
        assert!(entered.session_cookie().is_some());
        assert!(entered.cookie("active_org").is_some());
        assert!(entered.cookies().contains("slabs_session="));
        assert!(entered.cookies().contains("active_org="));

        client
            .get("/inspect")
            .await
            .assert_ok()
            .assert_contains("usr_1:org_alpha:alpha.example.test");

        let left = client.post_empty("/leave").await;
        left.assert_ok();
        assert!(left.cookie("active_org").is_none());
        assert!(client.cookie("active_org").is_none());

        client
            .get("/inspect")
            .await
            .assert_ok()
            .assert_contains("usr_1:none:alpha.example.test");
    }
}
