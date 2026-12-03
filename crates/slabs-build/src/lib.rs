//! Compile-time filesystem discovery and code generation for Slabs transaction scripts and background jobs.
//!
//! # What this crate owns
//!
//! - [`discover`]: a single-call `build.rs` entry point that scans `slabs/<feature>/*.rs` and
//!   `jobs/*.rs` under `CARGO_MANIFEST_DIR` and writes `$OUT_DIR/discovered_slabs.rs`.
//! - Generated items in `$OUT_DIR/discovered_slabs.rs` (included via `slabs::discover_slabs!()`):
//!   - `pub mod discovered_slabs`: one submodule per feature directory containing `#[path = "..."] pub mod <stem>;` for each discovered slab.
//!   - `pub mod discovered_jobs`: `#[path = "..."] pub mod <stem>;` for each discovered job.
//!   - `pub fn collect_slabs() -> Vec<::slabs::SlabDef>`: calls `slab()` on every discovered slab in sorted order.
//!   - `pub fn collect_jobs() -> Vec<::slabs::JobDef>`: calls `job()` on every discovered job in sorted order.
//!
//! # Agent invariants
//!
//! - Keep `build.rs` to one line: `slabs_build::discover();`.
//! - Every file at `slabs/<feature>/<action>.rs` must expose `pub fn slab() -> SlabDef`.
//! - Every file at `jobs/<name>.rs` must expose `pub fn job() -> JobDef`.
//! - Feature names and file stems must match `^[a-z][a-z0-9_]*$` and must not be Rust strict or
//!   reserved keywords.
//! - [`discover`] skips feature directories whose names start with `.` or `_`, skips `.rs`
//!   files named `mod.rs` or starting with `_`, and skips symlinks. Use a leading `_` (such as
//!   `_helpers.rs`) for private files that do not export `slab()` or `job()`.
//! - [`discover`] emits `cargo:rerun-if-changed` directives for `slabs/`, `jobs/`, each feature
//!   directory, and every discovered `.rs` file (rejecting paths with CR/LF characters).
//! - `cargo fmt` does not traverse files included from `OUT_DIR` via `include!`, so run `slabs fmt`
//!   to format files inside `slabs/` and `jobs/`.
//!
//! # Example
//!
//! Call [`discover`] from `build.rs`:
//!
//! ```rust,no_run
//! slabs_build::discover();
//! ```
//!
//! Then include the generated module in `src/lib.rs`:
//!
//! ```rust,ignore
//! slabs::discover_slabs!();
//! ```

use std::collections::BTreeMap;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

const RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "abstract", "become", "box", "do", "final", "macro",
    "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
];

#[derive(Debug, Default)]
struct DiscoverOutput {
    rerun_paths: Vec<String>,
    warnings: Vec<String>,
    code: String,
}

/// Scan `slabs/<feature>/*.rs` and `jobs/*.rs` under `CARGO_MANIFEST_DIR` and write `$OUT_DIR/discovered_slabs.rs`.
///
/// Skips directories starting with `.` or `_`, skips `.rs` files named `mod.rs` or starting
/// with `_`, and skips symlinks. Validates identifiers against `^[a-z][a-z0-9_]*$` (rejecting
/// Rust keywords), ensures canonicalized paths stay inside `CARGO_MANIFEST_DIR`, and rejects
/// paths containing CR or LF before emitting `cargo:rerun-if-changed` directives.
pub fn discover() {
    let manifest_dir =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set"));

    let output = discover_in(&manifest_dir, &out_dir).unwrap_or_else(|err| {
        panic!("slabs-build discovery failed: {err}");
    });

    for path in &output.rerun_paths {
        println!("cargo:rerun-if-changed={path}");
    }
    for warning in &output.warnings {
        println!("cargo:warning={warning}");
    }
}

fn discover_in(manifest_dir: &Path, out_dir: &Path) -> Result<DiscoverOutput, String> {
    let canonical_manifest = fs::canonicalize(manifest_dir).map_err(|e| {
        format!(
            "failed to canonicalize manifest dir `{}`: {e}",
            manifest_dir.display()
        )
    })?;

    let mut out = DiscoverOutput::default();
    let slabs_root = manifest_dir.join("slabs");
    let jobs_root = manifest_dir.join("jobs");

    out.rerun_paths.push(validate_cargo_path(&slabs_root)?);
    out.rerun_paths.push(validate_cargo_path(&jobs_root)?);

    let mut features: BTreeMap<String, Vec<(String, PathBuf)>> = BTreeMap::new();
    if let Some(slabs_dir) = check_non_symlink_dir(&slabs_root, &canonical_manifest, &mut out)? {
        let mut entries: Vec<PathBuf> = fs::read_dir(&slabs_dir)
            .map_err(|e| format!("failed to read `{}`: {e}", slabs_dir.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        entries.sort();

        for feature_dir in entries {
            let Some(feature_name) = feature_dir.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if feature_name.starts_with('.') || feature_name.starts_with('_') {
                continue;
            }
            let Some(canonical_feature_dir) =
                check_non_symlink_dir(&feature_dir, &canonical_manifest, &mut out)?
            else {
                continue;
            };
            validate_ident("feature directory", feature_name, &feature_dir)?;
            out.rerun_paths.push(validate_cargo_path(&feature_dir)?);

            let mut dir_entries: Vec<PathBuf> = fs::read_dir(&canonical_feature_dir)
                .map_err(|e| format!("failed to read `{}`: {e}", feature_dir.display()))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .collect();
            dir_entries.sort();

            let mut scripts = Vec::new();
            for entry in dir_entries {
                let Ok(meta) = fs::symlink_metadata(&entry) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    out.warnings.push(format!(
                        "slabs-build: skipping symlink `{}`",
                        sanitize_warning(&entry.display().to_string())
                    ));
                    continue;
                }
                if meta.file_type().is_dir() {
                    let sub_name = entry.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    if !sub_name.starts_with('.')
                        && !sub_name.starts_with('_')
                        && dir_contains_rs_files(&entry)
                    {
                        out.warnings.push(format!(
                            "slabs-build: ignoring nested directory `{}` containing .rs files; slabs must live directly under slabs/<feature>/*.rs",
                            sanitize_warning(&entry.display().to_string())
                        ));
                    }
                    continue;
                }
                if !meta.file_type().is_file()
                    || entry.extension().and_then(|e| e.to_str()) != Some("rs")
                {
                    continue;
                }

                let Some(stem) = entry.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if stem == "mod" || stem.starts_with('_') {
                    continue;
                }
                validate_ident("slab file", stem, &entry)?;
                ensure_within_manifest(&entry, &canonical_manifest)?;
                out.rerun_paths.push(validate_cargo_path(&entry)?);
                scripts.push((stem.to_string(), entry));
            }

            if !scripts.is_empty() {
                features.insert(feature_name.to_string(), scripts);
            }
        }
    }

    let mut jobs: Vec<(String, PathBuf)> = Vec::new();
    if let Some(jobs_dir) = check_non_symlink_dir(&jobs_root, &canonical_manifest, &mut out)? {
        let mut files: Vec<PathBuf> = fs::read_dir(&jobs_dir)
            .map_err(|e| format!("failed to read `{}`: {e}", jobs_dir.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        files.sort();

        for file in files {
            let Ok(meta) = fs::symlink_metadata(&file) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                out.warnings.push(format!(
                    "slabs-build: skipping symlink `{}`",
                    sanitize_warning(&file.display().to_string())
                ));
                continue;
            }
            if !meta.file_type().is_file()
                || file.extension().and_then(|e| e.to_str()) != Some("rs")
            {
                continue;
            }
            let Some(stem) = file.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if stem == "mod" || stem.starts_with('_') {
                continue;
            }
            validate_ident("job file", stem, &file)?;
            ensure_within_manifest(&file, &canonical_manifest)?;
            out.rerun_paths.push(validate_cargo_path(&file)?);
            jobs.push((stem.to_string(), file));
        }
    }

    let mut code = String::new();
    code.push_str("// @generated by slabs-build. Do not edit by hand.\n");
    code.push_str(
        "/// Auto-discovered HTTP Transaction Script modules (`slabs/<feature>/*.rs`).\n",
    );
    code.push_str("pub mod discovered_slabs {\n");
    for (feature, scripts) in &features {
        let _ = writeln!(
            code,
            "    /// Transaction scripts for the `{feature}` feature."
        );
        let _ = writeln!(code, "    pub mod {feature} {{");
        for (stem, path) in scripts {
            let _ = writeln!(
                code,
                "        /// Auto-discovered transaction script `{feature}.{stem}`."
            );
            let _ = writeln!(code, "        #[path = {:?}]", normalize_path(path));
            let _ = writeln!(code, "        pub mod {stem};");
        }
        code.push_str("    }\n");
    }
    code.push_str("}\n\n");

    code.push_str("/// Auto-discovered background job modules (`jobs/*.rs`).\n");
    code.push_str("pub mod discovered_jobs {\n");
    for (stem, path) in &jobs {
        let _ = writeln!(code, "    /// Auto-discovered background job `{stem}`.");
        let _ = writeln!(code, "    #[path = {:?}]", normalize_path(path));
        let _ = writeln!(code, "    pub mod {stem};");
    }
    code.push_str("}\n\n");

    code.push_str("/// Returns all auto-discovered [`::slabs::SlabDef`] route definitions.\n");
    code.push_str("#[must_use]\n");
    code.push_str("pub fn collect_slabs() -> Vec<::slabs::SlabDef> {\n");
    code.push_str("    vec![\n");
    for (feature, scripts) in &features {
        for (stem, _) in scripts {
            let _ = writeln!(code, "        discovered_slabs::{feature}::{stem}::slab(),");
        }
    }
    code.push_str("    ]\n");
    code.push_str("}\n\n");

    code.push_str(
        "/// Returns all auto-discovered [`::slabs::JobDef`] background job definitions.\n",
    );
    code.push_str("#[must_use]\n");
    code.push_str("pub fn collect_jobs() -> Vec<::slabs::JobDef> {\n");
    code.push_str("    vec![\n");
    for (stem, _) in &jobs {
        let _ = writeln!(code, "        discovered_jobs::{stem}::job(),");
    }
    code.push_str("    ]\n");
    code.push_str("}\n");

    fs::write(out_dir.join("discovered_slabs.rs"), &code)
        .map_err(|e| format!("failed to write discovered_slabs.rs: {e}"))?;
    out.code = code;

    Ok(out)
}

fn check_non_symlink_dir(
    path: &Path,
    canonical_manifest: &Path,
    out: &mut DiscoverOutput,
) -> Result<Option<PathBuf>, String> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Ok(None);
    };
    if meta.file_type().is_symlink() {
        out.warnings.push(format!(
            "slabs-build: skipping symlink `{}`",
            sanitize_warning(&path.display().to_string())
        ));
        return Ok(None);
    }
    if !meta.file_type().is_dir() {
        return Ok(None);
    }
    let canonical = ensure_within_manifest(path, canonical_manifest)?;
    Ok(Some(canonical))
}

fn ensure_within_manifest(path: &Path, canonical_manifest: &Path) -> Result<PathBuf, String> {
    let canonical = fs::canonicalize(path)
        .map_err(|e| format!("failed to canonicalize `{}`: {e}", path.display()))?;
    if !canonical.starts_with(canonical_manifest) {
        return Err(format!(
            "path `{}` escapes manifest directory `{}`",
            path.display(),
            canonical_manifest.display()
        ));
    }
    Ok(canonical)
}

fn is_valid_ident(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    if !bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
        return false;
    }
    !RUST_KEYWORDS.contains(&name)
}

fn validate_ident(kind: &str, name: &str, path: &Path) -> Result<(), String> {
    if is_valid_ident(name) {
        Ok(())
    } else {
        Err(format!(
            "invalid {kind} name `{name}` at `{}`: must match ^[a-z][a-z0-9_]*$ and not be a Rust keyword",
            path.display()
        ))
    }
}

fn validate_cargo_path(path: &Path) -> Result<String, String> {
    let s = path.to_string_lossy();
    if s.contains('\r') || s.contains('\n') {
        return Err(format!(
            "path `{}` contains forbidden CR or LF characters",
            path.display()
        ));
    }
    Ok(s.into_owned())
}

fn sanitize_warning(msg: &str) -> String {
    msg.replace(['\r', '\n'], " ")
}

fn dir_contains_rs_files(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.file_type().is_file() && path.extension().and_then(|e| e.to_str()) == Some("rs") {
            return true;
        }
        if meta.file_type().is_dir() && dir_contains_rs_files(&path) {
            return true;
        }
    }
    false
}

fn normalize_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn make_temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!(
            "slabs_build_test_{label}_{}_{}",
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn validates_identifiers_and_rejects_rust_keywords() {
        assert!(is_valid_ident("rooms"));
        assert!(is_valid_ident("create_room_2"));
        assert!(!is_valid_ident(""));
        assert!(!is_valid_ident("123room"));
        assert!(!is_valid_ident("Rooms"));
        assert!(!is_valid_ident("create-room"));
        assert!(!is_valid_ident("_private"));
        assert!(!is_valid_ident("match"));
        assert!(!is_valid_ident("async"));
        assert!(!is_valid_ident("type"));
        assert!(!is_valid_ident("yield"));
        assert!(!is_valid_ident("try"));
    }

    #[test]
    fn rejects_invalid_slab_or_keyword_file_name() {
        let root = make_temp_dir("bad_ident");
        let out = root.join("out");
        fs::create_dir_all(&out).unwrap();
        fs::create_dir_all(root.join("slabs/rooms")).unwrap();
        fs::write(root.join("slabs/rooms/match.rs"), "pub fn slab() {}").unwrap();

        let err = discover_in(&root, &out).unwrap_err();
        assert!(err.contains("match"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn warns_on_nested_subdirectory_with_rs_files() {
        let root = make_temp_dir("nested");
        let out = root.join("out");
        fs::create_dir_all(&out).unwrap();
        fs::create_dir_all(root.join("slabs/rooms/nested")).unwrap();
        fs::write(root.join("slabs/rooms/list.rs"), "pub fn slab() {}").unwrap();
        fs::write(root.join("slabs/rooms/nested/extra.rs"), "pub fn slab() {}").unwrap();

        let res = discover_in(&root, &out).unwrap();
        assert!(res.code.contains("pub mod list;"));
        assert!(!res.code.contains("extra"));
        assert!(res
            .warnings
            .iter()
            .any(|w| w.contains("ignoring nested directory")));

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn skips_symlinked_slab_and_job_files() {
        use std::os::unix::fs::symlink;

        let root = make_temp_dir("symlinks");
        let outside = make_temp_dir("outside");
        let out = root.join("out");
        fs::create_dir_all(&out).unwrap();
        fs::create_dir_all(root.join("slabs/rooms")).unwrap();
        fs::create_dir_all(root.join("jobs")).unwrap();

        fs::write(outside.join("evil.rs"), "pub fn slab() {}").unwrap();
        fs::write(root.join("slabs/rooms/ok.rs"), "pub fn slab() {}").unwrap();
        symlink(outside.join("evil.rs"), root.join("slabs/rooms/evil.rs")).unwrap();
        symlink(outside.join("evil.rs"), root.join("jobs/evil_job.rs")).unwrap();

        let res = discover_in(&root, &out).unwrap();
        assert!(res.code.contains("pub mod ok;"));
        assert!(!res.code.contains("evil"));
        assert!(res.warnings.iter().any(|w| w.contains("skipping symlink")));

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn rejects_crlf_in_cargo_rerun_paths() {
        let bad = Path::new("/tmp/foo\nbar/baz.rs");
        assert!(validate_cargo_path(bad).is_err());
        let bad_cr = Path::new("/tmp/foo\rbar/baz.rs");
        assert!(validate_cargo_path(bad_cr).is_err());
        assert!(validate_cargo_path(Path::new("/tmp/ok/baz.rs")).is_ok());
    }
}
