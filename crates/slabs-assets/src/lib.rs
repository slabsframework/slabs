//! Zero-build static asset store with SHA-256 content-hashed URLs.
//!
//! This crate owns [`Assets`] and [`AssetEntry`], which load static files into memory at boot
//! without a JS bundler or build step.
//!
//! # Route paths and URL format
//!
//! - [`Assets::url`] maps a relative path such as `"styles/app.css"` to `/assets/{hash}/{path}` (for example `/assets/a1b2c3d4e5f6/styles/app.css`).
//! - `{hash}` is the first 12 lowercase hex characters of the file's SHA-256 digest.
//! - Unknown paths resolve to `/assets/missing/{path}` so templates render a predictable broken path instead of panicking.
//! - `slabs-http` serves `GET /assets/{hash}/{*path}` via [`Assets::get`] with `Cache-Control: public, max-age=31536000, immutable` and returns HTTP 404 on missing paths or mismatched hashes.
//!
//! # Invariants
//!
//! - **Loaded once into memory**: [`Assets::from_dir`] recursively reads all files into an `Arc<BTreeMap<String, AssetEntry>>`. Disk changes are not visible until you build a new [`Assets`] instance.
//! - **Missing root is safe**: passing a non-existent directory to [`Assets::from_dir`] returns an empty store.
//! - **Normalized paths**: logical paths always use forward slashes (`/`), and [`Assets::url`] and [`Assets::get`] strip leading `/` characters.
//! - **Dot-prefixed paths are skipped**: any file whose relative path starts with `.` (such as `.DS_Store` or files under `.git/`) is ignored.
//! - **Deterministic discovery**: [`Assets::stylesheet_urls`] returns sorted URLs for `.css` files under `styles/`, and [`Assets::behavior_urls`] returns sorted URLs for `.js` files under `behaviors/` (case-insensitive extensions).
//! - **Exact hash verification**: [`Assets::get`] returns `None` unless both `logical_path` and the 12-character `hash` match the loaded entry.
//!
//! # Usage
//!
//! ```rust,no_run
//! use slabs_assets::Assets;
//! use std::path::Path;
//!
//! let assets = Assets::from_dir(Path::new("./assets"));
//! let app_css = assets.url("styles/app.css");
//! let all_css = assets.stylesheet_urls();
//! let all_js = assets.behavior_urls();
//!
//! // Serve a request to GET /assets/{hash}/{*path}.
//! if let Some(entry) = assets.get("a1b2c3d4e5f6", "styles/app.css") {
//!     let _ct = &entry.content_type;
//!     let _bytes = &entry.bytes;
//! }
//! let _ = (app_css, all_css, all_js);
//! ```

use bytes::Bytes;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Single static asset loaded into memory with its SHA-256 prefix and MIME type.
#[derive(Debug, Clone)]
pub struct AssetEntry {
    /// Forward-slash path relative to the asset root (for example `styles/app.css`).
    pub logical_path: String,
    /// First 12 lowercase hex characters of the file's SHA-256 digest.
    pub hash: String,
    /// Guessed MIME type for the HTTP `Content-Type` header, defaulting to `application/octet-stream`.
    pub content_type: String,
    /// Raw file bytes cached in memory.
    pub bytes: Bytes,
}

/// Immutable in-memory static asset store keyed by normalized logical path.
///
/// Scans an `assets/` directory at boot with [`Assets::from_dir`] and resolves content-hashed
/// `/assets/{hash}/{path}` URLs with zero external build tools.
#[derive(Clone, Default)]
pub struct Assets {
    entries: Arc<BTreeMap<String, AssetEntry>>,
}

impl fmt::Debug for Assets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Assets")
            .field("count", &self.entries.len())
            .finish()
    }
}

impl Assets {
    /// Returns an empty [`Assets`] store containing no entries.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Recursively reads files under `root`, computes 12-character SHA-256 hex prefixes, and caches bytes in memory.
    ///
    /// Skips files whose relative path starts with `.`. Returns an empty store if `root` is not a directory.
    #[must_use]
    pub fn from_dir(root: &Path) -> Self {
        let mut entries = BTreeMap::new();
        if root.is_dir() {
            collect_recursive(root, root, &mut entries);
        }
        Self {
            entries: Arc::new(entries),
        }
    }

    /// Resolves `logical_path` (for example `"styles/campfire.css"`) to `/assets/{hash}/{path}`.
    ///
    /// Strips leading `/` characters before lookup. Returns `/assets/missing/{path}` if no asset matches.
    pub fn url(&self, logical_path: &str) -> String {
        let clean = logical_path.trim_start_matches('/');
        if let Some(entry) = self.entries.get(clean) {
            format!("/assets/{}/{}", entry.hash, entry.logical_path)
        } else {
            format!("/assets/missing/{clean}")
        }
    }

    /// Returns all hashed `/assets/{hash}/{path}` URLs for `.css` files under `styles/`, sorted lexicographically.
    pub fn stylesheet_urls(&self) -> Vec<String> {
        self.entries
            .values()
            .filter(|e| {
                e.logical_path.starts_with("styles/")
                    && Path::new(&e.logical_path)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("css"))
            })
            .map(|e| format!("/assets/{}/{}", e.hash, e.logical_path))
            .collect()
    }

    /// Returns all hashed `/assets/{hash}/{path}` URLs for `.js` files under `behaviors/`, sorted lexicographically.
    pub fn behavior_urls(&self) -> Vec<String> {
        self.entries
            .values()
            .filter(|e| {
                e.logical_path.starts_with("behaviors/")
                    && Path::new(&e.logical_path)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("js"))
            })
            .map(|e| format!("/assets/{}/{}", e.hash, e.logical_path))
            .collect()
    }

    /// Looks up an [`AssetEntry`] for HTTP serving by exact `hash` and `logical_path`.
    ///
    /// Strips leading `/` characters from `logical_path`. Returns `None` if the path is unknown or `hash` does not match.
    pub fn get(&self, hash: &str, logical_path: &str) -> Option<&AssetEntry> {
        let clean = logical_path.trim_start_matches('/');
        let entry = self.entries.get(clean)?;
        if entry.hash == hash {
            Some(entry)
        } else {
            None
        }
    }
}

fn collect_recursive(root: &Path, current: &Path, out: &mut BTreeMap<String, AssetEntry>) {
    let Ok(read_dir) = fs::read_dir(current) else {
        return;
    };
    let mut paths: Vec<PathBuf> = read_dir.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();

    for path in paths {
        if path.is_dir() {
            collect_recursive(root, &path, out);
        } else if path.is_file() {
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let logical_path = rel.to_string_lossy().replace('\\', "/");
            if logical_path.starts_with('.') {
                continue;
            }
            let Ok(raw) = fs::read(&path) else {
                continue;
            };
            let mut hasher = Sha256::new();
            hasher.update(&raw);
            let hash = hex::encode(hasher.finalize())[..12].to_string();
            let content_type = mime_guess::from_path(&path)
                .first_or_octet_stream()
                .to_string();

            out.insert(
                logical_path.clone(),
                AssetEntry {
                    logical_path,
                    hash,
                    content_type,
                    bytes: Bytes::from(raw),
                },
            );
        }
    }
}
