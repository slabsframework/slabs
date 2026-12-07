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

use serde::{de::DeserializeOwned, Serialize};
use slabs_core::{format_rfc3339, Clock, SlabError, SlabResult};
use slabs_db::Db;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use time::{Duration, OffsetDateTime};

const DEFAULT_MAX_MEMORY_ENTRIES: usize = 256;

fn compute_expiry_dt(now: OffsetDateTime, ttl_seconds: i64) -> SlabResult<OffsetDateTime> {
    if ttl_seconds <= 0 {
        return Err(SlabError::bad_request(
            "cache ttl_seconds must be greater than zero",
        ));
    }
    now.checked_add(Duration::seconds(ttl_seconds))
        .ok_or_else(|| SlabError::bad_request("cache ttl_seconds overflow"))
}

fn compute_expiry(now: OffsetDateTime, ttl_seconds: i64) -> SlabResult<String> {
    Ok(format_rfc3339(compute_expiry_dt(now, ttl_seconds)?))
}

#[derive(Debug, Default)]
struct MemoryCacheState {
    entries: HashMap<String, (String, OffsetDateTime)>,
}

/// `SQLite`-backed TTL key-value cache reading and writing the `slabs_cache` table, paired with
/// an optional bounded in-memory L1 tier for hot public pages.
///
/// Requires [`slabs_db::Db::init_system_tables`] (or [`slabs_db::Db::migrate`]) before use.
#[derive(Debug, Clone)]
pub struct Cache {
    db: Db,
    clock: Clock,
    memory: Arc<Mutex<MemoryCacheState>>,
    max_memory_entries: usize,
}

impl Cache {
    /// Creates a [`Cache`] backed by the given [`Db`] handle.
    #[must_use]
    pub fn new(db: Db) -> Self {
        Self {
            db,
            clock: Clock::system(),
            memory: Arc::new(Mutex::new(MemoryCacheState::default())),
            max_memory_entries: DEFAULT_MAX_MEMORY_ENTRIES,
        }
    }

    /// Attach an injectable [`Clock`] for deterministic TTL expiration in tests.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Override the maximum number of entries held in the bounded in-memory L1 cache tier
    /// (default `256`, clamped to `>= 1`).
    #[must_use]
    pub fn with_max_memory_entries(mut self, max_entries: usize) -> Self {
        self.max_memory_entries = max_entries.max(1);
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
        let updated_at = format_rfc3339(now);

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

    /// Fetches the string value for `key` from `slabs_cache` when `expires_at` is later than the clock's now.
    ///
    /// Returns `Ok(None)` if `key` is absent or expired. Does not delete expired rows.
    pub async fn get(&self, key: &str) -> SlabResult<Option<String>> {
        let now_str = self.clock.now_rfc3339();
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

    /// Deletes the `slabs_cache` row and any in-memory L1 entry for `key`.
    pub async fn delete(&self, key: &str) -> SlabResult<()> {
        self.delete_memory(key);
        sqlx::query("DELETE FROM slabs_cache WHERE cache_key = ?")
            .bind(key)
            .execute(self.db.pool())
            .await?;
        Ok(())
    }

    /// Store `value` under `key` in the bounded in-memory L1 cache tier for `ttl_seconds`.
    ///
    /// Ideal for hot public pages or read-heavy endpoints where avoiding repeated `SQLite`
    /// queries protects against scraping and traffic bursts. Evicts expired entries first, then
    /// the earliest-expiring entry when full.
    pub fn set_memory(
        &self,
        key: &str,
        value: impl Into<String>,
        ttl_seconds: i64,
    ) -> SlabResult<()> {
        let now = self.clock.now();
        let expires_at = compute_expiry_dt(now, ttl_seconds)?;
        let mut guard = self
            .memory
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !guard.entries.contains_key(key) && guard.entries.len() >= self.max_memory_entries {
            guard.entries.retain(|_, (_, exp)| *exp > now);
            if guard.entries.len() >= self.max_memory_entries {
                if let Some(evict_key) = guard
                    .entries
                    .iter()
                    .min_by_key(|(_, (_, exp))| *exp)
                    .map(|(k, _)| k.clone())
                {
                    guard.entries.remove(&evict_key);
                }
            }
        }
        guard
            .entries
            .insert(key.to_owned(), (value.into(), expires_at));
        Ok(())
    }

    /// Fetch a non-expired string value for `key` from the bounded in-memory L1 cache tier.
    #[must_use]
    pub fn get_memory(&self, key: &str) -> Option<String> {
        let now = self.clock.now();
        let mut guard = self
            .memory
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((value, expires_at)) = guard.entries.get(key) {
            if *expires_at > now {
                return Some(value.clone());
            }
            guard.entries.remove(key);
        }
        None
    }

    /// Serialize `value` as JSON and store it in the bounded in-memory L1 cache tier for
    /// `ttl_seconds`.
    pub fn set_memory_json<T: Serialize>(
        &self,
        key: &str,
        value: &T,
        ttl_seconds: i64,
    ) -> SlabResult<()> {
        let json = serde_json::to_string(value)
            .map_err(|e| SlabError::internal(format!("memory cache serialize failed: {e}")))?;
        self.set_memory(key, json, ttl_seconds)
    }

    /// Fetch and deserialize a non-expired JSON value from the bounded in-memory L1 cache tier.
    pub fn get_memory_json<T: DeserializeOwned>(&self, key: &str) -> SlabResult<Option<T>> {
        let Some(raw) = self.get_memory(key) else {
            return Ok(None);
        };
        let parsed = serde_json::from_str(&raw)
            .map_err(|e| SlabError::internal(format!("memory cache deserialize failed: {e}")))?;
        Ok(Some(parsed))
    }

    /// Remove `key` from the in-memory L1 cache tier without touching `SQLite`.
    pub fn delete_memory(&self, key: &str) {
        let mut guard = self
            .memory
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.entries.remove(key);
    }

    /// Deletes all `slabs_cache` rows where `expires_at <= now` (and sweeps expired in-memory L1
    /// entries), returning the deleted `SQLite` row count.
    pub async fn purge_expired(&self) -> SlabResult<u64> {
        let now = self.clock.now();
        {
            let mut guard = self
                .memory
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.entries.retain(|_, (_, exp)| *exp > now);
        }
        let now_str = format_rfc3339(now);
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

    /// Delete the scoped `key` from `slabs_cache` and the in-memory L1 tier if present.
    pub async fn delete(&self, key: &str) -> SlabResult<()> {
        let full_key = self.key(key);
        self.cache.delete(&full_key).await
    }

    /// Store `value` under the scoped `key` in the bounded in-memory L1 tier for `ttl_seconds`.
    pub fn set_memory(
        &self,
        key: &str,
        value: impl Into<String>,
        ttl_seconds: i64,
    ) -> SlabResult<()> {
        let full_key = self.key(key);
        self.cache.set_memory(&full_key, value, ttl_seconds)
    }

    /// Fetch a non-expired string value for the scoped `key` from the bounded in-memory L1 tier.
    #[must_use]
    pub fn get_memory(&self, key: &str) -> Option<String> {
        let full_key = self.key(key);
        self.cache.get_memory(&full_key)
    }

    /// Serialize `value` as JSON and store it under the scoped `key` in the bounded in-memory L1 tier.
    pub fn set_memory_json<T: Serialize>(
        &self,
        key: &str,
        value: &T,
        ttl_seconds: i64,
    ) -> SlabResult<()> {
        let full_key = self.key(key);
        self.cache.set_memory_json(&full_key, value, ttl_seconds)
    }

    /// Fetch and deserialize a non-expired JSON value for the scoped `key` from the in-memory L1 tier.
    pub fn get_memory_json<T: DeserializeOwned>(&self, key: &str) -> SlabResult<Option<T>> {
        let full_key = self.key(key);
        self.cache.get_memory_json(&full_key)
    }

    /// Remove the scoped `key` from the in-memory L1 tier without touching `SQLite`.
    pub fn delete_memory(&self, key: &str) {
        let full_key = self.key(key);
        self.cache.delete_memory(&full_key);
    }

    /// Delete every `slabs_cache` row and in-memory L1 entry belonging to this scope using a
    /// primary-key range scan, returning the number of deleted `SQLite` rows.
    pub async fn clear_scope(&self) -> SlabResult<u64> {
        let prefix = format!("s{}:{}:", self.scope.len(), self.scope);
        {
            let mut guard = self
                .cache
                .memory
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.entries.retain(|k, _| !k.starts_with(&prefix));
        }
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

    /// Cache rows written while Slabs used chrono keep their stored `expires_at` text, so reads
    /// and the expiry sweep must treat them as before.
    #[tokio::test]
    async fn rows_stored_before_the_move_to_time_expire_on_time() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let clock = Clock::fixed(time::macros::datetime!(2030-01-02 03:04:05.5 UTC));
        let cache = Cache::new(db.clone()).with_clock(clock.clone());

        // `expires_at` exactly as chrono's `to_rfc3339_opts(SecondsFormat::Micros, true)` wrote it.
        for (key, expires_at) in [
            ("live", "2030-01-02T03:04:05.500001Z"),
            ("expired_now", "2030-01-02T03:04:05.500000Z"),
            ("expired_last_year", "2029-01-02T03:04:05.500000Z"),
        ] {
            sqlx::query(
                "INSERT INTO slabs_cache (cache_key, value_text, expires_at, updated_at)
                 VALUES (?, ?, ?, '2030-01-01T00:00:00.000000Z')",
            )
            .bind(key)
            .bind(format!("value for {key}"))
            .bind(expires_at)
            .execute(db.pool())
            .await
            .unwrap();
        }

        assert_eq!(
            cache.get("live").await.unwrap().as_deref(),
            Some("value for live")
        );
        assert_eq!(cache.get("expired_now").await.unwrap(), None);
        assert_eq!(cache.get("expired_last_year").await.unwrap(), None);
        assert_eq!(cache.purge_expired().await.unwrap(), 2);

        clock.advance(std::time::Duration::from_millis(1));
        assert_eq!(cache.get("live").await.unwrap(), None);
        assert_eq!(cache.purge_expired().await.unwrap(), 1);
    }

    #[test]
    fn rejects_non_positive_and_overflow_ttl() {
        let now = OffsetDateTime::now_utc();
        assert!(compute_expiry(now, 0).is_err());
        assert!(compute_expiry(now, -10).is_err());
        assert!(compute_expiry(now, i64::MAX).is_err());
    }

    #[test]
    fn formats_fixed_width_microsecond_rfc3339_timestamps() {
        let now = OffsetDateTime::now_utc();
        let ts = compute_expiry(now, 60).unwrap();
        assert_eq!(ts.len(), 27);
        assert!(ts.ends_with('Z'));
        assert!(ts > format_rfc3339(now));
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

    #[tokio::test]
    async fn memory_tier_respects_ttl_capacity_eviction_and_delete_invalidation() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let clock = Clock::fixed(OffsetDateTime::now_utc());
        let cache = Cache::new(db)
            .with_clock(clock.clone())
            .with_max_memory_entries(2);

        cache.set_memory("k1", "v1", 10).unwrap();
        cache.set_memory("k2", "v2", 60).unwrap();
        assert_eq!(cache.get_memory("k1").as_deref(), Some("v1"));

        // Inserting a 3rd key evicts the earliest-expiring entry (k1).
        cache.set_memory("k3", "v3", 120).unwrap();
        assert_eq!(cache.get_memory("k1"), None);
        assert_eq!(cache.get_memory("k2").as_deref(), Some("v2"));
        assert_eq!(cache.get_memory("k3").as_deref(), Some("v3"));

        // delete() invalidates both SQLite and in-memory L1 tier.
        cache.set("k2", "sqlite-v2", 60).await.unwrap();
        cache.delete("k2").await.unwrap();
        assert_eq!(cache.get_memory("k2"), None);
        assert_eq!(cache.get("k2").await.unwrap(), None);

        // JSON round-trip and clock expiration.
        cache
            .set_memory_json("status", &serde_json::json!({ "ok": true }), 15)
            .unwrap();
        let parsed: serde_json::Value = cache.get_memory_json("status").unwrap().unwrap();
        assert_eq!(parsed["ok"], true);

        clock.advance(std::time::Duration::from_secs(16));
        assert_eq!(cache.get_memory("status"), None);

        // Scoped clear_scope() also clears matching in-memory entries.
        let scoped = cache.scoped("tenant_1");
        scoped.set_memory("page", "html", 60).unwrap();
        assert_eq!(scoped.get_memory("page").as_deref(), Some("html"));
        scoped.clear_scope().await.unwrap();
        assert_eq!(scoped.get_memory("page"), None);
    }
}
