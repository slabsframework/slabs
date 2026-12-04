//! Compile-time filesystem discovery and code generation for Slabs transaction scripts and background jobs.
//!
//! # What this crate owns
//!
//! - [`discover`]: a single-call `build.rs` entry point that scans `slabs/<feature>/*.rs` and
//!   `jobs/*.rs` under `CARGO_MANIFEST_DIR` and writes `$OUT_DIR/discovered_slabs.rs`.
//! - Generated items in `$OUT_DIR/discovered_slabs.rs` (included via `slabs::discover_slabs!()`):
//!   - `pub mod discovered_slabs`: any top-level `_`-prefixed helper modules in `slabs/` (such as `slabs/_layout.rs`) plus one submodule per feature directory containing `#[path = "..."] pub mod <stem>;` for each discovered slab and any `_`-prefixed feature-local helper module (such as `_helpers.rs`).
//!   - `pub mod discovered_jobs`: `#[path = "..."] pub mod <stem>;` for each discovered job.
//!   - `pub fn collect_slabs() -> Vec<::slabs::SlabDef>`: calls `slab()` on every discovered slab in sorted order (excluding `_`-prefixed helper modules).
//!   - `pub fn collect_jobs() -> Vec<::slabs::JobDef>`: calls `job()` on every discovered job in sorted order.
//!   - `pub fn collect_schedules() -> Vec<::slabs::ScheduleDef>`: calls `schedule()` on every discovered job file exporting a top-level `pub fn schedule() -> ScheduleDef` in sorted order.
//!   - `pub mod routes`: compile-time typed reverse URL builders (`routes::<feature>::<action>(...)`) generated from static `SlabDef::<method>("<path>", ...)` declarations so renaming a route or path parameter fails at compile time.
//!
//! # Agent invariants
//!
//! - Keep `build.rs` to one line: `slabs_build::discover();`.
//! - Every file at `slabs/<feature>/<action>.rs` must expose `pub fn slab() -> SlabDef`.
//! - Every file at `jobs/<name>.rs` must expose `pub fn job() -> JobDef`, and may optionally expose
//!   `pub fn schedule() -> ScheduleDef` to auto-register a recurring schedule via `collect_schedules()`.
//! - Feature names and slab/job file stems must match `^[a-z][a-z0-9_]*$` and must not be Rust strict or
//!   reserved keywords.
//! - `_`-prefixed `.rs` files at the root of `slabs/` (such as `slabs/_layout.rs`) are declared as
//!   `pub mod _layout;` inside `discovered_slabs` so any slab can import them via
//!   `crate::discovered_slabs::_layout::...`, without calling `slab()` or registering them in `collect_slabs()`.
//! - `_`-prefixed `.rs` files inside `slabs/<feature>/` (such as `slabs/<feature>/_helpers.rs`) are
//!   declared as `pub mod _helpers;` inside `discovered_slabs::<feature>` so sibling slabs can import
//!   them via `super::_helpers::...`, without calling `slab()` or registering them in `collect_slabs()`.
//! - [`discover`] skips feature directories whose names start with `.` or `_`, skips `mod.rs`,
//!   skips `_`-prefixed files in `jobs/`, and skips symlinks.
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
    "unsafe", "use", "where", "while", "abstract", "become", "box", "do", "final", "gen", "macro",
    "override", "priv", "try", "typeof", "union", "unsized", "virtual", "yield",
];

#[derive(Debug, Default)]
struct DiscoverOutput {
    rerun_paths: Vec<String>,
    warnings: Vec<String>,
    code: String,
}

#[derive(Debug, Default)]
struct DiscoveredFeature {
    helpers: Vec<(String, PathBuf)>,
    scripts: Vec<(String, PathBuf)>,
}

/// Scan `slabs/<feature>/*.rs` and `jobs/*.rs` under `CARGO_MANIFEST_DIR` and write `$OUT_DIR/discovered_slabs.rs`.
///
/// Skips directories starting with `.` or `_`, skips `mod.rs`, skips `_`-prefixed files in
/// `jobs/`, and skips symlinks. Declares `_`-prefixed `.rs` files in `slabs/<feature>/` as
/// feature-local modules without registering them in `collect_slabs()`. Validates identifiers,
/// ensures canonicalized paths stay inside `CARGO_MANIFEST_DIR`, and rejects paths containing
/// CR or LF before emitting `cargo:rerun-if-changed` directives.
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

    if slabs_root.exists() {
        out.rerun_paths.push(validate_cargo_path(&slabs_root)?);
    }
    if jobs_root.exists() {
        out.rerun_paths.push(validate_cargo_path(&jobs_root)?);
    }
    if !slabs_root.exists() || !jobs_root.exists() {
        out.rerun_paths.push(validate_cargo_path(manifest_dir)?);
    }

    let mut root_helpers: Vec<(String, PathBuf)> = Vec::new();
    let mut features: BTreeMap<String, DiscoveredFeature> = BTreeMap::new();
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
            if feature_name.starts_with('.') {
                continue;
            }
            if feature_name.starts_with('_') {
                let Ok(meta) = fs::symlink_metadata(&feature_dir) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    out.warnings.push(format!(
                        "slabs-build: skipping symlink `{}`",
                        sanitize_warning(&feature_dir.display().to_string())
                    ));
                    continue;
                }
                if meta.file_type().is_file()
                    && feature_dir.extension().and_then(|e| e.to_str()) == Some("rs")
                {
                    if let Some(stem) = feature_dir.file_stem().and_then(|s| s.to_str()) {
                        validate_helper_ident(stem, &feature_dir)?;
                        ensure_within_manifest(&feature_dir, &canonical_manifest)?;
                        out.rerun_paths.push(validate_cargo_path(&feature_dir)?);
                        root_helpers.push((stem.to_string(), feature_dir));
                    }
                }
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

            let mut helpers = Vec::new();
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
                if stem == "mod" {
                    continue;
                }
                if stem.starts_with('_') {
                    validate_helper_ident(stem, &entry)?;
                    ensure_within_manifest(&entry, &canonical_manifest)?;
                    out.rerun_paths.push(validate_cargo_path(&entry)?);
                    helpers.push((stem.to_string(), entry));
                    continue;
                }
                validate_ident("slab file", stem, &entry)?;
                ensure_within_manifest(&entry, &canonical_manifest)?;
                out.rerun_paths.push(validate_cargo_path(&entry)?);
                scripts.push((stem.to_string(), entry));
            }

            if !scripts.is_empty() || !helpers.is_empty() {
                features.insert(
                    feature_name.to_string(),
                    DiscoveredFeature { helpers, scripts },
                );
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

    let mut scheduled_jobs: Vec<String> = Vec::new();
    for (stem, path) in &jobs {
        let source = fs::read_to_string(path)
            .map_err(|e| format!("failed to read `{}`: {e}", path.display()))?;
        if file_exports_schedule(&source) {
            scheduled_jobs.push(stem.clone());
        }
    }

    let mut route_builders: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (feature, discovered) in &features {
        let mut feature_routes = Vec::new();
        for (stem, path) in &discovered.scripts {
            let source = fs::read_to_string(path)
                .map_err(|e| format!("failed to read `{}`: {e}", path.display()))?;
            if let Some(route_path) = extract_slab_route_path(&source) {
                feature_routes.push((stem.clone(), route_path));
            }
        }
        if !feature_routes.is_empty() {
            route_builders.insert(feature.clone(), feature_routes);
        }
    }

    let mut code = String::new();
    code.push_str("// @generated by slabs-build. Do not edit by hand.\n");
    code.push_str(
        "/// Auto-discovered HTTP Transaction Script modules (`slabs/<feature>/*.rs`).\n",
    );
    code.push_str("pub mod discovered_slabs {\n");
    for (stem, path) in &root_helpers {
        let _ = writeln!(code, "    /// App-level shared helper module `{stem}`.");
        let _ = writeln!(code, "    #[path = {:?}]", normalize_path(path));
        let _ = writeln!(code, "    pub mod {stem};");
    }
    for (feature, discovered) in &features {
        let _ = writeln!(
            code,
            "    /// Transaction scripts for the `{feature}` feature."
        );
        let _ = writeln!(code, "    pub mod {feature} {{");
        for (stem, path) in &discovered.helpers {
            let _ = writeln!(
                code,
                "        /// Feature-local helper module `{feature}.{stem}`."
            );
            let _ = writeln!(code, "        #[path = {:?}]", normalize_path(path));
            let _ = writeln!(code, "        pub mod {stem};");
        }
        for (stem, path) in &discovered.scripts {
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
    for (feature, discovered) in &features {
        for (stem, _) in &discovered.scripts {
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
    code.push_str("}\n\n");

    code.push_str(
        "/// Returns all auto-discovered [`::slabs::ScheduleDef`] recurring schedules from `jobs/*.rs` files exporting `pub fn schedule()`.\n",
    );
    code.push_str("#[allow(dead_code, reason = \"apps without scheduled jobs may not call collect_schedules\")]\n");
    code.push_str("#[must_use]\n");
    code.push_str("pub fn collect_schedules() -> Vec<::slabs::ScheduleDef> {\n");
    code.push_str("    vec![\n");
    for stem in &scheduled_jobs {
        let _ = writeln!(code, "        discovered_jobs::{stem}::schedule(),");
    }
    code.push_str("    ]\n");
    code.push_str("}\n\n");

    emit_routes_module(&mut code, &route_builders);

    let dest = out_dir.join("discovered_slabs.rs");
    if fs::read_to_string(&dest).ok().as_deref() != Some(code.as_str()) {
        fs::write(&dest, &code).map_err(|e| format!("failed to write discovered_slabs.rs: {e}"))?;
    }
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

fn is_valid_helper_ident(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('_') else {
        return false;
    };
    !rest.is_empty()
        && rest
            .bytes()
            .any(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && rest
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn validate_helper_ident(name: &str, path: &Path) -> Result<(), String> {
    if is_valid_helper_ident(name) {
        Ok(())
    } else {
        Err(format!(
            "invalid helper module name `{name}` at `{}`: must start with `_` followed by lowercase ASCII letters, digits, or `_`",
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

#[derive(Debug, PartialEq, Eq)]
enum Token<'a> {
    Ident(&'a str),
    Punct(char),
    StrLit(String),
}

fn tokenize_rust(source: &str) -> Vec<Token<'_>> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut tokens = Vec::new();
    let mut i = 0;

    while i < len {
        let b = bytes[i];

        // Skip whitespace
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }

        // Line comment: // ... \n
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        // Nested block comment: /* ... */
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i < len && depth > 0 {
                if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }

        // Raw string literal: r"...", r#"..."#, br#"..."#, cr#"..."#
        if let Some((next, decoded)) = try_read_raw_string(source, i) {
            if let Some(val) = decoded {
                tokens.push(Token::StrLit(val));
            }
            i = next;
            continue;
        }

        // Normal, byte, or C string literal: "...", b"...", c"..."
        if b == b'"' || ((b == b'b' || b == b'c') && i + 1 < len && bytes[i + 1] == b'"') {
            let is_plain = b == b'"';
            let start_body = i + if is_plain { 1 } else { 2 };
            i = start_body;
            let mut decoded = String::new();
            while i < len {
                if bytes[i] == b'\\' {
                    if is_plain && i + 1 < len {
                        match bytes[i + 1] {
                            b'n' => decoded.push('\n'),
                            b'r' => decoded.push('\r'),
                            b't' => decoded.push('\t'),
                            b'\\' => decoded.push('\\'),
                            b'"' => decoded.push('"'),
                            b'\'' => decoded.push('\''),
                            other => decoded.push(char::from(other)),
                        }
                    }
                    i = (i + 2).min(len);
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else if let Some(ch) = source[i..].chars().next() {
                    if is_plain {
                        decoded.push(ch);
                    }
                    i += ch.len_utf8();
                } else {
                    break;
                }
            }
            if is_plain {
                tokens.push(Token::StrLit(decoded));
            }
            continue;
        }

        // Char or byte-char literal (distinct from lifetimes like 'a / 'static)
        if let Some(next) = try_skip_char_literal(source, i) {
            i = next;
            continue;
        }

        // ASCII identifier
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            tokens.push(Token::Ident(&source[start..i]));
            continue;
        }

        // Punctuation (advance by full UTF-8 character)
        if let Some(ch) = source[i..].chars().next() {
            tokens.push(Token::Punct(ch));
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    tokens
}

fn try_read_raw_string(source: &str, start: usize) -> Option<(usize, Option<String>)> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut j = start;
    let is_plain = if j < len && (bytes[j] == b'b' || bytes[j] == b'c') {
        j += 1;
        false
    } else {
        true
    };
    if j >= len || bytes[j] != b'r' {
        return None;
    }
    j += 1;
    let mut hashes = 0usize;
    while j < len && bytes[j] == b'#' {
        hashes += 1;
        j += 1;
    }
    if j >= len || bytes[j] != b'"' {
        return None;
    }
    j += 1; // past opening quote
    let body_start = j;
    while j < len {
        if bytes[j] == b'"' {
            let mut matched = 0usize;
            while matched < hashes && j + 1 + matched < len && bytes[j + 1 + matched] == b'#' {
                matched += 1;
            }
            if matched == hashes {
                let decoded = if is_plain {
                    Some(source[body_start..j].to_string())
                } else {
                    None
                };
                return Some((j + 1 + hashes, decoded));
            }
        }
        j += 1;
    }
    Some((len, None))
}

fn try_skip_char_literal(source: &str, start: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let quote_pos = if bytes[start] == b'\'' {
        start
    } else if bytes[start] == b'b' && start + 1 < len && bytes[start + 1] == b'\'' {
        start + 1
    } else {
        return None;
    };

    let after = quote_pos + 1;
    if after >= len {
        return None;
    }
    if bytes[after] == b'\\' {
        let mut j = after + 2;
        while j < len && bytes[j] != b'\'' && bytes[j] != b'\n' {
            j += 1;
        }
        if j < len && bytes[j] == b'\'' {
            return Some(j + 1);
        }
        return None;
    }
    let ch = source[after..].chars().next()?;
    if ch == '\'' || ch == '\n' {
        return None;
    }
    let close = after + ch.len_utf8();
    if close < len && bytes[close] == b'\'' {
        Some(close + 1)
    } else {
        None
    }
}

/// Returns `true` if `source` contains a top-level `pub fn schedule(` declaration outside
/// comments, string literals, and `#[cfg(test)]` items/blocks.
fn file_exports_schedule(source: &str) -> bool {
    let tokens = tokenize_rust(source);
    let len = tokens.len();
    let mut brace_depth = 0usize;
    let mut skip_next_item = false;
    let mut i = 0;

    while i < len {
        // Outer attribute #[...] at top level
        if brace_depth == 0
            && tokens[i] == Token::Punct('#')
            && i + 1 < len
            && tokens[i + 1] == Token::Punct('[')
        {
            let attr_start = i + 2;
            let mut bracket_depth = 1usize;
            let mut j = attr_start;
            while j < len && bracket_depth > 0 {
                match tokens[j] {
                    Token::Punct('[') => bracket_depth += 1,
                    Token::Punct(']') => bracket_depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            let attr_end = j.saturating_sub(1);
            let inner = &tokens[attr_start..attr_end];
            if inner
                == [
                    Token::Ident("cfg"),
                    Token::Punct('('),
                    Token::Ident("test"),
                    Token::Punct(')'),
                ]
            {
                skip_next_item = true;
            }
            i = j;
            continue;
        }

        match tokens[i] {
            Token::Punct('{') => {
                brace_depth += 1;
            }
            Token::Punct('}') => {
                brace_depth = brace_depth.saturating_sub(1);
                if brace_depth == 0 {
                    skip_next_item = false;
                }
            }
            Token::Punct(';') if brace_depth == 0 => {
                skip_next_item = false;
            }
            Token::Ident("pub")
                if brace_depth == 0
                    && !skip_next_item
                    && i + 3 < len
                    && tokens[i + 1] == Token::Ident("fn")
                    && tokens[i + 2] == Token::Ident("schedule")
                    && tokens[i + 3] == Token::Punct('(') =>
            {
                return true;
            }
            _ => {}
        }

        i += 1;
    }

    false
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RouteSegment {
    Literal(String),
    Param(String),
    Wildcard(String),
}

/// Extracts the first static route string passed to `SlabDef::<method>("<path>", ...)` outside
/// comments, string literals, and `#[cfg(test)]` items/blocks.
fn extract_slab_route_path(source: &str) -> Option<String> {
    let tokens = tokenize_rust(source);
    let len = tokens.len();
    let mut brace_depth = 0usize;
    let mut skip_next_item = false;
    let mut i = 0;

    while i < len {
        if brace_depth == 0
            && tokens[i] == Token::Punct('#')
            && i + 1 < len
            && tokens[i + 1] == Token::Punct('[')
        {
            let attr_start = i + 2;
            let mut bracket_depth = 1usize;
            let mut j = attr_start;
            while j < len && bracket_depth > 0 {
                match tokens[j] {
                    Token::Punct('[') => bracket_depth += 1,
                    Token::Punct(']') => bracket_depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            let attr_end = j.saturating_sub(1);
            let inner = &tokens[attr_start..attr_end];
            if inner
                == [
                    Token::Ident("cfg"),
                    Token::Punct('('),
                    Token::Ident("test"),
                    Token::Punct(')'),
                ]
            {
                skip_next_item = true;
            }
            i = j;
            continue;
        }

        match &tokens[i] {
            Token::Punct('{') => {
                brace_depth += 1;
            }
            Token::Punct('}') => {
                brace_depth = brace_depth.saturating_sub(1);
                if brace_depth == 0 {
                    skip_next_item = false;
                }
            }
            Token::Punct(';') if brace_depth == 0 => {
                skip_next_item = false;
            }
            Token::Ident("SlabDef")
                if !skip_next_item
                    && i + 5 < len
                    && tokens[i + 1] == Token::Punct(':')
                    && tokens[i + 2] == Token::Punct(':')
                    && matches!(
                        tokens[i + 3],
                        Token::Ident("get" | "post" | "put" | "patch" | "delete")
                    )
                    && tokens[i + 4] == Token::Punct('(') =>
            {
                if let Token::StrLit(path) = &tokens[i + 5] {
                    if path.starts_with('/') {
                        return Some(path.clone());
                    }
                }
            }
            _ => {}
        }

        i += 1;
    }

    None
}

fn parse_route_segments(path: &str) -> Option<Vec<RouteSegment>> {
    let mut segments = Vec::new();
    let mut literal = String::new();
    let mut chars = path.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '{' {
            if chars.peek() == Some(&'{') {
                let _ = chars.next();
                literal.push('{');
                continue;
            }
            if !literal.is_empty() {
                segments.push(RouteSegment::Literal(std::mem::take(&mut literal)));
            }
            let mut raw_param = String::new();
            let mut closed = false;
            for inner in chars.by_ref() {
                if inner == '}' {
                    closed = true;
                    break;
                }
                raw_param.push(inner);
            }
            if !closed || raw_param.is_empty() {
                return None;
            }
            if let Some(rest) = raw_param.strip_prefix('*') {
                if rest.is_empty() {
                    return None;
                }
                segments.push(RouteSegment::Wildcard(rest.to_string()));
            } else {
                segments.push(RouteSegment::Param(raw_param));
            }
        } else if ch == '}' && chars.peek() == Some(&'}') {
            let _ = chars.next();
            literal.push('}');
        } else {
            literal.push(ch);
        }
    }

    if !literal.is_empty() {
        segments.push(RouteSegment::Literal(literal));
    }

    Some(segments)
}

fn sanitize_param_ident(raw: &str, used: &mut Vec<String>) -> String {
    let mut ident = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            ident.push(ch.to_ascii_lowercase());
        } else {
            ident.push('_');
        }
    }
    if ident.is_empty() || !ident.as_bytes()[0].is_ascii_lowercase() {
        ident.insert_str(0, "p_");
    }
    if RUST_KEYWORDS.contains(&ident.as_str()) {
        ident.push_str("_param");
    }
    let base = ident.clone();
    let mut suffix = 2usize;
    while used.contains(&ident) {
        ident = format!("{base}_{suffix}");
        suffix += 1;
    }
    used.push(ident.clone());
    ident
}

fn emit_routes_module(code: &mut String, route_builders: &BTreeMap<String, Vec<(String, String)>>) {
    code.push_str("/// Compile-time typed reverse URL builders for discovered slabs.\n");
    code.push_str("///\n");
    code.push_str(
        "/// Generated from `SlabDef::<method>(\"<path>\", ...)` so renaming a route or path\n",
    );
    code.push_str("/// parameter turns broken links and HTMX targets into compile errors.\n");
    code.push_str("#[allow(dead_code, reason = \"generated reverse-route helpers may not all be called in every target\")]\n");
    code.push_str("pub mod routes {\n");
    code.push_str("    fn hex_nibble(n: u8) -> char {\n");
    code.push_str("        match n {\n");
    code.push_str("            0..=9 => char::from(b'0' + n),\n");
    code.push_str("            10..=15 => char::from(b'A' + (n - 10)),\n");
    code.push_str("            _ => '0',\n");
    code.push_str("        }\n");
    code.push_str("    }\n\n");
    code.push_str("    fn encode_segment(raw: &str, out: &mut ::std::string::String) {\n");
    code.push_str("        for byte in raw.bytes() {\n");
    code.push_str("            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {\n");
    code.push_str("                out.push(char::from(byte));\n");
    code.push_str("            } else {\n");
    code.push_str("                out.push('%');\n");
    code.push_str("                out.push(hex_nibble(byte >> 4));\n");
    code.push_str("                out.push(hex_nibble(byte & 0x0F));\n");
    code.push_str("            }\n");
    code.push_str("        }\n");
    code.push_str("    }\n\n");
    code.push_str("    fn encode_wildcard(raw: &str, out: &mut ::std::string::String) {\n");
    code.push_str("        let trimmed = raw.strip_prefix('/').unwrap_or(raw);\n");
    code.push_str("        for (idx, part) in trimmed.split('/').enumerate() {\n");
    code.push_str("            if idx > 0 {\n");
    code.push_str("                out.push('/');\n");
    code.push_str("            }\n");
    code.push_str("            encode_segment(part, out);\n");
    code.push_str("        }\n");
    code.push_str("    }\n");

    for (feature, entries) in route_builders {
        let _ = writeln!(
            code,
            "\n    /// Typed route URL helpers for the `{feature}` feature."
        );
        let _ = writeln!(code, "    pub mod {feature} {{");
        for (stem, path) in entries {
            let Some(segments) = parse_route_segments(path) else {
                continue;
            };
            let has_params = segments
                .iter()
                .any(|s| matches!(s, RouteSegment::Param(_) | RouteSegment::Wildcard(_)));

            let _ = writeln!(code, "        /// Build URL for `{path}`.");
            code.push_str("        #[must_use]\n");
            if has_params {
                let mut used = Vec::new();
                let mut params = Vec::new();
                let mut rendered_segments = Vec::new();
                for seg in segments {
                    match seg {
                        RouteSegment::Literal(lit) => {
                            rendered_segments.push(RouteSegment::Literal(lit));
                        }
                        RouteSegment::Param(name) => {
                            let ident = sanitize_param_ident(&name, &mut used);
                            params.push(format!("{ident}: impl ::std::fmt::Display"));
                            rendered_segments.push(RouteSegment::Param(ident));
                        }
                        RouteSegment::Wildcard(name) => {
                            let ident = sanitize_param_ident(&name, &mut used);
                            params.push(format!("{ident}: impl ::std::fmt::Display"));
                            rendered_segments.push(RouteSegment::Wildcard(ident));
                        }
                    }
                }
                let _ = writeln!(
                    code,
                    "        pub fn {stem}({}) -> ::std::string::String {{",
                    params.join(", ")
                );
                code.push_str("            let mut __slabs_url = ::std::string::String::new();\n");
                for seg in rendered_segments {
                    match seg {
                        RouteSegment::Literal(lit) => {
                            let mut chars = lit.chars();
                            if let (Some(ch), None) = (chars.next(), chars.next()) {
                                let _ = writeln!(code, "            __slabs_url.push({ch:?});");
                            } else {
                                let _ =
                                    writeln!(code, "            __slabs_url.push_str({lit:?});");
                            }
                        }
                        RouteSegment::Param(ident) => {
                            let _ = writeln!(
                                code,
                                "            super::encode_segment(&{ident}.to_string(), &mut __slabs_url);"
                            );
                        }
                        RouteSegment::Wildcard(ident) => {
                            let _ = writeln!(
                                code,
                                "            super::encode_wildcard(&{ident}.to_string(), &mut __slabs_url);"
                            );
                        }
                    }
                }
                code.push_str("            __slabs_url\n");
                code.push_str("        }\n");
            } else {
                let _ = writeln!(code, "        pub fn {stem}() -> &'static str {{");
                let _ = writeln!(code, "            {path:?}");
                code.push_str("        }\n");
            }
        }
        code.push_str("    }\n");
    }
    code.push_str("}\n");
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

    #[test]
    fn discovers_optional_job_schedules_and_ignores_comments_strings_and_cfg_test() {
        let root = make_temp_dir("schedules");
        let out = root.join("out");
        fs::create_dir_all(&out).unwrap();
        fs::create_dir_all(root.join("jobs")).unwrap();

        fs::write(
            root.join("jobs/cleanup_sessions.rs"),
            r"
pub fn job() {}

pub fn schedule() -> ScheduleDef {
    todo!()
}
",
        )
        .unwrap();

        fs::write(
            root.join("jobs/send_welcome.rs"),
            r"
pub fn job() {}
",
        )
        .unwrap();

        fs::write(
            root.join("jobs/commented_and_test.rs"),
            r##"
// pub fn schedule() -> ScheduleDef {}
/* pub fn schedule() -> ScheduleDef {} */
const DOC: &str = "pub fn schedule() -> ScheduleDef {}";
const RAW: &str = r#"pub fn schedule() -> ScheduleDef {}"#;

pub fn job() {}

#[cfg(test)]
mod tests {
    pub fn schedule() {}
}

#[cfg(test)]
pub fn schedule() {}
"##,
        )
        .unwrap();

        let res = discover_in(&root, &out).unwrap();
        assert!(res
            .code
            .contains("pub fn collect_schedules() -> Vec<::slabs::ScheduleDef>"));
        assert!(res
            .code
            .contains("discovered_jobs::cleanup_sessions::schedule(),"));
        assert!(!res
            .code
            .contains("discovered_jobs::send_welcome::schedule(),"));
        assert!(!res
            .code
            .contains("discovered_jobs::commented_and_test::schedule(),"));

        // All three jobs are still registered in collect_jobs()
        assert!(res
            .code
            .contains("discovered_jobs::cleanup_sessions::job(),"));
        assert!(res.code.contains("discovered_jobs::send_welcome::job(),"));
        assert!(res
            .code
            .contains("discovered_jobs::commented_and_test::job(),"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn file_exports_schedule_handles_nested_comments_and_post_cfg_test_items() {
        assert!(file_exports_schedule("pub fn schedule() -> ScheduleDef {}"));
        assert!(file_exports_schedule(
            "#[cfg(test)] mod tests { fn helper() {} }\npub fn schedule() -> ScheduleDef {}"
        ));
        assert!(!file_exports_schedule(
            "/* outer /* inner */ pub fn schedule() {} */"
        ));
        assert!(!file_exports_schedule("fn schedule() {}"));
        assert!(!file_exports_schedule("pub fn schedule_daily() {}"));
        assert!(!file_exports_schedule(
            "#[cfg(test)]\n#[allow(dead_code)]\npub fn schedule() {}"
        ));
    }

    #[test]
    fn declares_underscore_helper_modules_without_registering_in_collect_slabs() {
        let root = make_temp_dir("helpers");
        let out = root.join("out");
        fs::create_dir_all(&out).unwrap();
        fs::create_dir_all(root.join("slabs/rooms")).unwrap();

        fs::write(
            root.join("slabs/rooms/_helpers.rs"),
            "pub fn normalize_name(s: &str) -> String { s.trim().to_string() }",
        )
        .unwrap();
        fs::write(root.join("slabs/rooms/create_room.rs"), "pub fn slab() {}").unwrap();

        let res = discover_in(&root, &out).unwrap();
        assert!(res.code.contains("pub mod rooms {"));
        assert!(res.code.contains("pub mod _helpers;"));
        assert!(res.code.contains("pub mod create_room;"));
        assert!(res
            .code
            .contains("discovered_slabs::rooms::create_room::slab(),"));
        assert!(!res.code.contains("_helpers::slab()"));
        assert!(res
            .rerun_paths
            .iter()
            .any(|path| path.ends_with("slabs/rooms/_helpers.rs")
                || path.ends_with("slabs\\rooms\\_helpers.rs")));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn declares_root_layout_helper_module_without_registering_in_collect_slabs() {
        let root = make_temp_dir("root_layout");
        let out = root.join("out");
        fs::create_dir_all(&out).unwrap();
        fs::create_dir_all(root.join("slabs/pages")).unwrap();

        fs::write(
            root.join("slabs/_layout.rs"),
            "pub fn shell(title: &str) -> String { title.to_string() }",
        )
        .unwrap();
        fs::write(root.join("slabs/pages/show_home.rs"), "pub fn slab() {}").unwrap();

        let res = discover_in(&root, &out).unwrap();
        assert!(res.code.contains(
            "pub mod discovered_slabs {\n    /// App-level shared helper module `_layout`."
        ));
        assert!(res.code.contains("    pub mod _layout;"));
        assert!(res
            .code
            .contains("discovered_slabs::pages::show_home::slab(),"));
        assert!(!res.code.contains("_layout::slab()"));
        assert!(res
            .rerun_paths
            .iter()
            .any(|path| path.ends_with("slabs/_layout.rs") || path.ends_with("slabs\\_layout.rs")));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_invalid_helper_module_name() {
        let root = make_temp_dir("bad_helper");
        let out = root.join("out");
        fs::create_dir_all(&out).unwrap();
        fs::create_dir_all(root.join("slabs/rooms")).unwrap();
        fs::write(root.join("slabs/rooms/_.rs"), "pub fn x() {}").unwrap();

        let err = discover_in(&root, &out).unwrap_err();
        assert!(err.contains("invalid helper module name"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn generates_typed_reverse_route_helpers_for_static_param_and_wildcard_slabs() {
        let root = make_temp_dir("routes_codegen");
        let out = root.join("out");
        fs::create_dir_all(&out).unwrap();
        fs::create_dir_all(root.join("slabs/cards")).unwrap();
        fs::create_dir_all(root.join("slabs/files")).unwrap();

        fs::write(
            root.join("slabs/cards/list_cards.rs"),
            r#"
pub fn slab() -> SlabDef {
    SlabDef::get("/cards", handle).public()
}
async fn handle() {}
#[cfg(test)]
mod tests {
    fn ignored() { let _ = SlabDef::get("/ignored/{x}", handle); }
}
"#,
        )
        .unwrap();

        fs::write(
            root.join("slabs/cards/show_card.rs"),
            r#"
pub fn slab() -> SlabDef {
    SlabDef::get("/boards/{board_id}/{type}", handle).public()
}
async fn handle() {}
"#,
        )
        .unwrap();

        fs::write(
            root.join("slabs/files/serve_file.rs"),
            r#"
pub fn slab() -> SlabDef {
    SlabDef::get("/files/{*path}", handle).public()
}
async fn handle() {}
"#,
        )
        .unwrap();

        let res = discover_in(&root, &out).unwrap();
        assert!(res.code.contains("pub mod routes {"));
        assert!(res
            .code
            .contains("pub fn list_cards() -> &'static str {\n            \"/cards\"\n        }"));
        assert!(res.code.contains(
            "pub fn show_card(board_id: impl ::std::fmt::Display, type_param: impl ::std::fmt::Display) -> ::std::string::String {"
        ));
        assert!(res
            .code
            .contains("super::encode_segment(&board_id.to_string(), &mut __slabs_url);"));
        assert!(res.code.contains("__slabs_url.push('/');"));
        assert!(!res.code.contains("__slabs_url.push_str(\"/\");"));
        assert!(res
            .code
            .contains("super::encode_segment(&type_param.to_string(), &mut __slabs_url);"));
        assert!(res.code.contains(
            "pub fn serve_file(path: impl ::std::fmt::Display) -> ::std::string::String"
        ));
        assert!(res
            .code
            .contains("super::encode_wildcard(&path.to_string(), &mut __slabs_url);"));
        assert!(!res.code.contains("/ignored/"));

        let _ = fs::remove_dir_all(&root);
    }
}
