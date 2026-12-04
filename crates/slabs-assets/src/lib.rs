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
//! - **Dot-prefixed paths are skipped**: any file or directory whose name starts with `.` (such as `.DS_Store`, `.git/`, or `styles/.env`) is ignored before recursing.
//! - **Symlinks are skipped**: symbolic links (both files and directories) are ignored using `symlink_metadata` so asset loading cannot escape the asset root.
//! - **Bounded memory**: single files larger than [`MAX_ASSET_FILE_BYTES`] (10 MiB) and files that would push total loaded bytes past [`MAX_ASSETS_TOTAL_BYTES`] (128 MiB) are skipped.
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

/// Maximum allowed size in bytes for a single static asset (10 MiB).
pub const MAX_ASSET_FILE_BYTES: usize = 10 * 1024 * 1024;

/// Maximum allowed total size in bytes across all static assets loaded into memory (128 MiB).
pub const MAX_ASSETS_TOTAL_BYTES: usize = 128 * 1024 * 1024;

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
    stylesheet_urls: Arc<[String]>,
    behavior_urls: Arc<[String]>,
}

impl fmt::Debug for Assets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Assets")
            .field("count", &self.entries.len())
            .field("stylesheets", &self.stylesheet_urls.len())
            .field("behaviors", &self.behavior_urls.len())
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
    /// Skips symlinks, dot-prefixed files and directories (at any depth), files larger than
    /// [`MAX_ASSET_FILE_BYTES`] (10 MiB), and files that would exceed [`MAX_ASSETS_TOTAL_BYTES`]
    /// (128 MiB). Returns an empty store if `root` is not a directory.
    #[must_use]
    pub fn from_dir(root: &Path) -> Self {
        Self::from_dir_with_limits(root, MAX_ASSET_FILE_BYTES, MAX_ASSETS_TOTAL_BYTES)
    }

    fn from_dir_with_limits(root: &Path, max_file_bytes: usize, max_total_bytes: usize) -> Self {
        let mut entries = BTreeMap::new();
        let mut total_bytes = 0usize;
        if root.is_dir() {
            collect_recursive(
                root,
                root,
                &mut entries,
                &mut total_bytes,
                max_file_bytes,
                max_total_bytes,
            );
        }
        let stylesheet_urls: Vec<String> = entries
            .values()
            .filter(|e| {
                e.logical_path.starts_with("styles/")
                    && Path::new(&e.logical_path)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("css"))
            })
            .map(|e| format!("/assets/{}/{}", e.hash, e.logical_path))
            .collect();
        let behavior_urls: Vec<String> = entries
            .values()
            .filter(|e| {
                e.logical_path.starts_with("behaviors/")
                    && Path::new(&e.logical_path)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("js"))
            })
            .map(|e| format!("/assets/{}/{}", e.hash, e.logical_path))
            .collect();
        Self {
            entries: Arc::new(entries),
            stylesheet_urls: Arc::from(stylesheet_urls),
            behavior_urls: Arc::from(behavior_urls),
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
        self.stylesheet_urls.to_vec()
    }

    /// Borrows the precomputed slice of hashed `.css` URLs under `styles/` with zero allocation.
    #[must_use]
    pub fn stylesheet_urls_slice(&self) -> &[String] {
        &self.stylesheet_urls
    }

    /// Returns all hashed `/assets/{hash}/{path}` URLs for `.js` files under `behaviors/`, sorted lexicographically.
    pub fn behavior_urls(&self) -> Vec<String> {
        self.behavior_urls.to_vec()
    }

    /// Borrows the precomputed slice of hashed `.js` URLs under `behaviors/` with zero allocation.
    #[must_use]
    pub fn behavior_urls_slice(&self) -> &[String] {
        &self.behavior_urls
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

fn collect_recursive(
    root: &Path,
    current: &Path,
    out: &mut BTreeMap<String, AssetEntry>,
    total_bytes: &mut usize,
    max_file_bytes: usize,
    max_total_bytes: usize,
) {
    let Ok(read_dir) = fs::read_dir(current) else {
        return;
    };
    let mut paths: Vec<PathBuf> = read_dir.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();

    for path in paths {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }

        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let file_type = meta.file_type();
        if file_type.is_symlink() {
            continue;
        }

        if file_type.is_dir() {
            collect_recursive(
                root,
                &path,
                out,
                total_bytes,
                max_file_bytes,
                max_total_bytes,
            );
        } else if file_type.is_file() {
            let Ok(file_len) = usize::try_from(meta.len()) else {
                continue;
            };
            if file_len > max_file_bytes || total_bytes.saturating_add(file_len) > max_total_bytes {
                tracing::warn!(
                    path = %path.display(),
                    bytes = file_len,
                    max_file_bytes,
                    max_total_bytes,
                    "skipping static asset exceeding configured size limit"
                );
                continue;
            }

            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let logical_path = rel.to_string_lossy().replace('\\', "/");
            if logical_path.split('/').any(|seg| seg.starts_with('.')) {
                continue;
            }
            let raw = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(err) => {
                    tracing::warn!(
                        path = %path.display(),
                        error = %err,
                        "skipping unreadable static asset"
                    );
                    continue;
                }
            };
            if raw.len() > max_file_bytes || total_bytes.saturating_add(raw.len()) > max_total_bytes
            {
                tracing::warn!(
                    path = %path.display(),
                    bytes = raw.len(),
                    max_file_bytes,
                    max_total_bytes,
                    "skipping static asset exceeding configured size limit"
                );
                continue;
            }
            *total_bytes += raw.len();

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn make_temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "slabs_assets_test_{label}_{}_{}",
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn skips_nested_dotfiles_and_dot_directories() {
        let dir = make_temp_dir("dotfiles");
        fs::create_dir_all(dir.join("styles")).unwrap();
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join("styles/app.css"), "body{}").unwrap();
        fs::write(dir.join("styles/.env"), "SECRET=123").unwrap();
        fs::write(dir.join(".git/config"), "[core]").unwrap();
        fs::write(dir.join(".DS_Store"), "junk").unwrap();

        let assets = Assets::from_dir(&dir);
        assert!(assets.url("styles/app.css").starts_with("/assets/"));
        assert!(!assets.url("styles/app.css").contains("/missing/"));
        assert_eq!(assets.url("styles/.env"), "/assets/missing/styles/.env");
        assert_eq!(assets.url(".git/config"), "/assets/missing/.git/config");
        assert_eq!(assets.url(".DS_Store"), "/assets/missing/.DS_Store");

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn skips_symlinked_files_and_directories() {
        use std::os::unix::fs::symlink;

        let dir = make_temp_dir("symlinks");
        let outside = make_temp_dir("outside");
        fs::write(outside.join("secret.txt"), "top-secret").unwrap();
        fs::create_dir_all(outside.join("sub")).unwrap();
        fs::write(outside.join("sub/leak.css"), "body{}").unwrap();
        fs::write(dir.join("ok.txt"), "hello").unwrap();

        symlink(outside.join("secret.txt"), dir.join("linked.txt")).unwrap();
        symlink(outside.join("sub"), dir.join("linked_dir")).unwrap();

        let assets = Assets::from_dir(&dir);
        assert!(!assets.url("ok.txt").contains("/missing/"));
        assert_eq!(assets.url("linked.txt"), "/assets/missing/linked.txt");
        assert_eq!(
            assets.url("linked_dir/leak.css"),
            "/assets/missing/linked_dir/leak.css"
        );

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn enforces_per_file_and_total_size_caps() {
        let dir = make_temp_dir("caps");
        fs::write(dir.join("a.txt"), vec![b'a'; 60]).unwrap();
        fs::write(dir.join("b.txt"), vec![b'b'; 60]).unwrap();
        fs::write(dir.join("too_big.txt"), vec![b'x'; 200]).unwrap();

        // Cap: 100 bytes per file, 100 bytes total -> only a.txt loads, b.txt exceeds total, too_big exceeds per-file.
        let assets = Assets::from_dir_with_limits(&dir, 100, 100);
        assert!(!assets.url("a.txt").contains("/missing/"));
        assert_eq!(assets.url("b.txt"), "/assets/missing/b.txt");
        assert_eq!(assets.url("too_big.txt"), "/assets/missing/too_big.txt");

        let _ = fs::remove_dir_all(&dir);
    }
}
