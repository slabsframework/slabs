//! Authentication, browser sessions, magic links, personal access tokens, and HMAC signing for Slabs.
//!
//! # What this crate owns
//!
//! - Types: [`Auth`], [`Session`], [`Principal`], [`MagicLinkIssued`], [`MagicLinkConsumed`],
//!   [`AccessTokenIssued`], and [`SESSION_COOKIE_NAME`] (`"slabs_session"`).
//! - Framework SQLite tables created by `slabs_db::Db::init_system_tables`:
//!   - `slabs_sessions`: SHA-256 hashed browser session tokens, `user_id`, `role`, and `expires_at`.
//!   - `slabs_magic_links`: SHA-256 hashed 6-character verification codes, normalized `email`, `purpose`, and `expires_at`.
//!   - `slabs_access_tokens`: SHA-256 hashed `Authorization: Bearer` tokens, `user_id`, `role`, `permission`, `last_used_at`, and `expires_at`.
//! - User accounts live in your application's own `users` table in your SQL migrations. This crate does not own a `users` table.
//!
//! # Agent invariants
//!
//! - Put an explicit auth guard on line 1 of every protected slab handler. Do not rely on hidden middleware or callbacks.
//!   - [`Auth::require_session`]: requires a valid `slabs_session` cookie (HTTP 401 when missing or expired).
//!   - [`Auth::require_admin`]: requires a valid session with `role == "admin"` (HTTP 401 or 403).
//!   - [`Auth::require_auth`]: accepts either `Authorization: Bearer <token>` or a `slabs_session` cookie (HTTP 401).
//!   - [`Auth::require_write_auth`]: requires [`Auth::require_auth`] with `permission == "write"` (HTTP 403 for `"read"` tokens).
//! - Hash passwords with [`Auth::hash_password`] (`Argon2id` with a random OS salt) and verify with [`Auth::verify_password`].
//! - Magic links generate 6-character alphanumeric codes without ambiguous characters (`0`, `O`, `1`, `I`). [`Auth::consume_magic_link`] strips non-alphanumeric characters, uppercases the input, hashes with SHA-256, and runs `DELETE ... RETURNING` so every code is single-use.
//! - Personal access tokens start with `slb_` and are stored only as SHA-256 hex digests. Return [`AccessTokenIssued::token`] once at issuance because plaintext tokens cannot be recovered later.
//! - If an `Authorization: Bearer` header is present, [`Auth::optional_auth`] checks only the bearer token and does not fall back to a session cookie on failure.
//! - Use [`Auth::create_session_in_tx`] when creating a user and a browser session inside one SQLite transaction.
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
    Argon2,
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use chrono::{Duration, Utc};
use hmac::{Hmac, Mac};
use http::{header, HeaderMap};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use slabs_core::{id, SlabError, SlabResult};
use slabs_db::Db;
use sqlx::{Sqlite, Transaction};
use std::fmt;

type HmacSha256 = Hmac<Sha256>;

/// Cookie name used to store browser session tokens.
pub const SESSION_COOKIE_NAME: &str = "slabs_session";

/// Active browser session persisted in the `slabs_sessions` table.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Session {
    /// Prefixed session identifier (`ses_...`).
    pub id: String,
    /// Authenticated user's identifier.
    pub user_id: String,
    /// Role assigned to the user when the session was created (e.g. `"member"`, `"admin"`).
    pub role: String,
    /// RFC 3339 timestamp after which the session is no longer valid.
    pub expires_at: String,
    /// RFC 3339 timestamp when the session was created.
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
}

/// Result returned when a new one-time magic link code is issued.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MagicLinkIssued {
    /// Prefixed magic-link record identifier (`mlk_...`).
    pub id: String,
    /// Normalized lowercase email address the code was issued for.
    pub email: String,
    /// Application-defined purpose for the magic link (e.g. `"sign_in"`).
    pub purpose: String,
    /// Plaintext one-time verification code to deliver to the user.
    pub code: String,
    /// RFC 3339 timestamp when the code expires.
    pub expires_at: String,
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
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccessTokenIssued {
    /// Prefixed access-token record identifier (`pat_...`).
    pub id: String,
    /// Owner user identifier.
    pub user_id: String,
    /// Human-readable label describing the token's purpose.
    pub description: String,
    /// Permission scope granted to the token (`"write"` or `"read"`).
    pub permission: String,
    /// Plaintext bearer token shown once upon issuance (`slb_...`).
    pub token: String,
}

/// Explicit authentication and session service backed by `slabs_sessions`, `slabs_magic_links`, and `slabs_access_tokens`.
///
/// Supports `Argon2id` password hashing, single-use 6-character magic links, `HttpOnly` browser
/// session cookies, SHA-256 hashed `Authorization: Bearer` tokens, and HMAC-SHA256 signing.
#[derive(Clone)]
pub struct Auth {
    db: Db,
    secret_key: String,
    cookie_secure: bool,
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Auth")
            .field("db", &self.db)
            .field("secret_key", &"<redacted>")
            .field("cookie_secure", &self.cookie_secure)
            .finish()
    }
}

impl Auth {
    /// Create an [`Auth`] service backed by `db`, using `secret_key` for HMAC signing and `cookie_secure` for the cookie `Secure` flag.
    #[must_use]
    pub fn new(db: Db, secret_key: impl Into<String>, cookie_secure: bool) -> Self {
        Self {
            db,
            secret_key: secret_key.into(),
            cookie_secure,
        }
    }

    /// Hash a plaintext password with `Argon2id` and a random OS salt, returning a PHC string.
    pub fn hash_password(&self, password: &str) -> SlabResult<String> {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|e| SlabError::internal(format!("password hashing failed: {e}")))
    }

    /// Verify a plaintext password against a stored `Argon2id` PHC hash string.
    pub fn verify_password(&self, password: &str, password_hash: &str) -> bool {
        let Ok(parsed) = PasswordHash::new(password_hash) else {
            return false;
        };
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    }

    /// Compute the hex-encoded SHA-256 digest of a raw token or verification code.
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

    /// Compute a hex-encoded HMAC-SHA256 signature for `payload` using the configured secret key.
    pub fn sign(&self, payload: &str) -> String {
        let mut mac = HmacSha256::new_from_slice(self.secret_key.as_bytes())
            .expect("HMAC accepts keys of any size");
        mac.update(payload.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }

    /// Verify a hex-encoded HMAC-SHA256 signature for `payload` in constant time.
    pub fn verify_signature(&self, payload: &str, signature_hex: &str) -> bool {
        let Ok(sig_bytes) = hex::decode(signature_hex) else {
            return false;
        };
        let Ok(mut mac) = HmacSha256::new_from_slice(self.secret_key.as_bytes()) else {
            return false;
        };
        mac.update(payload.as_bytes());
        mac.verify_slice(&sig_bytes).is_ok()
    }

    // ---- Browser Sessions ----

    /// Insert a new browser session inside an existing SQLite transaction and return its cookie.
    pub async fn create_session_in_tx(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        user_id: &str,
        role: &str,
        ttl_days: i64,
    ) -> SlabResult<(Session, Cookie<'static>)> {
        let session_id = id::new("ses");
        let raw_token = self.generate_token();
        let token_hash = self.hash_token(&raw_token);
        let now = Utc::now();
        let expires = now + Duration::days(ttl_days);
        let now_str = now.to_rfc3339();
        let expires_str = expires.to_rfc3339();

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

        let cookie = self.build_session_cookie(raw_token);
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
        let mut tx = self.db.begin().await?;
        let res = self
            .create_session_in_tx(&mut tx, user_id, role, ttl_days)
            .await?;
        tx.commit().await?;
        Ok(res)
    }

    /// Look up the active, unexpired [`Session`] for the request's cookie jar, if present.
    pub async fn optional_session(&self, jar: &CookieJar) -> SlabResult<Option<Session>> {
        let Some(cookie) = jar.get(SESSION_COOKIE_NAME) else {
            return Ok(None);
        };
        let token_hash = self.hash_token(cookie.value());
        let now_str = Utc::now().to_rfc3339();

        let session: Option<Session> = sqlx::query_as(
            "SELECT id, user_id, role, expires_at, created_at
             FROM slabs_sessions
             WHERE token_hash = ? AND expires_at > ?",
        )
        .bind(&token_hash)
        .bind(&now_str)
        .fetch_optional(self.db.pool())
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
        if let Some(cookie) = jar.get(SESSION_COOKIE_NAME) {
            let token_hash = self.hash_token(cookie.value());
            sqlx::query("DELETE FROM slabs_sessions WHERE token_hash = ?")
                .bind(&token_hash)
                .execute(self.db.pool())
                .await?;
        }
        Ok(self.clear_session_cookie())
    }

    /// Build an `HttpOnly`, `SameSite=Lax` session cookie carrying `raw_token`.
    pub fn build_session_cookie(&self, raw_token: String) -> Cookie<'static> {
        Cookie::build((SESSION_COOKIE_NAME, raw_token))
            .path("/")
            .http_only(true)
            .same_site(SameSite::Lax)
            .secure(self.cookie_secure)
            .build()
    }

    /// Build an expired removal cookie that clears the browser session cookie.
    pub fn clear_session_cookie(&self) -> Cookie<'static> {
        let mut cookie = Cookie::build((SESSION_COOKIE_NAME, ""))
            .path("/")
            .http_only(true)
            .same_site(SameSite::Lax)
            .secure(self.cookie_secure)
            .build();
        cookie.make_removal();
        cookie
    }

    // ---- Passwordless Magic Links (extracted from Fizzy) ----

    /// Issue an expiring 6-character magic link code and store its SHA-256 hash in `slabs_magic_links`.
    pub async fn issue_magic_link(
        &self,
        email: &str,
        purpose: &str,
        ttl_minutes: i64,
    ) -> SlabResult<MagicLinkIssued> {
        let link_id = id::new("mlk");
        let code = self.generate_short_code(6);
        let code_hash = self.hash_token(&code);
        let now = Utc::now();
        let expires_at = (now + Duration::minutes(ttl_minutes)).to_rfc3339();
        let created_at = now.to_rfc3339();
        let email = email.trim().to_lowercase();

        sqlx::query(
            "INSERT INTO slabs_magic_links (id, email, purpose, code_hash, expires_at, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&link_id)
        .bind(&email)
        .bind(purpose)
        .bind(&code_hash)
        .bind(&expires_at)
        .bind(&created_at)
        .execute(self.db.pool())
        .await?;

        Ok(MagicLinkIssued {
            id: link_id,
            email,
            purpose: purpose.to_string(),
            code,
            expires_at,
        })
    }

    /// Atomically consume a valid, unexpired magic link code via `DELETE ... RETURNING` so each code works once.
    pub async fn consume_magic_link(&self, raw_code: &str) -> SlabResult<MagicLinkConsumed> {
        let sanitized: String = raw_code
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        if sanitized.is_empty() {
            return Err(SlabError::unauthorized(
                "invalid or expired magic link code",
            ));
        }

        let code_hash = self.hash_token(&sanitized);
        let now_str = Utc::now().to_rfc3339();

        let consumed: Option<(String, String, String)> = sqlx::query_as(
            "DELETE FROM slabs_magic_links
             WHERE code_hash = ? AND expires_at > ?
             RETURNING id, email, purpose",
        )
        .bind(&code_hash)
        .bind(&now_str)
        .fetch_optional(self.db.pool())
        .await?;

        let Some((id, email, purpose)) = consumed else {
            return Err(SlabError::unauthorized(
                "invalid or expired magic link code",
            ));
        };

        Ok(MagicLinkConsumed { id, email, purpose })
    }

    /// Delete all expired magic link rows and return the number of rows removed.
    pub async fn cleanup_expired_magic_links(&self) -> SlabResult<u64> {
        let now_str = Utc::now().to_rfc3339();
        let res = sqlx::query("DELETE FROM slabs_magic_links WHERE expires_at <= ?")
            .bind(&now_str)
            .execute(self.db.pool())
            .await?;
        Ok(res.rows_affected())
    }

    // ---- Personal Access Tokens / Bearer Auth (extracted from Fizzy for CLIs & Agents) ----

    /// Issue a personal access token prefixed with `slb_` and store its SHA-256 hash in `slabs_access_tokens`.
    pub async fn issue_access_token(
        &self,
        user_id: &str,
        role: &str,
        description: &str,
        permission: &str,
    ) -> SlabResult<AccessTokenIssued> {
        let token_id = id::new("pat");
        let raw_token = format!("slb_{}", self.generate_token());
        let token_hash = self.hash_token(&raw_token);
        let created_at = Utc::now().to_rfc3339();

        sqlx::query(
            "INSERT INTO slabs_access_tokens (id, user_id, role, description, permission, token_hash, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&token_id)
        .bind(user_id)
        .bind(role)
        .bind(description)
        .bind(permission)
        .bind(&token_hash)
        .bind(&created_at)
        .execute(self.db.pool())
        .await?;

        Ok(AccessTokenIssued {
            id: token_id,
            user_id: user_id.to_string(),
            description: description.to_string(),
            permission: permission.to_string(),
            token: raw_token,
        })
    }

    /// Authenticate via `Authorization: Bearer <token>` or the `slabs_session` cookie.
    ///
    /// When a `Bearer` header is present, this method validates only that token and returns `Ok(None)` if it is invalid.
    pub async fn optional_auth(
        &self,
        jar: &CookieJar,
        headers: &HeaderMap,
    ) -> SlabResult<Option<Principal>> {
        if let Some(auth_hdr) = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
        {
            if let Some(raw_token) = auth_hdr
                .strip_prefix("Bearer ")
                .or_else(|| auth_hdr.strip_prefix("bearer "))
            {
                let token_hash = self.hash_token(raw_token.trim());
                let now_str = Utc::now().to_rfc3339();

                let row: Option<(String, String, String, String)> = sqlx::query_as(
                    "SELECT id, user_id, role, permission
                     FROM slabs_access_tokens
                     WHERE token_hash = ? AND (expires_at IS NULL OR expires_at > ?)",
                )
                .bind(&token_hash)
                .bind(&now_str)
                .fetch_optional(self.db.pool())
                .await?;

                if let Some((token_id, user_id, role, permission)) = row {
                    let _ =
                        sqlx::query("UPDATE slabs_access_tokens SET last_used_at = ? WHERE id = ?")
                            .bind(&now_str)
                            .bind(&token_id)
                            .execute(self.db.pool())
                            .await;

                    return Ok(Some(Principal {
                        user_id,
                        role,
                        auth_kind: "bearer".to_string(),
                        permission,
                    }));
                }
                return Ok(None);
            }
        }

        if let Some(session) = self.optional_session(jar).await? {
            return Ok(Some(Principal {
                user_id: session.user_id,
                role: session.role,
                auth_kind: "session".to_string(),
                permission: "write".to_string(),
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
