//! Outbound webhook registration, transactional dispatch, and HMAC-SHA256 HTTP delivery.
//!
//! # Owned tables
//!
//! This crate reads and writes two tables created by `Db::init_system_tables`:
//!
//! - `slabs_webhooks`: webhook subscriptions per `scope_id`, storing `url`, `signing_secret`,
//!   and `subscribed_actions_json`. Indexed by `idx_slabs_webhooks_scope` on `(scope_id, active)`.
//! - `slabs_webhook_deliveries`: signed delivery attempts linked to `slabs_webhooks(id)` with
//!   `ON DELETE CASCADE`. Indexed by `idx_slabs_webhook_deliveries_webhook` on
//!   `(webhook_id, created_at DESC)`.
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
//! - [`Webhooks::deliver_http`] sends `X-Slabs-Signature: sha256=<hex>`, `X-Slabs-Event`, and
//!   `X-Slabs-Delivery` headers with a 10-second timeout.
//! - [`Webhooks::deliver_http`] checks [`Webhooks::is_loopback_url`] and blocks `localhost`,
//!   `127.0.0.1`, `0.0.0.0`, `::1`, `[::1]`, and `*.local` targets when `allow_local` is `false`.
//!   Pass `allow_local = true` only for local tests.
//! - Subscribing to `"*"` matches every action dispatched for that `scope_id`.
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

use chrono::Utc;
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;
use slabs_core::{id, SlabError, SlabResult};
use slabs_db::Db;
use slabs_jobs::Jobs;
use sqlx::{Sqlite, Transaction};
use std::time::Duration;

type HmacSha256 = Hmac<Sha256>;

/// Persisted webhook subscription row in the `slabs_webhooks` table.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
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
    pub signing_secret: String,
    /// JSON array of subscribed action names (or `["*"]` for all actions).
    pub subscribed_actions_json: String,
    /// Whether this webhook receives deliveries.
    pub active: bool,
    /// RFC 3339 creation timestamp.
    pub created_at: String,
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
    /// RFC 3339 timestamp when the delivery entered the queue.
    pub created_at: String,
    /// RFC 3339 timestamp when the delivery succeeded.
    pub delivered_at: Option<String>,
}

/// Manager for webhook subscriptions, transactional outbox dispatch, and signed HTTP delivery.
///
/// Records HMAC-SHA256-signed deliveries inside SQLite transactions and posts them with
/// `X-Slabs-Signature`, `X-Slabs-Event`, and `X-Slabs-Delivery` headers.
#[derive(Debug, Clone)]
pub struct Webhooks {
    db: Db,
    jobs: Jobs,
    http: reqwest::Client,
}

impl Webhooks {
    /// Create a webhook manager backed by `db` and `jobs` with a 10-second HTTP timeout.
    #[must_use]
    pub fn new(db: Db, jobs: Jobs) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .expect("failed to build reqwest client");
        Self { db, jobs, http }
    }

    /// Validate and trim a webhook URL, requiring an `http://` or `https://` scheme and no whitespace.
    pub fn validate_url(raw_url: &str) -> SlabResult<String> {
        let trimmed = raw_url.trim();
        if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
            return Err(SlabError::validation(
                "url",
                "must start with http:// or https://",
            ));
        }
        if trimmed.len() < 12 || trimmed.contains(char::is_whitespace) {
            return Err(SlabError::validation("url", "must be a valid URL"));
        }
        Ok(trimmed.to_string())
    }

    /// Return `true` when `url` targets `localhost`, `127.0.0.1`, `0.0.0.0`, `::1`, `[::1]`, or a `.local` host.
    #[must_use]
    pub fn is_loopback_url(url: &str) -> bool {
        let host = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .unwrap_or(url)
            .split('/')
            .next()
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();

        matches!(
            host.as_str(),
            "localhost" | "127.0.0.1" | "0.0.0.0" | "::1" | "[::1]"
        ) || host.strip_suffix(".local").is_some()
    }

    /// Compute the `sha256=<hex>` HMAC-SHA256 header value for `body` using `secret`.
    #[must_use]
    pub fn sign_payload(secret: &str, body: &str) -> String {
        let mut mac =
            HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts keys of any size");
        mac.update(body.as_bytes());
        format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
    }

    /// Insert an active webhook subscription into `slabs_webhooks` with a random `whsec_<hex>` secret.
    pub async fn register(
        &self,
        scope_id: &str,
        name: &str,
        url: &str,
        subscribed_actions: &[String],
    ) -> SlabResult<WebhookRecord> {
        let name = name.trim();
        if name.is_empty() {
            return Err(SlabError::validation(
                "name",
                "webhook name cannot be empty",
            ));
        }
        let url = Self::validate_url(url)?;
        if subscribed_actions.is_empty() {
            return Err(SlabError::validation(
                "subscribed_actions",
                "must subscribe to at least one action",
            ));
        }

        let webhook_id = id::new("whk");
        let mut secret_bytes = [0u8; 24];
        OsRng.fill_bytes(&mut secret_bytes);
        let signing_secret = format!("whsec_{}", hex::encode(secret_bytes));
        let actions_json = serde_json::to_string(subscribed_actions)
            .map_err(|e| SlabError::internal(format!("serialize actions: {e}")))?;
        let created_at = Utc::now().to_rfc3339();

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

        Ok(WebhookRecord {
            id: webhook_id,
            scope_id: scope_id.to_string(),
            name: name.to_string(),
            url,
            signing_secret,
            subscribed_actions_json: actions_json,
            active: true,
            created_at,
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

        let now_str = Utc::now().to_rfc3339();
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
    /// Rejects loopback and `.local` URLs with [`SlabError::Forbidden`] unless `allow_local` is `true`.
    /// Marks the delivery `delivered` on 2xx responses and `failed` on transport or non-2xx errors.
    pub async fn deliver_http(&self, delivery_id: &str, allow_local: bool) -> SlabResult<i64> {
        let row: Option<(String, String, String, String)> = sqlx::query_as(
            "SELECT w.url, d.action, d.payload_json, d.signature
             FROM slabs_webhook_deliveries d
             JOIN slabs_webhooks w ON w.id = d.webhook_id
             WHERE d.id = ?",
        )
        .bind(delivery_id)
        .fetch_optional(self.db.pool())
        .await?;

        let Some((url, action, payload_json, signature)) = row else {
            return Err(SlabError::not_found(format!(
                "webhook delivery `{delivery_id}` not found"
            )));
        };

        if !allow_local && Self::is_loopback_url(&url) {
            let msg = "refusing to deliver webhook to loopback/local address";
            self.mark_failed(delivery_id, None, msg).await?;
            return Err(SlabError::forbidden(msg));
        }

        let resp = match self
            .http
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
                return Err(SlabError::internal(msg));
            }
        };

        let status_code = i64::from(resp.status().as_u16());
        if resp.status().is_success() {
            self.mark_delivered(delivery_id, status_code).await?;
            Ok(status_code)
        } else {
            let body = resp.text().await.unwrap_or_default();
            let msg = format!("non-2xx response ({status_code}): {body}");
            self.mark_failed(delivery_id, Some(status_code), &msg)
                .await?;
            Err(SlabError::internal(msg))
        }
    }

    /// Return up to `limit` deliveries for `webhook_id` ordered from newest to oldest `created_at`.
    pub async fn list_deliveries(
        &self,
        webhook_id: &str,
        limit: i64,
    ) -> SlabResult<Vec<WebhookDelivery>> {
        let rows: Vec<WebhookDelivery> = sqlx::query_as(
            "SELECT id, webhook_id, action, payload_json, signature, status, response_status, last_error, created_at, delivered_at
             FROM slabs_webhook_deliveries
             WHERE webhook_id = ?
             ORDER BY created_at DESC
             LIMIT ?",
        )
        .bind(webhook_id)
        .bind(limit)
        .fetch_all(self.db.pool())
        .await?;
        Ok(rows)
    }

    /// Mark `delivery_id` as `delivered` with `response_status` and clear `last_error`.
    pub async fn mark_delivered(&self, delivery_id: &str, response_status: i64) -> SlabResult<()> {
        let now_str = Utc::now().to_rfc3339();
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

    /// Mark `delivery_id` as `failed` with an optional HTTP status code and error message.
    pub async fn mark_failed(
        &self,
        delivery_id: &str,
        response_status: Option<i64>,
        error: &str,
    ) -> SlabResult<()> {
        sqlx::query(
            "UPDATE slabs_webhook_deliveries
             SET status = 'failed', response_status = ?, last_error = ?
             WHERE id = ?",
        )
        .bind(response_status)
        .bind(error)
        .bind(delivery_id)
        .execute(self.db.pool())
        .await?;
        Ok(())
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
        let webhooks = Webhooks::new(db.clone(), jobs);

        let hook = webhooks
            .register(
                "brd_1",
                "Receiver",
                &format!("http://{addr}/hook"),
                &["card_closed".to_string()],
            )
            .await
            .unwrap();

        let mut tx = db.begin().await.unwrap();
        let ids = webhooks
            .dispatch_in_tx(&mut tx, "brd_1", "card_closed", &json!({ "number": 42 }))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(ids.len(), 1);

        // SSRF guard blocks loopback unless explicitly allowed
        assert!(webhooks.deliver_http(&ids[0], false).await.is_err());

        // With allow_local = true, live HTTP POST delivers and verifies HMAC signature
        let status = webhooks.deliver_http(&ids[0], true).await.unwrap();
        assert_eq!(status, 200);

        let (event, sig, body) = received.lock().unwrap().clone().expect("webhook received");
        assert_eq!(event, "card_closed");
        assert_eq!(sig, Webhooks::sign_payload(&hook.signing_secret, &body));
    }
}
