//! Blob storage backed by the local filesystem or an S3-compatible object store.
//!
//! # Owned table and environment variables
//!
//! This crate stores blob metadata in the `slabs_blobs` table created by `Db::init_system_tables`.
//! Each row stores `id` (`blb_<ulid>`), `filename`, `content_type`, `byte_size`,
//! `checksum_sha256`, `storage_key`, optional `scope`, and `created_at`.
//!
//! [`S3Config::from_env`] reads these environment variables to configure [`StorageBackend::S3`]:
//!
//! - `SLABS_S3_BUCKET` (required, must be non-empty)
//! - `SLABS_S3_ACCESS_KEY_ID` (required)
//! - `SLABS_S3_SECRET_ACCESS_KEY` (required)
//! - `SLABS_S3_REGION` (optional, defaults to `"us-east-1"`)
//! - `SLABS_S3_ENDPOINT` (optional, defaults to `https://s3.<region>.amazonaws.com`)
//!
//! When required S3 variables are absent, [`S3Config::from_env`] returns `None` and callers fall
//! back to [`StorageBackend::Local`].
//!
//! # Agent invariants
//!
//! - [`StorageBackend::Local`] writes files to `<root_dir>/<2-char-sha256-prefix>/<blob_id>`.
//! - [`StorageBackend::S3`] signs path-style requests with AWS `SigV4` and works with AWS S3,
//!   Cloudflare R2, `MinIO`, Tigris, and Garage.
//! - [`Storage::put`] sanitizes `filename` (stripping path separators, quotes, semicolons, and
//!   control bytes; defaulting to `"upload.bin"`), validates `content_type`, enforces
//!   `max_blob_bytes` (default 10 MiB), writes object bytes first, inserts the `slabs_blobs`
//!   metadata row, and removes the local file if the DB insert fails.
//! - [`Storage::get`] and [`Storage::delete`] validate `storage_key` with [`validate_storage_key`]
//!   and refuse symlinks before accessing the local filesystem.
//! - Serve downloaded blobs with [`BlobMeta::into_safe_response`] so active content (`image/svg+xml`,
//!   `text/html`, etc.) is always forced to `Content-Disposition: attachment` with
//!   `X-Content-Type-Options: nosniff` and `Content-Security-Policy: default-src 'none'; sandbox`.
//! - Metadata queries run on the database pool directly and do not join an open SQLite transaction.
//!
//! # Example
//!
//! ```rust,no_run
//! use bytes::Bytes;
//! use slabs_db::Db;
//! use slabs_storage::{S3Config, Storage, StorageBackend};
//! use std::path::PathBuf;
//!
//! # async fn run() -> slabs_core::SlabResult<()> {
//! let db = Db::connect("sqlite::memory:").await?;
//! db.init_system_tables().await?;
//!
//! let backend = match S3Config::from_env() {
//!     Some(cfg) => StorageBackend::S3(cfg),
//!     None => StorageBackend::Local {
//!         root_dir: PathBuf::from("./storage"),
//!     },
//! };
//! let storage = Storage::with_backend(db, backend);
//!
//! let meta = storage
//!     .put("avatar.png", None, Bytes::from_static(b"png-bytes"))
//!     .await?;
//! let (_meta, bytes) = storage.get(&meta.id).await?;
//! assert_eq!(bytes.as_ref(), b"png-bytes");
//! # Ok(())
//! # }
//! ```

use axum::{
    body::Body,
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use futures_util::{stream, Stream, StreamExt};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use slabs_core::{format_rfc3339, id, Clock, SlabError, SlabResult};
use slabs_db::Db;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::fs;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[cfg(feature = "images")]
use tokio::sync::Semaphore;

struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

type HmacSha256 = Hmac<Sha256>;

/// Default maximum blob upload size enforced by [`Storage::put`] and [`Storage::put_stream`] (10 MiB).
pub const DEFAULT_MAX_BLOB_BYTES: usize = 10 * 1024 * 1024;

const STREAM_READ_CHUNK_BYTES: usize = 64 * 1024;
const IMAGE_MAGIC_HEADER_BYTES: usize = 12;

/// Detect a passive raster image MIME type from leading magic bytes.
///
/// Recognizes PNG, JPEG, GIF (`GIF87a` / `GIF89a`), and WebP (`RIFF....WEBP`) from the first 12
/// bytes of a payload. Returns `None` for active formats (such as SVG or HTML) and unknown bytes.
#[must_use]
pub fn sniff_image_content_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= IMAGE_MAGIC_HEADER_BYTES
        && bytes.starts_with(b"RIFF")
        && bytes.get(8..12) == Some(b"WEBP")
    {
        Some("image/webp")
    } else {
        None
    }
}

/// Verify that `bytes` match a passive raster image `content_type` (`image/png`, `image/jpeg`,
/// `image/gif`, or `image/webp`) by inspecting its leading magic bytes.
///
/// Returns the canonical MIME type on success, or [`SlabError::BadRequest`] when `content_type` is
/// not a supported raster image type or the payload header does not match.
pub fn verify_image_magic_bytes(content_type: &str, bytes: &[u8]) -> SlabResult<&'static str> {
    let essence = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let expected = match essence.as_str() {
        "image/png" => "image/png",
        "image/jpeg" | "image/jpg" => "image/jpeg",
        "image/gif" => "image/gif",
        "image/webp" => "image/webp",
        _ => {
            return Err(SlabError::bad_request(
                "unsupported image type; allowed formats are PNG, JPEG, GIF, and WebP",
            ));
        }
    };
    let sniffed = sniff_image_content_type(bytes).ok_or_else(|| {
        SlabError::bad_request("upload contents do not match a valid PNG, JPEG, GIF, or WebP image")
    })?;
    if sniffed != expected {
        return Err(SlabError::bad_request(format!(
            "upload contents ({sniffed}) do not match declared content type ({expected})"
        )));
    }
    Ok(expected)
}

#[cfg(feature = "images")]
const IMAGE_DECODE_CONCURRENCY: usize = 4;

/// Validate that a blob storage key matches `^[0-9a-f]{2}/blb_[0-9a-zA-Z]+$` with no traversal segments.
pub fn validate_storage_key(key: &str) -> SlabResult<()> {
    let Some((shard, blob_part)) = key.split_once('/') else {
        return Err(SlabError::bad_request("invalid storage key"));
    };
    if shard.len() != 2
        || !shard
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(SlabError::bad_request("invalid storage key shard"));
    }
    let Some(suffix) = blob_part.strip_prefix("blb_") else {
        return Err(SlabError::bad_request("invalid storage key prefix"));
    };
    if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(SlabError::bad_request("invalid storage key identifier"));
    }
    Ok(())
}

fn clean_filename(raw: &str) -> String {
    let basename = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let filtered: String = basename
        .chars()
        .filter(|&c| !c.is_control() && !matches!(c, '\r' | '\n' | '\0' | '"' | ';' | '/' | '\\'))
        .take(200)
        .collect();
    let trimmed = filtered.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "upload.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

fn validate_content_type(ct: &str) -> SlabResult<()> {
    if ct.chars().any(char::is_control) {
        return Err(SlabError::bad_request(
            "content_type contains invalid control characters",
        ));
    }
    Ok(())
}

fn validate_scope(scope: &str) -> SlabResult<&str> {
    let trimmed = scope.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err(SlabError::bad_request(
            "blob scope must be a non-empty string without control characters",
        ));
    }
    Ok(trimmed)
}

async fn reject_if_symlink(root_dir: &Path, storage_key: &str) -> SlabResult<PathBuf> {
    validate_storage_key(storage_key)?;
    let (shard, _) = storage_key
        .split_once('/')
        .ok_or_else(|| SlabError::bad_request("invalid storage key"))?;
    let shard_dir = root_dir.join(shard);
    if let Ok(meta) = fs::symlink_metadata(&shard_dir).await {
        if meta.file_type().is_symlink() {
            return Err(SlabError::forbidden("refusing to traverse symlinked shard"));
        }
    }
    let disk_path = root_dir.join(storage_key);
    if let Ok(meta) = fs::symlink_metadata(&disk_path).await {
        if meta.file_type().is_symlink() {
            return Err(SlabError::forbidden("refusing to access symlinked blob"));
        }
    }
    Ok(disk_path)
}

/// Metadata for a stored blob recorded in the `slabs_blobs` table.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct BlobMeta {
    /// Unique blob identifier (`blb_<ulid>`).
    pub id: String,
    /// Sanitized basename of the uploaded file.
    pub filename: String,
    /// Resolved MIME content type.
    pub content_type: String,
    /// Blob payload length in bytes.
    pub byte_size: i64,
    /// Lowercase hex SHA-256 digest of the blob payload.
    pub checksum_sha256: String,
    /// Sharded key (`<2-char-sha256-prefix>/<blob_id>`) used on disk or in S3.
    pub storage_key: String,
    /// Optional logical isolation scope (for example `Some("bug_report")` for framework bug-report attachments, or `None` for general app uploads).
    pub scope: Option<String>,
    /// RFC 3339 UTC creation timestamp.
    pub created_at: String,
}

impl BlobMeta {
    /// Return `true` only for passive raster image types safe to render inline
    /// (`image/png`, `image/jpeg`, `image/webp`, `image/gif`).
    ///
    /// Returns `false` for active or script-capable content such as `image/svg+xml` and `text/html`.
    #[must_use]
    pub fn is_safe_inline_content_type(&self) -> bool {
        let essence = self
            .content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        matches!(
            essence.as_str(),
            "image/png" | "image/jpeg" | "image/webp" | "image/gif"
        )
    }

    /// Build a safe `Content-Disposition` header value for serving this blob.
    ///
    /// Uses `inline` only when `allow_inline_passive` is `true` and [`BlobMeta::is_safe_inline_content_type`]
    /// returns `true`; otherwise forces `attachment` to prevent stored XSS.
    ///
    /// For non-ASCII filenames, emits an ASCII fallback `filename="..."` alongside an RFC 5987
    /// `filename*=UTF-8''...` parameter so HTTP header encoding always succeeds and preserves the
    /// original UTF-8 filename and `inline` disposition.
    #[must_use]
    pub fn safe_content_disposition(&self, allow_inline_passive: bool) -> String {
        let safe_name = clean_filename(&self.filename);
        let disposition = if allow_inline_passive && self.is_safe_inline_content_type() {
            "inline"
        } else {
            "attachment"
        };
        if safe_name
            .bytes()
            .all(|b| (0x20..=0x7e).contains(&b) && b != b'"' && b != b'\\')
        {
            format!("{disposition}; filename=\"{safe_name}\"")
        } else {
            let ascii_fallback: String = safe_name
                .chars()
                .map(|c| {
                    if c.is_ascii() && !c.is_ascii_control() && c != '"' && c != '\\' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let mut rfc5987 = String::with_capacity(safe_name.len() * 2);
            for b in safe_name.as_bytes() {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                    rfc5987.push(char::from(*b));
                } else {
                    use std::fmt::Write as _;
                    let _ = write!(rfc5987, "%{b:02X}");
                }
            }
            format!("{disposition}; filename=\"{ascii_fallback}\"; filename*=UTF-8''{rfc5987}")
        }
    }

    fn safe_headers(&self, allow_inline_passive: bool) -> (HeaderValue, HeaderValue) {
        let ct = if self.content_type.chars().any(char::is_control) {
            HeaderValue::from_static("application/octet-stream")
        } else {
            HeaderValue::from_str(&self.content_type)
                .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"))
        };
        let cd = HeaderValue::from_str(&self.safe_content_disposition(allow_inline_passive))
            .unwrap_or_else(|_| HeaderValue::from_static("attachment; filename=\"upload.bin\""));
        (ct, cd)
    }

    /// Build a hardened HTTP [`Response`] for serving `bytes` with `Content-Type`,
    /// `Content-Disposition`, `X-Content-Type-Options: nosniff`, and
    /// `Content-Security-Policy: default-src 'none'; sandbox`.
    #[must_use]
    pub fn into_safe_response(
        &self,
        bytes: impl Into<Bytes>,
        allow_inline_passive: bool,
    ) -> Response {
        let (ct, cd) = self.safe_headers(allow_inline_passive);

        (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, ct),
                (header::CONTENT_DISPOSITION, cd),
                (
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                ),
                (
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static("default-src 'none'; sandbox"),
                ),
            ],
            bytes.into(),
        )
            .into_response()
    }

    /// Build a hardened streaming HTTP [`Response`] for serving `body` with `Content-Type`,
    /// `Content-Disposition`, `X-Content-Type-Options: nosniff`,
    /// `Content-Security-Policy: default-src 'none'; sandbox`, and `Content-Length` (when
    /// [`BlobMeta::byte_size`] is non-negative).
    #[must_use]
    pub fn into_safe_stream_response(&self, body: Body, allow_inline_passive: bool) -> Response {
        let (ct, cd) = self.safe_headers(allow_inline_passive);

        let mut resp = (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, ct),
                (header::CONTENT_DISPOSITION, cd),
                (
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                ),
                (
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static("default-src 'none'; sandbox"),
                ),
            ],
            body,
        )
            .into_response();

        if let Ok(len) = u64::try_from(self.byte_size) {
            resp.headers_mut()
                .insert(header::CONTENT_LENGTH, HeaderValue::from(len));
        }

        resp
    }
}

/// Configuration for an S3-compatible object store (AWS S3, Cloudflare R2, `MinIO`, Tigris, Garage).
#[derive(Clone)]
pub struct S3Config {
    /// Base endpoint URL without a trailing slash (for example `https://s3.us-east-1.amazonaws.com`).
    pub endpoint: String,
    /// Signing region (for example `"us-east-1"` or `"auto"`).
    pub region: String,
    /// Target bucket name.
    pub bucket: String,
    /// AWS-style access key ID.
    pub access_key_id: String,
    /// AWS-style secret access key used for `SigV4` request signing.
    pub secret_access_key: String,
}

impl fmt::Debug for S3Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3Config")
            .field("endpoint", &self.endpoint)
            .field("region", &self.region)
            .field("bucket", &self.bucket)
            .field("access_key_id", &self.access_key_id)
            .field("secret_access_key", &"<redacted>")
            .finish()
    }
}

impl S3Config {
    /// Load S3 configuration from `SLABS_S3_*` environment variables.
    ///
    /// Returns `None` if `SLABS_S3_BUCKET`, `SLABS_S3_ACCESS_KEY_ID`, or
    /// `SLABS_S3_SECRET_ACCESS_KEY` is missing or if `SLABS_S3_BUCKET` is empty.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        let bucket = std::env::var("SLABS_S3_BUCKET")
            .ok()
            .filter(|s| !s.is_empty())?;
        let access_key_id = std::env::var("SLABS_S3_ACCESS_KEY_ID").ok()?;
        let secret_access_key = std::env::var("SLABS_S3_SECRET_ACCESS_KEY").ok()?;
        let region = std::env::var("SLABS_S3_REGION").unwrap_or_else(|_| "us-east-1".into());
        let endpoint = std::env::var("SLABS_S3_ENDPOINT")
            .unwrap_or_else(|_| format!("https://s3.{region}.amazonaws.com"));

        Some(Self {
            endpoint: endpoint.trim_end_matches('/').to_string(),
            region,
            bucket,
            access_key_id,
            secret_access_key,
        })
    }
}

/// Storage backend target for [`Storage`].
#[derive(Debug, Clone)]
pub enum StorageBackend {
    /// Store blobs on the local filesystem under `root_dir`.
    Local {
        /// Root directory where sharded blob files live.
        root_dir: PathBuf,
    },
    /// Store blobs in an S3-compatible object store using path-style AWS `SigV4` signing.
    S3(S3Config),
}

/// Blob storage handle backed by [`StorageBackend`] and the `slabs_blobs` table.
#[derive(Debug, Clone)]
pub struct Storage {
    db: Db,
    clock: Clock,
    backend: StorageBackend,
    http: Arc<OnceLock<reqwest::Client>>,
    max_blob_bytes: usize,
    #[cfg(feature = "images")]
    image_permits: Arc<Semaphore>,
}

impl Storage {
    /// Create a local-filesystem storage handle rooted at `root_dir`.
    #[must_use]
    pub fn new(db: Db, root_dir: PathBuf) -> Self {
        Self::with_backend(db, StorageBackend::Local { root_dir })
    }

    /// Create a storage handle with an explicit [`StorageBackend`], lazily initialized S3 HTTP
    /// client (no redirects, 10s connect timeout, 60s read timeout), and a default 10 MiB blob
    /// size limit.
    #[must_use]
    pub fn with_backend(db: Db, backend: StorageBackend) -> Self {
        Self {
            db,
            clock: Clock::system(),
            backend,
            http: Arc::new(OnceLock::new()),
            max_blob_bytes: DEFAULT_MAX_BLOB_BYTES,
            #[cfg(feature = "images")]
            image_permits: Arc::new(Semaphore::new(IMAGE_DECODE_CONCURRENCY)),
        }
    }

    /// Attach an injectable [`Clock`] for deterministic timestamps in tests.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    fn http_client(&self) -> &reqwest::Client {
        self.http.get_or_init(|| {
            reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(10))
                .read_timeout(Duration::from_secs(60))
                .build()
                .expect("failed to build reqwest client")
        })
    }

    /// Override the maximum allowed blob size in bytes (default: 10 MiB).
    #[must_use]
    pub fn with_max_blob_bytes(mut self, max_bytes: usize) -> Self {
        self.max_blob_bytes = max_bytes;
        self
    }

    /// Return the configured maximum allowed blob size in bytes.
    #[must_use]
    pub fn max_blob_bytes(&self) -> usize {
        self.max_blob_bytes
    }

    /// Return a scope-bound view over [`Storage`] that tags uploaded blobs with `scope` and
    /// verifies `scope` on reads and deletes.
    ///
    /// Works with any scope identifier (organization ID, account slug, room ID, or feature name).
    #[must_use]
    pub fn scoped(&self, scope: impl Into<String>) -> ScopedStorage {
        ScopedStorage {
            storage: self.clone(),
            scope: scope.into(),
        }
    }

    /// Write `data` to the configured backend and insert its metadata row into `slabs_blobs`
    /// with `scope = None`.
    ///
    /// Enforces [`Storage::max_blob_bytes`], sanitizes `filename`, validates `content_type`, and
    /// cleans up the written local file if inserting the metadata row fails.
    pub async fn put(
        &self,
        filename: &str,
        content_type: Option<&str>,
        data: Bytes,
    ) -> SlabResult<BlobMeta> {
        self.put_with_scope(None, filename, content_type, data)
            .await
    }

    /// Write `data` to the configured backend tagged with an explicit isolation `scope`
    /// (for example `"bug_report"`).
    ///
    /// Blobs stored with a scope are hidden from [`Storage::get_scoped`] calls expecting a
    /// different scope (including `None`), preventing general upload endpoints from leaking
    /// framework or private scoped blobs.
    pub async fn put_scoped(
        &self,
        scope: &str,
        filename: &str,
        content_type: Option<&str>,
        data: &[u8],
    ) -> SlabResult<BlobMeta> {
        let trimmed = validate_scope(scope)?;
        self.put_with_scope(
            Some(trimmed),
            filename,
            content_type,
            Bytes::copy_from_slice(data),
        )
        .await
    }

    /// Stream chunks from `stream` into the configured backend and insert its metadata row into
    /// `slabs_blobs` with `scope = None`.
    ///
    /// On [`StorageBackend::Local`], chunks are streamed directly into a temporary file while
    /// computing the SHA-256 digest incrementally so the full payload is never buffered in RAM.
    /// Enforces [`Storage::max_blob_bytes`] on every chunk, removing the temporary file immediately
    /// on size overflow or stream error.
    pub async fn put_stream<S, E>(
        &self,
        filename: &str,
        content_type: Option<&str>,
        stream: S,
    ) -> SlabResult<BlobMeta>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
        E: fmt::Display,
    {
        self.put_stream_with_scope(None, filename, content_type, false, stream)
            .await
    }

    /// Stream chunks from `stream` into the configured backend tagged with an explicit isolation
    /// `scope` (for example `"bug_report"`).
    ///
    /// Validates `scope` identically to [`Storage::put_scoped`] (trimmed, non-empty, no control
    /// characters) and streams directly to disk on [`StorageBackend::Local`].
    pub async fn put_scoped_stream<S, E>(
        &self,
        scope: &str,
        filename: &str,
        content_type: Option<&str>,
        stream: S,
    ) -> SlabResult<BlobMeta>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
        E: fmt::Display,
    {
        let trimmed = validate_scope(scope)?;
        self.put_stream_with_scope(Some(trimmed), filename, content_type, false, stream)
            .await
    }

    /// Stream a passive raster image (`image/png`, `image/jpeg`, `image/gif`, or `image/webp`) into
    /// the configured backend with `scope = None`, verifying the leading magic bytes while
    /// streaming.
    ///
    /// Rejects active formats (such as SVG or HTML) and spoofed `Content-Type` headers before
    /// inserting a `slabs_blobs` row, cleaning up any temporary file on mismatch. When
    /// `content_type` is `None`, persists the sniffed canonical MIME type.
    pub async fn put_image_stream<S, E>(
        &self,
        filename: &str,
        content_type: Option<&str>,
        stream: S,
    ) -> SlabResult<BlobMeta>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
        E: fmt::Display,
    {
        self.put_stream_with_scope(None, filename, content_type, true, stream)
            .await
    }

    /// Stream a passive raster image tagged with an explicit isolation `scope`, verifying its
    /// leading magic bytes identically to [`Storage::put_image_stream`].
    pub async fn put_scoped_image_stream<S, E>(
        &self,
        scope: &str,
        filename: &str,
        content_type: Option<&str>,
        stream: S,
    ) -> SlabResult<BlobMeta>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
        E: fmt::Display,
    {
        let trimmed = validate_scope(scope)?;
        self.put_stream_with_scope(Some(trimmed), filename, content_type, true, stream)
            .await
    }

    async fn put_stream_with_scope<S, E>(
        &self,
        scope: Option<&str>,
        filename: &str,
        content_type: Option<&str>,
        verify_image: bool,
        mut stream: S,
    ) -> SlabResult<BlobMeta>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
        E: fmt::Display,
    {
        let blob_id = id::new("blb");
        let clean_name = clean_filename(filename);

        let declared_ct = content_type.map(str::trim).filter(|s| !s.is_empty());
        if let Some(ct) = declared_ct {
            validate_content_type(ct)?;
        }

        let mut resolved_ct = declared_ct.map_or_else(
            || {
                mime_guess::from_path(&clean_name)
                    .first_or_octet_stream()
                    .to_string()
            },
            ToString::to_string,
        );
        validate_content_type(&resolved_ct)?;

        let mut header_buf = [0u8; IMAGE_MAGIC_HEADER_BYTES];
        let mut header_len: usize = 0;
        let mut image_verified = !verify_image;
        let mut local_written_path: Option<PathBuf> = None;

        let check_image_header = |buf: &[u8]| -> SlabResult<&'static str> {
            match declared_ct {
                Some(ct) => verify_image_magic_bytes(ct, buf),
                None => sniff_image_content_type(buf).ok_or_else(|| {
                    SlabError::bad_request(
                        "upload contents do not match a valid PNG, JPEG, GIF, or WebP image",
                    )
                }),
            }
        };

        let (total_bytes, checksum_sha256, storage_key) = match &self.backend {
            StorageBackend::Local { root_dir } => {
                fs::create_dir_all(root_dir).await.map_err(|e| {
                    SlabError::internal(format!("failed to create storage root dir: {e}"))
                })?;

                let tmp_path = root_dir.join(format!(".tmp_{blob_id}"));
                let mut file = fs::File::create(&tmp_path).await.map_err(|e| {
                    SlabError::internal(format!("failed to create temp blob file: {e}"))
                })?;
                let mut tmp_guard = TempFileGuard(Some(tmp_path.clone()));

                let mut hasher = Sha256::new();
                let mut total_bytes: usize = 0;

                while let Some(chunk_res) = stream.next().await {
                    let chunk = match chunk_res {
                        Ok(c) => c,
                        Err(e) => {
                            drop(file);
                            let _ = fs::remove_file(&tmp_path).await;
                            return Err(SlabError::bad_request(format!(
                                "upload stream error: {e}"
                            )));
                        }
                    };

                    let Some(next_total) = total_bytes.checked_add(chunk.len()) else {
                        drop(file);
                        let _ = fs::remove_file(&tmp_path).await;
                        return Err(SlabError::bad_request(format!(
                            "blob size exceeds maximum allowed {} bytes",
                            self.max_blob_bytes
                        )));
                    };
                    if next_total > self.max_blob_bytes {
                        drop(file);
                        let _ = fs::remove_file(&tmp_path).await;
                        return Err(SlabError::bad_request(format!(
                            "blob size {next_total} exceeds maximum allowed {} bytes",
                            self.max_blob_bytes
                        )));
                    }

                    if !chunk.is_empty() {
                        if !image_verified && header_len < IMAGE_MAGIC_HEADER_BYTES {
                            let take = (IMAGE_MAGIC_HEADER_BYTES - header_len).min(chunk.len());
                            header_buf[header_len..header_len + take]
                                .copy_from_slice(&chunk[..take]);
                            header_len += take;
                            if header_len == IMAGE_MAGIC_HEADER_BYTES {
                                match check_image_header(&header_buf[..header_len]) {
                                    Ok(canonical) => {
                                        resolved_ct = canonical.to_string();
                                        image_verified = true;
                                    }
                                    Err(err) => {
                                        drop(file);
                                        let _ = fs::remove_file(&tmp_path).await;
                                        return Err(err);
                                    }
                                }
                            }
                        }

                        if let Err(e) = file.write_all(&chunk).await {
                            drop(file);
                            let _ = fs::remove_file(&tmp_path).await;
                            return Err(SlabError::internal(format!("failed to write blob: {e}")));
                        }
                        hasher.update(&chunk);
                        total_bytes = next_total;
                    }
                }

                if !image_verified {
                    match check_image_header(&header_buf[..header_len]) {
                        Ok(canonical) => {
                            resolved_ct = canonical.to_string();
                        }
                        Err(err) => {
                            drop(file);
                            let _ = fs::remove_file(&tmp_path).await;
                            return Err(err);
                        }
                    }
                }

                if let Err(e) = file.flush().await {
                    drop(file);
                    let _ = fs::remove_file(&tmp_path).await;
                    return Err(SlabError::internal(format!("failed to flush blob: {e}")));
                }
                drop(file);

                let checksum_sha256 = hex::encode(hasher.finalize());
                let shard = &checksum_sha256[..2];
                let storage_key = format!("{shard}/{blob_id}");

                let disk_path = match reject_if_symlink(root_dir, &storage_key).await {
                    Ok(p) => p,
                    Err(e) => {
                        let _ = fs::remove_file(&tmp_path).await;
                        return Err(e);
                    }
                };

                if let Some(parent) = disk_path.parent() {
                    if let Err(e) = fs::create_dir_all(parent).await {
                        let _ = fs::remove_file(&tmp_path).await;
                        return Err(SlabError::internal(format!(
                            "failed to create storage dir: {e}"
                        )));
                    }
                }

                if let Err(e) = fs::rename(&tmp_path, &disk_path).await {
                    let _ = fs::remove_file(&tmp_path).await;
                    return Err(SlabError::internal(format!(
                        "failed to move blob into place: {e}"
                    )));
                }
                tmp_guard.disarm();

                local_written_path = Some(disk_path);
                (total_bytes, checksum_sha256, storage_key)
            }
            StorageBackend::S3(s3) => {
                let mut buf = Vec::new();
                let mut hasher = Sha256::new();
                let mut total_bytes: usize = 0;

                while let Some(chunk_res) = stream.next().await {
                    let chunk = chunk_res
                        .map_err(|e| SlabError::bad_request(format!("upload stream error: {e}")))?;
                    let next_total = total_bytes.checked_add(chunk.len()).ok_or_else(|| {
                        SlabError::bad_request(format!(
                            "blob size exceeds maximum allowed {} bytes",
                            self.max_blob_bytes
                        ))
                    })?;
                    if next_total > self.max_blob_bytes {
                        return Err(SlabError::bad_request(format!(
                            "blob size {next_total} exceeds maximum allowed {} bytes",
                            self.max_blob_bytes
                        )));
                    }
                    if !chunk.is_empty() {
                        if !image_verified && header_len < IMAGE_MAGIC_HEADER_BYTES {
                            let take = (IMAGE_MAGIC_HEADER_BYTES - header_len).min(chunk.len());
                            header_buf[header_len..header_len + take]
                                .copy_from_slice(&chunk[..take]);
                            header_len += take;
                            if header_len == IMAGE_MAGIC_HEADER_BYTES {
                                resolved_ct =
                                    check_image_header(&header_buf[..header_len])?.to_string();
                                image_verified = true;
                            }
                        }
                        buf.extend_from_slice(&chunk);
                        hasher.update(&chunk);
                        total_bytes = next_total;
                    }
                }

                if !image_verified {
                    resolved_ct = check_image_header(&header_buf[..header_len])?.to_string();
                }

                let checksum_sha256 = hex::encode(hasher.finalize());
                let shard = &checksum_sha256[..2];
                let storage_key = format!("{shard}/{blob_id}");
                validate_storage_key(&storage_key)?;

                self.s3_request(
                    s3,
                    "PUT",
                    &storage_key,
                    Some(&resolved_ct),
                    Bytes::from(buf),
                )
                .await?;

                (total_bytes, checksum_sha256, storage_key)
            }
        };

        let created_at = self.clock.now_rfc3339();
        let Ok(byte_size) = i64::try_from(total_bytes) else {
            if let Some(disk_path) = local_written_path {
                let _ = fs::remove_file(&disk_path).await;
            }
            return Err(SlabError::bad_request("blob exceeds maximum size"));
        };

        if let Err(err) = sqlx::query(
            "INSERT INTO slabs_blobs (id, filename, content_type, byte_size, checksum_sha256, storage_key, scope, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&blob_id)
        .bind(&clean_name)
        .bind(&resolved_ct)
        .bind(byte_size)
        .bind(&checksum_sha256)
        .bind(&storage_key)
        .bind(scope)
        .bind(&created_at)
        .execute(self.db.pool())
        .await
        {
            if let Some(disk_path) = local_written_path {
                let _ = fs::remove_file(&disk_path).await;
            }
            return Err(err.into());
        }

        Ok(BlobMeta {
            id: blob_id,
            filename: clean_name,
            content_type: resolved_ct,
            byte_size,
            checksum_sha256,
            storage_key,
            scope: scope.map(ToOwned::to_owned),
            created_at,
        })
    }

    async fn put_with_scope(
        &self,
        scope: Option<&str>,
        filename: &str,
        content_type: Option<&str>,
        data: Bytes,
    ) -> SlabResult<BlobMeta> {
        if data.len() > self.max_blob_bytes {
            return Err(SlabError::bad_request(format!(
                "blob size {} exceeds maximum allowed {} bytes",
                data.len(),
                self.max_blob_bytes
            )));
        }

        let blob_id = id::new("blb");
        let clean_name = clean_filename(filename);

        if let Some(ct) = content_type {
            validate_content_type(ct)?;
        }

        let resolved_ct = content_type.filter(|s| !s.is_empty()).map_or_else(
            || {
                mime_guess::from_path(&clean_name)
                    .first_or_octet_stream()
                    .to_string()
            },
            ToString::to_string,
        );
        validate_content_type(&resolved_ct)?;

        let checksum_sha256 = sha256_hex(&data);
        let shard = &checksum_sha256[..2];
        let storage_key = format!("{shard}/{blob_id}");
        validate_storage_key(&storage_key)?;

        let mut local_written_path: Option<PathBuf> = None;

        match &self.backend {
            StorageBackend::Local { root_dir } => {
                let disk_path = reject_if_symlink(root_dir, &storage_key).await?;
                if let Some(parent) = disk_path.parent() {
                    fs::create_dir_all(parent).await.map_err(|e| {
                        SlabError::internal(format!("failed to create storage dir: {e}"))
                    })?;
                }
                fs::write(&disk_path, &data)
                    .await
                    .map_err(|e| SlabError::internal(format!("failed to write blob: {e}")))?;
                local_written_path = Some(disk_path);
            }
            StorageBackend::S3(s3) => {
                self.s3_request(s3, "PUT", &storage_key, Some(&resolved_ct), data.clone())
                    .await?;
            }
        }

        let created_at = self.clock.now_rfc3339();
        let byte_size = i64::try_from(data.len())
            .map_err(|_| SlabError::bad_request("blob exceeds maximum size"))?;

        if let Err(err) = sqlx::query(
            "INSERT INTO slabs_blobs (id, filename, content_type, byte_size, checksum_sha256, storage_key, scope, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&blob_id)
        .bind(&clean_name)
        .bind(&resolved_ct)
        .bind(byte_size)
        .bind(&checksum_sha256)
        .bind(&storage_key)
        .bind(scope)
        .bind(&created_at)
        .execute(self.db.pool())
        .await
        {
            if let Some(disk_path) = local_written_path {
                let _ = fs::remove_file(&disk_path).await;
            }
            return Err(err.into());
        }

        Ok(BlobMeta {
            id: blob_id,
            filename: clean_name,
            content_type: resolved_ct,
            byte_size,
            checksum_sha256,
            storage_key,
            scope: scope.map(ToOwned::to_owned),
            created_at,
        })
    }

    /// Decode an uploaded image with strict decompression-bomb limits (`8192x8192` max dimensions,
    /// `64 MiB` max decode allocation, bounded to 4 concurrent decodes), resize it to fit within
    /// `max_width` by `max_height` preserving aspect ratio, re-encode it as PNG, and store it via
    /// [`Storage::put`].
    ///
    /// Normalizes the stored filename extension to `.png` and stores with content type `"image/png"`.
    #[cfg(feature = "images")]
    pub async fn put_resized_image(
        &self,
        filename: &str,
        data: Bytes,
        max_width: u32,
        max_height: u32,
    ) -> SlabResult<BlobMeta> {
        self.put_resized_image_scoped(None, filename, data, max_width, max_height)
            .await
    }

    /// Decode and resize an uploaded image with the same decompression-bomb limits as
    /// [`Storage::put_resized_image`] and store it tagged with an optional isolation `scope`.
    #[cfg(feature = "images")]
    pub async fn put_resized_image_scoped(
        &self,
        scope: Option<&str>,
        filename: &str,
        data: Bytes,
        max_width: u32,
        max_height: u32,
    ) -> SlabResult<BlobMeta> {
        let validated_scope = match scope {
            Some(s) => Some(validate_scope(s)?.to_owned()),
            None => None,
        };
        if max_width == 0 || max_height == 0 {
            return Err(SlabError::bad_request(
                "max_width and max_height must be greater than zero",
            ));
        }
        if data.len() > self.max_blob_bytes {
            return Err(SlabError::bad_request(format!(
                "image size {} exceeds maximum allowed {} bytes",
                data.len(),
                self.max_blob_bytes
            )));
        }

        let _permit = self
            .image_permits
            .acquire()
            .await
            .map_err(|_| SlabError::internal("image decode semaphore closed"))?;

        let buf = tokio::task::spawn_blocking(move || -> SlabResult<Vec<u8>> {
            let mut reader = image::ImageReader::new(std::io::Cursor::new(&data))
                .with_guessed_format()
                .map_err(|e| SlabError::bad_request(format!("invalid image data: {e}")))?;

            let mut limits = image::Limits::default();
            limits.max_image_width = Some(8192);
            limits.max_image_height = Some(8192);
            limits.max_alloc = Some(64 * 1024 * 1024);
            reader.limits(limits);

            let img = reader
                .decode()
                .map_err(|e| SlabError::bad_request(format!("invalid or oversized image: {e}")))?;

            let resized = img.thumbnail(max_width, max_height);
            let mut cursor = std::io::Cursor::new(Vec::new());
            resized
                .write_to(&mut cursor, image::ImageFormat::Png)
                .map_err(|e| SlabError::internal(format!("failed to encode resized image: {e}")))?;
            Ok(cursor.into_inner())
        })
        .await
        .map_err(|e| SlabError::internal(format!("image resize task failed: {e}")))??;

        let clean = clean_filename(filename);
        let stem = Path::new(&clean)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
            .unwrap_or("image");
        let out_name = format!("{stem}.png");

        self.put_with_scope(
            validated_scope.as_deref(),
            &out_name,
            Some("image/png"),
            Bytes::from(buf),
        )
        .await
    }

    /// Fetch a blob's metadata row from `slabs_blobs` and read its bytes from the backend.
    ///
    /// Returns any matching blob regardless of `scope` for backward compatibility. Prefer
    /// [`Storage::get_scoped`] in HTTP handlers so scoped blobs (such as `"bug_report"`)
    /// cannot be read across boundaries.
    ///
    /// Validates `storage_key` with [`validate_storage_key`] and rejects symlinks before reading
    /// from local disk. Returns [`SlabError::NotFound`] if `blob_id` does not exist.
    pub async fn get(&self, blob_id: &str) -> SlabResult<(BlobMeta, Bytes)> {
        let meta: BlobMeta = sqlx::query_as(
            "SELECT id, filename, content_type, byte_size, checksum_sha256, storage_key, scope, created_at
             FROM slabs_blobs
             WHERE id = ?",
        )
        .bind(blob_id)
        .fetch_optional(self.db.reader())
        .await?
        .ok_or_else(|| SlabError::not_found(format!("blob `{blob_id}` not found")))?;

        let data = self.read_blob_bytes(&meta).await?;
        Ok((meta, data))
    }

    /// Fetch a blob only if its persisted `scope` exactly matches `expected_scope`.
    ///
    /// Returns `Ok(None)` when `blob_id` does not exist or when `meta.scope.as_deref() != expected_scope`.
    /// Pass `expected_scope = None` in general `/uploads/{blob_id}` handlers so scoped blobs
    /// such as `"bug_report"` can never be read outside their owning subsystem.
    pub async fn get_scoped(
        &self,
        blob_id: &str,
        expected_scope: Option<&str>,
    ) -> SlabResult<Option<(BlobMeta, Vec<u8>)>> {
        let meta: Option<BlobMeta> = sqlx::query_as(
            "SELECT id, filename, content_type, byte_size, checksum_sha256, storage_key, scope, created_at
             FROM slabs_blobs
             WHERE id = ?",
        )
        .bind(blob_id)
        .fetch_optional(self.db.reader())
        .await?;

        let Some(meta) = meta else {
            return Ok(None);
        };
        if meta.scope.as_deref() != expected_scope {
            return Ok(None);
        }

        let data = self.read_blob_bytes(&meta).await?;
        Ok(Some((meta, data.to_vec())))
    }

    /// Fetch a blob's metadata row from `slabs_blobs` and open a streaming [`Body`] from the
    /// configured backend.
    ///
    /// Returns any matching blob regardless of `scope` for backward compatibility. Prefer
    /// [`Storage::get_scoped_stream`] in HTTP handlers so scoped blobs (such as `"bug_report"`)
    /// cannot be read across boundaries.
    ///
    /// Validates `storage_key` with [`validate_storage_key`] and rejects symlinks before opening
    /// local files. Returns [`SlabError::NotFound`] if `blob_id` does not exist.
    pub async fn get_stream(&self, blob_id: &str) -> SlabResult<(BlobMeta, Body)> {
        let meta: BlobMeta = sqlx::query_as(
            "SELECT id, filename, content_type, byte_size, checksum_sha256, storage_key, scope, created_at
             FROM slabs_blobs
             WHERE id = ?",
        )
        .bind(blob_id)
        .fetch_optional(self.db.reader())
        .await?
        .ok_or_else(|| SlabError::not_found(format!("blob `{blob_id}` not found")))?;

        let body = self.open_blob_stream(&meta).await?;
        Ok((meta, body))
    }

    /// Fetch a blob as a streaming [`Body`] only if its persisted `scope` exactly matches
    /// `expected_scope`.
    ///
    /// Returns `Ok(None)` when `blob_id` does not exist or when
    /// `meta.scope.as_deref() != expected_scope`. Pass `expected_scope = None` in general
    /// `/uploads/{blob_id}` handlers so scoped blobs such as `"bug_report"` can never be read
    /// outside their owning subsystem.
    pub async fn get_scoped_stream(
        &self,
        blob_id: &str,
        expected_scope: Option<&str>,
    ) -> SlabResult<Option<(BlobMeta, Body)>> {
        let meta: Option<BlobMeta> = sqlx::query_as(
            "SELECT id, filename, content_type, byte_size, checksum_sha256, storage_key, scope, created_at
             FROM slabs_blobs
             WHERE id = ?",
        )
        .bind(blob_id)
        .fetch_optional(self.db.reader())
        .await?;

        let Some(meta) = meta else {
            return Ok(None);
        };
        if meta.scope.as_deref() != expected_scope {
            return Ok(None);
        }

        let body = self.open_blob_stream(&meta).await?;
        Ok(Some((meta, body)))
    }

    async fn open_blob_stream(&self, meta: &BlobMeta) -> SlabResult<Body> {
        validate_storage_key(&meta.storage_key)?;

        match &self.backend {
            StorageBackend::Local { root_dir } => {
                let disk_path = reject_if_symlink(root_dir, &meta.storage_key).await?;
                let file = fs::File::open(&disk_path).await.map_err(|e| {
                    SlabError::internal(format!("failed to open blob `{}`: {e}", meta.id))
                })?;
                let stream = stream::try_unfold(
                    (file, vec![0u8; STREAM_READ_CHUNK_BYTES]),
                    |(mut file, mut buf)| async move {
                        let n = file.read(&mut buf).await?;
                        if n == 0 {
                            Ok(None)
                        } else {
                            let chunk = Bytes::copy_from_slice(&buf[..n]);
                            Ok::<_, std::io::Error>(Some((chunk, (file, buf))))
                        }
                    },
                );
                Ok(Body::from_stream(stream))
            }
            StorageBackend::S3(s3) => self.s3_get_stream(s3, &meta.storage_key).await,
        }
    }

    async fn read_blob_bytes(&self, meta: &BlobMeta) -> SlabResult<Bytes> {
        validate_storage_key(&meta.storage_key)?;

        match &self.backend {
            StorageBackend::Local { root_dir } => {
                let disk_path = reject_if_symlink(root_dir, &meta.storage_key).await?;
                let raw = fs::read(&disk_path).await.map_err(|e| {
                    SlabError::internal(format!("failed to read blob `{}`: {e}", meta.id))
                })?;
                Ok(Bytes::from(raw))
            }
            StorageBackend::S3(s3) => {
                self.s3_request(s3, "GET", &meta.storage_key, None, Bytes::new())
                    .await
            }
        }
    }

    /// List `(blob_id, created_at)` pairs for all blobs stored under `scope`.
    ///
    /// Used by automatic housekeeping to identify stale or orphaned scoped blobs (such as
    /// `"bug_report"` attachments) without loading blob payloads.
    pub async fn list_ids_by_scope(&self, scope: &str) -> SlabResult<Vec<(String, String)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, created_at
             FROM slabs_blobs
             WHERE scope = ?",
        )
        .bind(scope)
        .fetch_all(self.db.reader())
        .await?;
        Ok(rows)
    }

    /// Delete the `slabs_blobs` row for `blob_id` and remove its backend object on a best-effort basis.
    ///
    /// Validates `storage_key` with [`validate_storage_key`] before touching the filesystem.
    /// Succeeds without error if `blob_id` does not exist.
    pub async fn delete(&self, blob_id: &str) -> SlabResult<()> {
        let meta: Option<(String,)> =
            sqlx::query_as("SELECT storage_key FROM slabs_blobs WHERE id = ?")
                .bind(blob_id)
                .fetch_optional(self.db.pool())
                .await?;

        if let Some((storage_key,)) = meta {
            validate_storage_key(&storage_key)?;

            sqlx::query("DELETE FROM slabs_blobs WHERE id = ?")
                .bind(blob_id)
                .execute(self.db.pool())
                .await?;

            match &self.backend {
                StorageBackend::Local { root_dir } => {
                    if let Ok(disk_path) = reject_if_symlink(root_dir, &storage_key).await {
                        let _ = fs::remove_file(disk_path).await;
                    }
                }
                StorageBackend::S3(s3) => {
                    let _ = self
                        .s3_request(s3, "DELETE", &storage_key, None, Bytes::new())
                        .await;
                }
            }
        }
        Ok(())
    }

    /// Delete `blob_id` only if its stored `scope` matches `expected_scope`.
    ///
    /// Returns `Ok(true)` when a matching blob was deleted and `Ok(false)` when `blob_id` does
    /// not exist or belongs to a different scope.
    pub async fn delete_scoped(
        &self,
        blob_id: &str,
        expected_scope: Option<&str>,
    ) -> SlabResult<bool> {
        let meta: Option<(String, Option<String>)> =
            sqlx::query_as("SELECT storage_key, scope FROM slabs_blobs WHERE id = ?")
                .bind(blob_id)
                .fetch_optional(self.db.pool())
                .await?;

        let Some((storage_key, actual_scope)) = meta else {
            return Ok(false);
        };
        if actual_scope.as_deref() != expected_scope {
            return Ok(false);
        }

        validate_storage_key(&storage_key)?;
        sqlx::query("DELETE FROM slabs_blobs WHERE id = ?")
            .bind(blob_id)
            .execute(self.db.pool())
            .await?;

        match &self.backend {
            StorageBackend::Local { root_dir } => {
                if let Ok(disk_path) = reject_if_symlink(root_dir, &storage_key).await {
                    let _ = fs::remove_file(disk_path).await;
                }
            }
            StorageBackend::S3(s3) => {
                let _ = self
                    .s3_request(s3, "DELETE", &storage_key, None, Bytes::new())
                    .await;
            }
        }
        Ok(true)
    }

    /// Return the total stored size in bytes of all blobs tagged with `scope`.
    ///
    /// Backed by `idx_slabs_blobs_scope_created` so apps can enforce per-scope storage quotas
    /// before accepting new uploads.
    pub async fn scope_usage_bytes(&self, scope: &str) -> SlabResult<i64> {
        let (total,): (i64,) =
            sqlx::query_as("SELECT COALESCE(SUM(byte_size), 0) FROM slabs_blobs WHERE scope = ?")
                .bind(scope)
                .fetch_one(self.db.reader())
                .await?;
        Ok(total)
    }

    /// Delete up to `limit` (clamped to `1..=1000`) blobs in `scope` created more than
    /// `retention_days` days ago, removing both metadata rows and underlying files/objects.
    ///
    /// Passing `retention_days == 0` disables pruning and returns `Ok(0)`.
    pub async fn purge_scoped_older_than(
        &self,
        scope: &str,
        retention_days: u64,
        limit: i64,
    ) -> SlabResult<u64> {
        if retention_days == 0 {
            return Ok(0);
        }
        let days = i64::try_from(retention_days)
            .map_err(|_| SlabError::bad_request("storage retention_days overflow"))?;
        let cutoff = days
            .checked_mul(86_400)
            .and_then(|secs| self.clock.now().checked_sub(time::Duration::seconds(secs)))
            .ok_or_else(|| SlabError::bad_request("storage retention_days overflow"))?;
        let cutoff_str = format_rfc3339(cutoff);
        let limit = limit.clamp(1, 1000);

        let ids: Vec<(String,)> = sqlx::query_as(
            "SELECT id FROM slabs_blobs
             WHERE scope = ? AND created_at < ?
             ORDER BY created_at ASC
             LIMIT ?",
        )
        .bind(scope)
        .bind(&cutoff_str)
        .bind(limit)
        .fetch_all(self.db.reader())
        .await?;

        let mut deleted = 0u64;
        for (id,) in ids {
            if self.delete_scoped(&id, Some(scope)).await? {
                deleted += 1;
            }
        }
        Ok(deleted)
    }

    /// Sign and send a path-style AWS Signature Version 4 (`SigV4`) S3 request and validate a
    /// successful status code.
    async fn send_s3_request(
        &self,
        s3: &S3Config,
        method: &str,
        key: &str,
        content_type: Option<&str>,
        body: Bytes,
    ) -> SlabResult<reqwest::Response> {
        let canonical_uri = format!("/{}/{}", s3.bucket, key.trim_start_matches('/'));
        let url = format!("{}{}", s3.endpoint, canonical_uri);

        let host = s3
            .endpoint
            .strip_prefix("https://")
            .or_else(|| s3.endpoint.strip_prefix("http://"))
            .unwrap_or(&s3.endpoint)
            .split('/')
            .next()
            .unwrap_or("localhost");

        let now = self.clock.now();
        let date_stamp = format!(
            "{:04}{:02}{:02}",
            now.year(),
            u8::from(now.month()),
            now.day()
        );
        let amz_date = format!(
            "{date_stamp}T{:02}{:02}{:02}Z",
            now.hour(),
            now.minute(),
            now.second()
        );
        let payload_hash = sha256_hex(&body);

        let canonical_headers =
            format!("host:{host}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n");
        let signed_headers = "host;x-amz-content-sha256;x-amz-date";
        let canonical_request = format!(
            "{method}\n{canonical_uri}\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
        );

        let credential_scope = format!("{date_stamp}/{}/s3/aws4_request", s3.region);
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{credential_scope}\n{}",
            sha256_hex(canonical_request.as_bytes())
        );

        let k_date = hmac_sha256(
            format!("AWS4{}", s3.secret_access_key).as_bytes(),
            date_stamp.as_bytes(),
        );
        let k_region = hmac_sha256(&k_date, s3.region.as_bytes());
        let k_service = hmac_sha256(&k_region, b"s3");
        let k_signing = hmac_sha256(&k_service, b"aws4_request");
        let signature = hex::encode(hmac_sha256(&k_signing, string_to_sign.as_bytes()));

        let authorization = format!(
            "AWS4-HMAC-SHA256 Credential={}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}",
            s3.access_key_id
        );

        let http = self.http_client();
        let mut req = match method {
            "PUT" => http.put(&url),
            "DELETE" => http.delete(&url),
            _ => http.get(&url),
        }
        .header("host", host)
        .header("x-amz-date", &amz_date)
        .header("x-amz-content-sha256", &payload_hash)
        .header("authorization", &authorization);

        if let Some(ct) = content_type {
            req = req.header("content-type", ct);
        }
        if !body.is_empty() {
            req = req.body(body);
        }

        let resp = req
            .send()
            .await
            .map_err(|e| SlabError::internal(format!("s3 {method} failed: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let err_body = resp.text().await.unwrap_or_default();
            return Err(SlabError::internal(format!(
                "s3 {method} error {status}: {err_body}"
            )));
        }

        Ok(resp)
    }

    /// Sign and send a path-style AWS Signature Version 4 (`SigV4`) S3 request and buffer its body.
    async fn s3_request(
        &self,
        s3: &S3Config,
        method: &str,
        key: &str,
        content_type: Option<&str>,
        body: Bytes,
    ) -> SlabResult<Bytes> {
        let resp = self
            .send_s3_request(s3, method, key, content_type, body)
            .await?;

        resp.bytes()
            .await
            .map_err(|e| SlabError::internal(format!("s3 read body failed: {e}")))
    }

    /// Sign and send a `SigV4` S3 `GET` request and expose the response payload as a streaming
    /// [`Body`].
    async fn s3_get_stream(&self, s3: &S3Config, key: &str) -> SlabResult<Body> {
        let resp = self
            .send_s3_request(s3, "GET", key, None, Bytes::new())
            .await?;

        let stream = stream::try_unfold(resp, |mut resp| async move {
            match resp.chunk().await {
                Ok(Some(chunk)) => Ok(Some((chunk, resp))),
                Ok(None) => Ok(None),
                Err(err) => Err(err),
            }
        });
        Ok(Body::from_stream(stream))
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts keys of any size");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// Scope-bound view over [`Storage`] created by [`Storage::scoped`].
///
/// Automatically tags uploaded blobs with `scope` and verifies `scope` on reads, streams, and
/// deletes so blobs cannot leak or be deleted across scopes.
#[derive(Debug, Clone)]
pub struct ScopedStorage {
    storage: Storage,
    scope: String,
}

impl ScopedStorage {
    /// Return the scope identifier bound to this storage handle.
    #[must_use]
    pub fn scope(&self) -> &str {
        &self.scope
    }

    /// Write `data` to the backend tagged with this handle's `scope`.
    pub async fn put(
        &self,
        filename: &str,
        content_type: Option<&str>,
        data: Bytes,
    ) -> SlabResult<BlobMeta> {
        self.storage
            .put_scoped(&self.scope, filename, content_type, &data)
            .await
    }

    /// Stream chunks from `stream` into the backend tagged with this handle's `scope`.
    pub async fn put_stream<S, E>(
        &self,
        filename: &str,
        content_type: Option<&str>,
        stream: S,
    ) -> SlabResult<BlobMeta>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
        E: fmt::Display,
    {
        self.storage
            .put_scoped_stream(&self.scope, filename, content_type, stream)
            .await
    }

    /// Stream a passive raster image into the backend tagged with this handle's `scope`, verifying
    /// its leading magic bytes while streaming.
    pub async fn put_image_stream<S, E>(
        &self,
        filename: &str,
        content_type: Option<&str>,
        stream: S,
    ) -> SlabResult<BlobMeta>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
        E: fmt::Display,
    {
        self.storage
            .put_scoped_image_stream(&self.scope, filename, content_type, stream)
            .await
    }

    /// Decode, resize, and store an uploaded image tagged with this handle's `scope`.
    #[cfg(feature = "images")]
    pub async fn put_resized_image(
        &self,
        filename: &str,
        data: Bytes,
        max_width: u32,
        max_height: u32,
    ) -> SlabResult<BlobMeta> {
        self.storage
            .put_resized_image_scoped(Some(&self.scope), filename, data, max_width, max_height)
            .await
    }

    /// Fetch `blob_id` only if it belongs to this handle's `scope`.
    pub async fn get(&self, blob_id: &str) -> SlabResult<Option<(BlobMeta, Bytes)>> {
        Ok(self
            .storage
            .get_scoped(blob_id, Some(&self.scope))
            .await?
            .map(|(meta, data)| (meta, Bytes::from(data))))
    }

    /// Stream `blob_id` only if it belongs to this handle's `scope`.
    pub async fn get_stream(&self, blob_id: &str) -> SlabResult<Option<(BlobMeta, Body)>> {
        self.storage
            .get_scoped_stream(blob_id, Some(&self.scope))
            .await
    }

    /// Delete `blob_id` only if it belongs to this handle's `scope`.
    pub async fn delete(&self, blob_id: &str) -> SlabResult<bool> {
        self.storage.delete_scoped(blob_id, Some(&self.scope)).await
    }

    /// Return the total stored size in bytes of all blobs in this handle's `scope`.
    pub async fn usage_bytes(&self) -> SlabResult<i64> {
        self.storage.scope_usage_bytes(&self.scope).await
    }

    /// Delete up to `limit` blobs in this handle's `scope` older than `retention_days` days.
    pub async fn purge_older_than(&self, retention_days: u64, limit: i64) -> SlabResult<u64> {
        self.storage
            .purge_scoped_older_than(&self.scope, retention_days, limit)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        extract::{Path, State},
        http::{HeaderMap, StatusCode},
        routing::put,
        Router,
    };
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    type MockS3Store = Arc<Mutex<HashMap<String, (String, Bytes)>>>;

    #[tokio::test]
    async fn s3_sigv4_put_get_delete_roundtrip() {
        let store: MockS3Store = Arc::new(Mutex::new(HashMap::new()));

        let app =
            Router::new()
                .route(
                    "/{bucket}/{*key}",
                    put(
                        |State(st): State<MockS3Store>,
                         Path((bucket, key)): Path<(String, String)>,
                         headers: HeaderMap,
                         body: Bytes| async move {
                            let auth = headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("")
                                .to_string();
                            assert!(auth.starts_with(
                                "AWS4-HMAC-SHA256 Credential=ak_test/20300102/us-east-1/s3/aws4_request,"
                            ));
                            assert_eq!(
                                headers.get("x-amz-date").and_then(|v| v.to_str().ok()),
                                Some("20300102T030405Z")
                            );
                            assert!(headers.contains_key("x-amz-content-sha256"));
                            st.lock()
                                .unwrap()
                                .insert(format!("{bucket}/{key}"), (auth, body));
                            StatusCode::OK
                        },
                    )
                    .get(
                        |State(st): State<MockS3Store>,
                         Path((bucket, key)): Path<(String, String)>| async move {
                            match st.lock().unwrap().get(&format!("{bucket}/{key}")) {
                                Some((_, bytes)) => (StatusCode::OK, bytes.clone()),
                                None => (StatusCode::NOT_FOUND, Bytes::new()),
                            }
                        },
                    )
                    .delete(
                        |State(st): State<MockS3Store>,
                         Path((bucket, key)): Path<(String, String)>| async move {
                            st.lock().unwrap().remove(&format!("{bucket}/{key}"));
                            StatusCode::NO_CONTENT
                        },
                    ),
                )
                .with_state(store);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();

        let storage = Storage::with_backend(
            db,
            StorageBackend::S3(S3Config {
                endpoint: format!("http://{addr}"),
                region: "us-east-1".into(),
                bucket: "slabs-uploads".into(),
                access_key_id: "ak_test".into(),
                secret_access_key: "sk_secret".into(),
            }),
        )
        .with_clock(Clock::fixed(time::macros::datetime!(
            2030-01-02 05:04:05.678 +02:00
        )));

        let meta = storage
            .put(
                "logo.txt",
                Some("text/plain"),
                Bytes::from_static(b"s3-sigv4-works"),
            )
            .await
            .unwrap();
        let (fetched_meta, fetched_bytes) = storage.get(&meta.id).await.unwrap();
        assert_eq!(fetched_meta.filename, "logo.txt");
        assert_eq!(fetched_bytes, Bytes::from_static(b"s3-sigv4-works"));

        storage.delete(&meta.id).await.unwrap();
        assert!(storage.get(&meta.id).await.is_err());
    }

    #[test]
    fn validate_storage_key_rejects_traversal_and_malformed_keys() {
        assert!(validate_storage_key("ab/blb_01j9xyz123").is_ok());
        assert!(validate_storage_key("../etc/passwd").is_err());
        assert!(validate_storage_key("/ab/blb_01j9xyz123").is_err());
        assert!(validate_storage_key("ab/blb_123/../secret").is_err());
        assert!(validate_storage_key("AB/blb_01j9xyz123").is_err());
        assert!(validate_storage_key("ab/not_a_blob").is_err());
        assert!(validate_storage_key("ab/blb_").is_err());
    }

    #[test]
    fn sniff_and_verify_image_magic_bytes_accepts_raster_and_rejects_spoofed_payloads() {
        assert_eq!(
            sniff_image_content_type(b"\x89PNG\r\n\x1a\nrest"),
            Some("image/png")
        );
        assert_eq!(
            sniff_image_content_type(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some("image/jpeg")
        );
        assert_eq!(sniff_image_content_type(b"GIF89a..."), Some("image/gif"));
        assert_eq!(
            sniff_image_content_type(b"RIFF\x24\x00\x00\x00WEBP"),
            Some("image/webp")
        );
        assert_eq!(sniff_image_content_type(b"<svg><script/></svg>"), None);

        assert_eq!(
            verify_image_magic_bytes("image/jpg", &[0xFF, 0xD8, 0xFF, 0xE1]).unwrap(),
            "image/jpeg"
        );
        assert!(verify_image_magic_bytes("image/png", b"<svg>bad</svg>").is_err());
        assert!(verify_image_magic_bytes("image/svg+xml", b"<svg/>").is_err());
        assert!(verify_image_magic_bytes("image/png", &[0xFF, 0xD8, 0xFF, 0xE0]).is_err());
    }

    #[tokio::test]
    async fn put_image_stream_verifies_magic_bytes_across_chunks_and_cleans_up_on_spoof() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();

        let root_dir = std::env::temp_dir().join(format!("slabs_img_stream_{}", id::new("tst")));
        let storage = Storage::new(db.clone(), root_dir.clone());

        // Valid WebP split into small 3-byte chunks succeeds and sniffs canonical MIME when omitted.
        let webp_chunks = stream::iter(
            b"RIFF\x24\x00\x00\x00WEBPVP8 "
                .chunks(3)
                .map(|c| Ok::<_, std::io::Error>(Bytes::copy_from_slice(c)))
                .collect::<Vec<_>>(),
        );
        let meta = storage
            .put_image_stream("photo.bin", None, webp_chunks)
            .await
            .unwrap();
        assert_eq!(meta.content_type, "image/webp");

        // Spoofed SVG declared as image/png is rejected without inserting a DB row or leaving temp files.
        let spoof_chunks = stream::iter(vec![
            Ok::<_, std::io::Error>(Bytes::from_static(
                b"<svg xmlns='http://www.w3.org/2000/svg'>",
            )),
            Ok::<_, std::io::Error>(Bytes::from_static(b"<script>alert(1)</script></svg>")),
        ]);
        let err = storage
            .put_scoped_image_stream("pictures", "evil.png", Some("image/png"), spoof_chunks)
            .await
            .unwrap_err();
        assert_eq!(err.status_code(), StatusCode::BAD_REQUEST);

        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM slabs_blobs")
            .fetch_one(db.reader())
            .await
            .unwrap();
        assert_eq!(count, 1);

        let leftovers: Vec<_> = std::fs::read_dir(&root_dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with(".tmp_"))
            .collect();
        assert!(leftovers.is_empty());

        let _ = std::fs::remove_dir_all(&root_dir);
    }

    #[tokio::test]
    async fn tampered_storage_key_in_db_is_rejected_on_get_and_delete() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();

        let root_dir = std::env::temp_dir().join(format!("slabs_trav_test_{}", id::new("tst")));
        let storage = Storage::new(db.clone(), root_dir.clone());

        sqlx::query(
            "INSERT INTO slabs_blobs (id, filename, content_type, byte_size, checksum_sha256, storage_key, created_at)
             VALUES ('blb_evil', 'passwd', 'text/plain', 10, '00', '../../etc/passwd', '2026-01-01T00:00:00.000000Z')",
        )
        .execute(db.pool())
        .await
        .unwrap();

        assert!(storage.get("blb_evil").await.is_err());
        assert!(storage.delete("blb_evil").await.is_err());

        let _ = std::fs::remove_dir_all(&root_dir);
    }

    #[test]
    fn safe_response_forces_svg_and_html_to_attachment_and_allows_inline_png() {
        let make_meta = |filename: &str, ct: &str| BlobMeta {
            id: "blb_1".into(),
            filename: filename.into(),
            content_type: ct.into(),
            byte_size: 4,
            checksum_sha256: "deadbeef".into(),
            storage_key: "de/blb_1".into(),
            scope: None,
            created_at: "2026-01-01T00:00:00.000000Z".into(),
        };

        let svg = make_meta("evil.svg", "image/svg+xml");
        assert!(!svg.is_safe_inline_content_type());
        assert_eq!(
            svg.safe_content_disposition(true),
            "attachment; filename=\"evil.svg\""
        );
        let resp = svg.into_safe_response(b"<svg/>".to_vec(), true);
        assert_eq!(
            resp.headers().get(header::CONTENT_DISPOSITION).unwrap(),
            "attachment; filename=\"evil.svg\""
        );
        assert_eq!(
            resp.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
            "nosniff"
        );
        assert_eq!(
            resp.headers().get(header::CONTENT_SECURITY_POLICY).unwrap(),
            "default-src 'none'; sandbox"
        );

        let html = make_meta("page.html", "text/html; charset=utf-8");
        assert!(!html.is_safe_inline_content_type());
        assert!(html
            .safe_content_disposition(true)
            .starts_with("attachment;"));

        let png = make_meta("avatar.png", "image/png");
        assert!(png.is_safe_inline_content_type());
        assert_eq!(
            png.safe_content_disposition(true),
            "inline; filename=\"avatar.png\""
        );
        assert_eq!(
            png.safe_content_disposition(false),
            "attachment; filename=\"avatar.png\""
        );

        // Non-ASCII filenames preserve inline disposition and emit RFC 5987 UTF-8 filename*.
        let utf8_png = make_meta("café.png", "image/png");
        let utf8_cd = utf8_png.safe_content_disposition(true);
        assert!(
            utf8_cd.starts_with("inline; filename=\"caf_.png\"; filename*=UTF-8''caf%C3%A9.png")
        );
        let utf8_resp = utf8_png.into_safe_response(b"png".to_vec(), true);
        assert_eq!(
            utf8_resp
                .headers()
                .get(header::CONTENT_DISPOSITION)
                .unwrap(),
            utf8_cd.as_str()
        );
    }

    #[tokio::test]
    async fn put_enforces_max_blob_bytes_and_sanitizes_filenames_and_content_type() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let root_dir = std::env::temp_dir().join(format!("slabs_put_test_{}", id::new("tst")));
        let storage = Storage::new(db, root_dir.clone()).with_max_blob_bytes(16);

        // Oversized upload rejected.
        let err = storage
            .put("big.bin", None, Bytes::from(vec![0u8; 17]))
            .await
            .unwrap_err();
        assert_eq!(err.status_code(), StatusCode::BAD_REQUEST);

        // Control chars in content_type rejected.
        let err = storage
            .put(
                "ok.txt",
                Some("text/plain\r\nX-Injected: 1"),
                Bytes::from_static(b"hi"),
            )
            .await
            .unwrap_err();
        assert_eq!(err.status_code(), StatusCode::BAD_REQUEST);

        // Traversal and quote/newline injection sanitized.
        let meta = storage
            .put("../../..", Some("text/plain"), Bytes::from_static(b"ok"))
            .await
            .unwrap();
        assert_eq!(meta.filename, "upload.bin");

        let meta2 = storage
            .put(
                "dir/a\"\r\n;b.txt",
                Some("text/plain"),
                Bytes::from_static(b"ok"),
            )
            .await
            .unwrap();
        assert_eq!(meta2.filename, "ab.txt");

        let _ = std::fs::remove_dir_all(&root_dir);
    }

    #[test]
    fn s3_config_debug_redacts_secret_access_key() {
        let cfg = S3Config {
            endpoint: "https://s3.example.com".into(),
            region: "us-east-1".into(),
            bucket: "uploads".into(),
            access_key_id: "AKIA_PUBLIC".into(),
            secret_access_key: "super_secret_s3_key".into(),
        };
        let rendered = format!("{cfg:?}");
        assert!(!rendered.contains("super_secret_s3_key"));
        assert!(rendered.contains("AKIA_PUBLIC"));
        assert!(rendered.contains("<redacted>"));
    }

    #[tokio::test]
    async fn put_scoped_and_get_scoped_isolate_blobs_by_scope() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let root_dir = std::env::temp_dir().join(format!("slabs_scope_test_{}", id::new("tst")));
        let storage = Storage::new(db, root_dir.clone());

        // Reject empty or control-char scopes.
        assert!(storage
            .put_scoped("   ", "a.txt", Some("text/plain"), b"x")
            .await
            .is_err());
        assert!(storage
            .put_scoped("bad\nscope", "a.txt", Some("text/plain"), b"x")
            .await
            .is_err());

        let app_blob = storage
            .put(
                "public.txt",
                Some("text/plain"),
                Bytes::from_static(b"app-upload"),
            )
            .await
            .unwrap();
        assert_eq!(app_blob.scope, None);

        let bug_blob = storage
            .put_scoped(
                "bug_report",
                "screen.png",
                Some("image/png"),
                b"private-screenshot",
            )
            .await
            .unwrap();
        assert_eq!(bug_blob.scope.as_deref(), Some("bug_report"));

        // get_scoped(id, None) returns unscoped app blobs and refuses bug_report blobs.
        let (meta, bytes) = storage
            .get_scoped(&app_blob.id, None)
            .await
            .unwrap()
            .expect("unscoped blob should match None scope");
        assert_eq!(meta.scope, None);
        assert_eq!(bytes, b"app-upload");
        assert!(storage
            .get_scoped(&bug_blob.id, None)
            .await
            .unwrap()
            .is_none());

        // get_scoped(id, Some("bug_report")) returns only bug_report blobs.
        let (bug_meta, bug_bytes) = storage
            .get_scoped(&bug_blob.id, Some("bug_report"))
            .await
            .unwrap()
            .expect("bug_report blob should match its scope");
        assert_eq!(bug_meta.scope.as_deref(), Some("bug_report"));
        assert_eq!(bug_bytes, b"private-screenshot");
        assert!(storage
            .get_scoped(&app_blob.id, Some("bug_report"))
            .await
            .unwrap()
            .is_none());
        assert!(storage
            .get_scoped(&bug_blob.id, Some("other_scope"))
            .await
            .unwrap()
            .is_none());
        assert!(storage
            .get_scoped("blb_does_not_exist", None)
            .await
            .unwrap()
            .is_none());

        // Unscoped get() remains backward-compatible for any blob.
        let (compat_meta, compat_bytes) = storage.get(&bug_blob.id).await.unwrap();
        assert_eq!(compat_meta.scope.as_deref(), Some("bug_report"));
        assert_eq!(compat_bytes.as_ref(), b"private-screenshot");

        let _ = std::fs::remove_dir_all(&root_dir);
    }

    #[tokio::test]
    async fn put_stream_and_get_stream_multi_chunk_roundtrip() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let root_dir = std::env::temp_dir().join(format!("slabs_stream_rt_{}", id::new("tst")));
        let storage = Storage::new(db, root_dir.clone());

        // > 64 KiB total across multiple chunks so both put_stream and get_stream span chunks.
        let chunk1 = Bytes::from(vec![b'a'; 40 * 1024]);
        let chunk2 = Bytes::from(vec![b'b'; 50 * 1024]);
        let chunk3 = Bytes::from(vec![b'c'; 17 * 1024 + 13]);
        let mut expected = Vec::with_capacity(chunk1.len() + chunk2.len() + chunk3.len());
        expected.extend_from_slice(&chunk1);
        expected.extend_from_slice(&chunk2);
        expected.extend_from_slice(&chunk3);

        let upload = stream::iter(vec![
            Ok::<Bytes, &'static str>(chunk1),
            Ok(Bytes::new()),
            Ok(chunk2),
            Ok(chunk3),
        ]);

        let meta = storage
            .put_stream("archive.bin", Some("application/octet-stream"), upload)
            .await
            .unwrap();
        assert_eq!(meta.filename, "archive.bin");
        assert_eq!(meta.content_type, "application/octet-stream");
        assert_eq!(meta.byte_size, i64::try_from(expected.len()).unwrap());
        assert_eq!(meta.checksum_sha256, sha256_hex(&expected));
        assert_eq!(meta.scope, None);

        let (fetched_meta, body) = storage.get_stream(&meta.id).await.unwrap();
        assert_eq!(fetched_meta.id, meta.id);
        assert_eq!(fetched_meta.checksum_sha256, meta.checksum_sha256);
        let streamed = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        assert_eq!(streamed.as_ref(), expected.as_slice());

        let _ = std::fs::remove_dir_all(&root_dir);
    }

    #[tokio::test]
    async fn put_scoped_stream_and_get_scoped_stream_isolate_by_scope() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let root_dir = std::env::temp_dir().join(format!("slabs_stream_scope_{}", id::new("tst")));
        let storage = Storage::new(db, root_dir.clone());

        // Reject invalid scopes identically to put_scoped.
        assert!(storage
            .put_scoped_stream(
                "   ",
                "a.txt",
                Some("text/plain"),
                stream::iter(vec![Ok::<Bytes, &'static str>(Bytes::from_static(b"x"))]),
            )
            .await
            .is_err());
        assert!(storage
            .put_scoped_stream(
                "bad\nscope",
                "a.txt",
                Some("text/plain"),
                stream::iter(vec![Ok::<Bytes, &'static str>(Bytes::from_static(b"x"))]),
            )
            .await
            .is_err());

        let unscoped = storage
            .put_stream(
                "public.txt",
                Some("text/plain"),
                stream::iter(vec![
                    Ok::<Bytes, &'static str>(Bytes::from_static(b"hello-")),
                    Ok(Bytes::from_static(b"public")),
                ]),
            )
            .await
            .unwrap();
        assert_eq!(unscoped.scope, None);

        let scoped = storage
            .put_scoped_stream(
                "  bug_report  ",
                "trace.log",
                Some("text/plain"),
                stream::iter(vec![
                    Ok::<Bytes, &'static str>(Bytes::from_static(b"secret-")),
                    Ok(Bytes::from_static(b"trace")),
                ]),
            )
            .await
            .unwrap();
        assert_eq!(scoped.scope.as_deref(), Some("bug_report"));

        // Wrong scopes return Ok(None).
        assert!(storage
            .get_scoped_stream(&scoped.id, None)
            .await
            .unwrap()
            .is_none());
        assert!(storage
            .get_scoped_stream(&scoped.id, Some("other"))
            .await
            .unwrap()
            .is_none());
        assert!(storage
            .get_scoped_stream(&unscoped.id, Some("bug_report"))
            .await
            .unwrap()
            .is_none());
        assert!(storage
            .get_scoped_stream("blb_does_not_exist", None)
            .await
            .unwrap()
            .is_none());

        // Matching scopes stream exact bytes.
        let (meta, body) = storage
            .get_scoped_stream(&scoped.id, Some("bug_report"))
            .await
            .unwrap()
            .expect("matching scope should stream");
        assert_eq!(meta.scope.as_deref(), Some("bug_report"));
        let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        assert_eq!(bytes.as_ref(), b"secret-trace");

        let (pub_meta, pub_body) = storage
            .get_scoped_stream(&unscoped.id, None)
            .await
            .unwrap()
            .expect("None scope should stream unscoped blob");
        assert_eq!(pub_meta.scope, None);
        let pub_bytes = axum::body::to_bytes(pub_body, usize::MAX).await.unwrap();
        assert_eq!(pub_bytes.as_ref(), b"hello-public");

        let _ = std::fs::remove_dir_all(&root_dir);
    }

    #[tokio::test]
    async fn put_stream_rejects_oversized_and_stream_errors_without_orphan_temp_files() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let root_dir = std::env::temp_dir().join(format!("slabs_stream_limit_{}", id::new("tst")));
        let storage = Storage::new(db, root_dir.clone()).with_max_blob_bytes(32);

        // Oversized multi-chunk upload fails early with 400 Bad Request.
        let oversized = stream::iter(vec![
            Ok::<Bytes, &'static str>(Bytes::from(vec![1u8; 16])),
            Ok(Bytes::from(vec![2u8; 16])),
            Ok(Bytes::from(vec![3u8; 1])),
            Ok(Bytes::from(vec![4u8; 1024])),
        ]);
        let err = storage
            .put_stream("too_big.bin", None, oversized)
            .await
            .unwrap_err();
        assert_eq!(err.status_code(), StatusCode::BAD_REQUEST);

        // Stream failure also cleans up any temporary file.
        let failing = stream::iter(vec![
            Ok::<Bytes, &'static str>(Bytes::from_static(b"partial")),
            Err("connection reset"),
        ]);
        let err = storage
            .put_stream("broken.bin", None, failing)
            .await
            .unwrap_err();
        assert_eq!(err.status_code(), StatusCode::BAD_REQUEST);

        // Verify no .tmp_* files remain in root_dir.
        let entries: Vec<String> = std::fs::read_dir(&root_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !entries.iter().any(|name| name.starts_with(".tmp_")),
            "found orphan temp files: {entries:?}"
        );

        let _ = std::fs::remove_dir_all(&root_dir);
    }

    #[tokio::test]
    async fn safe_stream_response_sets_security_headers_and_content_length() {
        let make_meta = |filename: &str, ct: &str, byte_size: i64| BlobMeta {
            id: "blb_stream_1".into(),
            filename: filename.into(),
            content_type: ct.into(),
            byte_size,
            checksum_sha256: "deadbeef".into(),
            storage_key: "de/blb_stream_1".into(),
            scope: None,
            created_at: "2026-01-01T00:00:00.000000Z".into(),
        };

        let svg = make_meta("evil.svg", "image/svg+xml", 6);
        let svg_resp = svg.into_safe_stream_response(Body::from("<svg/>"), true);
        assert_eq!(svg_resp.status(), StatusCode::OK);
        assert_eq!(
            svg_resp.headers().get(header::CONTENT_TYPE).unwrap(),
            "image/svg+xml"
        );
        assert_eq!(
            svg_resp.headers().get(header::CONTENT_DISPOSITION).unwrap(),
            "attachment; filename=\"evil.svg\""
        );
        assert_eq!(
            svg_resp
                .headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .unwrap(),
            "nosniff"
        );
        assert_eq!(
            svg_resp
                .headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .unwrap(),
            "default-src 'none'; sandbox"
        );
        assert_eq!(svg_resp.headers().get(header::CONTENT_LENGTH).unwrap(), "6");
        let svg_body = axum::body::to_bytes(svg_resp.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(svg_body.as_ref(), b"<svg/>");

        let png = make_meta("avatar.png", "image/png", 9);
        let png_inline = png.into_safe_stream_response(Body::from("png-bytes"), true);
        assert_eq!(
            png_inline
                .headers()
                .get(header::CONTENT_DISPOSITION)
                .unwrap(),
            "inline; filename=\"avatar.png\""
        );
        assert_eq!(
            png_inline
                .headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .unwrap(),
            "nosniff"
        );
        assert_eq!(
            png_inline
                .headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .unwrap(),
            "default-src 'none'; sandbox"
        );
        assert_eq!(
            png_inline.headers().get(header::CONTENT_LENGTH).unwrap(),
            "9"
        );

        let png_attachment = png.into_safe_stream_response(Body::from("png-bytes"), false);
        assert_eq!(
            png_attachment
                .headers()
                .get(header::CONTENT_DISPOSITION)
                .unwrap(),
            "attachment; filename=\"avatar.png\""
        );

        let unknown_len = make_meta("unknown.bin", "application/octet-stream", -1);
        let unknown_resp = unknown_len.into_safe_stream_response(Body::from("x"), true);
        assert!(unknown_resp.headers().get(header::CONTENT_LENGTH).is_none());
    }

    #[tokio::test]
    async fn s3_put_stream_and_get_stream_roundtrip() {
        let store: MockS3Store = Arc::new(Mutex::new(HashMap::new()));

        let app =
            Router::new()
                .route(
                    "/{bucket}/{*key}",
                    put(
                        |State(st): State<MockS3Store>,
                         Path((bucket, key)): Path<(String, String)>,
                         headers: HeaderMap,
                         body: Bytes| async move {
                            let auth = headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("")
                                .to_string();
                            assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=ak_stream/"));
                            st.lock()
                                .unwrap()
                                .insert(format!("{bucket}/{key}"), (auth, body));
                            StatusCode::OK
                        },
                    )
                    .get(
                        |State(st): State<MockS3Store>,
                         Path((bucket, key)): Path<(String, String)>| async move {
                            match st.lock().unwrap().get(&format!("{bucket}/{key}")) {
                                Some((_, bytes)) => (StatusCode::OK, bytes.clone()),
                                None => (StatusCode::NOT_FOUND, Bytes::new()),
                            }
                        },
                    ),
                )
                .with_state(store);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();

        let storage = Storage::with_backend(
            db,
            StorageBackend::S3(S3Config {
                endpoint: format!("http://{addr}"),
                region: "us-east-1".into(),
                bucket: "slabs-stream".into(),
                access_key_id: "ak_stream".into(),
                secret_access_key: "sk_stream".into(),
            }),
        )
        .with_max_blob_bytes(64);

        let upload = stream::iter(vec![
            Ok::<Bytes, &'static str>(Bytes::from_static(b"s3-stream-")),
            Ok(Bytes::from_static(b"roundtrip")),
        ]);
        let meta = storage
            .put_stream("note.txt", Some("text/plain"), upload)
            .await
            .unwrap();
        assert_eq!(meta.byte_size, 19);
        assert_eq!(meta.checksum_sha256, sha256_hex(b"s3-stream-roundtrip"));

        let (_meta, body) = storage.get_stream(&meta.id).await.unwrap();
        let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        assert_eq!(bytes.as_ref(), b"s3-stream-roundtrip");

        // Oversized S3 stream upload rejected with 400.
        let too_big = stream::iter(vec![
            Ok::<Bytes, &'static str>(Bytes::from(vec![0u8; 40])),
            Ok(Bytes::from(vec![1u8; 25])),
        ]);
        let err = storage
            .put_stream("huge.bin", None, too_big)
            .await
            .unwrap_err();
        assert_eq!(err.status_code(), StatusCode::BAD_REQUEST);
    }
}

#[cfg(all(test, feature = "images"))]
mod image_tests {
    use super::*;
    use std::io::Cursor;

    #[tokio::test]
    async fn put_resized_image_scales_preserving_aspect_ratio_and_encodes_png() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();

        let root_dir = std::env::temp_dir().join(format!("slabs_img_test_{}", id::new("tst")));
        let storage = Storage::new(db, root_dir.clone());

        let src = image::RgbaImage::from_pixel(40, 20, image::Rgba([32, 160, 240, 255]));
        let mut src_cursor = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(src)
            .write_to(&mut src_cursor, image::ImageFormat::Png)
            .unwrap();
        let src_bytes = Bytes::from(src_cursor.into_inner());

        let meta = storage
            .put_resized_image("uploads/banner.jpg", src_bytes, 16, 16)
            .await
            .unwrap();
        assert_eq!(meta.filename, "banner.png");
        assert_eq!(meta.content_type, "image/png");

        let (_fetched_meta, stored_bytes) = storage.get(&meta.id).await.unwrap();
        let decoded = image::load_from_memory(&stored_bytes).unwrap();
        assert_eq!(decoded.width(), 16);
        assert_eq!(decoded.height(), 8);

        let _ = std::fs::remove_dir_all(&root_dir);
    }

    #[tokio::test]
    async fn put_resized_image_rejects_oversized_dimensions_decompression_bomb() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();

        let root_dir = std::env::temp_dir().join(format!("slabs_bomb_test_{}", id::new("tst")));
        let storage = Storage::new(db, root_dir.clone());

        // Craft a minimal valid PNG header advertising 10000x10000 (> 8192 limit).
        let mut png_header = Vec::new();
        png_header.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]); // PNG signature
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(b"IHDR");
        ihdr.extend_from_slice(&10_000u32.to_be_bytes()); // width = 10000
        ihdr.extend_from_slice(&10_000u32.to_be_bytes()); // height = 10000
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
        let crc = crc32_ieee(&ihdr);
        png_header.extend_from_slice(&13u32.to_be_bytes());
        png_header.extend_from_slice(&ihdr);
        png_header.extend_from_slice(&crc.to_be_bytes());

        let err = storage
            .put_resized_image("bomb.png", Bytes::from(png_header), 64, 64)
            .await
            .unwrap_err();
        assert_eq!(err.status_code(), axum::http::StatusCode::BAD_REQUEST);

        let _ = std::fs::remove_dir_all(&root_dir);
    }

    fn crc32_ieee(data: &[u8]) -> u32 {
        let mut crc: u32 = 0xffff_ffff;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        !crc
    }

    #[tokio::test]
    async fn scoped_storage_isolates_reads_and_deletes_across_scopes() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let root_dir = std::env::temp_dir().join(format!("slabs_scoped_storage_{}", id::new("t")));
        let storage = Storage::new(db, root_dir.clone());

        let org_a = storage.scoped("org_a");
        let org_b = storage.scoped("org_b");

        let meta_a = org_a
            .put(
                "notes.txt",
                Some("text/plain"),
                Bytes::from_static(b"alpha"),
            )
            .await
            .unwrap();
        assert_eq!(meta_a.scope.as_deref(), Some("org_a"));

        let (_, bytes) = org_a
            .get(&meta_a.id)
            .await
            .unwrap()
            .expect("own scope read");
        assert_eq!(bytes, Bytes::from_static(b"alpha"));
        assert!(org_b.get(&meta_a.id).await.unwrap().is_none());
        assert!(org_b.get_stream(&meta_a.id).await.unwrap().is_none());

        // Cross-scope delete refuses and leaves blob intact.
        assert!(!org_b.delete(&meta_a.id).await.unwrap());
        assert!(org_a.get(&meta_a.id).await.unwrap().is_some());

        // Same-scope delete removes the blob.
        assert!(org_a.delete(&meta_a.id).await.unwrap());
        assert!(org_a.get(&meta_a.id).await.unwrap().is_none());

        let _ = std::fs::remove_dir_all(&root_dir);
    }

    #[tokio::test]
    async fn scope_usage_bytes_and_purge_scoped_older_than_enforce_quotas_and_retention() {
        let db = Db::connect("sqlite::memory:").await.unwrap();
        db.init_system_tables().await.unwrap();
        let clock = Clock::fixed(time::OffsetDateTime::now_utc());
        let root_dir = std::env::temp_dir().join(format!("slabs_scope_quota_{}", id::new("t")));
        let storage = Storage::new(db, root_dir.clone()).with_clock(clock.clone());

        let reports = storage.scoped("bug_report");
        let other = storage.scoped("avatars");

        let b1 = reports
            .put("a.txt", Some("text/plain"), Bytes::from_static(b"12345"))
            .await
            .unwrap();
        let _b2 = other
            .put(
                "b.txt",
                Some("text/plain"),
                Bytes::from_static(b"1234567890"),
            )
            .await
            .unwrap();
        assert_eq!(reports.usage_bytes().await.unwrap(), 5);
        assert_eq!(other.usage_bytes().await.unwrap(), 10);

        clock.advance(std::time::Duration::from_hours(10 * 24));
        let b3 = reports
            .put("c.txt", Some("text/plain"), Bytes::from_static(b"123"))
            .await
            .unwrap();
        assert_eq!(reports.usage_bytes().await.unwrap(), 8);

        let purged = reports.purge_older_than(7, 100).await.unwrap();
        assert_eq!(purged, 1);
        assert!(reports.get(&b1.id).await.unwrap().is_none());
        assert!(reports.get(&b3.id).await.unwrap().is_some());
        assert_eq!(reports.usage_bytes().await.unwrap(), 3);
        assert_eq!(other.usage_bytes().await.unwrap(), 10);

        let _ = std::fs::remove_dir_all(&root_dir);
    }
}
