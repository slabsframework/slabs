//! Authentication, browser sessions, magic links, personal access tokens, and HMAC signing for Slabs.
//!
//! # What this crate owns
//!
//! - Types: [`Auth`], [`ScopedAuth`], [`Session`], [`Principal`], [`MagicLinkIssued`],
//!   [`MagicLinkConsumed`], [`MagicLinkOptions`], [`AccessTokenIssued`], [`AccessTokenRecord`],
//!   [`IssueAccessTokenOptions`], [`SESSION_COOKIE_NAME`] (`"slabs_session"`), and
//!   [`HOST_SESSION_COOKIE_NAME`] (`"__Host-slabs_session"`).
//! - Framework SQLite tables created by `slabs_db::Db::init_system_tables`:
//!   - `slabs_sessions`: SHA-256 hashed browser session tokens, `user_id`, `role`, and `expires_at`.
//!   - `slabs_magic_links`: domain-separated HMAC-SHA256 hashed 6-digit verification codes bound to
//!     normalized `email` and `purpose`, plus `expires_at` and the durable failed-attempt lockout
//!     (`failed_attempts`, `max_attempts`, `lockout_secs`, `failures_reset_at`).
//!   - `slabs_access_tokens`: SHA-256 hashed `Authorization: Bearer` tokens, `user_id`, `role`, `permission`, optional `scope`, `last_used_at`, and `expires_at`.
//! - User accounts live in your application's own `users` table in your SQL migrations. This crate does not own a `users` table.
//!
//! # Agent invariants
//!
//! - Put an explicit auth guard on line 1 of every protected slab handler. Do not rely on hidden middleware or callbacks.
//!   - [`Auth::require_session`]: requires a valid session cookie (HTTP 401 when missing or expired).
//!   - [`Auth::require_admin`]: requires a valid session with `role == "admin"` (HTTP 401 or 403).
//!   - [`Auth::require_auth`]: accepts either `Authorization: Bearer <token>` or a session cookie (HTTP 401).
//!   - [`Auth::require_write_auth`]: requires [`Auth::require_auth`] with `permission == "write"` (HTTP 403 for `"read"` tokens).
//! - Hash passwords asynchronously with [`Auth::hash_password`] (`Argon2id` offloaded to `spawn_blocking` with a concurrency semaphore and the 1024-byte [`MAX_PASSWORD_BYTES`] ceiling) and verify with [`Auth::verify_password`] or [`Auth::verify_password_constant_time`].
//! - Magic links generate cryptographically uniform 6-digit numeric codes (`000000`–`999999`), hashed with a keyed domain-separated HMAC bound to `(email, purpose)`. [`Auth::consume_magic_link`] requires matching `email`, `purpose`, and code, and runs `DELETE ... RETURNING` so every code is single-use. Wrong codes are counted on the `slabs_magic_links` row, so the lockout (5 wrong codes per 15 minutes by default, tunable per purpose with [`Auth::issue_magic_link_with`] and [`MagicLinkOptions`]) survives restarts and holds across processes.
//! - Personal access tokens start with `slb_` and are stored only as SHA-256 hex digests. Return [`AccessTokenIssued::token`] once at issuance because plaintext tokens cannot be recovered later.
//! - If an `Authorization: Bearer` header is present, [`Auth::optional_auth`] checks only the bearer token, does not fall back to a session cookie, and returns HTTP 401 (`Unauthorized`) if the token is invalid, expired, or revoked.
//! - Use [`Auth::create_session_in_tx`] when creating a user and a browser session inside one SQLite transaction, and [`Auth::rotate_session`] on login or privilege escalation.
//! - Revoke credentials in the transaction that changes the password or removes access, with [`Auth::revoke_sessions_for_user_in_tx`], [`Auth::revoke_access_tokens_for_user_in_tx`], [`Auth::revoke_magic_links_in_tx`], or [`Auth::revoke_all_for_user_in_tx`], instead of writing SQL against the `slabs_*` tables. [`Auth::count_active_access_tokens`] counts the tokens that still work.
//!
//! # Example
//!
//! ```rust,no_run
//! use axum_extra::extract::CookieJar;
//! use http::HeaderMap;
//! use slabs_auth::Auth;
//! use slabs_core::SlabResult;
//!
//! async fn protected_handler(auth: &Auth, jar: &CookieJar, headers: &HeaderMap) -> SlabResult<()> {
//!     // Line 1 guard for browser-only endpoints:
//!     let session = auth.require_session(jar).await?;
//!
//!     // Or accept either a session cookie or a write-scoped Bearer token:
//!     let principal = auth.require_write_auth(jar, headers).await?;
//!
//!     let _ = (session.user_id, principal.user_id);
//!     Ok(())
//! }
//! ```

use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Algorithm, Argon2,
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use hmac::{Hmac, Mac};
use http::{header, HeaderMap};
use rand_core::{OsRng, RngCore};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use slabs_core::{format_rfc3339, id, Clock, SlabError, SlabResult, MAX_PASSWORD_BYTES};
use slabs_db::Db;
use sqlx::{Sqlite, Transaction};
use std::fmt;
use std::sync::{Arc, OnceLock};
use std::time::Duration as StdDuration;
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};
use tokio::sync::Semaphore;

type HmacSha256 = Hmac<Sha256>;

const DEFAULT_SESSION_TTL_DAYS: i64 = 30;
const ACCESS_TOKEN_LAST_USED_DEBOUNCE_SECS: i64 = 5 * 60;

static DUMMY_PASSWORD_HASH: OnceLock<String> = OnceLock::new();

fn dummy_password_hash() -> &'static str {
    DUMMY_PASSWORD_HASH.get_or_init(|| {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(b"slabs-dummy-password-for-constant-time-verify", &salt)
            .expect("dummy Argon2id hash generation must succeed")
            .to_string()
    })
}

#[derive(Serialize)]
struct SignedTokenEnvelopeRef<'a, T: ?Sized> {
    p: &'a str,
    exp: i64,
    d: &'a T,
}

#[derive(Deserialize)]
struct SignedTokenEnvelope<T> {
    p: String,
    exp: i64,
    d: T,
}

/// Cookie name used to store browser session tokens when `cookie_secure` is `false`.
pub const SESSION_COOKIE_NAME: &str = "slabs_session";

/// Host-prefixed cookie name used when `cookie_secure` is `true` (`__Host-` prefix prevents subdomain injection).
pub const HOST_SESSION_COOKIE_NAME: &str = "__Host-slabs_session";

/// Active browser session persisted in the `slabs_sessions` table.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Session {
    /// Prefixed session identifier (`ses_...`).
    pub id: String,
    /// Authenticated user's identifier.
    pub user_id: String,
    /// Role assigned to the user when the session was created (e.g. `"member"`, `"admin"`).
    pub role: String,
    /// RFC 3339 UTC timestamp after which the session is no longer valid.
    pub expires_at: String,
    /// RFC 3339 UTC timestamp when the session was created.
    pub created_at: String,
}

/// Authenticated actor resolved from either a browser session cookie or an `Authorization: Bearer` token.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Principal {
    /// Authenticated user's identifier.
    pub user_id: String,
    /// Role associated with the authenticated user.
    pub role: String,
    /// Authentication mechanism used (`"session"` or `"bearer"`).
    pub auth_kind: String,
    /// Granted permission level (`"write"` or `"read"`).
    pub permission: String,
    /// Optional tenant or resource scope bound to a Bearer access token (`None` for browser sessions
    /// or unscoped tokens).
    #[serde(default)]
    pub scope: Option<String>,
}

/// `expires_at` written by [`Auth::revoke_magic_links_in_tx`] on rows it keeps for an open lockout.
const REVOKED_MAGIC_LINK_EXPIRES_AT: &str = "1970-01-01T00:00:00.000000Z";

/// Expiry and lockout settings for [`Auth::issue_magic_link_with`].
///
/// Wrong codes are counted on the `slabs_magic_links` row, so the lockout survives restarts and
/// holds across every process that shares the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MagicLinkOptions {
    /// Minutes until the code expires (`1..=1440`, default `15`).
    pub ttl_minutes: i64,
    /// Wrong codes allowed for `(email, purpose)` within one lockout window (`1..=100`, default `5`).
    pub max_attempts: u32,
    /// Minutes the failure count lasts, measured from the first wrong code (`1..=1440`, default `15`).
    ///
    /// Reaching `max_attempts` inside the window expires the pending code and rejects every code
    /// for `(email, purpose)`, including codes issued later, until the window ends.
    pub lockout_minutes: i64,
}

impl Default for MagicLinkOptions {
    fn default() -> Self {
        Self {
            ttl_minutes: 15,
            max_attempts: 5,
            lockout_minutes: 15,
        }
    }
}

/// Result returned when a new one-time magic link code is issued.
#[derive(Clone, Serialize, Deserialize)]
pub struct MagicLinkIssued {
    /// Prefixed magic-link record identifier (`mlk_...`).
    pub id: String,
    /// Normalized lowercase email address the code was issued for.
    pub email: String,
    /// Application-defined purpose for the magic link (e.g. `"sign_in"`).
    pub purpose: String,
    /// Plaintext one-time verification code to deliver to the user.
    ///
    /// Six ASCII digits (`000000`–`999999`).
    pub code: String,
    /// RFC 3339 UTC timestamp when the code expires.
    pub expires_at: String,
}

impl fmt::Debug for MagicLinkIssued {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MagicLinkIssued")
            .field("id", &self.id)
            .field("email", &self.email)
            .field("purpose", &self.purpose)
            .field("code", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Verified metadata returned after atomically consuming a magic link code.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MagicLinkConsumed {
    /// Prefixed magic-link record identifier (`mlk_...`).
    pub id: String,
    /// Normalized email address associated with the consumed code.
    pub email: String,
    /// Application-defined purpose associated with the consumed code.
    pub purpose: String,
}

/// Result returned when a new personal access token is issued.
#[derive(Clone, Serialize, Deserialize)]
pub struct AccessTokenIssued {
    /// Prefixed access-token record identifier (`pat_...`).
    pub id: String,
    /// Owner user identifier.
    pub user_id: String,
    /// Human-readable label describing the token's purpose.
    pub description: String,
    /// Permission scope granted to the token (`"write"` or `"read"`).
    pub permission: String,
    /// Optional tenant or resource scope bound to the token.
    #[serde(default)]
    pub scope: Option<String>,
    /// Plaintext bearer token shown once upon issuance (`slb_...`).
    pub token: String,
}

impl fmt::Debug for AccessTokenIssued {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessTokenIssued")
            .field("id", &self.id)
            .field("user_id", &self.user_id)
            .field("description", &self.description)
            .field("permission", &self.permission)
            .field("scope", &self.scope)
            .field("token", &"[REDACTED]")
            .finish()
    }
}

/// Persisted metadata for an active personal access token (never includes the token hash or secret).
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct AccessTokenRecord {
    /// Prefixed access-token record identifier (`pat_...`).
    pub id: String,
    /// Owner user identifier.
    pub user_id: String,
    /// Role captured on the token.
    pub role: String,
    /// Human-readable label describing the token's purpose.
    pub description: String,
    /// Permission level granted to the token (`"write"` or `"read"`).
    pub permission: String,
    /// Optional tenant or resource scope bound to the token.
    pub scope: Option<String>,
    /// Optional fixed-width UTC RFC 3339 timestamp when the token last authenticated a request.
    pub last_used_at: Option<String>,
    /// Optional fixed-width UTC RFC 3339 timestamp when the token expires.
    pub expires_at: Option<String>,
    /// Fixed-width UTC RFC 3339 timestamp when the token was created.
    pub created_at: String,
}

/// Optional settings when issuing a personal access token inside a transaction via
/// [`Auth::issue_access_token_in_tx`].
#[derive(Debug, Clone, Default)]
pub struct IssueAccessTokenOptions<'a> {
    /// Optional tenant or resource scope bound to the token (`slabs_access_tokens.scope`).
    pub scope: Option<&'a str>,
    /// Optional expiration in days (`1..=3650`).
    pub ttl_days: Option<i64>,
    /// Optional cap on active (non-expired) tokens for `user_id` across all scopes, checked
    /// atomically inside the issuing transaction (`409 Conflict` when reached).
    pub max_active_for_user: Option<u64>,
}

/// Explicit authentication and session service backed by `slabs_sessions`, `slabs_magic_links`, and `slabs_access_tokens`.
///
/// Supports async `Argon2id` password hashing, single-use 6-digit magic links bound to
/// `(email, purpose)`, `HttpOnly` browser session cookies, SHA-256 hashed `Authorization: Bearer`
/// tokens, and domain-separated HMAC-SHA256 signing.
#[derive(Clone)]
pub struct Auth {
    db: Option<Db>,
    clock: Clock,
    secret_key: String,
    previous_secret_keys: Vec<String>,
    cookie_secure: bool,
    password_permits: Arc<Semaphore>,
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Auth")
            .field("db", &self.db)
            .field("secret_key", &"<redacted>")
            .field(
                "previous_secret_keys_count",
                &self.previous_secret_keys.len(),
            )
            .field("cookie_secure", &self.cookie_secure)
            .finish_non_exhaustive()
    }
}

impl Auth {
    fn default_password_permits() -> Arc<Semaphore> {
        let permits = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 16));
        Arc::new(Semaphore::new(permits))
    }

    /// Create an [`Auth`] service backed by `db`, using `secret_key` for HMAC signing and `cookie_secure` for the cookie `Secure` flag.
    #[must_use]
    pub fn new(db: Db, secret_key: impl Into<String>, cookie_secure: bool) -> Self {
        Self {
            db: Some(db),
            clock: Clock::system(),
            secret_key: secret_key.into(),
            previous_secret_keys: Vec::new(),
            cookie_secure,
            password_permits: Self::default_password_permits(),
        }
    }

    /// Create a stateless [`Auth`] handle for HMAC signing, token verification, and signed cookies without a database connection.
    #[must_use]
    pub fn for_signing(secret_key: impl Into<String>, cookie_secure: bool) -> Self {
        Self {
            db: None,
            clock: Clock::system(),
            secret_key: secret_key.into(),
            previous_secret_keys: Vec::new(),
            cookie_secure,
            password_permits: Self::default_password_permits(),
        }
    }

    /// Attach an injectable [`Clock`] for deterministic session, token, and magic-link expiry tests.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Attach previous secret keys accepted during signature verification for zero-downtime key rotation.
    ///
    /// New signatures always use the primary `secret_key`; verification checks the primary key
    /// first and then each non-empty previous key in order.
    #[must_use]
    pub fn with_previous_secret_keys(mut self, keys: Vec<String>) -> Self {
        self.previous_secret_keys = keys
            .into_iter()
            .map(|k| k.trim().to_owned())
            .filter(|k| !k.is_empty())
            .collect();
        self
    }

    /// Return whether cookies emitted by this [`Auth`] instance should set the `Secure` attribute.
    #[must_use]
    pub fn cookie_secure(&self) -> bool {
        self.cookie_secure
    }

    /// Return a scope-bound handle for issuing, listing, and revoking scoped personal access
    /// tokens under `scope` (for example an organization or workspace ID).
    #[must_use]
    pub fn scoped(&self, scope: impl Into<String>) -> ScopedAuth {
        ScopedAuth {
            auth: self.clone(),
            scope: scope.into(),
        }
    }

    /// Return the active session cookie name (`"__Host-slabs_session"` when `cookie_secure` is `true`,
    /// or `"slabs_session"` when `false`).
    #[must_use]
    pub fn session_cookie_name(&self) -> &'static str {
        if self.cookie_secure {
            HOST_SESSION_COOKIE_NAME
        } else {
            SESSION_COOKIE_NAME
        }
    }

    fn db(&self) -> SlabResult<&Db> {
        self.db
            .as_ref()
            .ok_or_else(|| SlabError::internal("Auth requires a database connection"))
    }

    /// Hash a plaintext password asynchronously with `Argon2id` and a random OS salt, returning a PHC string.
    ///
    /// Rejects passwords exceeding [`MAX_PASSWORD_BYTES`] (1024 UTF-8 bytes) with HTTP 400, and
    /// runs hashing inside `tokio::task::spawn_blocking` guarded by a bounded concurrency
    /// semaphore so CPU-heavy hashing cannot starve the async runtime.
    pub async fn hash_password(&self, password: &str) -> SlabResult<String> {
        if password.len() > MAX_PASSWORD_BYTES {
            return Err(SlabError::bad_request(format!(
                "password must be at most {MAX_PASSWORD_BYTES} bytes"
            )));
        }
        let password_owned = password.to_owned();
        self.run_password_work("hashing", move || {
            let salt = SaltString::generate(&mut OsRng);
            Argon2::default()
                .hash_password(password_owned.as_bytes(), &salt)
                .map(|h| h.to_string())
                .map_err(|e| SlabError::internal(format!("password hashing failed: {e}")))
        })
        .await?
    }

    /// Run Argon2 `work` on the blocking pool while holding a password permit.
    ///
    /// The permit moves into the blocking task. A caller that drops this future, such as a
    /// handler whose client disconnected mid-login, cannot free the slot while the hash keeps
    /// running, so the semaphore bounds the Argon2 buffers that are alive at once.
    async fn run_password_work<T, F>(&self, what: &str, work: F) -> SlabResult<T>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let permit = Arc::clone(&self.password_permits)
            .acquire_owned()
            .await
            .map_err(|_| SlabError::internal(format!("password {what} semaphore closed")))?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            work()
        })
        .await
        .map_err(|e| SlabError::internal(format!("password {what} task failed: {e}")))
    }

    /// Verify a plaintext password asynchronously against a stored `Argon2id` PHC hash string.
    ///
    /// Rejects passwords longer than [`MAX_PASSWORD_BYTES`] (1024 bytes), requires the parsed PHC hash to use
    /// [`argon2::Algorithm::Argon2id`], and executes verification inside `tokio::task::spawn_blocking`
    /// guarded by the password semaphore.
    pub async fn verify_password(&self, password: &str, encoded_hash: &str) -> SlabResult<bool> {
        if password.len() > MAX_PASSWORD_BYTES {
            return Err(SlabError::bad_request("password exceeds maximum length"));
        }
        let password_owned = password.to_owned();
        let hash_owned = encoded_hash.to_owned();
        self.run_password_work("verification", move || {
            let parsed = PasswordHash::new(&hash_owned)
                .ok()
                .filter(|p| Algorithm::try_from(p.algorithm).ok() == Some(Algorithm::Argon2id));
            if let Some(parsed) = parsed {
                Argon2::default()
                    .verify_password(password_owned.as_bytes(), &parsed)
                    .is_ok()
            } else {
                // Keep timing consistent even if a stored hash is malformed or uses a legacy algorithm.
                if let Ok(dummy) = PasswordHash::new(dummy_password_hash()) {
                    let _ = Argon2::default().verify_password(password_owned.as_bytes(), &dummy);
                }
                false
            }
        })
        .await
    }

    /// Verify a plaintext password against an optional stored `Argon2id` hash in constant time
    /// with respect to user existence.
    ///
    /// When `encoded_hash` is `None`, still runs an `Argon2id` verification against a precomputed
    /// dummy hash inside `spawn_blocking` and returns `Ok(false)` to prevent login timing enumeration.
    /// Enforces only the fixed [`MAX_PASSWORD_BYTES`] (1024-byte) ceiling so lowering
    /// `SLABS_MAX_PASSWORD_CHARS` never locks out existing accounts.
    pub async fn verify_password_constant_time(
        &self,
        password: &str,
        encoded_hash: Option<&str>,
    ) -> SlabResult<bool> {
        if password.len() > MAX_PASSWORD_BYTES {
            return Err(SlabError::bad_request("password exceeds maximum length"));
        }
        if let Some(hash) = encoded_hash {
            self.verify_password(password, hash).await
        } else {
            let password_owned = password.to_owned();
            self.run_password_work("verification", move || {
                if let Ok(dummy) = PasswordHash::new(dummy_password_hash()) {
                    let _ = Argon2::default().verify_password(password_owned.as_bytes(), &dummy);
                }
            })
            .await?;
            Ok(false)
        }
    }

    /// Compute the hex-encoded SHA-256 digest of a raw token.
    pub fn hash_token(&self, raw_token: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(raw_token.as_bytes());
        hex::encode(hasher.finalize())
    }

    /// Generate a cryptographically random 32-byte hex-encoded token.
    pub fn generate_token(&self) -> String {
        let mut bytes = [0u8; 32];
        OsRng.fill_bytes(&mut bytes);
        hex::encode(bytes)
    }

    /// Generate a random alphanumeric code of length `len`, omitting ambiguous `0`, `O`, `1`, and `I` characters.
    pub fn generate_short_code(&self, len: usize) -> String {
        const ALPHABET: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
        let mut bytes = vec![0u8; len];
        OsRng.fill_bytes(&mut bytes);
        bytes
            .into_iter()
            .map(|b| ALPHABET[(b as usize) % ALPHABET.len()] as char)
            .collect()
    }

    /// Draw a cryptographically uniform 6-digit numeric verification code (`000000`–`999999`).
    ///
    /// Pure 6-digit codes match Gmail's "Copy code" summary card and mobile OTP autofill while
    /// remaining protected by the stored [`MagicLinkOptions`] lockout (5 wrong codes per 15 minutes by default).
    fn generate_magic_link_code() -> String {
        const RANGE: u32 = 1_000_000;
        const LIMIT: u32 = (u32::MAX / RANGE) * RANGE;
        let mut bytes = [0u8; 4];
        loop {
            OsRng.fill_bytes(&mut bytes);
            let draw = u32::from_le_bytes(bytes);
            if draw < LIMIT {
                return format!("{:06}", draw % RANGE);
            }
        }
    }

    /// Compute a domain-separated hex-encoded HMAC-SHA256 signature over `"slabs:v1:{domain}\0{payload}"`.
    pub fn sign_with_domain(&self, domain: &str, payload: &str) -> String {
        let mut mac = HmacSha256::new_from_slice(self.secret_key.as_bytes())
            .expect("HMAC accepts keys of any size");
        mac.update(b"slabs:v1:");
        mac.update(domain.as_bytes());
        mac.update(b"\0");
        mac.update(payload.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }

    /// Verify a domain-separated hex-encoded HMAC-SHA256 signature in constant time.
    ///
    /// Checks the active `secret_key` first, then any configured previous keys from
    /// [`Auth::with_previous_secret_keys`] (`SLABS_PREVIOUS_SECRET_KEYS`) for zero-downtime rotation.
    /// Rejects empty keys.
    pub fn verify_with_domain(&self, domain: &str, payload: &str, signature_hex: &str) -> bool {
        let Ok(sig_bytes) = hex::decode(signature_hex) else {
            return false;
        };
        std::iter::once(self.secret_key.as_str())
            .chain(self.previous_secret_keys.iter().map(String::as_str))
            .filter(|key| !key.is_empty())
            .any(|key| {
                let Ok(mut mac) = HmacSha256::new_from_slice(key.as_bytes()) else {
                    return false;
                };
                mac.update(b"slabs:v1:");
                mac.update(domain.as_bytes());
                mac.update(b"\0");
                mac.update(payload.as_bytes());
                mac.verify_slice(&sig_bytes).is_ok()
            })
    }

    /// Compute a hex-encoded HMAC-SHA256 signature for `payload` under the `"raw"` domain.
    pub fn sign(&self, payload: &str) -> String {
        self.sign_with_domain("raw", payload)
    }

    /// Verify a hex-encoded HMAC-SHA256 signature for `payload` under the `"raw"` domain in constant time.
    pub fn verify_signature(&self, payload: &str, signature_hex: &str) -> bool {
        self.verify_with_domain("raw", payload, signature_hex)
    }

    /// Mint a purpose-bound, expiring HMAC-signed token carrying `payload`.
    ///
    /// Encodes `{"p": purpose, "exp": unix_ts, "d": payload}` as URL-safe base64 without padding
    /// and appends `.<hex_hmac_sig>` signed under the `"token"` domain.
    pub fn sign_token<T: Serialize>(
        &self,
        purpose: &str,
        payload: &T,
        ttl: StdDuration,
    ) -> SlabResult<String> {
        let ttl_secs = i64::try_from(ttl.as_secs())
            .map_err(|_| SlabError::bad_request("token ttl exceeds supported range"))?;
        let exp = self
            .clock
            .now()
            .unix_timestamp()
            .checked_add(ttl_secs)
            .ok_or_else(|| SlabError::bad_request("token expiration timestamp overflow"))?;
        let envelope = SignedTokenEnvelopeRef {
            p: purpose,
            exp,
            d: payload,
        };
        let json = sqlx::types::Json(&envelope)
            .encode_to_string()
            .map_err(|e| SlabError::internal(format!("failed to serialize signed token: {e}")))?;
        let encoded = URL_SAFE_NO_PAD.encode(json.as_bytes());
        let sig = self.sign_with_domain("token", &encoded);
        Ok(format!("{encoded}.{sig}"))
    }

    /// Verify a signed token produced by [`Auth::sign_token`], enforcing purpose and expiration.
    ///
    /// Returns a uniform HTTP `401 Unauthorized` (`"invalid or expired token"`) when the format,
    /// HMAC signature, encoding, payload shape, purpose, or expiration check fails.
    pub fn verify_token<T: DeserializeOwned>(&self, purpose: &str, token: &str) -> SlabResult<T> {
        let invalid = || SlabError::unauthorized("invalid or expired token");

        let Some((encoded, sig)) = token.split_once('.') else {
            return Err(invalid());
        };
        if encoded.is_empty() || sig.is_empty() || sig.contains('.') {
            return Err(invalid());
        }
        if !self.verify_with_domain("token", encoded, sig) {
            return Err(invalid());
        }
        let raw = URL_SAFE_NO_PAD.decode(encoded).map_err(|_| invalid())?;
        let envelope = sqlx::types::Json::<SignedTokenEnvelope<T>>::decode_from_bytes(&raw)
            .map_err(|_| invalid())?
            .0;
        if envelope.p != purpose || envelope.exp <= self.clock.now().unix_timestamp() {
            return Err(invalid());
        }
        Ok(envelope.d)
    }

    // ---- Signed URLs, Signed Cookies, and Purpose-Bound AEAD Encryption ----

    /// Append an expiring HMAC-SHA256 signature (`expires=<unix>&sig=<hex>`) to a relative path
    /// or absolute URL (for example `"/downloads/blb_123"` or `"/unsubscribe?uid=usr_1"`).
    ///
    /// Signed URLs are domain-separated under `"signed_url"` and verify across key rotations via
    /// [`Auth::verify_signed_url`]. Preserves an optional `#fragment` suffix.
    pub fn sign_url(&self, path_and_query: &str, ttl: StdDuration) -> SlabResult<String> {
        let trimmed = path_and_query.trim();
        if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(SlabError::bad_request(
                "signed URL must be non-empty without whitespace or control characters",
            ));
        }
        let (base, fragment) = match trimmed.split_once('#') {
            Some((b, f)) => (b, Some(f)),
            None => (trimmed, None),
        };
        if let Some((_, query)) = base.split_once('?') {
            if query
                .split('&')
                .any(|pair| pair.starts_with("expires=") || pair.starts_with("sig="))
            {
                return Err(SlabError::bad_request(
                    "signed URL must not already contain `expires` or `sig` parameters",
                ));
            }
        }
        let ttl_secs = i64::try_from(ttl.as_secs())
            .map_err(|_| SlabError::bad_request("signed URL ttl exceeds supported range"))?;
        let exp = self
            .clock
            .now()
            .unix_timestamp()
            .checked_add(ttl_secs)
            .ok_or_else(|| SlabError::bad_request("signed URL expiration timestamp overflow"))?;
        let sep = if base.contains('?') { '&' } else { '?' };
        let unsigned = format!("{base}{sep}expires={exp}");
        let sig = self.sign_with_domain("signed_url", &unsigned);
        Ok(match fragment {
            Some(frag) => format!("{unsigned}&sig={sig}#{frag}"),
            None => format!("{unsigned}&sig={sig}"),
        })
    }

    /// Sign a relative path and prepend `base_url` (an `http://` or `https://` origin) to produce
    /// a full clickable signed URL suitable for emails and external callbacks.
    ///
    /// The HMAC signature covers the relative `path_and_query` so incoming HTTP requests (whose
    /// request target is origin-form) verify cleanly with [`Auth::verify_signed_url`] or
    /// [`Auth::verify_signed_uri`].
    ///
    /// # Errors
    ///
    /// Returns [`SlabError::BadRequest`] if `base_url` is not a valid `http://` or `https://`
    /// origin, or if `path_and_query` is invalid.
    pub fn sign_absolute_url(
        &self,
        base_url: &str,
        path_and_query: &str,
        ttl: StdDuration,
    ) -> SlabResult<String> {
        let trimmed_base = base_url.trim().trim_end_matches('/');
        let rest = trimmed_base
            .strip_prefix("https://")
            .or_else(|| trimmed_base.strip_prefix("http://"))
            .filter(|after| {
                !after.is_empty() && !after.chars().any(|c| c.is_whitespace() || c.is_control())
            })
            .ok_or_else(|| {
                SlabError::bad_request(
                    "base URL must start with http:// or https:// and include a host",
                )
            })?;
        let _ = rest;
        let trimmed_path = path_and_query.trim();
        let normalized_path = if trimmed_path.starts_with('/') {
            trimmed_path.to_owned()
        } else {
            format!("/{trimmed_path}")
        };
        let signed = self.sign_url(&normalized_path, ttl)?;
        Ok(format!("{trimmed_base}{signed}"))
    }

    fn verify_signed_target(&self, target: &str) -> bool {
        let Some((unsigned, sig)) = target.rsplit_once("&sig=") else {
            return false;
        };
        if sig.is_empty() || sig.contains('&') {
            return false;
        }
        if !self.verify_with_domain("signed_url", unsigned, sig) {
            return false;
        }
        let exp_str = unsigned
            .rsplit_once("&expires=")
            .or_else(|| unsigned.rsplit_once("?expires="))
            .map(|(_, val)| val);
        let Some(Ok(exp)) = exp_str.map(str::parse::<i64>) else {
            return false;
        };
        exp > self.clock.now().unix_timestamp()
    }

    /// Verify a URL produced by [`Auth::sign_url`] or [`Auth::sign_absolute_url`], checking the
    /// HMAC signature (including rotated previous keys) and ensuring `expires` is still in the
    /// future.
    ///
    /// When passed an absolute `http://` or `https://` URL whose signature was computed over the
    /// relative path and query, the scheme and authority are stripped before verification so both
    /// full email links and origin-form HTTP request URIs verify consistently.
    #[must_use]
    pub fn verify_signed_url(&self, uri: &str) -> bool {
        let base = uri.split('#').next().unwrap_or(uri);
        if self.verify_signed_target(base) {
            return true;
        }
        if let Some(after_scheme) = base
            .strip_prefix("https://")
            .or_else(|| base.strip_prefix("http://"))
        {
            if let Some(slash_idx) = after_scheme.find('/') {
                let path_and_query = &after_scheme[slash_idx..];
                return self.verify_signed_target(path_and_query);
            }
        }
        false
    }

    /// Verify an Axum / `http` [`http::Uri`] produced by [`Auth::sign_url`] or
    /// [`Auth::sign_absolute_url`], using its `path_and_query` component.
    #[must_use]
    pub fn verify_signed_uri(&self, uri: &http::Uri) -> bool {
        let target = uri
            .path_and_query()
            .map_or_else(|| uri.path(), http::uri::PathAndQuery::as_str);
        self.verify_signed_url(target)
    }

    /// Build a tamper-evident, expiring `HttpOnly`, `SameSite=Lax` cookie named `name` carrying
    /// `value`, bound to the cookie's own name so it cannot be replayed under a different cookie.
    pub fn sign_cookie(
        &self,
        name: &str,
        value: &str,
        ttl: StdDuration,
    ) -> SlabResult<Cookie<'static>> {
        if name.trim().is_empty() || name.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(SlabError::bad_request("invalid cookie name"));
        }
        let ttl_secs = i64::try_from(ttl.as_secs())
            .map_err(|_| SlabError::bad_request("cookie ttl exceeds supported range"))?;
        let purpose = format!("cookie:{name}");
        let signed = self.sign_token(&purpose, &value, ttl)?;
        Ok(Cookie::build((name.to_owned(), signed))
            .path("/")
            .http_only(true)
            .same_site(SameSite::Lax)
            .secure(self.cookie_secure)
            .max_age(time::Duration::seconds(ttl_secs))
            .build())
    }

    /// Verify and extract the plaintext value of a signed cookie created with [`Auth::sign_cookie`].
    ///
    /// Returns `None` if the cookie is missing, tampered with, expired, or copied from a cookie
    /// with a different name.
    #[must_use]
    pub fn verify_cookie(&self, jar: &CookieJar, name: &str) -> Option<String> {
        let raw = jar.get(name)?.value();
        let purpose = format!("cookie:{name}");
        self.verify_token::<String>(&purpose, raw).ok()
    }

    /// Build an expired removal cookie matching [`Auth::sign_cookie`] attributes (`Path=/`,
    /// `HttpOnly`, `SameSite=Lax`, and `Secure` when `cookie_secure` is enabled).
    ///
    /// Pass the returned cookie to `jar.add(...)` (or `jar.remove(...)`) to immediately expire
    /// a signed application cookie (`Max-Age=0`) in the browser.
    #[must_use]
    pub fn clear_cookie(&self, name: &str) -> Cookie<'static> {
        let mut cookie = Cookie::build((name.to_owned(), ""))
            .path("/")
            .http_only(true)
            .same_site(SameSite::Lax)
            .secure(self.cookie_secure)
            .build();
        cookie.make_removal();
        cookie
    }

    fn derive_aead_key(purpose: &str, secret_key: &str) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(b"slabs:aead:v1:");
        hasher.update(purpose.as_bytes());
        hasher.update(b"\0");
        hasher.update(secret_key.as_bytes());
        let digest = hasher.finalize();
        let mut key = [0u8; 32];
        key.copy_from_slice(&digest);
        key
    }

    /// Encrypt `plaintext` with authenticated `AES-256-GCM` using a domain-separated key derived
    /// from `purpose` and the primary secret key.
    ///
    /// Returns a self-contained string formatted as `v1.<base64url(nonce || ciphertext || tag)>`
    /// suitable for storing sensitive columns (OAuth tokens, API keys, TOTP seeds) in SQLite.
    pub fn encrypt_str(&self, purpose: &str, plaintext: &str) -> SlabResult<String> {
        if self.secret_key.is_empty() {
            return Err(SlabError::internal(
                "cannot encrypt without a non-empty secret key",
            ));
        }
        let key_bytes = Self::derive_aead_key(purpose, &self.secret_key);
        let unbound = UnboundKey::new(&AES_256_GCM, &key_bytes)
            .map_err(|_| SlabError::internal("failed to initialize AEAD key"))?;
        let key = LessSafeKey::new(unbound);

        let mut nonce_bytes = [0u8; NONCE_LEN];
        OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::assume_unique_for_key(nonce_bytes);

        let mut in_out = plaintext.as_bytes().to_vec();
        key.seal_in_place_append_tag(nonce, Aad::from(purpose.as_bytes()), &mut in_out)
            .map_err(|_| SlabError::internal("AEAD encryption failed"))?;

        let mut combined = Vec::with_capacity(NONCE_LEN + in_out.len());
        combined.extend_from_slice(&nonce_bytes);
        combined.extend_from_slice(&in_out);

        Ok(format!("v1.{}", URL_SAFE_NO_PAD.encode(combined)))
    }

    /// Decrypt a ciphertext produced by [`Auth::encrypt_str`] under the same `purpose`.
    ///
    /// Checks the primary secret key first and then any configured `SLABS_PREVIOUS_SECRET_KEYS`
    /// for zero-downtime key rotation. Returns a uniform error on tampering, wrong purpose,
    /// wrong key, or malformed input.
    pub fn decrypt_str(&self, purpose: &str, ciphertext: &str) -> SlabResult<String> {
        let invalid = || SlabError::bad_request("invalid or corrupted ciphertext");
        let Some(encoded) = ciphertext.strip_prefix("v1.") else {
            return Err(invalid());
        };
        let raw = URL_SAFE_NO_PAD.decode(encoded).map_err(|_| invalid())?;
        if raw.len() < NONCE_LEN + AES_256_GCM.tag_len() {
            return Err(invalid());
        }
        let nonce_bytes: [u8; NONCE_LEN] = raw[..NONCE_LEN].try_into().map_err(|_| invalid())?;
        let sealed = &raw[NONCE_LEN..];

        for candidate_key in std::iter::once(self.secret_key.as_str())
            .chain(self.previous_secret_keys.iter().map(String::as_str))
            .filter(|k| !k.is_empty())
        {
            let key_bytes = Self::derive_aead_key(purpose, candidate_key);
            let Ok(unbound) = UnboundKey::new(&AES_256_GCM, &key_bytes) else {
                continue;
            };
            let key = LessSafeKey::new(unbound);
            let mut buf = sealed.to_vec();
            let nonce = Nonce::assume_unique_for_key(nonce_bytes);
            if let Ok(plain) = key.open_in_place(nonce, Aad::from(purpose.as_bytes()), &mut buf) {
                return String::from_utf8(plain.to_vec()).map_err(|_| invalid());
            }
        }
        Err(invalid())
    }

    // ---- Browser Sessions ----

    /// Insert a new browser session inside an existing SQLite transaction and return its cookie.
    ///
    /// Rejects `ttl_days` outside `1..=365`.
    pub async fn create_session_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        user_id: &str,
        role: &str,
        ttl_days: i64,
    ) -> SlabResult<(Session, Cookie<'static>)> {
        if !(1..=365).contains(&ttl_days) {
            return Err(SlabError::bad_request(
                "session ttl_days must be between 1 and 365",
            ));
        }

        let session_id = id::new("ses");
        let raw_token = self.generate_token();
        let token_hash = self.hash_token(&raw_token);
        let now = self.clock.now();
        let expires = now
            .checked_add(Duration::days(ttl_days))
            .ok_or_else(|| SlabError::bad_request("session expiration timestamp overflow"))?;
        let now_str = format_rfc3339(now);
        let expires_str = format_rfc3339(expires);

        sqlx::query(
            "INSERT INTO slabs_sessions (id, user_id, role, token_hash, expires_at, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&session_id)
        .bind(user_id)
        .bind(role)
        .bind(&token_hash)
        .bind(&expires_str)
        .bind(&now_str)
        .execute(&mut **tx)
        .await?;

        let cookie = self.build_session_cookie_with_ttl(raw_token, ttl_days);
        let session = Session {
            id: session_id,
            user_id: user_id.to_string(),
            role: role.to_string(),
            expires_at: expires_str,
            created_at: now_str,
        };
        Ok((session, cookie))
    }

    /// Create and persist a new browser session in its own transaction and return its cookie.
    pub async fn create_session(
        &self,
        user_id: &str,
        role: &str,
        ttl_days: i64,
    ) -> SlabResult<(Session, Cookie<'static>)> {
        let mut tx = self.db()?.begin().await?;
        let res = self
            .create_session_in_tx(&mut tx, user_id, role, ttl_days)
            .await?;
        tx.commit().await?;
        Ok(res)
    }

    /// Atomically revoke any existing session cookie in `jar` (checking both `__Host-slabs_session`
    /// and `slabs_session`) and create a new session inside an open `SQLite` transaction.
    ///
    /// Use this on sign-in, sign-up, password reset, or role changes to prevent session fixation
    /// while keeping session rotation atomic with surrounding domain writes.
    pub async fn rotate_session_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        jar: &CookieJar,
        user_id: &str,
        role: &str,
        ttl_days: i64,
    ) -> SlabResult<(Session, Cookie<'static>)> {
        if !(1..=365).contains(&ttl_days) {
            return Err(SlabError::bad_request(
                "session ttl_days must be between 1 and 365",
            ));
        }

        for cookie_name in [HOST_SESSION_COOKIE_NAME, SESSION_COOKIE_NAME] {
            if let Some(cookie) = jar.get(cookie_name) {
                let old_raw = cookie.value();
                if !old_raw.is_empty() {
                    let old_hash = self.hash_token(old_raw);
                    sqlx::query("DELETE FROM slabs_sessions WHERE token_hash = ?")
                        .bind(&old_hash)
                        .execute(&mut **tx)
                        .await?;
                }
            }
        }

        self.create_session_in_tx(tx, user_id, role, ttl_days).await
    }

    /// Atomically revoke an existing session token (if present) and create a new session in a single transaction.
    ///
    /// Use this on authentication or privilege changes to prevent session fixation.
    pub async fn rotate_session(
        &self,
        old_raw_token: &str,
        user_id: &str,
        role: &str,
        ttl_days: i64,
    ) -> SlabResult<(Session, Cookie<'static>)> {
        let mut tx = self.db()?.begin().await?;
        if !old_raw_token.is_empty() {
            let old_hash = self.hash_token(old_raw_token);
            sqlx::query("DELETE FROM slabs_sessions WHERE token_hash = ?")
                .bind(&old_hash)
                .execute(&mut *tx)
                .await?;
        }
        let res = self
            .create_session_in_tx(&mut tx, user_id, role, ttl_days)
            .await?;
        tx.commit().await?;
        Ok(res)
    }

    /// Look up the active, unexpired [`Session`] for the request's cookie jar, if present.
    pub async fn optional_session(&self, jar: &CookieJar) -> SlabResult<Option<Session>> {
        let Some(cookie) = jar.get(self.session_cookie_name()) else {
            return Ok(None);
        };
        let token_hash = self.hash_token(cookie.value());
        let now_str = self.clock.now_rfc3339();

        let session: Option<Session> = sqlx::query_as(
            "SELECT id, user_id, role, expires_at, created_at
             FROM slabs_sessions
             WHERE token_hash = ? AND expires_at > ?",
        )
        .bind(&token_hash)
        .bind(&now_str)
        .fetch_optional(self.db()?.reader())
        .await?;

        Ok(session)
    }

    /// Require a valid browser session from `jar`, failing with HTTP 401 if unauthenticated.
    pub async fn require_session(&self, jar: &CookieJar) -> SlabResult<Session> {
        self.optional_session(jar)
            .await?
            .ok_or_else(|| SlabError::unauthorized("authentication required"))
    }

    /// Require a valid browser session with the `"admin"` role, failing with HTTP 401 or 403 otherwise.
    pub async fn require_admin(&self, jar: &CookieJar) -> SlabResult<Session> {
        let session = self.require_session(jar).await?;
        if session.role != "admin" {
            return Err(SlabError::forbidden("administrator role required"));
        }
        Ok(session)
    }

    /// Delete the current session from the database (if present) and return a removal cookie.
    pub async fn destroy_session(&self, jar: &CookieJar) -> SlabResult<Cookie<'static>> {
        if let Some(cookie) = jar.get(self.session_cookie_name()) {
            let token_hash = self.hash_token(cookie.value());
            sqlx::query("DELETE FROM slabs_sessions WHERE token_hash = ?")
                .bind(&token_hash)
                .execute(self.db()?.pool())
                .await?;
        }
        Ok(self.clear_session_cookie())
    }

    /// Delete all active browser sessions belonging to `user_id` and return the number of sessions removed.
    pub async fn destroy_user_sessions(&self, user_id: &str) -> SlabResult<u64> {
        let res = sqlx::query("DELETE FROM slabs_sessions WHERE user_id = ?")
            .bind(user_id)
            .execute(self.db()?.pool())
            .await?;
        Ok(res.rows_affected())
    }

    /// Delete every browser session (`slabs_sessions`) belonging to `user_id` inside an open
    /// `SQLite` transaction and return the number of rows removed.
    ///
    /// Use this when a password changes or an account loses access, so every signed-in browser
    /// is signed out in the same transaction as the user update. The count includes expired
    /// sessions that hourly housekeeping has not deleted yet.
    ///
    /// # Security
    ///
    /// - Revocation takes effect when `tx` commits. Every request reads its session from
    ///   `slabs_sessions` and nothing caches sessions in memory, so a deleted session fails its
    ///   next auth guard. A request already past its guard runs to completion.
    /// - This also deletes the session that made the request. To keep that browser signed in,
    ///   call [`Auth::create_session_in_tx`] in the same transaction and send its cookie.
    /// - Sessions are not the only credential. On a password change, also call
    ///   [`Auth::revoke_magic_links_in_tx`] so an unused sign-in code cannot open a new session,
    ///   and decide whether to call [`Auth::revoke_access_tokens_for_user_in_tx`].
    pub async fn revoke_sessions_for_user_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        user_id: &str,
    ) -> SlabResult<u64> {
        let res = sqlx::query("DELETE FROM slabs_sessions WHERE user_id = ?")
            .bind(user_id)
            .execute(&mut **tx)
            .await?;
        Ok(res.rows_affected())
    }

    /// Delete all browser sessions (`slabs_sessions`) and personal access tokens
    /// (`slabs_access_tokens`) belonging to `user_id` inside an open `SQLite` transaction.
    ///
    /// Returns the total number of revoked session and access-token rows. Use this on password
    /// changes, account deactivation, or privilege revocation so every active credential is
    /// invalidated atomically with the user update. Call
    /// [`Auth::revoke_sessions_for_user_in_tx`] and
    /// [`Auth::revoke_access_tokens_for_user_in_tx`] instead when you need the two counts
    /// separately or want to keep the tokens.
    pub async fn revoke_all_for_user_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        user_id: &str,
    ) -> SlabResult<u64> {
        let sessions = self.revoke_sessions_for_user_in_tx(tx, user_id).await?;
        let tokens = self
            .revoke_access_tokens_for_user_in_tx(tx, user_id)
            .await?;
        Ok(sessions.saturating_add(tokens))
    }

    /// Invalidate all pending magic links (`slabs_magic_links`) for `email` across all purposes
    /// inside an open `SQLite` transaction.
    ///
    /// Normalizes `email` with `trim().to_lowercase()` to match [`Auth::issue_magic_link`] and
    /// returns the number of codes that stopped working. Rows inside an open failure window are
    /// expired instead of deleted, so revoking never clears a wrong-code lockout.
    pub async fn revoke_magic_links_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        email: &str,
    ) -> SlabResult<u64> {
        let email_lower = email.trim().to_lowercase();
        let now_str = self.clock.now_rfc3339();
        // A fixed past instant, not `now`, so no consumer clock reading can still accept the code.
        let expired = sqlx::query(
            "UPDATE slabs_magic_links SET expires_at = ?
             WHERE email = ? AND failures_reset_at > ? AND expires_at > ?",
        )
        .bind(REVOKED_MAGIC_LINK_EXPIRES_AT)
        .bind(&email_lower)
        .bind(&now_str)
        .bind(&now_str)
        .execute(&mut **tx)
        .await?;
        let deleted = sqlx::query(
            "DELETE FROM slabs_magic_links
             WHERE email = ? AND (failures_reset_at IS NULL OR failures_reset_at <= ?)",
        )
        .bind(&email_lower)
        .bind(&now_str)
        .execute(&mut **tx)
        .await?;
        Ok(expired
            .rows_affected()
            .saturating_add(deleted.rows_affected()))
    }

    /// Delete all expired session rows from `slabs_sessions` and return the number of rows removed.
    pub async fn cleanup_expired_sessions(&self) -> SlabResult<u64> {
        let now_str = self.clock.now_rfc3339();
        let res = sqlx::query("DELETE FROM slabs_sessions WHERE expires_at <= ?")
            .bind(&now_str)
            .execute(self.db()?.pool())
            .await?;
        Ok(res.rows_affected())
    }

    /// Build an `HttpOnly`, `SameSite=Lax` session cookie carrying `raw_token` with an explicit `Max-Age` in days (clamped to `1..=365`).
    pub fn build_session_cookie_with_ttl(
        &self,
        raw_token: impl Into<String>,
        ttl_days: i64,
    ) -> Cookie<'static> {
        let clamped_days = ttl_days.clamp(1, 365);
        Cookie::build((self.session_cookie_name(), raw_token.into()))
            .path("/")
            .http_only(true)
            .same_site(SameSite::Lax)
            .secure(self.cookie_secure)
            .max_age(time::Duration::days(clamped_days))
            .build()
    }

    /// Build an `HttpOnly`, `SameSite=Lax` session cookie carrying `raw_token` with a default 30-day `Max-Age`.
    pub fn build_session_cookie(&self, raw_token: impl Into<String>) -> Cookie<'static> {
        self.build_session_cookie_with_ttl(raw_token, DEFAULT_SESSION_TTL_DAYS)
    }

    /// Build an expired removal cookie that clears the browser session cookie.
    #[must_use]
    pub fn clear_session_cookie(&self) -> Cookie<'static> {
        self.clear_cookie(self.session_cookie_name())
    }

    // ---- Passwordless Magic Links (extracted from Fizzy) ----

    fn hash_magic_link_code_with_key(
        key: &str,
        email_lower: &str,
        purpose: &str,
        code: &str,
    ) -> String {
        let mut mac =
            HmacSha256::new_from_slice(key.as_bytes()).expect("HMAC accepts keys of any size");
        mac.update(b"slabs:v1:magic_link\0");
        mac.update(email_lower.as_bytes());
        mac.update(b"\0");
        mac.update(purpose.as_bytes());
        mac.update(b"\0");
        mac.update(code.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }

    fn hash_magic_link_code(&self, email_lower: &str, purpose: &str, code: &str) -> String {
        Self::hash_magic_link_code_with_key(&self.secret_key, email_lower, purpose, code)
    }

    /// Issue an expiring 6-digit numeric magic link code (`000000`–`999999`) bound to `(email, purpose)` and store its keyed HMAC digest in `slabs_magic_links`.
    ///
    /// Uses the default [`MagicLinkOptions`] lockout (5 wrong codes per 15 minutes). Call
    /// [`Auth::issue_magic_link_with`] to tune the attempt budget or lockout window per purpose.
    /// Rejects `ttl_minutes` outside `1..=1440`.
    pub async fn issue_magic_link(
        &self,
        email: &str,
        purpose: &str,
        ttl_minutes: i64,
    ) -> SlabResult<MagicLinkIssued> {
        self.issue_magic_link_with(
            email,
            purpose,
            MagicLinkOptions {
                ttl_minutes,
                ..MagicLinkOptions::default()
            },
        )
        .await
    }

    /// Issue a 6-digit magic link code with an explicit expiry, attempt budget, and lockout window.
    ///
    /// Replaces any prior pending code for `(email, purpose)` in one transaction. An active failure
    /// count carries over to the new row, so requesting a fresh code neither resets nor lifts a
    /// lockout. Rejects values outside the ranges documented on [`MagicLinkOptions`].
    pub async fn issue_magic_link_with(
        &self,
        email: &str,
        purpose: &str,
        options: MagicLinkOptions,
    ) -> SlabResult<MagicLinkIssued> {
        let MagicLinkOptions {
            ttl_minutes,
            max_attempts,
            lockout_minutes,
        } = options;
        if !(1..=1440).contains(&ttl_minutes) {
            return Err(SlabError::bad_request(
                "magic link ttl_minutes must be between 1 and 1440",
            ));
        }
        if !(1..=100).contains(&max_attempts) {
            return Err(SlabError::bad_request(
                "magic link max_attempts must be between 1 and 100",
            ));
        }
        if !(1..=1440).contains(&lockout_minutes) {
            return Err(SlabError::bad_request(
                "magic link lockout_minutes must be between 1 and 1440",
            ));
        }

        let link_id = id::new("mlk");
        let code = Self::generate_magic_link_code();
        let email = email.trim().to_lowercase();
        let code_hash = self.hash_magic_link_code(&email, purpose, &code);
        let now = self.clock.now();
        let expires = now
            .checked_add(Duration::minutes(ttl_minutes))
            .ok_or_else(|| SlabError::bad_request("magic link expiration timestamp overflow"))?;
        let expires_at = format_rfc3339(expires);
        let created_at = format_rfc3339(now);

        let mut tx = self.db()?.begin().await?;
        let carried: Option<(i64, String)> = sqlx::query_as(
            "SELECT failed_attempts, failures_reset_at FROM slabs_magic_links
             WHERE email = ? AND purpose = ? AND failures_reset_at > ?
             ORDER BY failed_attempts DESC
             LIMIT 1",
        )
        .bind(&email)
        .bind(purpose)
        .bind(&created_at)
        .fetch_optional(&mut *tx)
        .await?;
        let (failed_attempts, failures_reset_at) =
            carried.map_or((0, None), |(count, reset_at)| (count, Some(reset_at)));

        sqlx::query("DELETE FROM slabs_magic_links WHERE email = ? AND purpose = ?")
            .bind(&email)
            .bind(purpose)
            .execute(&mut *tx)
            .await?;

        sqlx::query(
            "INSERT INTO slabs_magic_links
                (id, email, purpose, code_hash, expires_at, created_at,
                 failed_attempts, max_attempts, lockout_secs, failures_reset_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&link_id)
        .bind(&email)
        .bind(purpose)
        .bind(&code_hash)
        .bind(&expires_at)
        .bind(&created_at)
        .bind(failed_attempts)
        .bind(i64::from(max_attempts))
        .bind(lockout_minutes * 60)
        .bind(failures_reset_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        Ok(MagicLinkIssued {
            id: link_id,
            email,
            purpose: purpose.to_string(),
            code,
            expires_at,
        })
    }

    /// Count one wrong code against every row for `(email, purpose)` inside `tx`.
    ///
    /// Starts a new window when the previous one has ended. Reaching `max_attempts` expires the
    /// pending code immediately; the row stays until `failures_reset_at` so the lockout holds.
    async fn record_magic_link_failure(
        tx: &mut Transaction<'_, Sqlite>,
        email_lower: &str,
        purpose: &str,
        now: OffsetDateTime,
    ) -> SlabResult<()> {
        let now_str = format_rfc3339(now);
        let rows: Vec<(String, String, i64, i64, i64, Option<String>)> = sqlx::query_as(
            "SELECT id, expires_at, failed_attempts, max_attempts, lockout_secs, failures_reset_at
             FROM slabs_magic_links
             WHERE email = ? AND purpose = ?",
        )
        .bind(email_lower)
        .bind(purpose)
        .fetch_all(&mut **tx)
        .await?;

        for (id, expires_at, failed_attempts, max_attempts, lockout_secs, reset_at) in rows {
            let window_open = reset_at.as_deref().is_some_and(|at| at > now_str.as_str());
            let (failed_attempts, reset_at) = if window_open {
                (failed_attempts.saturating_add(1), reset_at)
            } else {
                let reset = now
                    .checked_add(Duration::seconds(lockout_secs))
                    .ok_or_else(|| SlabError::internal("magic link lockout timestamp overflow"))?;
                (1, Some(format_rfc3339(reset)))
            };
            let expires_at = if failed_attempts >= max_attempts && expires_at > now_str {
                now_str.clone()
            } else {
                expires_at
            };
            sqlx::query(
                "UPDATE slabs_magic_links
                 SET failed_attempts = ?, failures_reset_at = ?, expires_at = ?
                 WHERE id = ?",
            )
            .bind(failed_attempts)
            .bind(reset_at)
            .bind(expires_at)
            .bind(id)
            .execute(&mut **tx)
            .await?;
        }
        Ok(())
    }

    /// Atomically consume a valid, unexpired magic link code bound to `email` and `purpose`.
    ///
    /// Returns `Ok(Some(MagicLinkConsumed))` on success, or `Ok(None)` if the code is invalid,
    /// expired, mismatched, or locked out. Wrong codes are counted on the `slabs_magic_links` row
    /// inside a `BEGIN IMMEDIATE` transaction, so the lockout from [`MagicLinkOptions`] survives
    /// restarts, holds across processes, and cannot be raced by parallel guesses. A locked-out
    /// pair returns `Ok(None)` like any wrong code, so responses never reveal whether an account
    /// exists.
    pub async fn consume_magic_link(
        &self,
        email: &str,
        purpose: &str,
        raw_code: &str,
    ) -> SlabResult<Option<MagicLinkConsumed>> {
        let email_lower = email.trim().to_lowercase();
        let sanitized: String = raw_code
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        // Read the clock only after BEGIN IMMEDIATE holds the write lock, so a revoke or failure
        // that committed while this call waited is judged against a time after it.
        let mut tx = self.db()?.begin().await?;
        let now = self.clock.now();
        let now_str = format_rfc3339(now);
        let locked: Option<(i64,)> = sqlx::query_as(
            "SELECT 1 FROM slabs_magic_links
             WHERE email = ? AND purpose = ?
               AND failures_reset_at > ? AND failed_attempts >= max_attempts
             LIMIT 1",
        )
        .bind(&email_lower)
        .bind(purpose)
        .bind(&now_str)
        .fetch_optional(&mut *tx)
        .await?;
        if locked.is_some() {
            tx.rollback().await?;
            return Ok(None);
        }

        if !sanitized.is_empty() {
            for candidate_key in std::iter::once(self.secret_key.as_str())
                .chain(self.previous_secret_keys.iter().map(String::as_str))
                .filter(|k| !k.is_empty())
            {
                let code_hash = Self::hash_magic_link_code_with_key(
                    candidate_key,
                    &email_lower,
                    purpose,
                    &sanitized,
                );
                let consumed: Option<(String, String, String)> = sqlx::query_as(
                    "DELETE FROM slabs_magic_links
                     WHERE email = ? AND purpose = ? AND code_hash = ? AND expires_at > ?
                     RETURNING id, email, purpose",
                )
                .bind(&email_lower)
                .bind(purpose)
                .bind(&code_hash)
                .bind(&now_str)
                .fetch_optional(&mut *tx)
                .await?;
                if let Some((id, email, purpose)) = consumed {
                    tx.commit().await?;
                    return Ok(Some(MagicLinkConsumed { id, email, purpose }));
                }
            }
        }

        Self::record_magic_link_failure(&mut tx, &email_lower, purpose, now).await?;
        tx.commit().await?;
        Ok(None)
    }

    /// Delete expired magic link rows whose lockout window has also ended, and return the number of rows removed.
    pub async fn cleanup_expired_magic_links(&self) -> SlabResult<u64> {
        let now_str = self.clock.now_rfc3339();
        let res = sqlx::query(
            "DELETE FROM slabs_magic_links
             WHERE expires_at <= ? AND (failures_reset_at IS NULL OR failures_reset_at <= ?)",
        )
        .bind(&now_str)
        .bind(&now_str)
        .execute(self.db()?.pool())
        .await?;
        Ok(res.rows_affected())
    }

    // ---- Personal Access Tokens / Bearer Auth (extracted from Fizzy for CLIs & Agents) ----

    /// Issue a personal access token prefixed with `slb_` inside an open `SQLite` transaction.
    ///
    /// Validates `permission` (`"read"` or `"write"`), optional `ttl_days` (`1..=3650`), and
    /// optional `scope` (trimmed; non-empty when `Some`), atomically enforces
    /// [`IssueAccessTokenOptions::max_active_for_user`] inside `tx` (returning `409 Conflict` when
    /// reached), and stores only the SHA-256 hex digest in `slabs_access_tokens`.
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors issue_access_token_with_expiry with explicit tx and options struct"
    )]
    pub async fn issue_access_token_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        user_id: &str,
        role: &str,
        description: &str,
        permission: &str,
        options: IssueAccessTokenOptions<'_>,
    ) -> SlabResult<AccessTokenIssued> {
        if permission != "read" && permission != "write" {
            return Err(SlabError::validation(
                "permission",
                "must be \"read\" or \"write\"",
            ));
        }

        let scope = match options.scope {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err(SlabError::bad_request("access token scope cannot be empty"));
                }
                Some(trimmed.to_owned())
            }
            None => None,
        };

        let now = self.clock.now();
        let created_at = format_rfc3339(now);
        let expires_at = match options.ttl_days {
            Some(days) => {
                if !(1..=3650).contains(&days) {
                    return Err(SlabError::bad_request(
                        "access token ttl_days must be between 1 and 3650",
                    ));
                }
                let exp = now.checked_add(Duration::days(days)).ok_or_else(|| {
                    SlabError::bad_request("access token expiration timestamp overflow")
                })?;
                Some(format_rfc3339(exp))
            }
            None => None,
        };

        if let Some(max_active) = options.max_active_for_user {
            let (active_count,): (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM slabs_access_tokens
                 WHERE user_id = ? AND (expires_at IS NULL OR expires_at > ?)",
            )
            .bind(user_id)
            .bind(&created_at)
            .fetch_one(&mut **tx)
            .await?;
            if u64::try_from(active_count).unwrap_or(0) >= max_active {
                return Err(SlabError::conflict(format!(
                    "maximum active personal access tokens reached ({max_active})"
                )));
            }
        }

        let token_id = id::new("pat");
        let raw_token = format!("slb_{}", self.generate_token());
        let token_hash = self.hash_token(&raw_token);

        sqlx::query(
            "INSERT INTO slabs_access_tokens
                (id, user_id, role, description, permission, scope, token_hash, expires_at, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&token_id)
        .bind(user_id)
        .bind(role)
        .bind(description)
        .bind(permission)
        .bind(&scope)
        .bind(&token_hash)
        .bind(&expires_at)
        .bind(&created_at)
        .execute(&mut **tx)
        .await?;

        Ok(AccessTokenIssued {
            id: token_id,
            user_id: user_id.to_string(),
            description: description.to_string(),
            permission: permission.to_string(),
            scope,
            token: raw_token,
        })
    }

    /// Issue a personal access token prefixed with `slb_` and optional expiration in days.
    ///
    /// Validates that `permission` is `"read"` or `"write"`, and stores only the SHA-256 hex digest.
    pub async fn issue_access_token_with_expiry(
        &self,
        user_id: &str,
        role: &str,
        description: &str,
        permission: &str,
        ttl_days: Option<i64>,
    ) -> SlabResult<AccessTokenIssued> {
        let mut tx = self.db()?.begin().await?;
        let issued = self
            .issue_access_token_in_tx(
                &mut tx,
                user_id,
                role,
                description,
                permission,
                IssueAccessTokenOptions {
                    scope: None,
                    ttl_days,
                    max_active_for_user: None,
                },
            )
            .await?;
        tx.commit().await?;
        Ok(issued)
    }

    /// Issue a non-expiring personal access token prefixed with `slb_` and store its SHA-256 hash in `slabs_access_tokens`.
    ///
    /// Validates that `permission` is `"read"` or `"write"`.
    pub async fn issue_access_token(
        &self,
        user_id: &str,
        role: &str,
        description: &str,
        permission: &str,
    ) -> SlabResult<AccessTokenIssued> {
        self.issue_access_token_with_expiry(user_id, role, description, permission, None)
            .await
    }

    /// List all active (non-expired) personal access tokens belonging to `user_id`, newest first.
    pub async fn list_access_tokens(&self, user_id: &str) -> SlabResult<Vec<AccessTokenRecord>> {
        let now_str = self.clock.now_rfc3339();
        let rows: Vec<AccessTokenRecord> = sqlx::query_as(
            "SELECT id, user_id, role, description, permission, scope, last_used_at, expires_at, created_at
             FROM slabs_access_tokens
             WHERE user_id = ? AND (expires_at IS NULL OR expires_at > ?)
             ORDER BY created_at DESC, id DESC",
        )
        .bind(user_id)
        .bind(&now_str)
        .fetch_all(self.db()?.reader())
        .await?;
        Ok(rows)
    }

    /// Fetch one active (non-expired) personal access token owned by `user_id`.
    pub async fn get_access_token(
        &self,
        token_id: &str,
        user_id: &str,
    ) -> SlabResult<Option<AccessTokenRecord>> {
        let now_str = self.clock.now_rfc3339();
        let row: Option<AccessTokenRecord> = sqlx::query_as(
            "SELECT id, user_id, role, description, permission, scope, last_used_at, expires_at, created_at
             FROM slabs_access_tokens
             WHERE id = ? AND user_id = ? AND (expires_at IS NULL OR expires_at > ?)",
        )
        .bind(token_id)
        .bind(user_id)
        .bind(&now_str)
        .fetch_optional(self.db()?.reader())
        .await?;
        Ok(row)
    }

    /// Rename an active (non-expired) personal access token owned by `user_id` inside an open
    /// transaction, returning `Ok(true)` if a row was updated.
    pub async fn rename_access_token_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        token_id: &str,
        user_id: &str,
        description: &str,
    ) -> SlabResult<bool> {
        let now_str = self.clock.now_rfc3339();
        let res = sqlx::query(
            "UPDATE slabs_access_tokens
             SET description = ?
             WHERE id = ? AND user_id = ? AND (expires_at IS NULL OR expires_at > ?)",
        )
        .bind(description)
        .bind(token_id)
        .bind(user_id)
        .bind(&now_str)
        .execute(&mut **tx)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Revoke a personal access token owned by `user_id` inside an open transaction, returning
    /// `Ok(true)` if a row was deleted.
    pub async fn revoke_access_token_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        token_id: &str,
        user_id: &str,
    ) -> SlabResult<bool> {
        let res = sqlx::query("DELETE FROM slabs_access_tokens WHERE id = ? AND user_id = ?")
            .bind(token_id)
            .bind(user_id)
            .execute(&mut **tx)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Revoke a personal access token owned by `user_id`, returning `Ok(true)` if a row was deleted.
    pub async fn revoke_access_token(&self, token_id: &str, user_id: &str) -> SlabResult<bool> {
        let res = sqlx::query("DELETE FROM slabs_access_tokens WHERE id = ? AND user_id = ?")
            .bind(token_id)
            .bind(user_id)
            .execute(self.db()?.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Delete every personal access token bound to `scope` inside an open transaction (for example
    /// when deleting an organization or workspace) and return the number of rows removed.
    pub async fn revoke_access_tokens_for_scope_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        scope: &str,
    ) -> SlabResult<u64> {
        let res = sqlx::query("DELETE FROM slabs_access_tokens WHERE scope = ?")
            .bind(scope)
            .execute(&mut **tx)
            .await?;
        Ok(res.rows_affected())
    }

    /// Delete every personal access token owned by `user_id` and bound to `scope` inside an open
    /// transaction (for example when removing a member from an organization) and return the number
    /// of rows removed.
    pub async fn revoke_user_access_tokens_for_scope_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        user_id: &str,
        scope: &str,
    ) -> SlabResult<u64> {
        let res = sqlx::query("DELETE FROM slabs_access_tokens WHERE user_id = ? AND scope = ?")
            .bind(user_id)
            .bind(scope)
            .execute(&mut **tx)
            .await?;
        Ok(res.rows_affected())
    }

    /// Delete every personal access token (`slabs_access_tokens`) belonging to `user_id` inside
    /// an open `SQLite` transaction and return the number of rows removed.
    ///
    /// The count includes expired tokens, which stay in the table until something deletes them.
    /// Use [`Auth::count_active_access_tokens`] before the transaction for the number of tokens
    /// that still work.
    ///
    /// # Security
    ///
    /// - Revocation takes effect when `tx` commits. [`Auth::optional_auth`] reads the token row
    ///   on every Bearer request and nothing caches tokens in memory, so a deleted token gets
    ///   HTTP 401 on its next request. A request already past its guard runs to completion.
    /// - Every integration that uses one of these tokens stops working. On a routine password
    ///   change, let the user choose. When the account may be compromised, revoke them.
    pub async fn revoke_access_tokens_for_user_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        user_id: &str,
    ) -> SlabResult<u64> {
        let res = sqlx::query("DELETE FROM slabs_access_tokens WHERE user_id = ?")
            .bind(user_id)
            .execute(&mut **tx)
            .await?;
        Ok(res.rows_affected())
    }

    /// Count the personal access tokens belonging to `user_id` that can still authenticate.
    ///
    /// A token counts when its `expires_at` is empty or later than this [`Auth`]'s clock, the
    /// same rule [`Auth::optional_auth`] applies. Use it to word a choice such as "Also delete my
    /// 3 personal access tokens" before calling [`Auth::revoke_access_tokens_for_user_in_tx`].
    ///
    /// Reads from the reader pool, so call it before opening a write transaction. In-memory test
    /// databases share one connection between both pools, so a call made while a transaction is
    /// open waits for that connection.
    pub async fn count_active_access_tokens(&self, user_id: &str) -> SlabResult<u64> {
        let now_str = self.clock.now_rfc3339();
        let (count,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM slabs_access_tokens
             WHERE user_id = ? AND (expires_at IS NULL OR expires_at > ?)",
        )
        .bind(user_id)
        .bind(&now_str)
        .fetch_one(self.db()?.reader())
        .await?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    /// Authenticate via `Authorization: Bearer <token>` or the session cookie.
    ///
    /// Returns `Ok(None)` for anonymous requests or expired browser session cookies.
    /// When an explicit `Authorization: Bearer` header is present, this method validates only
    /// that token on the read pool (debouncing `last_used_at` writes to at most once every 5
    /// minutes), never falls back to a session cookie, and returns [`SlabError::Unauthorized`]
    /// if the token is empty, invalid, expired, or revoked.
    pub async fn optional_auth(
        &self,
        jar: &CookieJar,
        headers: &HeaderMap,
    ) -> SlabResult<Option<Principal>> {
        #[derive(sqlx::FromRow)]
        struct AccessTokenAuthRow {
            id: String,
            user_id: String,
            role: String,
            permission: String,
            scope: Option<String>,
            last_used_at: Option<String>,
        }

        if let Some(auth_hdr) = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
        {
            let trimmed = auth_hdr.trim();
            let bearer_token = if trimmed.eq_ignore_ascii_case("bearer") {
                Some("")
            } else {
                trimmed
                    .get(..7)
                    .filter(|prefix| prefix.eq_ignore_ascii_case("bearer "))
                    .map(|_| trimmed[7..].trim())
            };

            if let Some(raw_token) = bearer_token {
                if raw_token.is_empty() {
                    return Err(SlabError::unauthorized("invalid or expired Bearer token"));
                }

                let token_hash = self.hash_token(raw_token);
                let now = self.clock.now();
                let now_str = format_rfc3339(now);

                let db = self.db()?;
                let row: Option<AccessTokenAuthRow> = sqlx::query_as(
                    "SELECT id, user_id, role, permission, scope, last_used_at
                     FROM slabs_access_tokens
                     WHERE token_hash = ? AND (expires_at IS NULL OR expires_at > ?)",
                )
                .bind(&token_hash)
                .bind(&now_str)
                .fetch_optional(db.reader())
                .await?;

                if let Some(row) = row {
                    let should_update_last_used = match row.last_used_at.as_deref() {
                        None => true,
                        Some(ts) => OffsetDateTime::parse(ts, &Rfc3339).map_or(true, |parsed| {
                            (now - parsed).whole_seconds() >= ACCESS_TOKEN_LAST_USED_DEBOUNCE_SECS
                        }),
                    };

                    if should_update_last_used {
                        let _ = sqlx::query(
                            "UPDATE slabs_access_tokens SET last_used_at = ? WHERE id = ?",
                        )
                        .bind(&now_str)
                        .bind(&row.id)
                        .execute(db.pool())
                        .await;
                    }

                    return Ok(Some(Principal {
                        user_id: row.user_id,
                        role: row.role,
                        auth_kind: "bearer".to_string(),
                        permission: row.permission,
                        scope: row.scope,
                    }));
                }
                return Err(SlabError::unauthorized("invalid or expired Bearer token"));
            }
        }

        if let Some(session) = self.optional_session(jar).await? {
            return Ok(Some(Principal {
                user_id: session.user_id,
                role: session.role,
                auth_kind: "session".to_string(),
                permission: "write".to_string(),
                scope: None,
            }));
        }

        Ok(None)
    }

    /// Require authentication via either session cookie or `Authorization: Bearer` token.
    pub async fn require_auth(
        &self,
        jar: &CookieJar,
        headers: &HeaderMap,
    ) -> SlabResult<Principal> {
        self.optional_auth(jar, headers).await?.ok_or_else(|| {
            SlabError::unauthorized("authentication required (session cookie or Bearer token)")
        })
    }

    /// Require an authenticated [`Principal`] with `"write"` permission.
    pub async fn require_write_auth(
        &self,
        jar: &CookieJar,
        headers: &HeaderMap,
    ) -> SlabResult<Principal> {
        let principal = self.require_auth(jar, headers).await?;
        if principal.permission != "write" {
            return Err(SlabError::forbidden(
                "access token does not have write permission",
            ));
        }
        Ok(principal)
    }
}

/// Scope-bound view over [`Auth`] created by [`Auth::scoped`].
///
/// Binds newly issued personal access tokens to `scope` and scopes listing and revocation helpers
/// without requiring a side table or raw SQL against `slabs_access_tokens`.
#[derive(Debug, Clone)]
pub struct ScopedAuth {
    auth: Auth,
    scope: String,
}

impl ScopedAuth {
    /// Return the scope identifier bound to this auth handle.
    #[must_use]
    pub fn scope(&self) -> &str {
        &self.scope
    }

    /// Issue a personal access token bound to this scope inside an open `SQLite` transaction.
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors Auth::issue_access_token_in_tx with scope fixed by ScopedAuth"
    )]
    pub async fn issue_access_token_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        user_id: &str,
        role: &str,
        description: &str,
        permission: &str,
        ttl_days: Option<i64>,
        max_active_for_user: Option<u64>,
    ) -> SlabResult<AccessTokenIssued> {
        self.auth
            .issue_access_token_in_tx(
                tx,
                user_id,
                role,
                description,
                permission,
                IssueAccessTokenOptions {
                    scope: Some(&self.scope),
                    ttl_days,
                    max_active_for_user,
                },
            )
            .await
    }

    /// List all active (non-expired) personal access tokens owned by `user_id` and bound to this
    /// scope, newest first.
    pub async fn list_access_tokens(&self, user_id: &str) -> SlabResult<Vec<AccessTokenRecord>> {
        let now_str = self.auth.clock.now_rfc3339();
        let rows: Vec<AccessTokenRecord> = sqlx::query_as(
            "SELECT id, user_id, role, description, permission, scope, last_used_at, expires_at, created_at
             FROM slabs_access_tokens
             WHERE user_id = ? AND scope = ? AND (expires_at IS NULL OR expires_at > ?)
             ORDER BY created_at DESC, id DESC",
        )
        .bind(user_id)
        .bind(&self.scope)
        .bind(&now_str)
        .fetch_all(self.auth.db()?.reader())
        .await?;
        Ok(rows)
    }

    /// Delete every personal access token bound to this scope inside an open transaction.
    pub async fn revoke_access_tokens_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
    ) -> SlabResult<u64> {
        self.auth
            .revoke_access_tokens_for_scope_in_tx(tx, &self.scope)
            .await
    }

    /// Delete every personal access token owned by `user_id` and bound to this scope inside an
    /// open transaction.
    pub async fn revoke_user_access_tokens_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        user_id: &str,
    ) -> SlabResult<u64> {
        self.auth
            .revoke_user_access_tokens_for_scope_in_tx(tx, user_id, &self.scope)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct InvitePayload {
        user_id: String,
        org_id: String,
    }

    fn test_auth() -> Auth {
        Auth::for_signing("unit-test-secret-key-for-signed-tokens", false)
    }

    async fn db_auth(cookie_secure: bool) -> (Db, Auth) {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let auth = Auth::new(
            db.clone(),
            "unit-test-secret-key-for-db-auth",
            cookie_secure,
        );
        (db, auth)
    }

    /// Sessions and access tokens written while Slabs used chrono keep their stored text, so
    /// expiry checks, the expired-session sweep, and the `last_used_at` debounce must still read
    /// those rows correctly.
    #[tokio::test]
    async fn rows_stored_before_the_move_to_time_still_expire_and_debounce() {
        let (db, auth) = db_auth(false).await;
        let auth = auth.with_clock(Clock::fixed(time::macros::datetime!(
            2030-01-02 03:04:05.5 UTC
        )));

        // `expires_at` exactly as chrono's `to_rfc3339_opts(SecondsFormat::Micros, true)` wrote it.
        for (raw, expires_at) in [
            ("live", "2030-01-02T03:04:05.500001Z"),
            ("expired_now", "2030-01-02T03:04:05.500000Z"),
            ("expired_yesterday", "2030-01-01T03:04:05.500000Z"),
        ] {
            sqlx::query(
                "INSERT INTO slabs_sessions (id, user_id, role, token_hash, expires_at, created_at)
                 VALUES (?, 'usr_1', 'member', ?, ?, '2029-12-01T00:00:00.000000Z')",
            )
            .bind(id::new("ses"))
            .bind(auth.hash_token(raw))
            .bind(expires_at)
            .execute(db.pool())
            .await
            .unwrap();
        }
        let jar =
            |raw: &str| CookieJar::new().add(Cookie::new(SESSION_COOKIE_NAME, raw.to_owned()));
        let live = auth.optional_session(&jar("live")).await.unwrap().unwrap();
        assert_eq!(live.expires_at, "2030-01-02T03:04:05.500001Z");
        assert!(auth
            .optional_session(&jar("expired_now"))
            .await
            .unwrap()
            .is_none());
        assert!(auth
            .optional_session(&jar("expired_yesterday"))
            .await
            .unwrap()
            .is_none());
        assert_eq!(auth.cleanup_expired_sessions().await.unwrap(), 2);

        // `last_used_at` written by Slabs (`...Z`) or by an app that bound chrono values through
        // sqlx (`+00:00`). Only a use five or more minutes ago is rewritten.
        for (token_id, raw, last_used_at) in [
            ("tok_recent", "recent", "2030-01-02T03:00:05.500001Z"),
            (
                "tok_recent_sqlx",
                "recent_sqlx",
                "2030-01-02T03:00:06+00:00",
            ),
            ("tok_stale", "stale", "2030-01-02T02:59:05.500000Z"),
        ] {
            sqlx::query(
                "INSERT INTO slabs_access_tokens
                     (id, user_id, role, permission, token_hash, last_used_at, expires_at, created_at)
                 VALUES (?, 'usr_1', 'member', 'write', ?, ?, '2030-02-01T00:00:00.000000Z',
                         '2029-12-01T00:00:00.000000Z')",
            )
            .bind(token_id)
            .bind(auth.hash_token(raw))
            .bind(last_used_at)
            .execute(db.pool())
            .await
            .unwrap();
            let mut headers = HeaderMap::new();
            headers.insert(
                header::AUTHORIZATION,
                format!("Bearer {raw}").parse().unwrap(),
            );
            let principal = auth
                .optional_auth(&CookieJar::new(), &headers)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(principal.auth_kind, "bearer");
        }
        let last_used: Vec<(String, String)> =
            sqlx::query_as("SELECT id, last_used_at FROM slabs_access_tokens ORDER BY id")
                .fetch_all(db.reader())
                .await
                .unwrap();
        assert_eq!(
            last_used,
            [
                (
                    "tok_recent".to_owned(),
                    "2030-01-02T03:00:05.500001Z".to_owned()
                ),
                (
                    "tok_recent_sqlx".to_owned(),
                    "2030-01-02T03:00:06+00:00".to_owned()
                ),
                (
                    "tok_stale".to_owned(),
                    "2030-01-02T03:04:05.500000Z".to_owned()
                ),
            ]
        );
    }

    #[tokio::test]
    async fn async_argon2id_hashes_verifies_and_enforces_limits() {
        let auth = test_auth();
        let hash = auth.hash_password("correct-horse-battery").await.unwrap();
        assert!(hash.starts_with("$argon2id$"));

        assert!(auth
            .verify_password("correct-horse-battery", &hash)
            .await
            .unwrap());
        assert!(!auth.verify_password("wrong-password", &hash).await.unwrap());

        // Constant-time verify handles both Some and None without erroring.
        assert!(auth
            .verify_password_constant_time("correct-horse-battery", Some(&hash))
            .await
            .unwrap());
        assert!(!auth
            .verify_password_constant_time("correct-horse-battery", None)
            .await
            .unwrap());

        // Non-Argon2id algorithm string must be rejected.
        let argon2i_hash = hash.replacen("$argon2id$", "$argon2i$", 1);
        assert!(!auth
            .verify_password("correct-horse-battery", &argon2i_hash)
            .await
            .unwrap());

        // Passwords over 1024 bytes are rejected with 400 Bad Request.
        let oversized = "a".repeat(1025);
        assert_eq!(
            auth.hash_password(&oversized)
                .await
                .unwrap_err()
                .status_code(),
            http::StatusCode::BAD_REQUEST
        );
        assert_eq!(
            auth.verify_password(&oversized, &hash)
                .await
                .unwrap_err()
                .status_code(),
            http::StatusCode::BAD_REQUEST
        );
        assert_eq!(
            auth.verify_password_constant_time(&oversized, None)
                .await
                .unwrap_err()
                .status_code(),
            http::StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn validate_password_len_and_hash_password_share_the_byte_cap() {
        let auth = test_auth();
        let at_cap = "é".repeat(MAX_PASSWORD_BYTES / 2);
        let over_cap = format!("{at_cap}é");
        assert_eq!(at_cap.len(), MAX_PASSWORD_BYTES);

        let mut v = slabs_core::Validate::new();
        v.password_len("password", &at_cap, 8, MAX_PASSWORD_BYTES);
        assert!(v.is_empty());
        assert!(auth.hash_password(&at_cap).await.is_ok());

        let mut v = slabs_core::Validate::new();
        v.password_len("password", &over_cap, 8, MAX_PASSWORD_BYTES);
        assert!(!v.is_empty());
        assert_eq!(
            auth.hash_password(&over_cap)
                .await
                .unwrap_err()
                .status_code(),
            http::StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn scoped_and_transactional_access_token_lifecycle() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let clock = Clock::fixed(time::macros::datetime!(2030-01-01 00:00 UTC));
        let auth = Auth::new(db.clone(), "test-secret-key-at-least-32-bytes-long", false)
            .with_clock(clock.clone());

        let org_a = auth.scoped("org_a");
        let org_b = auth.scoped("org_b");

        let mut tx = db.begin().await.unwrap();
        let tok_a = org_a
            .issue_access_token_in_tx(
                &mut tx,
                "usr_1",
                "admin",
                "CI A",
                "write",
                Some(30),
                Some(2),
            )
            .await
            .unwrap();
        assert_eq!(tok_a.scope.as_deref(), Some("org_a"));

        let tok_b = org_b
            .issue_access_token_in_tx(&mut tx, "usr_1", "member", "CI B", "read", None, Some(2))
            .await
            .unwrap();
        assert_eq!(tok_b.scope.as_deref(), Some("org_b"));

        // Third token exceeds max_active_for_user = 2 across all scopes.
        let cap_err = org_a
            .issue_access_token_in_tx(&mut tx, "usr_1", "admin", "Third", "read", None, Some(2))
            .await
            .unwrap_err();
        assert_eq!(cap_err.status_code(), http::StatusCode::CONFLICT);
        tx.commit().await.unwrap();

        // Principal carries scope on Bearer auth and None on session auth.
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {}", tok_a.token).parse().unwrap(),
        );
        let principal = auth
            .require_auth(&CookieJar::new(), &headers)
            .await
            .unwrap();
        assert_eq!(principal.scope.as_deref(), Some("org_a"));

        // List all tokens vs list scoped tokens.
        assert_eq!(auth.list_access_tokens("usr_1").await.unwrap().len(), 2);
        assert_eq!(org_a.list_access_tokens("usr_1").await.unwrap().len(), 1);
        assert_eq!(
            auth.get_access_token(&tok_a.id, "usr_1")
                .await
                .unwrap()
                .unwrap()
                .description,
            "CI A"
        );

        // Rename inside a transaction.
        let mut tx = db.begin().await.unwrap();
        assert!(auth
            .rename_access_token_in_tx(&mut tx, &tok_a.id, "usr_1", "Nightly A")
            .await
            .unwrap());
        assert!(!auth
            .rename_access_token_in_tx(&mut tx, &tok_a.id, "usr_other", "Nope")
            .await
            .unwrap());
        tx.commit().await.unwrap();
        assert_eq!(
            auth.get_access_token(&tok_a.id, "usr_1")
                .await
                .unwrap()
                .unwrap()
                .description,
            "Nightly A"
        );

        // Revoke user tokens for org_a leaves org_b untouched.
        let mut tx = db.begin().await.unwrap();
        assert_eq!(
            org_a
                .revoke_user_access_tokens_in_tx(&mut tx, "usr_1")
                .await
                .unwrap(),
            1
        );
        tx.commit().await.unwrap();
        assert_eq!(auth.list_access_tokens("usr_1").await.unwrap().len(), 1);
        assert_eq!(org_b.list_access_tokens("usr_1").await.unwrap().len(), 1);

        // Revoke all tokens for org_b clears the remaining token.
        let mut tx = db.begin().await.unwrap();
        assert_eq!(org_b.revoke_access_tokens_in_tx(&mut tx).await.unwrap(), 1);
        tx.commit().await.unwrap();
        assert!(auth.list_access_tokens("usr_1").await.unwrap().is_empty());
    }

    #[test]
    fn domain_separated_hmac_prevents_cross_domain_reuse() {
        let auth = test_auth();
        let raw_sig = auth.sign("payload");
        assert!(auth.verify_signature("payload", &raw_sig));
        assert!(auth.verify_with_domain("raw", "payload", &raw_sig));
        assert!(!auth.verify_with_domain("token", "payload", &raw_sig));
        assert!(!auth.verify_with_domain("magic_link", "payload", &raw_sig));

        let token_sig = auth.sign_with_domain("token", "payload");
        assert_ne!(raw_sig, token_sig);
        assert!(auth.verify_with_domain("token", "payload", &token_sig));
        assert!(!auth.verify_signature("payload", &token_sig));
    }

    #[test]
    fn sign_and_verify_token_roundtrip_and_uniform_errors() {
        let auth = test_auth();
        let payload = InvitePayload {
            user_id: "usr_01".to_string(),
            org_id: "org_42".to_string(),
        };

        let token = auth
            .sign_token("invite", &payload, StdDuration::from_secs(300))
            .unwrap();
        let decoded: InvitePayload = auth.verify_token("invite", &token).unwrap();
        assert_eq!(decoded, payload);

        // Wrong purpose, tampered signature, bad format, and expired tokens all return uniform 401.
        let wrong_purpose = auth
            .verify_token::<InvitePayload>("other", &token)
            .unwrap_err();
        let (encoded, sig) = token.split_once('.').unwrap();
        let flipped = if sig.starts_with('a') { 'b' } else { 'a' };
        let tampered_tok = format!("{encoded}.{flipped}{}", &sig[1..]);
        let tampered = auth
            .verify_token::<InvitePayload>("invite", &tampered_tok)
            .unwrap_err();
        let bad_fmt = auth
            .verify_token::<InvitePayload>("invite", "not-a-token")
            .unwrap_err();
        let expired_tok = auth
            .sign_token("invite", &payload, StdDuration::ZERO)
            .unwrap();
        let expired = auth
            .verify_token::<InvitePayload>("invite", &expired_tok)
            .unwrap_err();

        for err in [wrong_purpose, tampered, bad_fmt, expired] {
            assert_eq!(err.status_code(), http::StatusCode::UNAUTHORIZED);
            assert_eq!(err.to_string(), "unauthorized: invalid or expired token");
        }
    }

    #[tokio::test]
    async fn session_cookie_prefix_rotation_and_cleanup() {
        let (_db, secure_auth) = db_auth(true).await;
        assert_eq!(secure_auth.session_cookie_name(), "__Host-slabs_session");

        let (ses1, cookie1) = secure_auth
            .create_session("usr_1", "member", 7)
            .await
            .unwrap();
        assert_eq!(cookie1.name(), "__Host-slabs_session");
        assert_eq!(cookie1.secure(), Some(true));
        assert_eq!(cookie1.max_age(), Some(time::Duration::days(7)));

        let jar1 = CookieJar::new().add(cookie1.clone());
        let fetched = secure_auth.optional_session(&jar1).await.unwrap().unwrap();
        assert_eq!(fetched.id, ses1.id);

        // Rotate invalidates old session and creates a new one atomically.
        let (ses2, cookie2) = secure_auth
            .rotate_session(cookie1.value(), "usr_1", "admin", 14)
            .await
            .unwrap();
        assert_ne!(ses1.id, ses2.id);
        assert!(secure_auth.optional_session(&jar1).await.unwrap().is_none());

        let jar2 = CookieJar::new().add(cookie2);
        let fetched2 = secure_auth.optional_session(&jar2).await.unwrap().unwrap();
        assert_eq!(fetched2.role, "admin");

        // Reject invalid TTLs.
        assert!(secure_auth
            .create_session("usr_1", "member", 0)
            .await
            .is_err());
        assert!(secure_auth
            .create_session("usr_1", "member", 366)
            .await
            .is_err());

        // Destroy all sessions for user.
        let removed = secure_auth.destroy_user_sessions("usr_1").await.unwrap();
        assert_eq!(removed, 1);
        assert!(secure_auth.optional_session(&jar2).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn magic_link_binds_email_purpose_and_locks_out_after_five_failures() {
        let (_db, auth) = db_auth(false).await;
        let issued = auth
            .issue_magic_link("Alice@Example.com", "sign_in", 15)
            .await
            .unwrap();

        // Debug redacts the code.
        let dbg = format!("{issued:?}");
        assert!(!dbg.contains(&issued.code));
        assert!(dbg.contains("[REDACTED]"));

        // Wrong email or wrong purpose fails to consume the valid code.
        assert!(auth
            .consume_magic_link("bob@example.com", "sign_in", &issued.code)
            .await
            .unwrap()
            .is_none());
        assert!(auth
            .consume_magic_link("alice@example.com", "reset_password", &issued.code)
            .await
            .unwrap()
            .is_none());

        // 5 failed attempts for (alice@example.com, sign_in) lock out and delete the pending code.
        for _ in 0..5 {
            assert!(auth
                .consume_magic_link("alice@example.com", "sign_in", "ZZZZZZ")
                .await
                .unwrap()
                .is_none());
        }
        // Now even the real code is rejected because the lockout deleted it.
        assert!(auth
            .consume_magic_link("alice@example.com", "sign_in", &issued.code)
            .await
            .unwrap()
            .is_none());

        // A separate email/purpose still succeeds when matching email, purpose, and code.
        let issued2 = auth
            .issue_magic_link("charlie@example.com", "sign_in", 15)
            .await
            .unwrap();
        let consumed = auth
            .consume_magic_link("CHARLIE@example.com", "sign_in", &issued2.code)
            .await
            .unwrap()
            .expect("valid code should consume");
        assert_eq!(consumed.email, "charlie@example.com");
        assert_eq!(consumed.purpose, "sign_in");

        // Replaying the same code fails (single-use).
        assert!(auth
            .consume_magic_link("charlie@example.com", "sign_in", &issued2.code)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn issued_magic_link_code_is_six_ascii_digits() {
        let (_db, auth) = db_auth(false).await;
        for n in 0..100 {
            let issued = auth
                .issue_magic_link(&format!("digit-{n}@example.com"), "sign_in", 15)
                .await
                .unwrap();
            assert_eq!(issued.code.len(), 6);
            assert!(
                issued.code.chars().all(|c| c.is_ascii_digit()),
                "issued code {} is not 6 ASCII digits",
                issued.code
            );
        }
    }

    #[tokio::test]
    async fn access_token_validates_permission_expiry_revocation_and_debug_redaction() {
        let (_db, auth) = db_auth(false).await;

        assert!(auth
            .issue_access_token("usr_1", "member", "bad", "admin")
            .await
            .is_err());

        let issued = auth
            .issue_access_token_with_expiry("usr_1", "member", "cli", "read", Some(7))
            .await
            .unwrap();
        let dbg = format!("{issued:?}");
        assert!(!dbg.contains(&issued.token));
        assert!(dbg.contains("[REDACTED]"));

        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {}", issued.token).parse().unwrap(),
        );
        let jar = CookieJar::new();
        let principal = auth.optional_auth(&jar, &headers).await.unwrap().unwrap();
        assert_eq!(principal.user_id, "usr_1");
        assert_eq!(principal.permission, "read");

        // Wrong owner cannot revoke token.
        assert!(!auth.revoke_access_token(&issued.id, "usr_2").await.unwrap());
        assert!(auth.revoke_access_token(&issued.id, "usr_1").await.unwrap());
        assert!(matches!(
            auth.optional_auth(&jar, &headers).await,
            Err(SlabError::Unauthorized(_))
        ));
    }

    #[tokio::test]
    async fn optional_auth_rejects_invalid_bearer_and_never_falls_back_to_session_cookie() {
        let (_db, auth) = db_auth(false).await;
        let (_session, session_cookie) = auth.create_session("usr_1", "member", 7).await.unwrap();
        let jar = CookieJar::new().add(session_cookie);

        // Anonymous request returns Ok(None).
        assert!(auth
            .optional_auth(&CookieJar::new(), &HeaderMap::new())
            .await
            .unwrap()
            .is_none());

        // Session cookie works when no Bearer header is sent.
        let from_cookie = auth
            .optional_auth(&jar, &HeaderMap::new())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(from_cookie.user_id, "usr_1");
        assert_eq!(from_cookie.auth_kind, "session");

        // Invalid or empty Bearer headers fail closed with 401 even when a valid session cookie is present.
        for raw_header in ["Bearer slb_invalid_token", "bearer   ", "Bearer"] {
            let mut headers = HeaderMap::new();
            headers.insert(header::AUTHORIZATION, raw_header.parse().unwrap());
            assert!(
                matches!(
                    auth.optional_auth(&jar, &headers).await,
                    Err(SlabError::Unauthorized(_))
                ),
                "expected 401 for Authorization: {raw_header:?}"
            );
            assert!(matches!(
                auth.optional_auth(&CookieJar::new(), &headers).await,
                Err(SlabError::Unauthorized(_))
            ));
        }

        // Non-Bearer Authorization headers do not block session cookie resolution.
        let mut basic_headers = HeaderMap::new();
        basic_headers.insert(header::AUTHORIZATION, "Basic dXNlcjpwYXNz".parse().unwrap());
        let with_basic = auth
            .optional_auth(&jar, &basic_headers)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(with_basic.user_id, "usr_1");
        assert_eq!(with_basic.auth_kind, "session");
    }

    #[tokio::test]
    async fn rotate_session_in_tx_replaces_host_and_plain_cookies_atomically() {
        let (db, secure_auth) = db_auth(true).await;
        let plain_auth = Auth::new(db.clone(), "unit-test-secret-key-for-db-auth", false);

        let (host_ses, host_cookie) = secure_auth
            .create_session("usr_1", "member", 7)
            .await
            .unwrap();
        let (plain_ses, plain_cookie) = plain_auth
            .create_session("usr_1", "member", 7)
            .await
            .unwrap();

        let jar_both = CookieJar::new()
            .add(host_cookie.clone())
            .add(plain_cookie.clone());

        // Rolled-back rotation keeps old sessions alive.
        let mut rollback_tx = db.begin().await.unwrap();
        let _ = secure_auth
            .rotate_session_in_tx(&mut rollback_tx, &jar_both, "usr_1", "admin", 14)
            .await
            .unwrap();
        rollback_tx.rollback().await.unwrap();
        assert!(secure_auth
            .optional_session(&CookieJar::new().add(host_cookie.clone()))
            .await
            .unwrap()
            .is_some());
        assert!(plain_auth
            .optional_session(&CookieJar::new().add(plain_cookie.clone()))
            .await
            .unwrap()
            .is_some());

        // Committed rotation deletes both old cookies and activates the new session.
        let mut tx = db.begin().await.unwrap();
        let (new_ses, new_cookie) = secure_auth
            .rotate_session_in_tx(&mut tx, &jar_both, "usr_1", "admin", 14)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        assert_ne!(new_ses.id, host_ses.id);
        assert_ne!(new_ses.id, plain_ses.id);
        assert!(secure_auth
            .optional_session(&CookieJar::new().add(host_cookie))
            .await
            .unwrap()
            .is_none());
        assert!(plain_auth
            .optional_session(&CookieJar::new().add(plain_cookie))
            .await
            .unwrap()
            .is_none());

        let new_jar = CookieJar::new().add(new_cookie);
        let active = secure_auth
            .optional_session(&new_jar)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(active.id, new_ses.id);
        assert_eq!(active.role, "admin");
    }

    #[tokio::test]
    async fn revoke_all_for_user_in_tx_deletes_sessions_and_access_tokens_only_for_target_user() {
        let (db, auth) = db_auth(false).await;

        let (_, c1) = auth
            .create_session("usr_target", "member", 7)
            .await
            .unwrap();
        let (_, c2) = auth
            .create_session("usr_target", "member", 7)
            .await
            .unwrap();
        let pat = auth
            .issue_access_token("usr_target", "member", "cli", "write")
            .await
            .unwrap();

        let (_, other_cookie) = auth.create_session("usr_other", "member", 7).await.unwrap();
        let other_pat = auth
            .issue_access_token("usr_other", "member", "cli", "write")
            .await
            .unwrap();

        let mut tx = db.begin().await.unwrap();
        let revoked = auth
            .revoke_all_for_user_in_tx(&mut tx, "usr_target")
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(revoked, 3);

        // Target user's sessions and bearer tokens are all revoked.
        assert!(auth
            .optional_session(&CookieJar::new().add(c1))
            .await
            .unwrap()
            .is_none());
        assert!(auth
            .optional_session(&CookieJar::new().add(c2))
            .await
            .unwrap()
            .is_none());
        let mut target_headers = HeaderMap::new();
        target_headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {}", pat.token).parse().unwrap(),
        );
        assert!(matches!(
            auth.optional_auth(&CookieJar::new(), &target_headers).await,
            Err(SlabError::Unauthorized(_))
        ));

        // Other user's session and bearer token remain valid.
        assert!(auth
            .optional_session(&CookieJar::new().add(other_cookie))
            .await
            .unwrap()
            .is_some());
        let mut other_headers = HeaderMap::new();
        other_headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {}", other_pat.token).parse().unwrap(),
        );
        assert!(auth
            .optional_auth(&CookieJar::new(), &other_headers)
            .await
            .unwrap()
            .is_some());
    }

    #[test]
    fn previous_secret_keys_verify_rotated_tokens_and_cookies() {
        let old_key = "old-secret-key-at-least-thirty-two-bytes-1111";
        let new_key = "new-secret-key-at-least-thirty-two-bytes-2222";
        let old_auth = Auth::for_signing(old_key, false);

        let old_sig = old_auth.sign_with_domain("flash:v1", "payload");
        let old_token = old_auth
            .sign_token("invite", &"usr_1", StdDuration::from_secs(300))
            .unwrap();

        let rotated =
            Auth::for_signing(new_key, false).with_previous_secret_keys(vec![old_key.to_string()]);
        assert!(rotated.verify_with_domain("flash:v1", "payload", &old_sig));
        assert_eq!(
            rotated
                .verify_token::<String>("invite", &old_token)
                .unwrap(),
            "usr_1"
        );

        // New signatures use the new primary key, not the previous key.
        let new_sig = rotated.sign_with_domain("flash:v1", "payload");
        assert_ne!(new_sig, old_sig);
        assert!(!old_auth.verify_with_domain("flash:v1", "payload", &new_sig));
        assert!(rotated.verify_with_domain("flash:v1", "payload", &new_sig));

        // Unknown keys still fail verification.
        let unrelated = Auth::for_signing("unrelated-secret-key-at-least-32-bytes!", false);
        assert!(!unrelated.verify_with_domain("flash:v1", "payload", &old_sig));

        // Empty secret key never verifies.
        let empty = Auth::for_signing("", false);
        let empty_sig = empty.sign_with_domain("raw", "hello");
        assert!(!empty.verify_with_domain("raw", "hello", &empty_sig));
    }

    #[test]
    fn sign_and_verify_url_cookie_and_aead_encryption_with_rotation() {
        let clock = Clock::system();
        let old_key = "old-secret-key-at-least-thirty-two-bytes-1111";
        let new_key = "new-secret-key-at-least-thirty-two-bytes-2222";
        let old_auth = Auth::for_signing(old_key, true).with_clock(clock.clone());
        let rotated = Auth::for_signing(new_key, true)
            .with_clock(clock.clone())
            .with_previous_secret_keys(vec![old_key.to_string()]);

        // Signed URLs roundtrip, preserve fragments, reject tampering, support rotation, and expire.
        let signed_url = old_auth
            .sign_url(
                "/downloads/blb_1?fmt=pdf#page=2",
                StdDuration::from_secs(60),
            )
            .unwrap();
        assert!(signed_url.contains("fmt=pdf&expires="));
        assert!(signed_url.ends_with("#page=2"));
        assert!(old_auth.verify_signed_url(&signed_url));
        assert!(rotated.verify_signed_url(&signed_url));
        assert!(!rotated.verify_signed_url(&signed_url.replace("blb_1", "blb_2")));

        // Signed cookies bind to their cookie name and survive key rotation.
        let cookie = old_auth
            .sign_cookie("prefs", "compact", StdDuration::from_secs(60))
            .unwrap();
        assert_eq!(cookie.secure(), Some(true));
        let jar = CookieJar::new().add(cookie.clone());
        assert_eq!(
            rotated.verify_cookie(&jar, "prefs").as_deref(),
            Some("compact")
        );
        let stolen_cookie = Cookie::build(("other", cookie.value().to_string())).build();
        let stolen_jar = CookieJar::new().add(stolen_cookie);
        assert!(rotated.verify_cookie(&stolen_jar, "other").is_none());

        // AEAD encryption roundtrips, uses random nonces, rejects wrong purpose/tampering, and rotates.
        let ct1 = old_auth
            .encrypt_str("oauth_token", "gho_secret_123")
            .unwrap();
        let ct2 = old_auth
            .encrypt_str("oauth_token", "gho_secret_123")
            .unwrap();
        assert!(ct1.starts_with("v1."));
        assert_ne!(ct1, ct2);
        assert_eq!(
            old_auth.decrypt_str("oauth_token", &ct1).unwrap(),
            "gho_secret_123"
        );
        assert_eq!(
            rotated.decrypt_str("oauth_token", &ct1).unwrap(),
            "gho_secret_123"
        );
        assert!(rotated.decrypt_str("wrong_purpose", &ct1).is_err());
        let mut tampered = ct1.clone();
        tampered.push('A');
        assert!(rotated.decrypt_str("oauth_token", &tampered).is_err());

        // Advancing clock expires signed URLs and signed cookies.
        clock.advance(StdDuration::from_secs(120));
        assert!(!rotated.verify_signed_url(&signed_url));
        assert!(rotated.verify_cookie(&jar, "prefs").is_none());
    }

    #[tokio::test]
    async fn magic_link_supports_key_rotation_and_clock_expiry_of_lockout() {
        let clock = Clock::system();
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();

        let old_key = "old-secret-key-at-least-thirty-two-bytes-aaaa";
        let new_key = "new-secret-key-at-least-thirty-two-bytes-bbbb";
        let old_auth = Auth::new(db.clone(), old_key, false).with_clock(clock.clone());
        let issued = old_auth
            .issue_magic_link("rot@example.com", "sign_in", 30)
            .await
            .unwrap();

        let rotated = Auth::new(db, new_key, false)
            .with_clock(clock.clone())
            .with_previous_secret_keys(vec![old_key.to_string()]);
        let consumed = rotated
            .consume_magic_link("rot@example.com", "sign_in", &issued.code)
            .await
            .unwrap();
        assert!(consumed.is_some());

        // Lockout expires deterministically when injectable clock advances past 15 minutes.
        rotated
            .issue_magic_link("lock@example.com", "sign_in", 30)
            .await
            .unwrap();
        for _ in 0..5 {
            assert!(rotated
                .consume_magic_link("lock@example.com", "sign_in", "BAD000")
                .await
                .unwrap()
                .is_none());
        }
        let fresh = rotated
            .issue_magic_link("lock@example.com", "sign_in", 30)
            .await
            .unwrap();
        assert!(rotated
            .consume_magic_link("lock@example.com", "sign_in", &fresh.code)
            .await
            .unwrap()
            .is_none());
        clock.advance(StdDuration::from_mins(16));
        let ok = rotated
            .consume_magic_link("lock@example.com", "sign_in", &fresh.code)
            .await
            .unwrap();
        assert!(ok.is_some());
    }

    #[tokio::test]
    async fn magic_link_lockout_survives_restart_and_reissue() {
        let clock = Clock::system();
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let key = "restart-secret-key-at-least-thirty-two-bytes";

        let before = Auth::new(db.clone(), key, false).with_clock(clock.clone());
        before
            .issue_magic_link("dana@example.com", "sign_in", 15)
            .await
            .unwrap();
        for _ in 0..4 {
            assert!(before
                .consume_magic_link("dana@example.com", "sign_in", "000000")
                .await
                .unwrap()
                .is_none());
        }

        // A fresh code does not reset the count: one more wrong code locks the pair.
        let reissued = before
            .issue_magic_link("dana@example.com", "sign_in", 15)
            .await
            .unwrap();
        assert!(before
            .consume_magic_link("dana@example.com", "sign_in", "000000")
            .await
            .unwrap()
            .is_none());

        // A new Auth on the same database (a restart or a second machine) still sees the lockout.
        let after = Auth::new(db.clone(), key, false).with_clock(clock.clone());
        let during_lockout = after
            .issue_magic_link("dana@example.com", "sign_in", 30)
            .await
            .unwrap();
        assert!(after
            .consume_magic_link("dana@example.com", "sign_in", &reissued.code)
            .await
            .unwrap()
            .is_none());
        assert!(after
            .consume_magic_link("dana@example.com", "sign_in", &during_lockout.code)
            .await
            .unwrap()
            .is_none());

        // Cleanup keeps the locked row until the window ends, then the code issued during the
        // lockout works.
        clock.advance(StdDuration::from_mins(16));
        assert!(after
            .consume_magic_link("dana@example.com", "sign_in", &during_lockout.code)
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn revoking_magic_links_keeps_the_failure_count_and_lockout() {
        let clock = Clock::system();
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let auth = Auth::new(
            db.clone(),
            "revoke-secret-key-at-least-thirty-two-bytes",
            false,
        )
        .with_clock(clock.clone());

        let first = auth
            .issue_magic_link("erin@example.com", "sign_in", 15)
            .await
            .unwrap();
        for _ in 0..4 {
            assert!(auth
                .consume_magic_link("erin@example.com", "sign_in", "000000")
                .await
                .unwrap()
                .is_none());
        }

        // Revoking stops the pending code but keeps the count of four failures.
        let mut tx = db.begin().await.unwrap();
        let revoked = auth
            .revoke_magic_links_in_tx(&mut tx, "erin@example.com")
            .await
            .unwrap();
        assert_eq!(revoked, 1);
        tx.commit().await.unwrap();
        let (expires_at,): (String,) = sqlx::query_as(
            "SELECT expires_at FROM slabs_magic_links WHERE email = 'erin@example.com'",
        )
        .fetch_one(db.reader())
        .await
        .unwrap();
        assert_eq!(expires_at, REVOKED_MAGIC_LINK_EXPIRES_AT);
        assert!(auth
            .consume_magic_link("erin@example.com", "sign_in", &first.code)
            .await
            .unwrap()
            .is_none());

        // That miss was the fifth failure, so revoking and reissuing cannot unlock the pair.
        let mut tx = db.begin().await.unwrap();
        auth.revoke_magic_links_in_tx(&mut tx, "erin@example.com")
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let reissued = auth
            .issue_magic_link("erin@example.com", "sign_in", 30)
            .await
            .unwrap();
        assert!(auth
            .consume_magic_link("erin@example.com", "sign_in", &reissued.code)
            .await
            .unwrap()
            .is_none());

        clock.advance(StdDuration::from_mins(16));
        assert!(auth
            .consume_magic_link("erin@example.com", "sign_in", &reissued.code)
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn magic_link_options_tune_attempts_and_window_and_cleanup_waits_for_lockout() {
        let clock = Clock::system();
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let auth = Auth::new(
            db.clone(),
            "options-secret-key-at-least-thirty-two-bytes",
            false,
        )
        .with_clock(clock.clone());
        let strict = MagicLinkOptions {
            ttl_minutes: 5,
            max_attempts: 2,
            lockout_minutes: 60,
        };

        for bad in [
            MagicLinkOptions {
                max_attempts: 0,
                ..strict
            },
            MagicLinkOptions {
                max_attempts: 101,
                ..strict
            },
            MagicLinkOptions {
                lockout_minutes: 0,
                ..strict
            },
            MagicLinkOptions {
                ttl_minutes: 1441,
                ..strict
            },
        ] {
            assert!(auth
                .issue_magic_link_with("eve@example.com", "email_change", bad)
                .await
                .is_err());
        }

        let issued = auth
            .issue_magic_link_with("eve@example.com", "email_change", strict)
            .await
            .unwrap();
        for _ in 0..2 {
            assert!(auth
                .consume_magic_link("eve@example.com", "email_change", "111111")
                .await
                .unwrap()
                .is_none());
        }
        assert!(auth
            .consume_magic_link("eve@example.com", "email_change", &issued.code)
            .await
            .unwrap()
            .is_none());

        // The burned code expired, but the row stays until the 60-minute window ends.
        clock.advance(StdDuration::from_mins(10));
        assert_eq!(auth.cleanup_expired_magic_links().await.unwrap(), 0);
        clock.advance(StdDuration::from_mins(51));
        assert_eq!(auth.cleanup_expired_magic_links().await.unwrap(), 1);
        let fresh = auth
            .issue_magic_link_with("eve@example.com", "email_change", strict)
            .await
            .unwrap();
        assert!(auth
            .consume_magic_link("eve@example.com", "email_change", &fresh.code)
            .await
            .unwrap()
            .is_some());
    }

    #[test]
    fn sign_absolute_url_and_verify_signed_uri_handle_full_and_relative_targets() {
        let auth = Auth::for_signing("secret-key-at-least-thirty-two-bytes-long-1234", false);

        let abs = auth
            .sign_absolute_url(
                "https://beaconprobes.com/",
                "/subscribe/confirm?id=sub_1",
                StdDuration::from_secs(3600),
            )
            .unwrap();
        assert!(abs.starts_with("https://beaconprobes.com/subscribe/confirm?id=sub_1&expires="));

        // Full URL, origin-form path+query, and parsed http::Uri all verify cleanly.
        assert!(auth.verify_signed_url(&abs));
        let path_only = abs.strip_prefix("https://beaconprobes.com").unwrap();
        assert!(auth.verify_signed_url(path_only));

        let parsed_abs: http::Uri = abs.parse().unwrap();
        assert!(auth.verify_signed_uri(&parsed_abs));
        let parsed_rel: http::Uri = path_only.parse().unwrap();
        assert!(auth.verify_signed_uri(&parsed_rel));

        // Tampered signature and invalid base URLs are rejected.
        let tampered = format!("{abs}0");
        assert!(!auth.verify_signed_url(&tampered));
        assert!(auth
            .sign_absolute_url(
                "javascript:alert(1)",
                "/confirm",
                StdDuration::from_secs(60)
            )
            .is_err());
        assert!(auth
            .sign_absolute_url("https://", "/confirm", StdDuration::from_secs(60))
            .is_err());
    }

    #[test]
    fn clear_cookie_matches_sign_cookie_attributes_and_expires_immediately() {
        let auth = Auth::for_signing("secret-key-for-clear-cookie-test-32bytes", true);
        let cleared = auth.clear_cookie("active_org");
        assert_eq!(cleared.name(), "active_org");
        assert_eq!(cleared.value(), "");
        assert_eq!(cleared.path(), Some("/"));
        assert_eq!(cleared.http_only(), Some(true));
        assert_eq!(cleared.same_site(), Some(SameSite::Lax));
        assert_eq!(cleared.secure(), Some(true));
        assert_eq!(cleared.max_age(), Some(time::Duration::ZERO));

        let insecure_auth = Auth::for_signing("secret-key-for-clear-cookie-test-32bytes", false);
        assert_eq!(
            insecure_auth.clear_cookie("active_org").secure(),
            Some(false)
        );
    }

    #[tokio::test]
    async fn revoke_magic_links_in_tx_normalizes_email_and_respects_rollback() {
        let (db, auth) = db_auth(false).await;
        let sign_in = auth
            .issue_magic_link("alice@example.com", "sign_in", 15)
            .await
            .unwrap();
        let verify = auth
            .issue_magic_link("alice@example.com", "email_verify", 15)
            .await
            .unwrap();
        let bob = auth
            .issue_magic_link("bob@example.com", "sign_in", 15)
            .await
            .unwrap();

        // Rollback preserves pending magic links.
        let mut tx = db.begin().await.unwrap();
        let rolled_back = auth
            .revoke_magic_links_in_tx(&mut tx, "  ALICE@Example.com ")
            .await
            .unwrap();
        assert_eq!(rolled_back, 2);
        tx.rollback().await.unwrap();

        let (still_pending,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM slabs_magic_links WHERE email = 'alice@example.com'",
        )
        .fetch_one(db.reader())
        .await
        .unwrap();
        assert_eq!(still_pending, 2);

        // Commit removes all purposes for Alice while leaving Bob's magic link valid.
        let mut tx = db.begin().await.unwrap();
        let removed = auth
            .revoke_magic_links_in_tx(&mut tx, "  ALICE@Example.com ")
            .await
            .unwrap();
        assert_eq!(removed, 2);
        tx.commit().await.unwrap();

        assert!(auth
            .consume_magic_link("alice@example.com", "sign_in", &sign_in.code)
            .await
            .unwrap()
            .is_none());
        assert!(auth
            .consume_magic_link("alice@example.com", "email_verify", &verify.code)
            .await
            .unwrap()
            .is_none());
        assert!(auth
            .consume_magic_link("bob@example.com", "sign_in", &bob.code)
            .await
            .unwrap()
            .is_some());
    }

    fn bearer_headers(token: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {token}").parse().unwrap(),
        );
        headers
    }

    async fn session_is_active(auth: &Auth, cookie: &Cookie<'static>) -> bool {
        auth.optional_session(&CookieJar::new().add(cookie.clone()))
            .await
            .unwrap()
            .is_some()
    }

    async fn token_is_active(auth: &Auth, token: &str) -> bool {
        auth.optional_auth(&CookieJar::new(), &bearer_headers(token))
            .await
            .is_ok()
    }

    #[tokio::test]
    async fn revoke_sessions_for_user_in_tx_is_scoped_to_user_and_respects_rollback() {
        let (db, auth) = db_auth(false).await;
        let (_, target_a) = auth
            .create_session("usr_target", "member", 7)
            .await
            .unwrap();
        let (_, target_b) = auth
            .create_session("usr_target", "member", 7)
            .await
            .unwrap();
        let target_pat = auth
            .issue_access_token("usr_target", "member", "cli", "write")
            .await
            .unwrap();
        let (_, other) = auth.create_session("usr_other", "member", 7).await.unwrap();

        // Rollback keeps every session.
        let mut tx = db.begin().await.unwrap();
        let rolled_back = auth
            .revoke_sessions_for_user_in_tx(&mut tx, "usr_target")
            .await
            .unwrap();
        assert_eq!(rolled_back, 2);
        tx.rollback().await.unwrap();
        assert!(session_is_active(&auth, &target_a).await);
        assert!(session_is_active(&auth, &target_b).await);

        // Commit signs out only the target user's browsers and leaves their token working.
        let mut tx = db.begin().await.unwrap();
        let revoked = auth
            .revoke_sessions_for_user_in_tx(&mut tx, "usr_target")
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(revoked, 2);
        assert!(!session_is_active(&auth, &target_a).await);
        assert!(!session_is_active(&auth, &target_b).await);
        assert!(session_is_active(&auth, &other).await);
        assert!(token_is_active(&auth, &target_pat.token).await);

        // A second revocation finds nothing left.
        let mut tx = db.begin().await.unwrap();
        let again = auth
            .revoke_sessions_for_user_in_tx(&mut tx, "usr_target")
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(again, 0);
    }

    #[tokio::test]
    async fn revoke_access_tokens_for_user_in_tx_is_scoped_to_user_and_respects_rollback() {
        let (db, auth) = db_auth(false).await;
        let target_read = auth
            .issue_access_token("usr_target", "member", "ci", "read")
            .await
            .unwrap();
        let target_write = auth
            .issue_access_token_with_expiry("usr_target", "member", "cli", "write", Some(30))
            .await
            .unwrap();
        let (_, target_session) = auth
            .create_session("usr_target", "member", 7)
            .await
            .unwrap();
        let other_pat = auth
            .issue_access_token("usr_other", "member", "cli", "write")
            .await
            .unwrap();

        // Rollback keeps every token.
        let mut tx = db.begin().await.unwrap();
        let rolled_back = auth
            .revoke_access_tokens_for_user_in_tx(&mut tx, "usr_target")
            .await
            .unwrap();
        assert_eq!(rolled_back, 2);
        tx.rollback().await.unwrap();
        assert!(token_is_active(&auth, &target_read.token).await);
        assert!(token_is_active(&auth, &target_write.token).await);
        assert_eq!(
            auth.count_active_access_tokens("usr_target").await.unwrap(),
            2
        );

        // Commit revokes only the target user's tokens and leaves their session signed in.
        let mut tx = db.begin().await.unwrap();
        let revoked = auth
            .revoke_access_tokens_for_user_in_tx(&mut tx, "usr_target")
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(revoked, 2);
        assert!(matches!(
            auth.optional_auth(&CookieJar::new(), &bearer_headers(&target_read.token))
                .await,
            Err(SlabError::Unauthorized(_))
        ));
        assert!(!token_is_active(&auth, &target_write.token).await);
        assert!(token_is_active(&auth, &other_pat.token).await);
        assert!(session_is_active(&auth, &target_session).await);
        assert_eq!(
            auth.count_active_access_tokens("usr_target").await.unwrap(),
            0
        );
        assert_eq!(
            auth.count_active_access_tokens("usr_other").await.unwrap(),
            1
        );
    }

    #[tokio::test]
    async fn count_active_access_tokens_uses_the_auth_clock_and_skips_expired_tokens() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let clock = Clock::system();
        let auth = Auth::new(db.clone(), "unit-test-secret-key-for-db-auth", false)
            .with_clock(clock.clone());

        assert_eq!(
            auth.count_active_access_tokens("usr_target").await.unwrap(),
            0
        );

        auth.issue_access_token("usr_target", "member", "forever", "read")
            .await
            .unwrap();
        auth.issue_access_token_with_expiry("usr_target", "member", "one day", "write", Some(1))
            .await
            .unwrap();
        auth.issue_access_token_with_expiry("usr_target", "member", "ten days", "write", Some(10))
            .await
            .unwrap();
        auth.issue_access_token("usr_other", "member", "other", "write")
            .await
            .unwrap();

        assert_eq!(
            auth.count_active_access_tokens("usr_target").await.unwrap(),
            3
        );
        assert_eq!(
            auth.count_active_access_tokens("usr_other").await.unwrap(),
            1
        );

        // Two days later the one-day token has expired but is still stored.
        clock.advance(StdDuration::from_hours(2 * 24));
        assert_eq!(
            auth.count_active_access_tokens("usr_target").await.unwrap(),
            2
        );

        // Revocation deletes expired rows too, so it reports more rows than the active count.
        let mut tx = db.begin().await.unwrap();
        let revoked = auth
            .revoke_access_tokens_for_user_in_tx(&mut tx, "usr_target")
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(revoked, 3);
        assert_eq!(
            auth.count_active_access_tokens("usr_target").await.unwrap(),
            0
        );
    }

    /// Drop `check` after 1 ms, as when a client disconnects mid-login, and assert that its
    /// permit stays taken until the Argon2 work on the blocking pool finishes.
    async fn assert_dropped_check_keeps_its_permit<T>(
        auth: &Auth,
        check: impl std::future::Future<Output = T>,
    ) {
        let total = auth.password_permits.available_permits();
        let dropped = tokio::time::timeout(std::time::Duration::from_millis(1), check).await;
        assert!(
            dropped.is_err(),
            "the check should still be running after 1 ms"
        );
        assert_eq!(auth.password_permits.available_permits(), total - 1);

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
        while auth.password_permits.available_permits() < total {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the permit never came back"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn dropped_password_checks_keep_their_permit_until_the_hash_finishes() {
        let auth = test_auth();
        let hash = auth.hash_password("correct-horse-battery").await.unwrap();

        assert_dropped_check_keeps_its_permit(&auth, auth.hash_password("correct-horse-battery"))
            .await;
        assert_dropped_check_keeps_its_permit(
            &auth,
            auth.verify_password("correct-horse-battery", &hash),
        )
        .await;
        assert_dropped_check_keeps_its_permit(
            &auth,
            auth.verify_password_constant_time("correct-horse-battery", None),
        )
        .await;
    }
}
