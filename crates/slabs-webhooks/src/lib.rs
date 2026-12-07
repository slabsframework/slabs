//! Outbound and inbound webhook helpers: subscription management, transactional dispatch,
//! HMAC-SHA256 HTTP delivery with SSRF defenses, inbound signature and timestamp verification,
//! and expiring idempotency keys.
//!
//! # Owned tables
//!
//! This crate reads and writes tables created by `Db::init_system_tables`:
//!
//! - `slabs_webhooks`: webhook subscriptions per `scope_id`, storing `url`, `signing_secret`,
//!   `subscribed_actions_json`, `consecutive_failures`, and `disabled_at`. Indexed by
//!   `idx_slabs_webhooks_scope` on `(scope_id, active)`.
//! - `slabs_webhook_deliveries`: signed delivery attempts linked to `slabs_webhooks(id)` with
//!   `ON DELETE CASCADE`. Indexed by `idx_slabs_webhook_deliveries_webhook` on
//!   `(webhook_id, created_at DESC)`.
//! - `slabs_idempotency_keys`: `(scope, key)` replay guard with `expires_at` claimed atomically by
//!   [`Webhooks::claim_idempotency_in_tx`] and purged by [`Webhooks::purge_expired_idempotency_keys`].
//!
//! [`Webhooks::dispatch_in_tx`] also enqueues `"slabs.deliver_webhook"` jobs on the `"webhooks"`
//! queue in `slabs_jobs` with `max_attempts = 5`.
//!
//! # Agent invariants
//!
//! - Always call [`Webhooks::dispatch_in_tx`] inside an open domain transaction so delivery rows
//!   and `slabs_jobs` entries commit atomically with the triggering mutation.
//! - [`Webhooks::dispatch_in_tx`] wraps each payload in
//!   `{"action", "scope_id", "occurred_at", "data"}` and computes an HMAC-SHA256 signature with
//!   the webhook's `whsec_<hex>` secret.
//! - [`WebhookRecord::signing_secret`] is skipped during JSON serialization and redacted in `Debug`
//!   so returning `Json(webhook)` never leaks the signing secret.
//! - [`Webhooks::deliver_http`] sends `X-Slabs-Signature: sha256=<hex>`, `X-Slabs-Event`, and
//!   `X-Slabs-Delivery` headers with a 10-second timeout, no HTTP redirects, bounded response reads
//!   (2 KiB max), URL validation, and a custom DNS resolver that blocks all non-global IPv4/IPv6
//!   addresses (including IPv4-mapped IPv6) unless `allow_local` is `true`.
//! - Subscribing to `"*"` matches every action dispatched for that `scope_id`.
//! - [`Webhooks::deliver_http`] counts consecutive failed attempts per webhook and resets the count
//!   on any 2xx response. When the count reaches the limit set by
//!   [`Webhooks::with_disable_after_failures`] (default [`DEFAULT_DISABLE_AFTER_FAILURES`]), the
//!   webhook is set inactive and `disabled_at` is stamped. Call [`Webhooks::reactivate`] (or
//!   [`ScopedWebhooks::reactivate`]) after the receiver is fixed.
//!
//! # Example
//!
//! ```rust,no_run
//! use serde_json::json;
//! use slabs_db::Db;
//! use slabs_jobs::Jobs;
//! use slabs_webhooks::Webhooks;
//!
//! # async fn run() -> slabs_core::SlabResult<()> {
//! let db = Db::connect("sqlite::memory:").await?;
//! db.init_system_tables().await?;
//! let jobs = Jobs::new(db.clone());
//! let webhooks = Webhooks::new(db.clone(), jobs);
//!
//! let hook = webhooks
//!     .register(
//!         "org_1",
//!         "Billing listener",
//!         "https://hooks.example.com/slabs",
//!         &["invoice.paid".to_string()],
//!     )
//!     .await?;
//!
//! let mut tx = db.begin().await?;
//! let delivery_ids = webhooks
//!     .dispatch_in_tx(
//!         &mut tx,
//!         &hook.scope_id,
//!         "invoice.paid",
//!         &json!({ "amount": 2500 }),
//!     )
//!     .await?;
//! tx.commit().await?;
//!
//! for delivery_id in delivery_ids {
//!     webhooks.deliver_http(&delivery_id, false).await?;
//! }
//! # Ok(())
//! # }
//! ```

use chrono::{DateTime, Duration as ChronoDuration, SecondsFormat, Utc};
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;
use slabs_core::{id, redact::redact_text, Clock, SlabError, SlabResult};
use slabs_db::Db;
use slabs_jobs::Jobs;
use sqlx::{Sqlite, Transaction};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use url::{Host, Url};

type HmacSha256 = Hmac<Sha256>;

const MAX_RESPONSE_BODY_BYTES: usize = 2 * 1024;
const MAX_ERROR_SUMMARY_CHARS: usize = 256;
const DEFAULT_IDEMPOTENCY_TTL_DAYS: i64 = 7;

fn utc_timestamp(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Micros, true)
}

fn is_global_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _d] = ip.octets();
    !(ip.is_unspecified()
        || a == 0
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.is_documentation()
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 240)
}

fn is_global_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_global_v4(v4);
    }
    let segs = ip.segments();
    if ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || (segs[0] & 0xfe00) == 0xfc00
        || (segs[0] & 0xffc0) == 0xfe80
        || (segs[0] & 0xffc0) == 0xfec0
        || (segs[0] == 0x2001 && segs[1] == 0x0db8)
        || (segs[0] == 0x2001 && segs[1] == 0x0000) // Teredo
        || (segs[0] == 0x2001 && (segs[1] & 0xfff0) == 0x0010) // ORCHID
        || (segs[0] == 0x2001 && (segs[1] & 0xfff0) == 0x0020) // ORCHIDv2
        || segs[0] == 0x2002 // 6to4
        || (segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0)
        || (segs[0] == 0x2001 && segs[1] == 0x0002 && segs[2] == 0)
        || (segs[0] == 0x0064 && segs[1] == 0xff9b)
        || (segs[0] == 0
            && segs[1] == 0
            && segs[2] == 0
            && segs[3] == 0
            && segs[4] == 0xffff
            && segs[5] == 0)
    // IPv4-translated (::ffff:0:0/96)
    {
        return false;
    }
    if segs[0] == 0 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0 && segs[4] == 0 && segs[5] == 0
    {
        return false;
    }
    true
}

fn is_global_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_global_v4(v4),
        IpAddr::V6(v6) => is_global_v6(v6),
    }
}

fn is_blocked_hostname(domain: &str) -> bool {
    let lower = domain.trim_end_matches('.').to_ascii_lowercase();
    if lower.is_empty()
        || lower == "localhost"
        || lower == "local"
        || lower == "internal"
        || lower.strip_suffix(".localhost").is_some()
        || lower.strip_suffix(".local").is_some()
        || lower.strip_suffix(".internal").is_some()
    {
        return true;
    }
    if let Ok(ip) = lower.parse::<IpAddr>() {
        return !is_global_ip(ip);
    }
    false
}

/// DNS resolver that enforces SSRF protections by rejecting any non-global resolved IP address
/// (including IPv4-mapped IPv6 addresses) when `allow_local` is `false`.
#[derive(Debug, Clone, Copy)]
struct SafeDnsResolver {
    allow_local: bool,
}

impl reqwest::dns::Resolve for SafeDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        let allow_local = self.allow_local;
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
                .collect();

            if addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "no DNS records found for webhook host",
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }

            if !allow_local {
                for addr in &addrs {
                    if !is_global_ip(addr.ip()) {
                        return Err(Box::new(std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            format!("blocked webhook delivery to non-global IP {}", addr.ip()),
                        ))
                            as Box<dyn std::error::Error + Send + Sync>);
                    }
                }
            }

            let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

fn build_http_client(allow_local: bool) -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(Arc::new(SafeDnsResolver { allow_local }))
        .build()
        .expect("failed to build reqwest client")
}

/// Build an SSRF-hardened [`reqwest::Client`] for outbound application HTTP calls.
///
/// Uses a 10-second connect timeout, a 30-second overall request timeout, disables automatic
/// redirects (which could otherwise bounce to private IPs), and resolves DNS through Slabs'
/// global-IP-only resolver blocking loopback, RFC 1918, link-local, CGNAT, ULA, and IPv4-mapped
/// private addresses.
#[must_use]
pub fn build_ssrf_safe_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(Arc::new(SafeDnsResolver { allow_local: false }))
        .build()
        .expect("failed to build SSRF-safe reqwest client")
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

fn sanitize_error_summary(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_ERROR_SUMMARY_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Default number of consecutive failed delivery attempts after which [`Webhooks::deliver_http`]
/// disables a webhook. Every delivery job makes up to 5 attempts, so 50 attempts is roughly
/// 10 events in a row that never reached the receiver.
pub const DEFAULT_DISABLE_AFTER_FAILURES: u32 = 50;

/// Persisted webhook subscription row in the `slabs_webhooks` table.
///
/// `signing_secret` is omitted during JSON serialization and redacted in `Debug` output so
/// returning `Json(webhook)` never leaks the secret.
#[derive(Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct WebhookRecord {
    /// Unique webhook identifier (`whk_<ulid>`).
    pub id: String,
    /// Owning resource or tenant scope identifier.
    pub scope_id: String,
    /// Human-readable label for the webhook.
    pub name: String,
    /// Destination HTTP or HTTPS callback URL.
    pub url: String,
    /// Random `whsec_<hex>` secret used to compute HMAC-SHA256 signatures.
    #[serde(default, skip_serializing)]
    pub signing_secret: String,
    /// JSON array of subscribed action names (or `["*"]` for all actions).
    pub subscribed_actions_json: String,
    /// Whether this webhook receives deliveries.
    pub active: bool,
    /// RFC 3339 UTC creation timestamp.
    pub created_at: String,
    /// Failed delivery attempts since the last 2xx response.
    #[sqlx(default)]
    #[serde(default)]
    pub consecutive_failures: i64,
    /// RFC 3339 UTC timestamp when [`Webhooks::deliver_http`] disabled this webhook after too many
    /// consecutive failures, or `None` if it was never auto-disabled (or has been reactivated).
    #[sqlx(default)]
    #[serde(default)]
    pub disabled_at: Option<String>,
}

impl fmt::Debug for WebhookRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebhookRecord")
            .field("id", &self.id)
            .field("scope_id", &self.scope_id)
            .field("name", &self.name)
            .field("url", &self.url)
            .field("signing_secret", &"[REDACTED]")
            .field("subscribed_actions_json", &self.subscribed_actions_json)
            .field("active", &self.active)
            .field("created_at", &self.created_at)
            .field("consecutive_failures", &self.consecutive_failures)
            .field("disabled_at", &self.disabled_at)
            .finish()
    }
}

/// Persisted outbound webhook delivery attempt in the `slabs_webhook_deliveries` table.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct WebhookDelivery {
    /// Unique delivery identifier (`whd_<ulid>`).
    pub id: String,
    /// Identifier of the target [`WebhookRecord`].
    pub webhook_id: String,
    /// Event action name that triggered the delivery.
    pub action: String,
    /// JSON-serialized event envelope sent as the HTTP request body.
    pub payload_json: String,
    /// Precomputed `sha256=<hex>` signature for `X-Slabs-Signature`.
    pub signature: String,
    /// Current delivery state (`pending`, `delivered`, or `failed`).
    pub status: String,
    /// HTTP status code returned by the receiver, if a response arrived.
    pub response_status: Option<i64>,
    /// Error description from the most recent failed attempt.
    pub last_error: Option<String>,
    /// RFC 3339 UTC timestamp when the delivery entered the queue.
    pub created_at: String,
    /// RFC 3339 UTC timestamp when the delivery succeeded.
    pub delivered_at: Option<String>,
}

/// Options governing [`Webhooks::register_with_options`] and [`ScopedWebhooks::register_with_options`].
#[derive(Debug, Clone, Default)]
pub struct RegisterWebhookOptions {
    /// Optional maximum number of webhooks allowed in a single `scope_id`.
    /// Checked atomically inside a `BEGIN IMMEDIATE` transaction before inserting.
    pub max_per_scope: Option<i64>,
    /// Optional explicit allowlist of subscribable action names.
    /// When set, any action not in this list (including `"*"`) is rejected with HTTP 422.
    pub allowed_actions: Option<Vec<String>>,
}

impl RegisterWebhookOptions {
    /// Create default options with no per-scope cap and no action allowlist.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Enforce an atomic per-scope webhook count cap (`max_per_scope`).
    #[must_use]
    pub const fn max_per_scope(mut self, limit: i64) -> Self {
        self.max_per_scope = Some(limit);
        self
    }

    /// Restrict `subscribed_actions` to an explicit allowlist of action names.
    #[must_use]
    pub fn allowed_actions<I, S>(mut self, actions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.allowed_actions = Some(actions.into_iter().map(Into::into).collect());
        self
    }
}

/// Manager for webhook subscriptions, transactional outbox dispatch, and signed HTTP delivery.
///
/// Records HMAC-SHA256-signed deliveries inside SQLite transactions and posts them with
/// `X-Slabs-Signature`, `X-Slabs-Event`, and `X-Slabs-Delivery` headers using an SSRF-hardened
/// HTTP client.
#[derive(Debug, Clone)]
pub struct Webhooks {
    db: Db,
    clock: Clock,
    jobs: Jobs,
    allow_local: bool,
    disable_after_failures: u32,
    http: Arc<OnceLock<reqwest::Client>>,
    http_local: Arc<OnceLock<reqwest::Client>>,
}

impl Webhooks {
    /// Create a webhook manager backed by `db` and `jobs` with strict SSRF protection (`allow_local = false`),
    /// lazily initialized HTTP clients, no HTTP redirects, a 10-second HTTP timeout, and automatic
    /// disabling after [`DEFAULT_DISABLE_AFTER_FAILURES`] consecutive failed attempts.
    #[must_use]
    pub fn new(db: Db, jobs: Jobs) -> Self {
        Self {
            db,
            clock: Clock::system(),
            jobs,
            allow_local: false,
            disable_after_failures: DEFAULT_DISABLE_AFTER_FAILURES,
            http: Arc::new(OnceLock::new()),
            http_local: Arc::new(OnceLock::new()),
        }
    }

    /// Attach an injectable [`Clock`] for deterministic timestamps and idempotency expiry in tests.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    fn http_client(&self, allow_local: bool) -> &reqwest::Client {
        if allow_local {
            self.http_local.get_or_init(|| build_http_client(true))
        } else {
            self.http.get_or_init(|| build_http_client(false))
        }
    }

    /// Configure whether local/private/HTTP webhook URLs are permitted (for local development and tests only).
    #[must_use]
    pub fn with_allow_local(mut self, allow_local: bool) -> Self {
        self.allow_local = allow_local;
        self
    }

    /// Disable a webhook after `limit` consecutive failed delivery attempts (`0` never disables).
    ///
    /// A failed attempt is a transport error, a non-2xx response, or a URL refused by the SSRF
    /// policy. Any 2xx response resets the count to zero.
    #[must_use]
    pub const fn with_disable_after_failures(mut self, limit: u32) -> Self {
        self.disable_after_failures = limit;
        self
    }

    /// Validate a webhook URL using this manager's `allow_local` setting.
    pub fn validate_url(&self, raw_url: &str) -> SlabResult<String> {
        Self::validate_url_with_policy(raw_url, self.allow_local)
    }

    /// Validate and canonicalize a webhook URL under an explicit `allow_local` policy.
    ///
    /// Parses with [`url::Url::parse`], rejects embedded credentials (`user:pass@`), requires
    /// `https://` unless `allow_local` is `true` (in which case `http://` is also permitted), and
    /// rejects non-global IP literals and `localhost` / `*.local` / `*.internal` hostnames when
    /// `allow_local` is `false`.
    pub fn validate_url_with_policy(raw_url: &str, allow_local: bool) -> SlabResult<String> {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
            return Err(SlabError::validation("url", "must be a valid URL"));
        }

        let parsed =
            Url::parse(trimmed).map_err(|_| SlabError::validation("url", "must be a valid URL"))?;

        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(SlabError::validation(
                "url",
                "must not contain embedded credentials",
            ));
        }

        match parsed.scheme() {
            "https" => {}
            "http" if allow_local => {}
            "http" => {
                return Err(SlabError::validation("url", "must use https://"));
            }
            _ => {
                return Err(SlabError::validation(
                    "url",
                    "must start with http:// or https://",
                ));
            }
        }

        let Some(host) = parsed.host() else {
            return Err(SlabError::validation("url", "must include a valid host"));
        };

        if !allow_local {
            match host {
                Host::Ipv4(v4) => {
                    if !is_global_v4(v4) {
                        return Err(SlabError::validation(
                            "url",
                            "target IP address is not globally routable",
                        ));
                    }
                }
                Host::Ipv6(v6) => {
                    if !is_global_v6(v6) {
                        return Err(SlabError::validation(
                            "url",
                            "target IP address is not globally routable",
                        ));
                    }
                }
                Host::Domain(domain) => {
                    if is_blocked_hostname(domain) {
                        return Err(SlabError::validation("url", "target host is not allowed"));
                    }
                }
            }
        }

        Ok(parsed.to_string())
    }

    /// Return `true` when `url` targets a non-global IP literal (including loopback, private,
    /// link-local, CGNAT, ULA, or IPv4-mapped IPv6) or a `localhost` / `.local` / `.internal` host,
    /// or fails URL parsing.
    #[must_use]
    pub fn is_loopback_url(url: &str) -> bool {
        let Ok(parsed) = Url::parse(url.trim()) else {
            return true;
        };
        match parsed.host() {
            Some(Host::Ipv4(v4)) => !is_global_v4(v4),
            Some(Host::Ipv6(v6)) => !is_global_v6(v6),
            Some(Host::Domain(domain)) => is_blocked_hostname(domain),
            None => true,
        }
    }

    /// Compute the `sha256=<hex>` HMAC-SHA256 header value for `body` using `secret`.
    #[must_use]
    pub fn sign_payload(secret: &str, body: &str) -> String {
        let mut mac =
            HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts keys of any size");
        mac.update(body.as_bytes());
        format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
    }

    /// Verify an inbound webhook HMAC-SHA256 signature header in constant time.
    ///
    /// Returns `false` immediately if `secret` is empty, the prefix does not match, the hex is
    /// invalid, or the signature does not match.
    #[must_use]
    pub fn verify_incoming_hmac_sha256(
        secret: &str,
        body: &[u8],
        signature_header: &str,
        prefix: &str,
    ) -> bool {
        if secret.is_empty() {
            return false;
        }
        let Some(hex_digest) = signature_header.strip_prefix(prefix) else {
            return false;
        };
        let Ok(expected) = hex::decode(hex_digest) else {
            return false;
        };
        let mut mac =
            HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts keys of any size");
        mac.update(body);
        mac.verify_slice(&expected).is_ok()
    }

    /// Return `true` when `unix_ts` (seconds since Unix epoch) is within `max_skew_secs` of now.
    ///
    /// Negative `max_skew_secs` values are clamped to `0`.
    #[must_use]
    pub fn verify_timestamp_window(unix_ts: i64, max_skew_secs: i64) -> bool {
        Utc::now().timestamp().abs_diff(unix_ts) <= max_skew_secs.max(0).unsigned_abs()
    }

    /// Verify an inbound timestamp-bound HMAC-SHA256 webhook signature in constant time.
    ///
    /// First enforces [`Webhooks::verify_timestamp_window`] so replayed payloads outside
    /// `max_skew_seconds` are rejected, then signs `{timestamp_unix}.` concatenated with `body`
    /// and verifies against `provided_signature` using [`Webhooks::verify_incoming_hmac_sha256`].
    #[must_use]
    pub fn verify_signed_timestamped_webhook(
        secret: &str,
        timestamp_unix: i64,
        max_skew_seconds: i64,
        body: &[u8],
        provided_signature: &str,
        prefix: &str,
    ) -> bool {
        if !Self::verify_timestamp_window(timestamp_unix, max_skew_seconds) {
            return false;
        }
        let mut signed = format!("{timestamp_unix}.").into_bytes();
        signed.extend_from_slice(body);
        Self::verify_incoming_hmac_sha256(secret, &signed, provided_signature, prefix)
    }

    /// Claim an idempotency `(scope, key)` pair inside an open `SQLite` transaction with a 7-day
    /// expiration timestamp (`expires_at`).
    ///
    /// Returns `Ok(true)` when first claimed or `Ok(false)` on a duplicate replay.
    pub async fn claim_idempotency_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        scope: &str,
        key: &str,
    ) -> SlabResult<bool> {
        let now = self.clock.now();
        let now_str = utc_timestamp(now);
        let expires_at = utc_timestamp(now + ChronoDuration::days(DEFAULT_IDEMPOTENCY_TTL_DAYS));
        // Evict an expired key with the same (scope, key) so re-claims do not wait for housekeeping.
        sqlx::query(
            "DELETE FROM slabs_idempotency_keys
             WHERE scope = ? AND key = ? AND expires_at IS NOT NULL AND expires_at <= ?",
        )
        .bind(scope)
        .bind(key)
        .bind(&now_str)
        .execute(&mut **tx)
        .await?;
        let res = sqlx::query(
            "INSERT OR IGNORE INTO slabs_idempotency_keys (scope, key, expires_at, created_at)
             VALUES (?, ?, ?, ?)",
        )
        .bind(scope)
        .bind(key)
        .bind(&expires_at)
        .bind(&now_str)
        .execute(&mut **tx)
        .await?;
        Ok(res.rows_affected() == 1)
    }

    /// Delete all expired rows from `slabs_idempotency_keys` and return the number of rows removed.
    pub async fn purge_expired_idempotency_keys(&self) -> SlabResult<u64> {
        let now_str = utc_timestamp(self.clock.now());
        let res = sqlx::query(
            "DELETE FROM slabs_idempotency_keys WHERE expires_at IS NOT NULL AND expires_at <= ?",
        )
        .bind(&now_str)
        .execute(self.db.pool())
        .await?;
        Ok(res.rows_affected())
    }

    /// Insert an active webhook subscription into `slabs_webhooks` with a random `whsec_<hex>` secret.
    pub async fn register(
        &self,
        scope_id: &str,
        name: &str,
        url: &str,
        subscribed_actions: &[String],
    ) -> SlabResult<WebhookRecord> {
        self.register_with_options(
            scope_id,
            name,
            url,
            subscribed_actions,
            &RegisterWebhookOptions::default(),
        )
        .await
    }

    /// Insert an active webhook subscription into `slabs_webhooks` with optional atomic per-scope
    /// quota enforcement (`options.max_per_scope`) and action allowlist validation
    /// (`options.allowed_actions`).
    ///
    /// Trims and deduplicates `subscribed_actions`, rejects invalid URLs with HTTP 422, rejects
    /// disallowed actions with HTTP 422, and returns HTTP 409 (`SlabError::Conflict`) when
    /// `options.max_per_scope` is already reached for `scope_id`.
    pub async fn register_with_options(
        &self,
        scope_id: &str,
        name: &str,
        url: &str,
        subscribed_actions: &[String],
        options: &RegisterWebhookOptions,
    ) -> SlabResult<WebhookRecord> {
        let name = name.trim();
        if name.is_empty() {
            return Err(SlabError::validation(
                "name",
                "webhook name cannot be empty",
            ));
        }
        if name.chars().count() > 80 {
            return Err(SlabError::validation(
                "name",
                "webhook name must be at most 80 characters",
            ));
        }
        let url = self.validate_url(url)?;

        let mut cleaned_actions = Vec::with_capacity(subscribed_actions.len());
        for raw in subscribed_actions {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(allowed) = &options.allowed_actions {
                if !allowed.iter().any(|a| a == trimmed) {
                    return Err(SlabError::validation(
                        "subscribed_actions",
                        format!("unsupported webhook action `{trimmed}`"),
                    ));
                }
            }
            if !cleaned_actions
                .iter()
                .any(|existing: &String| existing == trimmed)
            {
                cleaned_actions.push(trimmed.to_owned());
            }
        }
        if cleaned_actions.is_empty() {
            return Err(SlabError::validation(
                "subscribed_actions",
                "must subscribe to at least one action",
            ));
        }

        let webhook_id = id::new("whk");
        let mut secret_bytes = [0u8; 24];
        OsRng.fill_bytes(&mut secret_bytes);
        let signing_secret = format!("whsec_{}", hex::encode(secret_bytes));
        let actions_json = serde_json::to_string(&cleaned_actions)
            .map_err(|e| SlabError::internal(format!("serialize actions: {e}")))?;
        let created_at = utc_timestamp(self.clock.now());

        if let Some(max_hooks) = options.max_per_scope {
            let mut tx = self.db.begin().await?;
            let (existing_count,): (i64,) =
                sqlx::query_as("SELECT COUNT(*) FROM slabs_webhooks WHERE scope_id = ?")
                    .bind(scope_id)
                    .fetch_one(&mut *tx)
                    .await?;
            if existing_count >= max_hooks {
                return Err(SlabError::conflict(format!(
                    "maximum of {max_hooks} webhooks per scope reached"
                )));
            }
            sqlx::query(
                "INSERT INTO slabs_webhooks
                    (id, scope_id, name, url, signing_secret, subscribed_actions_json, active, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, 1, ?)",
            )
            .bind(&webhook_id)
            .bind(scope_id)
            .bind(name)
            .bind(&url)
            .bind(&signing_secret)
            .bind(&actions_json)
            .bind(&created_at)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
        } else {
            sqlx::query(
                "INSERT INTO slabs_webhooks
                    (id, scope_id, name, url, signing_secret, subscribed_actions_json, active, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, 1, ?)",
            )
            .bind(&webhook_id)
            .bind(scope_id)
            .bind(name)
            .bind(&url)
            .bind(&signing_secret)
            .bind(&actions_json)
            .bind(&created_at)
            .execute(self.db.pool())
            .await?;
        }

        Ok(WebhookRecord {
            id: webhook_id,
            scope_id: scope_id.to_string(),
            name: name.to_string(),
            url,
            signing_secret,
            subscribed_actions_json: actions_json,
            active: true,
            created_at,
            consecutive_failures: 0,
            disabled_at: None,
        })
    }

    /// Record signed deliveries in `slabs_webhook_deliveries` and enqueue delivery jobs in `tx`.
    ///
    /// Matches active subscriptions in `scope_id` whose `subscribed_actions_json` contains
    /// `action` or `"*"`. Enqueues one `"slabs.deliver_webhook"` job per matching subscription
    /// and returns the created `whd_<ulid>` delivery IDs.
    pub async fn dispatch_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        scope_id: &str,
        action: &str,
        payload: &Value,
    ) -> SlabResult<Vec<String>> {
        let hooks: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT id, signing_secret, subscribed_actions_json
             FROM slabs_webhooks
             WHERE scope_id = ? AND active = 1",
        )
        .bind(scope_id)
        .fetch_all(&mut **tx)
        .await?;

        let now_str = utc_timestamp(self.clock.now());
        let envelope = json!({
            "action": action,
            "scope_id": scope_id,
            "occurred_at": now_str,
            "data": payload,
        });
        let payload_json = envelope.to_string();
        let mut delivery_ids = Vec::new();

        for (webhook_id, secret, actions_json) in hooks {
            let actions: Vec<String> = serde_json::from_str(&actions_json).unwrap_or_default();
            if !actions.iter().any(|a| a == action || a == "*") {
                continue;
            }

            let delivery_id = id::new("whd");
            let signature = Self::sign_payload(&secret, &payload_json);

            sqlx::query(
                "INSERT INTO slabs_webhook_deliveries
                    (id, webhook_id, action, payload_json, signature, status, created_at)
                 VALUES (?, ?, ?, ?, ?, 'pending', ?)",
            )
            .bind(&delivery_id)
            .bind(&webhook_id)
            .bind(action)
            .bind(&payload_json)
            .bind(&signature)
            .bind(&now_str)
            .execute(&mut **tx)
            .await?;

            self.jobs
                .enqueue_with_options_in_tx(
                    tx,
                    "slabs.deliver_webhook",
                    "webhooks",
                    json!({ "delivery_id": delivery_id }),
                    5,
                    0,
                )
                .await?;

            delivery_ids.push(delivery_id);
        }

        Ok(delivery_ids)
    }

    /// Send a signed HTTP POST request for `delivery_id` and update its row in `slabs_webhook_deliveries`.
    ///
    /// Enforces URL and DNS SSRF checks (blocking HTTP redirects and all non-global IPs unless
    /// `allow_local` is `true`), caps response reading to 2 KiB, and marks the delivery `delivered`
    /// on 2xx responses or `failed` on transport or non-2xx errors.
    ///
    /// Each failed attempt (other than one against an already inactive webhook) increments the
    /// webhook's `consecutive_failures`; reaching the [`Webhooks::with_disable_after_failures`]
    /// limit sets the webhook inactive. A 2xx response resets the count. Attempts against an
    /// inactive webhook return [`SlabError::Forbidden`] without contacting the receiver.
    pub async fn deliver_http(&self, delivery_id: &str, allow_local: bool) -> SlabResult<i64> {
        #[derive(sqlx::FromRow)]
        struct DeliveryAttemptRow {
            webhook_id: String,
            url: String,
            active: bool,
            consecutive_failures: i64,
            action: String,
            payload_json: String,
            signature: String,
            status: String,
            response_status: Option<i64>,
        }

        let row: Option<DeliveryAttemptRow> = sqlx::query_as(
            "SELECT w.id AS webhook_id, w.url, w.active, w.consecutive_failures, d.action, d.payload_json,
                    d.signature, d.status, d.response_status
             FROM slabs_webhook_deliveries d
             JOIN slabs_webhooks w ON w.id = d.webhook_id
             WHERE d.id = ?",
        )
        .bind(delivery_id)
        .fetch_optional(self.db.reader())
        .await?;

        let Some(DeliveryAttemptRow {
            webhook_id,
            url,
            active,
            consecutive_failures,
            action,
            payload_json,
            signature,
            status,
            response_status: prev_status,
        }) = row
        else {
            return Err(SlabError::not_found(format!(
                "webhook delivery `{delivery_id}` not found"
            )));
        };

        if status == "delivered" {
            return Ok(prev_status.unwrap_or(200));
        }
        if !active {
            let msg = "webhook subscription is inactive";
            self.mark_failed(delivery_id, None, msg).await?;
            return Err(SlabError::forbidden(msg));
        }

        if let Err(validation_err) = Self::validate_url_with_policy(&url, allow_local) {
            let msg = format!("refusing webhook delivery: {validation_err}");
            self.mark_failed(delivery_id, None, &msg).await?;
            self.record_delivery_failure(&webhook_id).await?;
            return Err(SlabError::forbidden(msg));
        }

        let client = self.http_client(allow_local);

        let resp = match client
            .post(&url)
            .header("content-type", "application/json")
            .header("x-slabs-event", &action)
            .header("x-slabs-delivery", delivery_id)
            .header("x-slabs-signature", &signature)
            .body(payload_json)
            .send()
            .await
        {
            Ok(r) => r,
            Err(err) => {
                let msg = format!("http request failed: {err}");
                self.mark_failed(delivery_id, None, &msg).await?;
                self.record_delivery_failure(&webhook_id).await?;
                return Err(SlabError::internal(msg));
            }
        };

        let status = resp.status();
        let status_code = i64::from(status.as_u16());
        if status.is_success() {
            self.mark_delivered(delivery_id, status_code).await?;
            if consecutive_failures != 0 {
                sqlx::query("UPDATE slabs_webhooks SET consecutive_failures = 0 WHERE id = ?")
                    .bind(&webhook_id)
                    .execute(self.db.pool())
                    .await?;
            }
            Ok(status_code)
        } else {
            let raw_body = read_body_capped(resp, MAX_RESPONSE_BODY_BYTES).await;
            let summary = sanitize_error_summary(&raw_body);
            let msg = if summary.is_empty() {
                format!("HTTP {status_code}")
            } else {
                format!("HTTP {status_code}: {summary}")
            };
            self.mark_failed(delivery_id, Some(status_code), &msg)
                .await?;
            self.record_delivery_failure(&webhook_id).await?;
            Err(SlabError::internal(msg))
        }
    }

    /// Increment `consecutive_failures` for `webhook_id` and disable the webhook in the same
    /// statement once the count reaches `disable_after_failures`.
    async fn record_delivery_failure(&self, webhook_id: &str) -> SlabResult<()> {
        let limit = i64::from(self.disable_after_failures);
        let now_str = utc_timestamp(self.clock.now());
        let row: Option<(i64, bool, Option<String>)> = sqlx::query_as(
            "UPDATE slabs_webhooks
             SET consecutive_failures = consecutive_failures + 1,
                 active = CASE WHEN ? > 0 AND consecutive_failures + 1 >= ? THEN 0 ELSE active END,
                 disabled_at = CASE
                     WHEN ? > 0 AND consecutive_failures + 1 >= ? AND active = 1 THEN ?
                     ELSE disabled_at
                 END
             WHERE id = ?
             RETURNING consecutive_failures, active, disabled_at",
        )
        .bind(limit)
        .bind(limit)
        .bind(limit)
        .bind(limit)
        .bind(&now_str)
        .bind(webhook_id)
        .fetch_optional(self.db.pool())
        .await?;
        if let Some((failures, false, Some(disabled_at))) = row {
            if disabled_at == now_str {
                tracing::warn!(
                    webhook_id,
                    consecutive_failures = failures,
                    "disabled webhook after consecutive failed delivery attempts"
                );
            }
        }
        Ok(())
    }

    /// Set a webhook in `scope_id` active again and clear its failure count and `disabled_at`.
    ///
    /// Use this after a webhook was disabled by [`Webhooks::deliver_http`] and the receiver has
    /// been fixed. Returns `Ok(false)` if no webhook with `webhook_id` exists in `scope_id`.
    /// Deliveries recorded while the webhook was inactive are not replayed.
    pub async fn reactivate(&self, scope_id: &str, webhook_id: &str) -> SlabResult<bool> {
        let res = sqlx::query(
            "UPDATE slabs_webhooks
             SET active = 1, consecutive_failures = 0, disabled_at = NULL
             WHERE id = ? AND scope_id = ?",
        )
        .bind(webhook_id)
        .bind(scope_id)
        .execute(self.db.pool())
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Return up to `limit` (clamped to `1..=500`) deliveries for `webhook_id` on the read pool,
    /// ordered from newest to oldest `created_at`.
    pub async fn list_deliveries(
        &self,
        webhook_id: &str,
        limit: i64,
    ) -> SlabResult<Vec<WebhookDelivery>> {
        let clamped_limit = limit.clamp(1, 500);
        let rows: Vec<WebhookDelivery> = sqlx::query_as(
            "SELECT id, webhook_id, action, payload_json, signature, status, response_status, last_error, created_at, delivered_at
             FROM slabs_webhook_deliveries
             WHERE webhook_id = ?
             ORDER BY created_at DESC
             LIMIT ?",
        )
        .bind(webhook_id)
        .bind(clamped_limit)
        .fetch_all(self.db.reader())
        .await?;
        Ok(rows)
    }

    /// Return up to `limit` (clamped to `1..=500`) deliveries for `webhook_id` scoped to `scope_id`.
    ///
    /// Verifies that `webhook_id` belongs to `scope_id` in `slabs_webhooks` and returns
    /// [`SlabError::NotFound`] (`"webhook not found"`) if it does not exist or belongs to another
    /// scope, preventing cross-tenant delivery IDOR.
    pub async fn list_deliveries_for_scope(
        &self,
        scope_id: &str,
        webhook_id: &str,
        limit: i64,
    ) -> SlabResult<Vec<WebhookDelivery>> {
        let owned: Option<(i64,)> =
            sqlx::query_as("SELECT 1 FROM slabs_webhooks WHERE id = ? AND scope_id = ?")
                .bind(webhook_id)
                .bind(scope_id)
                .fetch_optional(self.db.reader())
                .await?;

        if owned.is_none() {
            return Err(SlabError::not_found("webhook not found"));
        }

        let clamped_limit = limit.clamp(1, 500);
        let rows: Vec<WebhookDelivery> = sqlx::query_as(
            "SELECT d.id, d.webhook_id, d.action, d.payload_json, d.signature, d.status,
                    d.response_status, d.last_error, d.created_at, d.delivered_at
             FROM slabs_webhook_deliveries d
             JOIN slabs_webhooks w ON w.id = d.webhook_id
             WHERE d.webhook_id = ? AND w.scope_id = ?
             ORDER BY d.created_at DESC
             LIMIT ?",
        )
        .bind(webhook_id)
        .bind(scope_id)
        .bind(clamped_limit)
        .fetch_all(self.db.reader())
        .await?;
        Ok(rows)
    }

    /// Return a scoped handle bound to `scope_id` for registering, dispatching, listing,
    /// claiming idempotency keys, and cleaning up webhooks within a single scope.
    #[must_use]
    pub fn scoped(&self, scope_id: impl Into<String>) -> ScopedWebhooks {
        ScopedWebhooks {
            webhooks: self.clone(),
            scope_id: scope_id.into(),
        }
    }

    /// List webhooks belonging to `scope_id` ordered newest first.
    pub async fn list_for_scope(&self, scope_id: &str) -> SlabResult<Vec<WebhookRecord>> {
        let rows: Vec<WebhookRecord> = sqlx::query_as(
            "SELECT id, scope_id, name, url, signing_secret, subscribed_actions_json, active, created_at,
                    consecutive_failures, disabled_at
             FROM slabs_webhooks
             WHERE scope_id = ?
             ORDER BY created_at DESC",
        )
        .bind(scope_id)
        .fetch_all(self.db.reader())
        .await?;
        Ok(rows)
    }

    /// Delete a single webhook (and cascaded deliveries) belonging to `scope_id`.
    ///
    /// Returns `Ok(true)` if a matching webhook was deleted or `Ok(false)` if not found in `scope_id`.
    pub async fn delete(&self, scope_id: &str, webhook_id: &str) -> SlabResult<bool> {
        let res = sqlx::query("DELETE FROM slabs_webhooks WHERE id = ? AND scope_id = ?")
            .bind(webhook_id)
            .bind(scope_id)
            .execute(self.db.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Delete a single webhook (and cascaded deliveries) belonging to `scope_id` inside an open
    /// transaction.
    ///
    /// Returns `Ok(true)` if a matching webhook was deleted or `Ok(false)` if not found in `scope_id`.
    pub async fn delete_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        scope_id: &str,
        webhook_id: &str,
    ) -> SlabResult<bool> {
        let res = sqlx::query("DELETE FROM slabs_webhooks WHERE id = ? AND scope_id = ?")
            .bind(webhook_id)
            .bind(scope_id)
            .execute(&mut **tx)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Delete every webhook (and cascaded deliveries) belonging to `scope_id` inside an open
    /// transaction and return the number of deleted webhook rows.
    pub async fn delete_for_scope_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        scope_id: &str,
    ) -> SlabResult<u64> {
        let res = sqlx::query("DELETE FROM slabs_webhooks WHERE scope_id = ?")
            .bind(scope_id)
            .execute(&mut **tx)
            .await?;
        Ok(res.rows_affected())
    }

    /// Delete `slabs_webhook_deliveries` rows older than `retention_days` days using `self.clock`.
    ///
    /// Passing `0` disables pruning and returns `Ok(0)`.
    pub async fn purge_deliveries_older_than(&self, retention_days: u64) -> SlabResult<u64> {
        if retention_days == 0 {
            return Ok(0);
        }
        let days = i64::try_from(retention_days)
            .map_err(|_| SlabError::bad_request("webhook delivery retention_days overflow"))?;
        let cutoff = self
            .clock
            .now()
            .checked_sub_signed(ChronoDuration::days(days))
            .ok_or_else(|| SlabError::bad_request("webhook delivery retention_days overflow"))?;
        let cutoff_str = utc_timestamp(cutoff);
        let res = sqlx::query("DELETE FROM slabs_webhook_deliveries WHERE created_at < ?")
            .bind(&cutoff_str)
            .execute(self.db.pool())
            .await?;
        Ok(res.rows_affected())
    }

    /// Mark `delivery_id` as `delivered` with `response_status` and clear `last_error`.
    pub async fn mark_delivered(&self, delivery_id: &str, response_status: i64) -> SlabResult<()> {
        let now_str = utc_timestamp(self.clock.now());
        sqlx::query(
            "UPDATE slabs_webhook_deliveries
             SET status = 'delivered', response_status = ?, last_error = NULL, delivered_at = ?
             WHERE id = ?",
        )
        .bind(response_status)
        .bind(&now_str)
        .bind(delivery_id)
        .execute(self.db.pool())
        .await?;
        Ok(())
    }

    /// Mark `delivery_id` as `failed` with an optional HTTP status code and redacted error message.
    pub async fn mark_failed(
        &self,
        delivery_id: &str,
        response_status: Option<i64>,
        error: &str,
    ) -> SlabResult<()> {
        let redacted = sanitize_error_summary(&redact_text(error));
        sqlx::query(
            "UPDATE slabs_webhook_deliveries
             SET status = 'failed', response_status = ?, last_error = ?
             WHERE id = ?",
        )
        .bind(response_status)
        .bind(&redacted)
        .bind(delivery_id)
        .execute(self.db.pool())
        .await?;
        Ok(())
    }
}

/// Scope-bound view over [`Webhooks`] created by [`Webhooks::scoped`].
///
/// Automatically binds `scope_id` on webhook registration, transactional dispatch, delivery
/// inspection, idempotency claims, and bulk deletion.
#[derive(Debug, Clone)]
pub struct ScopedWebhooks {
    webhooks: Webhooks,
    scope_id: String,
}

impl ScopedWebhooks {
    /// Return the `scope_id` bound to this handle.
    #[must_use]
    pub fn scope_id(&self) -> &str {
        &self.scope_id
    }

    /// Register a new active webhook subscription within this scope.
    pub async fn register(
        &self,
        name: &str,
        url: &str,
        actions: &[String],
    ) -> SlabResult<WebhookRecord> {
        self.webhooks
            .register(&self.scope_id, name, url, actions)
            .await
    }

    /// Register a new active webhook subscription within this scope with quota and action-allowlist
    /// options.
    pub async fn register_with_options(
        &self,
        name: &str,
        url: &str,
        actions: &[String],
        options: &RegisterWebhookOptions,
    ) -> SlabResult<WebhookRecord> {
        self.webhooks
            .register_with_options(&self.scope_id, name, url, actions, options)
            .await
    }

    /// Delete a single webhook in this scope by ID.
    pub async fn delete(&self, webhook_id: &str) -> SlabResult<bool> {
        self.webhooks.delete(&self.scope_id, webhook_id).await
    }

    /// Delete a single webhook in this scope by ID inside an open transaction.
    pub async fn delete_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        webhook_id: &str,
    ) -> SlabResult<bool> {
        self.webhooks
            .delete_in_tx(tx, &self.scope_id, webhook_id)
            .await
    }

    /// Set a webhook in this scope active again and clear its failure count and `disabled_at`.
    pub async fn reactivate(&self, webhook_id: &str) -> SlabResult<bool> {
        self.webhooks.reactivate(&self.scope_id, webhook_id).await
    }

    /// List all webhook subscriptions within this scope, ordered newest first.
    pub async fn list(&self) -> SlabResult<Vec<WebhookRecord>> {
        self.webhooks.list_for_scope(&self.scope_id).await
    }

    /// Record deliveries and enqueue delivery jobs inside `tx` for active webhooks in this scope.
    pub async fn dispatch_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        action: &str,
        data: &Value,
    ) -> SlabResult<Vec<String>> {
        self.webhooks
            .dispatch_in_tx(tx, &self.scope_id, action, data)
            .await
    }

    /// Return up to `limit` deliveries for `webhook_id`, verifying it belongs to this scope.
    pub async fn list_deliveries(
        &self,
        webhook_id: &str,
        limit: i64,
    ) -> SlabResult<Vec<WebhookDelivery>> {
        self.webhooks
            .list_deliveries_for_scope(&self.scope_id, webhook_id, limit)
            .await
    }

    /// Atomically claim an expiring idempotency key namespaced under this scope inside `tx`.
    pub async fn claim_idempotency_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        key: &str,
    ) -> SlabResult<bool> {
        self.webhooks
            .claim_idempotency_in_tx(tx, &self.scope_id, key)
            .await
    }

    /// Delete every webhook (and cascaded deliveries) in this scope inside `tx`.
    pub async fn delete_all_in_tx(&self, tx: &mut Transaction<'_, Sqlite>) -> SlabResult<u64> {
        self.webhooks
            .delete_for_scope_in_tx(tx, &self.scope_id)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::State, http::HeaderMap, routing::post, Router};
    use std::sync::{Arc, Mutex};

    type ReceivedWebhook = Arc<Mutex<Option<(String, String, String)>>>;

    #[tokio::test]
    async fn live_http_webhook_delivers_signed_payload_and_blocks_loopback_when_disallowed() {
        let received: ReceivedWebhook = Arc::new(Mutex::new(None));
        let app = Router::new()
            .route(
                "/hook",
                post(
                    |State(rec): State<ReceivedWebhook>,
                     headers: HeaderMap,
                     body: String| async move {
                        let event = headers
                            .get("x-slabs-event")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string();
                        let sig = headers
                            .get("x-slabs-signature")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string();
                        *rec.lock().unwrap() = Some((event, sig, body));
                        "ok"
                    },
                ),
            )
            .with_state(received.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let jobs = Jobs::new(db.clone());
        let webhooks = Webhooks::new(db.clone(), jobs).with_allow_local(true);

        let hook = webhooks
            .register(
                "brd_1",
                "Receiver",
                &format!("http://{addr}/hook"),
                &["card_closed".to_string()],
            )
            .await
            .unwrap();

        // Debug and JSON serialization must never leak signing_secret.
        let dbg = format!("{hook:?}");
        assert!(!dbg.contains(&hook.signing_secret));
        assert!(dbg.contains("[REDACTED]"));
        let serialized = serde_json::to_string(&hook).unwrap();
        assert!(!serialized.contains(&hook.signing_secret));
        assert!(!serialized.contains("signing_secret"));

        let mut tx = db.begin().await.unwrap();
        let ids = webhooks
            .dispatch_in_tx(&mut tx, "brd_1", "card_closed", &json!({ "number": 42 }))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(ids.len(), 1);

        // SSRF guard blocks loopback unless explicitly allowed.
        assert!(webhooks.deliver_http(&ids[0], false).await.is_err());

        // With allow_local = true, live HTTP POST delivers and verifies HMAC signature.
        let status = webhooks.deliver_http(&ids[0], true).await.unwrap();
        assert_eq!(status, 200);

        let (event, sig, body) = received.lock().unwrap().clone().expect("webhook received");
        assert_eq!(event, "card_closed");
        assert_eq!(sig, Webhooks::sign_payload(&hook.signing_secret, &body));
        assert!(Webhooks::verify_incoming_hmac_sha256(
            &hook.signing_secret,
            body.as_bytes(),
            &sig,
            "sha256=",
        ));
    }

    #[tokio::test]
    async fn deliver_http_disables_webhook_after_consecutive_failures_and_resets_on_success() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let healthy = Arc::new(AtomicBool::new(false));
        let app = Router::new()
            .route(
                "/hook",
                post(|State(ok): State<Arc<AtomicBool>>| async move {
                    if ok.load(Ordering::SeqCst) {
                        axum::http::StatusCode::OK
                    } else {
                        axum::http::StatusCode::INTERNAL_SERVER_ERROR
                    }
                }),
            )
            .with_state(healthy.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let webhooks = Webhooks::new(db.clone(), Jobs::new(db.clone()))
            .with_allow_local(true)
            .with_disable_after_failures(3);
        let scoped = webhooks.scoped("org_1");
        let hook = scoped
            .register(
                "Receiver",
                &format!("http://{addr}/hook"),
                &["*".to_string()],
            )
            .await
            .unwrap();

        let dispatch = || async {
            let mut tx = db.begin().await.unwrap();
            let ids = scoped
                .dispatch_in_tx(&mut tx, "card.closed", &json!({}))
                .await
                .unwrap();
            tx.commit().await.unwrap();
            ids
        };
        let current = || async {
            scoped
                .list()
                .await
                .unwrap()
                .into_iter()
                .find(|w| w.id == hook.id)
                .unwrap()
        };

        // Two failures, then a success, resets the count.
        for _ in 0..2 {
            let ids = dispatch().await;
            assert!(webhooks.deliver_http(&ids[0], true).await.is_err());
        }
        assert_eq!(current().await.consecutive_failures, 2);
        healthy.store(true, Ordering::SeqCst);
        let ids = dispatch().await;
        assert_eq!(webhooks.deliver_http(&ids[0], true).await.unwrap(), 200);
        let after_success = current().await;
        assert_eq!(after_success.consecutive_failures, 0);
        assert!(after_success.active);

        // Three failures in a row disable the webhook.
        healthy.store(false, Ordering::SeqCst);
        let mut last_ids = Vec::new();
        for _ in 0..3 {
            last_ids = dispatch().await;
            assert!(webhooks.deliver_http(&last_ids[0], true).await.is_err());
        }
        let disabled = current().await;
        assert!(!disabled.active);
        assert_eq!(disabled.consecutive_failures, 3);
        assert!(disabled.disabled_at.is_some());

        // Disabled webhooks receive no new deliveries, and retries of old ones stop at the guard
        // without adding to the count.
        assert_eq!(dispatch().await.len(), 0);
        let retry = webhooks.deliver_http(&last_ids[0], true).await.unwrap_err();
        assert!(matches!(retry, SlabError::Forbidden(_)));
        assert_eq!(current().await.consecutive_failures, 3);

        // Reactivation is scoped and clears the breaker state.
        assert!(!webhooks.reactivate("org_2", &hook.id).await.unwrap());
        assert!(scoped.reactivate(&hook.id).await.unwrap());
        let reactivated = current().await;
        assert!(reactivated.active);
        assert_eq!(reactivated.consecutive_failures, 0);
        assert!(reactivated.disabled_at.is_none());
        assert_eq!(dispatch().await.len(), 1);
    }

    #[tokio::test]
    async fn deliver_http_never_disables_when_limit_is_zero() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let webhooks =
            Webhooks::new(db.clone(), Jobs::new(db.clone())).with_disable_after_failures(0);
        let hook = webhooks
            .register(
                "org_1",
                "Receiver",
                "https://hooks.example.com/cb",
                &["*".to_string()],
            )
            .await
            .unwrap();
        for _ in 0..5 {
            let mut tx = db.begin().await.unwrap();
            let ids = webhooks
                .dispatch_in_tx(&mut tx, "org_1", "card.closed", &json!({}))
                .await
                .unwrap();
            tx.commit().await.unwrap();
            // Point the stored URL at loopback so the SSRF policy refuses it without network I/O.
            sqlx::query("UPDATE slabs_webhooks SET url = 'https://127.0.0.1/cb' WHERE id = ?")
                .bind(&hook.id)
                .execute(db.pool())
                .await
                .unwrap();
            assert!(webhooks.deliver_http(&ids[0], false).await.is_err());
        }
        let row = webhooks.list_for_scope("org_1").await.unwrap().remove(0);
        assert!(row.active);
        assert_eq!(row.consecutive_failures, 5);
        assert!(row.disabled_at.is_none());
    }

    #[test]
    fn ssrf_url_validation_blocks_non_global_ips_credentials_and_plain_http() {
        let blocked = [
            "http://hooks.example.com/cb",
            "https://user:pass@hooks.example.com/cb",
            "https://[::1]/cb",
            "https://127.0.0.1/cb",
            "https://169.254.169.254/latest/meta-data/",
            "https://10.0.0.1/internal",
            "https://172.16.0.1/internal",
            "https://192.168.1.1/internal",
            "https://100.64.0.1/cgnat",
            "https://[::ffff:127.0.0.1]/cb",
            "https://[::ffff:169.254.169.254]/cb",
            "https://[fe80::1]/cb",
            "https://[fc00::1]/cb",
            "https://localhost/cb",
            "https://service.local/cb",
            "https://metadata.google.internal/cb",
            "https://2130706433/cb",
        ];
        for url in blocked {
            assert!(
                Webhooks::validate_url_with_policy(url, false).is_err(),
                "expected SSRF guard to reject {url}"
            );
        }

        // Public HTTPS URL passes.
        assert!(Webhooks::validate_url_with_policy("https://hooks.example.com/cb", false).is_ok());

        // IPv4-mapped IPv6 global helper checks.
        assert!(!is_global_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(!is_global_ip("::ffff:169.254.169.254".parse().unwrap()));
        assert!(!is_global_ip("::ffff:10.0.0.1".parse().unwrap()));
        assert!(is_global_ip("::ffff:93.184.216.34".parse().unwrap()));
        assert!(is_global_ip("93.184.216.34".parse().unwrap()));
    }

    #[test]
    fn verify_incoming_hmac_sha256_validates_and_rejects_empty_secret_and_invalid_inputs() {
        let secret = "whsec_test_secret";
        let body = br#"{"event":"invoice.paid","amount":2500}"#;
        let valid_sig = Webhooks::sign_payload(secret, std::str::from_utf8(body).unwrap());
        let raw_hex = valid_sig.strip_prefix("sha256=").unwrap();

        // Empty secret MUST always return false, even with a matching HMAC over "".
        let empty_sig = Webhooks::sign_payload("", std::str::from_utf8(body).unwrap());
        assert!(!Webhooks::verify_incoming_hmac_sha256(
            "", body, &empty_sig, "sha256=",
        ));

        assert!(Webhooks::verify_incoming_hmac_sha256(
            secret, body, &valid_sig, "sha256=",
        ));
        assert!(Webhooks::verify_incoming_hmac_sha256(
            secret, body, raw_hex, "",
        ));
        assert!(!Webhooks::verify_incoming_hmac_sha256(
            secret,
            br#"{"event":"invoice.paid","amount":9999}"#,
            &valid_sig,
            "sha256=",
        ));
        assert!(!Webhooks::verify_incoming_hmac_sha256(
            "whsec_wrong_secret",
            body,
            &valid_sig,
            "sha256=",
        ));
        assert!(!Webhooks::verify_incoming_hmac_sha256(
            secret, body, &valid_sig, "v1=",
        ));
        assert!(!Webhooks::verify_incoming_hmac_sha256(
            secret, body, raw_hex, "sha256=",
        ));
        assert!(!Webhooks::verify_incoming_hmac_sha256(
            secret,
            body,
            "sha256=not-valid-hex!",
            "sha256=",
        ));
        assert!(!Webhooks::verify_incoming_hmac_sha256(
            secret,
            body,
            "sha256=deadbeef",
            "sha256=",
        ));
    }

    #[test]
    fn verify_timestamp_window_accepts_fresh_and_rejects_stale() {
        let now = Utc::now().timestamp();

        assert!(Webhooks::verify_timestamp_window(now, 300));
        assert!(Webhooks::verify_timestamp_window(now - 120, 300));
        assert!(Webhooks::verify_timestamp_window(now + 120, 300));
        assert!(!Webhooks::verify_timestamp_window(now - 301, 300));
        assert!(!Webhooks::verify_timestamp_window(now + 301, 300));
        assert!(!Webhooks::verify_timestamp_window(now - 5, -10));
        assert!(!Webhooks::verify_timestamp_window(i64::MIN, 300));
        assert!(!Webhooks::verify_timestamp_window(i64::MAX, 300));
    }

    #[tokio::test]
    async fn claim_idempotency_in_tx_claims_once_rejects_replays_and_purges_expired() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();

        let jobs = Jobs::new(db.clone());
        let webhooks = Webhooks::new(db.clone(), jobs);

        let mut tx = db.begin().await.unwrap();
        assert!(webhooks
            .claim_idempotency_in_tx(&mut tx, "stripe", "evt_1")
            .await
            .unwrap());
        assert!(!webhooks
            .claim_idempotency_in_tx(&mut tx, "stripe", "evt_1")
            .await
            .unwrap());
        assert!(webhooks
            .claim_idempotency_in_tx(&mut tx, "github", "evt_1")
            .await
            .unwrap());
        tx.commit().await.unwrap();

        // Replay in a subsequent transaction returns false.
        let mut tx2 = db.begin().await.unwrap();
        assert!(!webhooks
            .claim_idempotency_in_tx(&mut tx2, "stripe", "evt_1")
            .await
            .unwrap());
        tx2.commit().await.unwrap();

        // Insert an already-expired idempotency key and verify purge removes only expired rows.
        sqlx::query(
            "INSERT INTO slabs_idempotency_keys (scope, key, expires_at, created_at)
             VALUES ('stripe', 'evt_old', '2020-01-01T00:00:00.000000Z', '2020-01-01T00:00:00.000000Z')",
        )
        .execute(db.pool())
        .await
        .unwrap();

        let purged = webhooks.purge_expired_idempotency_keys().await.unwrap();
        assert_eq!(purged, 1);

        // Rolled-back claim does not persist.
        let mut tx3 = db.begin().await.unwrap();
        assert!(webhooks
            .claim_idempotency_in_tx(&mut tx3, "stripe", "evt_rollback")
            .await
            .unwrap());
        tx3.rollback().await.unwrap();

        let mut tx4 = db.begin().await.unwrap();
        assert!(webhooks
            .claim_idempotency_in_tx(&mut tx4, "stripe", "evt_rollback")
            .await
            .unwrap());
        tx4.commit().await.unwrap();
    }

    #[tokio::test]
    async fn list_deliveries_for_scope_enforces_scope_ownership() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let jobs = Jobs::new(db.clone());
        let webhooks = Webhooks::new(db.clone(), jobs);

        let hook_a = webhooks
            .register(
                "org_alpha",
                "Alpha Hook",
                "https://hooks.example.com/alpha",
                &["order.created".to_string()],
            )
            .await
            .unwrap();
        let hook_empty = webhooks
            .register(
                "org_alpha",
                "Alpha Idle Hook",
                "https://hooks.example.com/idle",
                &["invoice.voided".to_string()],
            )
            .await
            .unwrap();

        let mut tx = db.begin().await.unwrap();
        webhooks
            .dispatch_in_tx(&mut tx, "org_alpha", "order.created", &json!({ "id": 1 }))
            .await
            .unwrap();
        tx.commit().await.unwrap();

        // Owner scope sees deliveries.
        let deliveries = webhooks
            .list_deliveries_for_scope("org_alpha", &hook_a.id, 10)
            .await
            .unwrap();
        assert_eq!(deliveries.len(), 1);
        assert_eq!(deliveries[0].webhook_id, hook_a.id);

        // Owned hook with no deliveries returns empty list cleanly.
        let idle = webhooks
            .list_deliveries_for_scope("org_alpha", &hook_empty.id, 10)
            .await
            .unwrap();
        assert!(idle.is_empty());

        // Different scope or nonexistent webhook returns 404 Not Found.
        let wrong_scope = webhooks
            .list_deliveries_for_scope("org_beta", &hook_a.id, 10)
            .await
            .unwrap_err();
        assert_eq!(wrong_scope.status_code(), axum::http::StatusCode::NOT_FOUND);

        let missing = webhooks
            .list_deliveries_for_scope("org_alpha", "whk_missing", 10)
            .await
            .unwrap_err();
        assert_eq!(missing.status_code(), axum::http::StatusCode::NOT_FOUND);
    }

    #[test]
    fn verify_signed_timestamped_webhook_binds_timestamp_and_rejects_replay() {
        let secret = "whsec_inbound_provider_secret";
        let body = br#"{"event":"payment.succeeded","id":"evt_123"}"#;
        let now = Utc::now().timestamp();

        let signed_payload = format!("{now}.{}", std::str::from_utf8(body).unwrap());
        let valid_sig = Webhooks::sign_payload(secret, &signed_payload);
        let raw_hex = valid_sig.strip_prefix("sha256=").unwrap();
        let v1_sig = format!("v1={raw_hex}");

        assert!(Webhooks::verify_signed_timestamped_webhook(
            secret, now, 300, body, &valid_sig, "sha256="
        ));
        assert!(Webhooks::verify_signed_timestamped_webhook(
            secret, now, 300, body, &v1_sig, "v1="
        ));

        // Tampered timestamp with original signature must fail.
        assert!(!Webhooks::verify_signed_timestamped_webhook(
            secret,
            now - 1,
            300,
            body,
            &valid_sig,
            "sha256="
        ));

        // Valid signature over a stale timestamp must fail window check.
        let stale_ts = now - 600;
        let stale_payload = format!("{stale_ts}.{}", std::str::from_utf8(body).unwrap());
        let stale_sig = Webhooks::sign_payload(secret, &stale_payload);
        assert!(!Webhooks::verify_signed_timestamped_webhook(
            secret, stale_ts, 300, body, &stale_sig, "sha256="
        ));

        // Tampered body or wrong secret must fail.
        assert!(!Webhooks::verify_signed_timestamped_webhook(
            secret,
            now,
            300,
            br#"{"event":"payment.succeeded","id":"evt_tampered"}"#,
            &valid_sig,
            "sha256="
        ));
        assert!(!Webhooks::verify_signed_timestamped_webhook(
            "", now, 300, body, &valid_sig, "sha256="
        ));
    }

    #[tokio::test]
    async fn scoped_webhooks_isolate_registration_dispatch_deliveries_and_cleanup() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let jobs = Jobs::new(db.clone());
        let webhooks = Webhooks::new(db.clone(), jobs);

        let org_a = webhooks.scoped("org_a");
        let org_b = webhooks.scoped("org_b");

        let hook_a = org_a
            .register(
                "Alpha Hook",
                "https://alpha.example.com/hook",
                &["*".to_string()],
            )
            .await
            .unwrap();
        let hook_b = org_b
            .register(
                "Beta Hook",
                "https://beta.example.com/hook",
                &["*".to_string()],
            )
            .await
            .unwrap();

        assert_eq!(org_a.list().await.unwrap().len(), 1);
        assert_eq!(org_b.list().await.unwrap().len(), 1);

        let mut tx = db.begin().await.unwrap();
        let delivered_a = org_a
            .dispatch_in_tx(&mut tx, "incident.opened", &json!({ "id": "inc_1" }))
            .await
            .unwrap();
        assert!(org_a
            .claim_idempotency_in_tx(&mut tx, "evt_1")
            .await
            .unwrap());
        assert!(org_b
            .claim_idempotency_in_tx(&mut tx, "evt_1")
            .await
            .unwrap());
        tx.commit().await.unwrap();

        assert_eq!(delivered_a.len(), 1);
        assert_eq!(
            org_a.list_deliveries(&hook_a.id, 10).await.unwrap().len(),
            1
        );
        assert!(org_a.list_deliveries(&hook_b.id, 10).await.is_err());
        assert_eq!(
            org_b.list_deliveries(&hook_b.id, 10).await.unwrap().len(),
            0
        );

        let mut tx = db.begin().await.unwrap();
        let removed = org_a.delete_all_in_tx(&mut tx).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(removed, 1);
        assert!(org_a.list().await.unwrap().is_empty());
        assert_eq!(org_b.list().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn register_with_options_enforces_atomic_cap_action_allowlist_and_delete() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let clock = Clock::fixed(Utc::now());
        let jobs = Jobs::new(db.clone()).with_clock(clock.clone());
        let webhooks = Webhooks::new(db.clone(), jobs).with_clock(clock.clone());

        let opts = RegisterWebhookOptions::new()
            .max_per_scope(2)
            .allowed_actions(["monitor.down", "monitor.up"]);

        // Disallowed action (including wildcard) rejected with 422.
        let err = webhooks
            .register_with_options(
                "usr_1",
                "Bad",
                "https://example.com/hook",
                &["*".into()],
                &opts,
            )
            .await
            .unwrap_err();
        assert_eq!(
            err.status_code(),
            axum::http::StatusCode::UNPROCESSABLE_ENTITY
        );

        let h1 = webhooks
            .register_with_options(
                "usr_1",
                "Hook 1",
                "https://example.com/h1",
                &["monitor.down".into(), "monitor.down".into()],
                &opts,
            )
            .await
            .unwrap();
        assert_eq!(h1.subscribed_actions_json, r#"["monitor.down"]"#);

        let _h2 = webhooks
            .register_with_options(
                "usr_1",
                "Hook 2",
                "https://example.com/h2",
                &["monitor.up".into()],
                &opts,
            )
            .await
            .unwrap();

        // 3rd webhook in same scope hits 409 Conflict.
        let cap_err = webhooks
            .register_with_options(
                "usr_1",
                "Hook 3",
                "https://example.com/h3",
                &["monitor.up".into()],
                &opts,
            )
            .await
            .unwrap_err();
        assert_eq!(cap_err.status_code(), axum::http::StatusCode::CONFLICT);

        // Wrong scope cannot delete h1.
        assert!(!webhooks.delete("usr_2", &h1.id).await.unwrap());
        // Owning scope can delete h1 inside a tx and then register another.
        let mut tx = db.begin().await.unwrap();
        assert!(webhooks
            .delete_in_tx(&mut tx, "usr_1", &h1.id)
            .await
            .unwrap());
        tx.commit().await.unwrap();

        let h3 = webhooks
            .register_with_options(
                "usr_1",
                "Hook 3",
                "https://example.com/h3",
                &["monitor.up".into()],
                &opts,
            )
            .await
            .unwrap();
        let mut tx = db.begin().await.unwrap();
        webhooks
            .dispatch_in_tx(&mut tx, "usr_1", "monitor.up", &json!({ "ok": true }))
            .await
            .unwrap();
        tx.commit().await.unwrap();

        clock.advance(Duration::from_hours(15 * 24));
        let purged = webhooks.purge_deliveries_older_than(14).await.unwrap();
        assert_eq!(purged, 2);
        assert!(webhooks
            .list_deliveries(&h3.id, 10)
            .await
            .unwrap()
            .is_empty());
    }
}
