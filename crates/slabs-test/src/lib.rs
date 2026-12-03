//! Isolated, parallel test helper for Slabs Transaction Script tests.
//!
//! [`TestApp::boot`] creates an ephemeral in-memory `SQLite` database, runs migrations, allocates a
//! temporary blob directory removed on drop, and builds the Axum router in-process so every
//! `#[tokio::test]` runs in parallel with zero shared state.
//!
//! # HTTP requests and session cookies
//!
//! Issue in-process requests with [`TestApp::get`], [`TestApp::post_json`],
//! [`TestApp::post_form_with_cookie`], [`TestApp::patch_json_with_cookie`],
//! [`TestApp::delete_with_cookie`], and [`TestApp::request`].
//! Extract the `slabs_session=...` cookie from a sign-in response with
//! [`TestResponse::session_cookie`] and pass it into subsequent `*_with_cookie` calls to persist
//! an authenticated session across requests.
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
    http::{header, Method, Request, StatusCode},
    Router,
};
use bytes::Bytes;
use http_body_util::BodyExt;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use slabs_core::{id, AppConfig};
use slabs_http::{build_router, AppCtx, JobDef, JobRegistry, SlabDef};
use slabs_mail::SentEmail;
use sqlx::migrate::Migrator;
use std::path::PathBuf;
use tower::ServiceExt;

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
        let temp_dir = std::env::temp_dir().join(format!("slabs_test_{}", id::new("dir")));
        std::fs::create_dir_all(&temp_dir).expect("failed to create test storage dir");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&temp_dir, std::fs::Permissions::from_mode(0o700))
                .expect("failed to set test storage dir permissions");
        }

        let config = AppConfig::for_test(app_name, temp_dir.clone());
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

    /// Send a raw HTTP [`Request`] through the router and collect the full [`TestResponse`].
    pub async fn request(&self, req: Request<Body>) -> TestResponse {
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

    /// Send an HTMX `POST` request (`HX-Request: true`) with a URL-encoded form body and a `Cookie` header.
    pub async fn post_form_with_cookie(
        &self,
        uri: &str,
        cookie: &str,
        form_body: &str,
    ) -> TestResponse {
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header("hx-request", "true")
            .header(header::COOKIE, cookie)
            .body(Body::from(form_body.to_string()))
            .unwrap();
        self.request(req).await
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

    /// Return up to 100 emails captured by the in-process test mailer.
    pub async fn sent_emails(&self) -> Vec<SentEmail> {
        self.ctx
            .mail
            .list_sent(100)
            .await
            .expect("failed to list sent emails")
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.temp_dir);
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

    /// Extract the `slabs_session=...` cookie pair from `Set-Cookie` headers, if present.
    ///
    /// Pass the returned string to [`TestApp`] `*_with_cookie` methods to keep the session active.
    pub fn session_cookie(&self) -> Option<String> {
        for value in self.headers.get_all(header::SET_COOKIE) {
            if let Ok(s) = value.to_str() {
                if let Some(pair) = s.split(';').next() {
                    if pair.starts_with("slabs_session=")
                        || pair.starts_with("__Host-slabs_session=")
                    {
                        return Some(pair.to_string());
                    }
                }
            }
        }
        None
    }
}
