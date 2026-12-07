//! `SQLite`-backed TTL key-value cache for Slabs applications.
//!
//! This crate owns [`Cache`], which stores string and JSON entries in the `slabs_cache` system table
//! with no external cache daemon.
//!
//! # Database table
//!
//! [`Cache`] reads and writes the `slabs_cache` table created by [`slabs_db::Db::init_system_tables`]:
//!
//! - `cache_key TEXT PRIMARY KEY NOT NULL`
//! - `value_text TEXT NOT NULL`
//! - `expires_at TEXT NOT NULL` (UTC RFC 3339 timestamp, indexed by `idx_slabs_cache_expires_at`)
//! - `updated_at TEXT NOT NULL` (UTC RFC 3339 timestamp)
//!
//! # Invariants
//!
//! - **Strict read-time TTL check**: [`Cache::get`] and [`Cache::get_json`] filter with `expires_at > now` (fixed-width UTC RFC 3339 microseconds). Expired rows return `Ok(None)` immediately.
//! - **Lazy row cleanup**: expired rows stay in `slabs_cache` until overwritten by [`Cache::set`] or [`Cache::set_json`], removed by [`Cache::delete`], or swept by [`Cache::purge_expired`].
//! - **Positive TTL required**: passing `ttl_seconds <= 0` or an overflowing TTL returns [`SlabError::BadRequest`].
//! - **Pool usage**: all cache operations execute against `db.pool()` (the writer pool), keeping writes and immediate reads serialized.
//! - **JSON errors**: [`Cache::set_json`] and [`Cache::get_json`] return [`SlabError::Internal`] if `serde_json` fails.
//!
//! # Usage
//!
//! ```rust,no_run
//! use serde::{Deserialize, Serialize};
//! use slabs_cache::Cache;
//! use slabs_core::SlabResult;
//! use slabs_db::Db;
//!
//! #[derive(Serialize, Deserialize)]
//! struct RoomStats {
//!     members: u64,
//! }
//!
//! async fn example(db: Db) -> SlabResult<()> {
//!     let cache = Cache::new(db);
//!     cache.set("banner", "maintenance at 02:00 UTC", 300).await?;
//!     let _banner: Option<String> = cache.get("banner").await?;
//!
//!     cache
//!         .set_json("room:1:stats", &RoomStats { members: 12 }, 60)
//!         .await?;
//!     let _stats: Option<RoomStats> = cache.get_json("room:1:stats").await?;
//!
//!     let _removed = cache.purge_expired().await?;
//!     Ok(())
//! }
//! ```

use chrono::{Duration, SecondsFormat, Utc};
use serde::{de::DeserializeOwned, Serialize};
use slabs_core::{Clock, SlabError, SlabResult};
use slabs_db::Db;

fn format_utc_timestamp(dt: chrono::DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Micros, true)
}

fn compute_expiry(now: chrono::DateTime<Utc>, ttl_seconds: i64) -> SlabResult<String> {
    if ttl_seconds <= 0 {
        return Err(SlabError::bad_request(
            "cache ttl_seconds must be greater than zero",
        ));
    }
    let delta = Duration::try_seconds(ttl_seconds)
        .ok_or_else(|| SlabError::bad_request("cache ttl_seconds overflow"))?;
    let expires = now
        .checked_add_signed(delta)
        .ok_or_else(|| SlabError::bad_request("cache ttl_seconds overflow"))?;
    Ok(format_utc_timestamp(expires))
}

/// `SQLite`-backed TTL key-value cache reading and writing the `slabs_cache` table.
///
/// Requires [`slabs_db::Db::init_system_tables`] (or [`slabs_db::Db::migrate`]) before use.
#[derive(Debug, Clone)]
pub struct Cache {
    db: Db,
    clock: Clock,
}

impl Cache {
    /// Creates a [`Cache`] backed by the given [`Db`] handle.
    #[must_use]
    pub fn new(db: Db) -> Self {
        Self {
            db,
            clock: Clock::system(),
        }
    }

    /// Attach an injectable [`Clock`] for deterministic TTL expiration in tests.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Return a collision-free scoped handle that namespaces every cache key under `scope`.
    ///
    /// Works with any scope identifier (organization ID, account slug, room ID, or user ID)
    /// without coupling to a specific tenancy schema.
    #[must_use]
    pub fn scoped(&self, scope: impl Into<String>) -> ScopedCache {
        ScopedCache {
            cache: self.clone(),
            scope: scope.into(),
        }
    }

    /// Upserts `value` under `key` in `slabs_cache` with a UTC expiration of `now + ttl_seconds`.
    ///
    /// Overwrites any existing value and TTL for `key`. Returns [`SlabError::BadRequest`] if
    /// `ttl_seconds <= 0` or if computing the expiration timestamp overflows.
    pub async fn set(&self, key: &str, value: &str, ttl_seconds: i64) -> SlabResult<()> {
        let now = self.clock.now();
        let expires_at = compute_expiry(now, ttl_seconds)?;
        let updated_at = format_utc_timestamp(now);

        sqlx::query(
            "INSERT INTO slabs_cache (cache_key, value_text, expires_at, updated_at)
             VALUES (?, ?, ?, ?)
             ON CONFLICT(cache_key) DO UPDATE SET
               value_text = excluded.value_text,
               expires_at = excluded.expires_at,
               updated_at = excluded.updated_at",
        )
        .bind(key)
        .bind(value)
        .bind(&expires_at)
        .bind(&updated_at)
        .execute(self.db.pool())
        .await?;

        Ok(())
    }

    /// Fetches the string value for `key` from `slabs_cache` when `expires_at > Utc::now()`.
    ///
    /// Returns `Ok(None)` if `key` is absent or expired. Does not delete expired rows.
    pub async fn get(&self, key: &str) -> SlabResult<Option<String>> {
        let now_str = format_utc_timestamp(self.clock.now());
        let row: Option<(String,)> = sqlx::query_as(
            "SELECT value_text FROM slabs_cache WHERE cache_key = ? AND expires_at > ?",
        )
        .bind(key)
        .bind(&now_str)
        .fetch_optional(self.db.reader())
        .await?;

        Ok(row.map(|(v,)| v))
    }

    /// Serializes `value` with `serde_json` and upserts it under `key` for `ttl_seconds`.
    ///
    /// Returns [`SlabError::Internal`] if serialization fails.
    pub async fn set_json<T: Serialize>(
        &self,
        key: &str,
        value: &T,
        ttl_seconds: i64,
    ) -> SlabResult<()> {
        let json = serde_json::to_string(value)
            .map_err(|e| SlabError::internal(format!("cache serialize failed: {e}")))?;
        self.set(key, &json, ttl_seconds).await
    }

    /// Fetches a non-expired entry for `key` and deserializes it from JSON.
    ///
    /// Returns `Ok(None)` if `key` is absent or expired, and [`SlabError::Internal`] if JSON decoding fails.
    pub async fn get_json<T: DeserializeOwned>(&self, key: &str) -> SlabResult<Option<T>> {
        let Some(raw) = self.get(key).await? else {
            return Ok(None);
        };
        let parsed = serde_json::from_str(&raw)
            .map_err(|e| SlabError::internal(format!("cache deserialize failed: {e}")))?;
        Ok(Some(parsed))
    }

    /// Deletes the `slabs_cache` row for `key` if it exists.
    pub async fn delete(&self, key: &str) -> SlabResult<()> {
        sqlx::query("DELETE FROM slabs_cache WHERE cache_key = ?")
            .bind(key)
            .execute(self.db.pool())
            .await?;
        Ok(())
    }

    /// Deletes all `slabs_cache` rows where `expires_at <= Utc::now()` and returns the deleted row count.
    pub async fn purge_expired(&self) -> SlabResult<u64> {
        let now_str = format_utc_timestamp(self.clock.now());
        let res = sqlx::query("DELETE FROM slabs_cache WHERE expires_at <= ?")
            .bind(&now_str)
            .execute(self.db.pool())
            .await?;
        Ok(res.rows_affected())
    }
}

fn format_scoped_key(scope: &str, key: &str) -> String {
    format!("s{}:{scope}:{key}", scope.len())
}

/// Namespace-isolated view over [`Cache`] created by [`Cache::scoped`].
///
/// Every key is prefixed with a length-delimited scope tag (`s<len>:<scope>:<key>`) so distinct
/// scopes can never collide even if a scope or key contains colons.
#[derive(Debug, Clone)]
pub struct ScopedCache {
    cache: Cache,
    scope: String,
}

impl ScopedCache {
    /// Return the scope identifier bound to this cache view.
    #[must_use]
    pub fn scope(&self) -> &str {
        &self.scope
    }

    /// Return the fully qualified storage key used in `slabs_cache` for `key`.
    #[must_use]
    pub fn key(&self, key: &str) -> String {
        format_scoped_key(&self.scope, key)
    }

    /// Upsert `value` under the scoped `key` with a UTC expiration of `now + ttl_seconds`.
    pub async fn set(&self, key: &str, value: &str, ttl_seconds: i64) -> SlabResult<()> {
        let full_key = self.key(key);
        self.cache.set(&full_key, value, ttl_seconds).await
    }

    /// Fetch the non-expired string value for the scoped `key`.
    pub async fn get(&self, key: &str) -> SlabResult<Option<String>> {
        let full_key = self.key(key);
        self.cache.get(&full_key).await
    }

    /// Serialize `value` as JSON and upsert it under the scoped `key` for `ttl_seconds`.
    pub async fn set_json<T: Serialize>(
        &self,
        key: &str,
        value: &T,
        ttl_seconds: i64,
    ) -> SlabResult<()> {
        let full_key = self.key(key);
        self.cache.set_json(&full_key, value, ttl_seconds).await
    }

    /// Fetch and deserialize a non-expired JSON entry for the scoped `key`.
    pub async fn get_json<T: DeserializeOwned>(&self, key: &str) -> SlabResult<Option<T>> {
        let full_key = self.key(key);
        self.cache.get_json(&full_key).await
    }

    /// Delete the scoped `key` from `slabs_cache` if present.
    pub async fn delete(&self, key: &str) -> SlabResult<()> {
        let full_key = self.key(key);
        self.cache.delete(&full_key).await
    }

    /// Delete every `slabs_cache` row belonging to this scope using a primary-key range scan
    /// and return the number of deleted rows.
    pub async fn clear_scope(&self) -> SlabResult<u64> {
        let prefix = format!("s{}:{}:", self.scope.len(), self.scope);
        let upper = format!("s{}:{};", self.scope.len(), self.scope);
        let res = sqlx::query("DELETE FROM slabs_cache WHERE cache_key >= ? AND cache_key < ?")
            .bind(&prefix)
            .bind(&upper)
            .execute(self.cache.db.pool())
            .await?;
        Ok(res.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_positive_and_overflow_ttl() {
        let now = Utc::now();
        assert!(compute_expiry(now, 0).is_err());
        assert!(compute_expiry(now, -10).is_err());
        assert!(compute_expiry(now, i64::MAX).is_err());
    }

    #[test]
    fn formats_fixed_width_microsecond_rfc3339_timestamps() {
        let now = Utc::now();
        let ts = compute_expiry(now, 60).unwrap();
        assert_eq!(ts.len(), 27);
        assert!(ts.ends_with('Z'));
        assert!(ts > format_utc_timestamp(now));
    }

    #[test]
    fn scoped_key_is_injective_across_colon_boundaries() {
        assert_ne!(format_scoped_key("a", "b:c"), format_scoped_key("a:b", "c"));
        assert_eq!(format_scoped_key("org_1", "summary"), "s5:org_1:summary");
    }

    #[tokio::test]
    async fn scoped_cache_isolates_entries_and_clears_only_its_own_scope() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let cache = Cache::new(db);

        let org_a = cache.scoped("org_a");
        let org_b = cache.scoped("org_b");
        org_a.set("summary", "alpha", 300).await.unwrap();
        org_a.set("counts", "10", 300).await.unwrap();
        org_b.set("summary", "beta", 300).await.unwrap();
        cache.set("summary", "global", 300).await.unwrap();

        assert_eq!(
            org_a.get("summary").await.unwrap().as_deref(),
            Some("alpha")
        );
        assert_eq!(org_b.get("summary").await.unwrap().as_deref(), Some("beta"));
        assert_eq!(
            cache.get("summary").await.unwrap().as_deref(),
            Some("global")
        );

        let removed = org_a.clear_scope().await.unwrap();
        assert_eq!(removed, 2);
        assert_eq!(org_a.get("summary").await.unwrap(), None);
        assert_eq!(org_a.get("counts").await.unwrap(), None);
        assert_eq!(org_b.get("summary").await.unwrap().as_deref(), Some("beta"));
        assert_eq!(
            cache.get("summary").await.unwrap().as_deref(),
            Some("global")
        );
    }
}
