//! Transactional email delivery and SQLite outbox logging for Slabs applications.
//!
//! # Owned table and environment variables
//!
//! This crate logs every sent message to the `slabs_mail_outbox` table created by
//! `Db::init_system_tables`.
//! Each row stores `id` (`eml_<ulid>`), `from_addr`, `to_addr`, `subject`, `text_body`,
//! `html_body`, and `sent_at`.
//!
//! [`MailTransport::from_env`] selects a delivery backend in this order:
//!
//! - `SLABS_RESEND_API_KEY`: selects [`MailTransport::Resend`]. Set `SLABS_RESEND_URL` to
//!   override the default `https://api.resend.com/emails` endpoint.
//! - `SLABS_SMTP_URL`: selects [`MailTransport::Smtp`] via `lettre` (for example
//!   `smtps://user:pass@smtp.host`).
//! - Neither variable set: selects [`MailTransport::OutboxOnly`].
//!
//! # Agent invariants
//!
//! - [`Mailer::send`] validates `from`, `to`, and `subject` against header-injection control bytes
//!   (`\r`, `\n`, `\0`) before doing any network or database I/O.
//! - [`Mailer::send`] performs network I/O for Resend and SMTP transports before writing to
//!   `slabs_mail_outbox`. It does not participate in a SQLite transaction.
//! - For live transports ([`MailTransport::Resend`] and [`MailTransport::Smtp`]), the persisted
//!   outbox row stores `"[redacted]"` for `text_body` and `None` for `html_body` so production
//!   OTPs and password-reset links are never persisted in plaintext.
//! - To send email atomically with a domain write, enqueue a job via
//!   `ctx.jobs.enqueue_in_tx(&mut tx, ...)` and call [`Mailer::send`] inside the job handler.
//! - In development and tests, [`MailTransport::OutboxOnly`] makes no network calls and stores
//!   every message in `slabs_mail_outbox`. Inspect sent mail via [`Mailer::list_sent`],
//!   `TestApp::sent_emails` in tests, or `GET /_slabs/mail` in development.
//! - Leave [`Email::from`] empty to fall back to [`Mailer::default_from`].
//!
//! # Example
//!
//! ```rust,no_run
//! use slabs_db::Db;
//! use slabs_mail::{Email, MailTransport, Mailer};
//!
//! # async fn run() -> slabs_core::SlabResult<()> {
//! let db = Db::connect("sqlite::memory:").await?;
//! db.init_system_tables().await?;
//!
//! let mailer = Mailer::with_transport(db, "noreply@example.com", MailTransport::from_env());
//! mailer
//!     .send(Email {
//!         from: String::new(),
//!         to: "user@example.com".into(),
//!         subject: "Sign in to Slabs".into(),
//!         text_body: "Use this link to sign in.".into(),
//!         html_body: Some("<p>Use this link to sign in.</p>".into()),
//!     })
//!     .await?;
//!
//! let sent = mailer.list_sent(10).await?;
//! assert_eq!(sent.len(), 1);
//! # Ok(())
//! # }
//! ```

use chrono::{Duration as ChronoDuration, SecondsFormat};
use lettre::{
    message::{header::ContentType, MultiPart},
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use slabs_core::{id, AppEnv, Clock, SlabError, SlabResult};
use slabs_db::Db;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

const MAX_RESEND_ERROR_BYTES: usize = 4 * 1024;
const SMTP_TIMEOUT: Duration = Duration::from_secs(15);

/// Outgoing email message passed to [`Mailer::send`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Email {
    /// Sender address. Uses [`Mailer::default_from`] when empty.
    pub from: String,
    /// Recipient email address.
    pub to: String,
    /// Message subject line.
    pub subject: String,
    /// Plain-text message body.
    pub text_body: String,
    /// Optional HTML alternative body.
    pub html_body: Option<String>,
}

impl Email {
    /// Attach an HTML alternative body to this [`Email`] and return it.
    #[must_use]
    pub fn html_markup(mut self, html: impl Into<String>) -> Self {
        self.html_body = Some(html.into());
        self
    }
}

/// Persisted record of a sent email in the `slabs_mail_outbox` table.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct SentEmail {
    /// Unique email identifier (`eml_<ulid>`).
    pub id: String,
    /// Resolved sender email address.
    pub from_addr: String,
    /// Recipient email address.
    pub to_addr: String,
    /// Message subject line.
    pub subject: String,
    /// Plain-text message body (`"[redacted]"` for non-`OutboxOnly` transports).
    pub text_body: String,
    /// Optional HTML alternative body (`None` for non-`OutboxOnly` transports).
    pub html_body: Option<String>,
    /// RFC 3339 UTC timestamp when [`Mailer::send`] recorded the message.
    pub sent_at: String,
}

/// Delivery backend used by [`Mailer`].
#[derive(Clone)]
pub enum MailTransport {
    /// Development and test default. Persists rows to `slabs_mail_outbox` without network I/O.
    OutboxOnly,
    /// HTTP delivery through the Resend API (`SLABS_RESEND_API_KEY`).
    Resend {
        /// Bearer API key for the Resend API.
        api_key: String,
        /// Resend email submission endpoint URL.
        endpoint: String,
    },
    /// SMTP delivery through `lettre` (`SLABS_SMTP_URL`, for example `smtps://user:pass@smtp.host`).
    Smtp {
        /// SMTP connection URL parsed by `lettre`.
        url: String,
    },
}

impl fmt::Debug for MailTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutboxOnly => f.write_str("OutboxOnly"),
            Self::Resend { endpoint, .. } => f
                .debug_struct("Resend")
                .field("api_key", &"<redacted>")
                .field("endpoint", endpoint)
                .finish(),
            Self::Smtp { .. } => f.debug_struct("Smtp").field("url", &"<redacted>").finish(),
        }
    }
}

impl MailTransport {
    /// Detect the mail transport from `SLABS_RESEND_API_KEY` or `SLABS_SMTP_URL`.
    ///
    /// Checks `SLABS_RESEND_API_KEY` first, then `SLABS_SMTP_URL`, and defaults to
    /// [`MailTransport::OutboxOnly`].
    #[must_use]
    pub fn from_env() -> Self {
        if let Ok(api_key) = std::env::var("SLABS_RESEND_API_KEY") {
            let api_key = api_key.trim().to_string();
            if !api_key.is_empty() {
                let endpoint = std::env::var("SLABS_RESEND_URL")
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| "https://api.resend.com/emails".to_string());
                return Self::Resend { api_key, endpoint };
            }
        }
        if let Ok(url) = std::env::var("SLABS_SMTP_URL") {
            let url = url.trim().to_string();
            if !url.is_empty() {
                return Self::Smtp { url };
            }
        }
        Self::OutboxOnly
    }
}

/// Outbound email client backed by [`MailTransport`] and `slabs_mail_outbox`.
///
/// Delivers each message through the configured transport and records metadata in
/// `slabs_mail_outbox` (redacting message bodies for live network transports).
#[derive(Debug, Clone)]
pub struct Mailer {
    db: Db,
    clock: Clock,
    default_from: String,
    transport: MailTransport,
    http: Arc<OnceLock<reqwest::Client>>,
    smtp_pool: Arc<Mutex<Option<AsyncSmtpTransport<Tokio1Executor>>>>,
    allow_insecure_transport: bool,
    max_per_hour: Option<i64>,
    max_per_day: Option<i64>,
    max_per_scope_day: Option<u64>,
}

impl Mailer {
    /// Create a mailer using [`MailTransport::OutboxOnly`].
    #[must_use]
    pub fn new(db: Db, default_from: impl Into<String>) -> Self {
        Self::with_transport(db, default_from, MailTransport::OutboxOnly)
    }

    /// Create a mailer with an explicit [`MailTransport`] backend, lazily initialized HTTP/SMTP
    /// clients, no HTTP redirects, and a 10-second HTTP timeout.
    #[must_use]
    pub fn with_transport(
        db: Db,
        default_from: impl Into<String>,
        transport: MailTransport,
    ) -> Self {
        Self {
            db,
            clock: Clock::system(),
            default_from: default_from.into(),
            transport,
            http: Arc::new(OnceLock::new()),
            smtp_pool: Arc::new(Mutex::new(None)),
            allow_insecure_transport: false,
            max_per_hour: None,
            max_per_day: None,
            max_per_scope_day: None,
        }
    }

    /// Attach an injectable [`Clock`] for deterministic timestamps in tests.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Configure optional outbound email spend caps enforced across [`Mailer::send`],
    /// [`Mailer::send_with_quota`], and [`Mailer::check_quota`].
    ///
    /// - `max_per_hour`: global rolling 1-hour cap backed by `slabs_mail_outbox`.
    /// - `max_per_day`: global rolling 24-hour cap backed by `slabs_mail_outbox`.
    /// - `max_per_scope_day`: per-scope 24-hour cap applied to non-auth emails in
    ///   [`Mailer::send_with_quota`].
    #[must_use]
    pub fn with_quotas(
        mut self,
        max_per_hour: Option<i64>,
        max_per_day: Option<i64>,
        max_per_scope_day: Option<u64>,
    ) -> Self {
        self.max_per_hour = max_per_hour.filter(|&v| v > 0);
        self.max_per_day = max_per_day.filter(|&v| v > 0);
        self.max_per_scope_day = max_per_scope_day.filter(|&v| v > 0);
        self
    }

    fn http_client(&self) -> &reqwest::Client {
        self.http.get_or_init(|| {
            reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(10))
                .build()
                .expect("failed to build reqwest client")
        })
    }

    fn get_or_build_smtp(&self, url: &str) -> SlabResult<AsyncSmtpTransport<Tokio1Executor>> {
        let mut guard = self
            .smtp_pool
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(existing) = guard.as_ref() {
            return Ok(existing.clone());
        }
        let built = AsyncSmtpTransport::<Tokio1Executor>::from_url(url)
            .map_err(|_| SlabError::internal("invalid SLABS_SMTP_URL configuration"))?
            .timeout(Some(SMTP_TIMEOUT))
            .build();
        *guard = Some(built.clone());
        Ok(built)
    }

    /// Configure whether insecure transports (`http://` Resend endpoints or plaintext `smtp://`)
    /// are allowed based on [`AppEnv::is_dev_or_test`].
    #[must_use]
    pub fn with_env(mut self, env: AppEnv) -> Self {
        self.allow_insecure_transport = env.is_dev_or_test();
        self
    }

    /// Explicitly enable or disable insecure transport URLs (`http://` Resend or plaintext `smtp://`).
    #[must_use]
    pub fn with_allow_insecure_transport(mut self, allow: bool) -> Self {
        self.allow_insecure_transport = allow;
        self
    }

    /// Return the default sender address used when [`Email::from`] is empty.
    pub fn default_from(&self) -> &str {
        &self.default_from
    }

    /// Return the configured [`MailTransport`] backend.
    pub fn transport(&self) -> &MailTransport {
        &self.transport
    }

    async fn check_global_quota(&self) -> SlabResult<bool> {
        let now = self.clock.now();
        if let Some(max_hr) = self.max_per_hour {
            let hour_cutoff =
                (now - ChronoDuration::hours(1)).to_rfc3339_opts(SecondsFormat::Micros, true);
            let (count,): (i64,) =
                sqlx::query_as("SELECT COUNT(*) FROM slabs_mail_outbox WHERE sent_at >= ?")
                    .bind(&hour_cutoff)
                    .fetch_one(self.db.reader())
                    .await?;
            if count >= max_hr {
                return Ok(false);
            }
        }
        if let Some(max_day) = self.max_per_day {
            let day_cutoff =
                (now - ChronoDuration::hours(24)).to_rfc3339_opts(SecondsFormat::Micros, true);
            let (count,): (i64,) =
                sqlx::query_as("SELECT COUNT(*) FROM slabs_mail_outbox WHERE sent_at >= ?")
                    .bind(&day_cutoff)
                    .fetch_one(self.db.reader())
                    .await?;
            if count >= max_day {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Count the emails recorded for `scope` in `slabs_mail_outbox` over the last 24 hours and
    /// compare them against `max_per_scope_day`.
    async fn scope_quota_available(&self, scope: &str) -> SlabResult<bool> {
        let Some(limit) = self.max_per_scope_day else {
            return Ok(true);
        };
        let day_cutoff = (self.clock.now() - ChronoDuration::hours(24))
            .to_rfc3339_opts(SecondsFormat::Micros, true);
        let (count,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM slabs_mail_outbox WHERE scope = ? AND sent_at >= ?",
        )
        .bind(scope)
        .bind(&day_cutoff)
        .fetch_one(self.db.reader())
        .await?;
        Ok(u64::try_from(count).unwrap_or(0) < limit)
    }

    /// Check whether an outbound email is within configured global hourly/daily caps and (when
    /// `!is_auth_email` and `scope` is `Some`) the per-scope daily cap without consuming quota.
    pub async fn check_quota(&self, scope: Option<&str>, is_auth_email: bool) -> SlabResult<bool> {
        if !self.check_global_quota().await? {
            return Ok(false);
        }
        match scope {
            Some(scope_key) if !is_auth_email => self.scope_quota_available(scope_key).await,
            _ => Ok(true),
        }
    }

    /// Deliver `email` if configured spend caps permit it, returning `Ok(None)` when a quota
    /// cap suppresses delivery instead of failing the caller.
    ///
    /// Pass `is_auth_email = true` for login/magic-link/password-reset emails so they bypass
    /// per-scope notification caps while still respecting global hourly/daily spend ceilings.
    /// Non-auth emails sent with a `scope` are recorded under that scope in `slabs_mail_outbox`,
    /// so the per-scope count survives restarts. Caps are checked before delivery, so concurrent
    /// sends can overshoot a cap by the number of sends in flight.
    pub async fn send_with_quota(
        &self,
        email: Email,
        scope: Option<&str>,
        is_auth_email: bool,
    ) -> SlabResult<Option<SentEmail>> {
        if !self.check_global_quota().await? {
            tracing::warn!(
                scope = scope.unwrap_or("global"),
                is_auth_email,
                "outbound email suppressed by global hourly/daily mail quota"
            );
            return Ok(None);
        }

        let quota_scope = if is_auth_email { None } else { scope };
        if let Some(scope_key) = quota_scope {
            if !self.scope_quota_available(scope_key).await? {
                tracing::warn!(
                    scope = scope_key,
                    "outbound email suppressed by per-scope daily mail quota"
                );
                return Ok(None);
            }
        }

        self.send_unchecked(email, quota_scope).await.map(Some)
    }

    /// Deliver `email` via the active transport and insert a row into `slabs_mail_outbox`.
    ///
    /// Enforces configured global hourly/daily quotas (`SLABS_MAIL_MAX_PER_HOUR`,
    /// `SLABS_MAIL_MAX_PER_DAY`) with HTTP 429 (`SlabError::TooManyRequests`) when exceeded.
    /// Rejects `\r`, `\n`, and `\0` in `from`, `to`, and `subject` with HTTP 400.
    /// Returns an error without inserting into `slabs_mail_outbox` if Resend or SMTP delivery fails.
    /// For live transports (`Resend` and `Smtp`), stores `"[redacted]"` for `text_body` and `None`
    /// for `html_body` in `slabs_mail_outbox`.
    pub async fn send(&self, email: Email) -> SlabResult<SentEmail> {
        if !self.check_global_quota().await? {
            return Err(SlabError::too_many_requests(
                300,
                "outbound email quota exceeded",
            ));
        }
        self.send_unchecked(email, None).await
    }

    async fn send_unchecked(&self, email: Email, scope: Option<&str>) -> SlabResult<SentEmail> {
        let from_addr = if email.from.is_empty() {
            self.default_from.clone()
        } else {
            email.from
        };

        reject_header_injection("from", &from_addr)?;
        reject_header_injection("to", &email.to)?;
        reject_header_injection("subject", &email.subject)?;

        let mail_id = id::new("eml");
        let sent_at = self
            .clock
            .now()
            .to_rfc3339_opts(SecondsFormat::Micros, true);

        match &self.transport {
            MailTransport::OutboxOnly => {}
            MailTransport::Resend { api_key, endpoint } => {
                validate_resend_endpoint(endpoint, self.allow_insecure_transport)?;

                let mut payload = json!({
                    "from": &from_addr,
                    "to": [&email.to],
                    "subject": &email.subject,
                    "text": &email.text_body,
                });
                if let Some(html) = &email.html_body {
                    payload["html"] = json!(html);
                }

                let resp = self
                    .http_client()
                    .post(endpoint)
                    .bearer_auth(api_key)
                    .json(&payload)
                    .send()
                    .await
                    .map_err(|e| SlabError::internal(format!("resend request failed: {e}")))?;

                if !resp.status().is_success() {
                    let status = resp.status();
                    let body = read_body_capped(resp, MAX_RESEND_ERROR_BYTES).await;
                    return Err(SlabError::internal(format!(
                        "resend API error {status}: {body}"
                    )));
                }
            }
            MailTransport::Smtp { url } => {
                validate_smtp_url(url, self.allow_insecure_transport)?;

                let mailer = self.get_or_build_smtp(url)?;

                let builder =
                    Message::builder()
                        .from(from_addr.parse().map_err(|e| {
                            SlabError::bad_request(format!("invalid from addr: {e}"))
                        })?)
                        .to(email
                            .to
                            .parse()
                            .map_err(|e| SlabError::bad_request(format!("invalid to addr: {e}")))?)
                        .subject(&email.subject);

                let msg = if let Some(html) = &email.html_body {
                    builder
                        .multipart(MultiPart::alternative_plain_html(
                            email.text_body.clone(),
                            html.clone(),
                        ))
                        .map_err(|e| SlabError::internal(format!("smtp build failed: {e}")))?
                } else {
                    builder
                        .header(ContentType::TEXT_PLAIN)
                        .body(email.text_body.clone())
                        .map_err(|e| SlabError::internal(format!("smtp build failed: {e}")))?
                };

                mailer
                    .send(msg)
                    .await
                    .map_err(|e| SlabError::internal(format!("smtp send failed: {e}")))?;
            }
        }

        let (stored_text, stored_html) = if matches!(self.transport, MailTransport::OutboxOnly) {
            (email.text_body, email.html_body)
        } else {
            ("[redacted]".to_string(), None)
        };

        let record = SentEmail {
            id: mail_id,
            from_addr,
            to_addr: email.to,
            subject: email.subject,
            text_body: stored_text,
            html_body: stored_html,
            sent_at,
        };

        sqlx::query(
            "INSERT INTO slabs_mail_outbox (id, from_addr, to_addr, subject, text_body, html_body, sent_at, scope)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&record.id)
        .bind(&record.from_addr)
        .bind(&record.to_addr)
        .bind(&record.subject)
        .bind(&record.text_body)
        .bind(&record.html_body)
        .bind(&record.sent_at)
        .bind(scope)
        .execute(self.db.pool())
        .await?;

        let recipient_domain = recipient_domain(&record.to_addr);
        tracing::info!(
            mail_id = %record.id,
            to_domain = %recipient_domain,
            "email delivered"
        );

        Ok(record)
    }

    /// Return up to `limit` (clamped to `1..=500`) rows from `slabs_mail_outbox` on the read pool,
    /// ordered from newest to oldest `sent_at`.
    pub async fn list_sent(&self, limit: i64) -> SlabResult<Vec<SentEmail>> {
        let clamped_limit = limit.clamp(1, 500);
        let rows: Vec<SentEmail> = sqlx::query_as(
            "SELECT id, from_addr, to_addr, subject, text_body, html_body, sent_at
             FROM slabs_mail_outbox
             ORDER BY sent_at DESC
             LIMIT ?",
        )
        .bind(clamped_limit)
        .fetch_all(self.db.reader())
        .await?;
        Ok(rows)
    }

    /// Delete `slabs_mail_outbox` rows older than `retention_days` days using `self.clock`.
    ///
    /// Passing `0` disables pruning and returns `Ok(0)`.
    pub async fn purge_older_than(&self, retention_days: u64) -> SlabResult<u64> {
        if retention_days == 0 {
            return Ok(0);
        }
        let days = i64::try_from(retention_days)
            .map_err(|_| SlabError::bad_request("mail retention_days overflow"))?;
        let cutoff = self
            .clock
            .now()
            .checked_sub_signed(ChronoDuration::days(days))
            .ok_or_else(|| SlabError::bad_request("mail retention_days overflow"))?;
        let cutoff_str = cutoff.to_rfc3339_opts(SecondsFormat::Micros, true);
        let res = sqlx::query("DELETE FROM slabs_mail_outbox WHERE sent_at < ?")
            .bind(&cutoff_str)
            .execute(self.db.pool())
            .await?;
        Ok(res.rows_affected())
    }
}

fn reject_header_injection(field: &str, value: &str) -> SlabResult<()> {
    if value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
        return Err(SlabError::bad_request(format!(
            "invalid control character in email {field}"
        )));
    }
    Ok(())
}

fn validate_resend_endpoint(endpoint: &str, allow_insecure: bool) -> SlabResult<()> {
    let trimmed = endpoint.trim();
    if trimmed.starts_with("https://") {
        return Ok(());
    }
    if allow_insecure && trimmed.starts_with("http://") {
        return Ok(());
    }
    Err(SlabError::internal(
        "Resend endpoint must use https:// in production environments",
    ))
}

fn validate_smtp_url(url: &str, allow_insecure: bool) -> SlabResult<()> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let without_fragment = lower.split('#').next().unwrap_or(&lower);
    let query = without_fragment.split_once('?').map(|(_, q)| q);
    let has_tls_none = query.is_some_and(|q| q.split('&').any(|p| p == "tls=none"));
    let has_tls_opportunistic =
        query.is_some_and(|q| q.split('&').any(|p| p == "tls=opportunistic"));
    let has_tls_required = query.is_some_and(|q| q.split('&').any(|p| p == "tls=required"));

    if without_fragment.starts_with("smtps://") {
        if (has_tls_none || has_tls_opportunistic) && !allow_insecure {
            return Err(SlabError::internal(
                "SMTP configuration error: tls=none and tls=opportunistic are not permitted",
            ));
        }
        return Ok(());
    }
    if without_fragment.starts_with("smtp://") {
        if allow_insecure {
            return Ok(());
        }
        if has_tls_required && !has_tls_none && !has_tls_opportunistic {
            return Ok(());
        }
        return Err(SlabError::internal(
            "SMTP configuration error: production SMTP requires smtps:// or tls=required",
        ));
    }
    Err(SlabError::internal(
        "SMTP configuration error: unsupported URL scheme",
    ))
}

fn recipient_domain(addr: &str) -> &str {
    let trimmed = addr.trim().trim_end_matches('>');
    trimmed
        .rsplit_once('@')
        .map_or("<unknown>", |(_, domain)| domain)
}

async fn read_body_capped(mut resp: reqwest::Response, max_bytes: usize) -> String {
    let mut buf = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        buf.extend_from_slice(&chunk[..take]);
        if buf.len() >= max_bytes {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::State, http::HeaderMap, routing::post, Json, Router};
    use std::sync::{Arc, Mutex};

    type CapturedRequest = Arc<Mutex<Option<(String, serde_json::Value)>>>;

    #[tokio::test]
    async fn resend_transport_sends_bearer_auth_json_body_and_redacts_outbox() {
        let captured: CapturedRequest = Arc::new(Mutex::new(None));
        let cap_clone = captured.clone();

        let app = Router::new()
            .route(
                "/emails",
                post(
                    |State(cap): State<CapturedRequest>,
                     headers: HeaderMap,
                     Json(body): Json<serde_json::Value>| async move {
                        let auth = headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string();
                        *cap.lock().unwrap() = Some((auth, body));
                        Json(json!({ "id": "re_123" }))
                    },
                ),
            )
            .with_state(cap_clone);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();

        // In production mode (allow_insecure_transport = false), http:// Resend endpoint is rejected.
        let strict_mailer = Mailer::with_transport(
            db.clone(),
            "noreply@slabs.dev",
            MailTransport::Resend {
                api_key: "re_test_key".into(),
                endpoint: format!("http://{addr}/emails"),
            },
        );
        assert!(strict_mailer
            .send(Email {
                from: String::new(),
                to: "dhh@37signals.com".into(),
                subject: "Blocked".into(),
                text_body: "Secret OTP 123456".into(),
                html_body: None,
            })
            .await
            .is_err());

        // With allow_insecure_transport enabled (dev/test), delivery succeeds and outbox redacts bodies.
        let mailer = strict_mailer.with_allow_insecure_transport(true);
        let sent = mailer
            .send(
                Email {
                    from: String::new(),
                    to: "dhh@37signals.com".into(),
                    subject: "Hello Resend".into(),
                    text_body: "Secret OTP 999888".into(),
                    html_body: None,
                }
                .html_markup("<p>Secret OTP 999888</p>"),
            )
            .await
            .unwrap();

        let (auth, body) = captured.lock().unwrap().clone().expect("request captured");
        assert_eq!(auth, "Bearer re_test_key");
        assert_eq!(body["to"][0], "dhh@37signals.com");
        assert_eq!(body["subject"], "Hello Resend");
        assert_eq!(body["html"], "<p>Secret OTP 999888</p>");

        // Persisted outbox row MUST redact text_body and clear html_body.
        assert_eq!(sent.text_body, "[redacted]");
        assert_eq!(sent.html_body, None);
        let stored = mailer.list_sent(10).await.unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].text_body, "[redacted]");
        assert_eq!(stored[0].html_body, None);
    }

    #[tokio::test]
    async fn header_injection_is_rejected_for_from_to_and_subject() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let mailer = Mailer::new(db, "noreply@example.com");

        for bad_email in [
            Email {
                from: "sender@example.com\r\nBcc: attacker@evil.com".into(),
                to: "user@example.com".into(),
                subject: "Hi".into(),
                text_body: "Body".into(),
                html_body: None,
            },
            Email {
                from: String::new(),
                to: "user@example.com\nCc: attacker@evil.com".into(),
                subject: "Hi".into(),
                text_body: "Body".into(),
                html_body: None,
            },
            Email {
                from: String::new(),
                to: "user@example.com".into(),
                subject: "Hi\0Injected".into(),
                text_body: "Body".into(),
                html_body: None,
            },
        ] {
            let err = mailer.send(bad_email).await.unwrap_err();
            assert_eq!(err.status_code(), axum::http::StatusCode::BAD_REQUEST);
        }
        assert!(mailer.list_sent(10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn smtp_rejects_insecure_urls_and_never_leaks_credentials() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();

        for bad_url in [
            "smtp://user:supersecretpw@smtp.example.com:25",
            "smtp://user:supersecretpw@smtp.example.com:587?tls=none",
            "smtp://user:supersecretpw@smtp.example.com:587?tls=opportunistic",
            "smtp://user:supersecretpw@smtp.example.com:587#?tls=required",
            "smtps://user:supersecretpw@smtp.example.com:465?tls=none",
            "smtps://user:supersecretpw@smtp.example.com:465?tls=opportunistic",
            "ftp://user:supersecretpw@smtp.example.com",
        ] {
            let mailer = Mailer::with_transport(
                db.clone(),
                "noreply@example.com",
                MailTransport::Smtp {
                    url: bad_url.into(),
                },
            );
            let err = mailer
                .send(Email {
                    from: String::new(),
                    to: "user@example.com".into(),
                    subject: "Test".into(),
                    text_body: "Hello".into(),
                    html_body: None,
                })
                .await
                .unwrap_err();
            assert!(!err.to_string().contains("supersecretpw"));
        }

        // Valid production SMTP URLs pass URL validation.
        assert!(validate_smtp_url("smtps://user:pw@smtp.example.com:465", false).is_ok());
        assert!(
            validate_smtp_url("smtp://user:pw@smtp.example.com:587?tls=required", false).is_ok()
        );
    }

    #[test]
    fn mail_transport_debug_redacts_credentials() {
        let resend = MailTransport::Resend {
            api_key: "re_live_secret".into(),
            endpoint: "https://api.resend.com/emails".into(),
        };
        let resend_dbg = format!("{resend:?}");
        assert!(!resend_dbg.contains("re_live_secret"));
        assert!(resend_dbg.contains("<redacted>"));
        assert!(resend_dbg.contains("https://api.resend.com/emails"));

        let smtp = MailTransport::Smtp {
            url: "smtps://user:hunter2@smtp.example.com".into(),
        };
        let smtp_dbg = format!("{smtp:?}");
        assert!(!smtp_dbg.contains("hunter2"));
        assert!(smtp_dbg.contains("<redacted>"));
    }

    #[tokio::test]
    async fn mailer_quotas_and_purge_enforce_spend_caps_and_retention() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let clock = Clock::fixed(chrono::Utc::now());
        let mailer = Mailer::new(db.clone(), "noreply@example.com")
            .with_clock(clock.clone())
            .with_quotas(Some(3), Some(5), Some(1));

        let make_email = |to: &str| Email {
            from: String::new(),
            to: to.into(),
            subject: "Alert".into(),
            text_body: "body".into(),
            html_body: None,
        };

        // Non-auth email in scope_a succeeds once, second is suppressed by per-scope daily cap.
        assert!(mailer
            .send_with_quota(make_email("a@example.com"), Some("scope_a"), false)
            .await
            .unwrap()
            .is_some());
        assert!(!mailer.check_quota(Some("scope_a"), false).await.unwrap());
        assert!(mailer
            .send_with_quota(make_email("a@example.com"), Some("scope_a"), false)
            .await
            .unwrap()
            .is_none());

        // Auth email in scope_a bypasses per-scope cap and succeeds.
        assert!(mailer.check_quota(Some("scope_a"), true).await.unwrap());
        assert!(mailer
            .send_with_quota(make_email("a@example.com"), Some("scope_a"), true)
            .await
            .unwrap()
            .is_some());

        // The per-scope count lives in `slabs_mail_outbox`, so a restarted Mailer still enforces it.
        let restarted = Mailer::new(db.clone(), "noreply@example.com")
            .with_clock(clock.clone())
            .with_quotas(None, None, Some(1));
        assert!(!restarted.check_quota(Some("scope_a"), false).await.unwrap());

        // Another scope consumes the 3rd hourly slot.
        assert!(mailer
            .send_with_quota(make_email("b@example.com"), Some("scope_b"), false)
            .await
            .unwrap()
            .is_some());

        // Global hourly cap (3) now suppresses send_with_quota and returns 429 on send().
        assert!(mailer
            .send_with_quota(make_email("c@example.com"), Some("scope_c"), true)
            .await
            .unwrap()
            .is_none());
        let err = mailer.send(make_email("c@example.com")).await.unwrap_err();
        assert_eq!(err.status_code(), axum::http::StatusCode::TOO_MANY_REQUESTS);

        // Advancing 31 days resets quotas and allows purge_older_than(30) to remove all 3 old rows.
        clock.advance(Duration::from_secs(31 * 86_400));
        assert!(mailer.check_quota(Some("scope_a"), false).await.unwrap());
        let purged = mailer.purge_older_than(30).await.unwrap();
        assert_eq!(purged, 3);
        assert!(mailer.list_sent(10).await.unwrap().is_empty());
    }
}
