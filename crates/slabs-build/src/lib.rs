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
//! - [`discover`] skips feature directories whose names start with `.` or `_`, and skips `.rs`
//!   files named `mod.rs` or starting with `_`. Use a leading `_` (such as `_helpers.rs`) for
//!   private files that do not export `slab()` or `job()`.
//! - [`discover`] emits `cargo:rerun-if-changed` directives for `slabs/`, `jobs/`, each feature
//!   directory, and every discovered `.rs` file.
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

/// Scan `slabs/<feature>/*.rs` and `jobs/*.rs` under `CARGO_MANIFEST_DIR` and write `$OUT_DIR/discovered_slabs.rs`.
///
/// Skips directories starting with `.` or `_`, and skips `.rs` files named `mod.rs` or starting
/// with `_`. Emits `cargo:rerun-if-changed` lines and generates `discovered_slabs`,
/// `discovered_jobs`, `collect_slabs()`, and `collect_jobs()` so parallel agents can add endpoints
/// and jobs without editing shared route or module files.
pub fn discover() {
    let manifest_dir =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set"));

    let slabs_root = manifest_dir.join("slabs");
    let jobs_root = manifest_dir.join("jobs");

    println!("cargo:rerun-if-changed={}", slabs_root.display());
    println!("cargo:rerun-if-changed={}", jobs_root.display());

    let mut features: BTreeMap<String, Vec<(String, PathBuf)>> = BTreeMap::new();
    if slabs_root.is_dir() {
        let mut entries: Vec<PathBuf> = fs::read_dir(&slabs_root)
            .expect("failed to read slabs/ directory")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        entries.sort();

        for feature_dir in entries {
            if !feature_dir.is_dir() {
                continue;
            }
            let Some(feature_name) = feature_dir.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if feature_name.starts_with('.') || feature_name.starts_with('_') {
                continue;
            }
            println!("cargo:rerun-if-changed={}", feature_dir.display());

            let mut files: Vec<PathBuf> = fs::read_dir(&feature_dir)
                .expect("failed to read feature directory")
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("rs"))
                .collect();
            files.sort();

            let mut scripts = Vec::new();
            for file in files {
                let Some(stem) = file.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if stem == "mod" || stem.starts_with('_') {
                    continue;
                }
                println!("cargo:rerun-if-changed={}", file.display());
                scripts.push((stem.to_string(), file));
            }

            if !scripts.is_empty() {
                features.insert(feature_name.to_string(), scripts);
            }
        }
    }

    let mut jobs: Vec<(String, PathBuf)> = Vec::new();
    if jobs_root.is_dir() {
        let mut files: Vec<PathBuf> = fs::read_dir(&jobs_root)
            .expect("failed to read jobs/ directory")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("rs"))
            .collect();
        files.sort();

        for file in files {
            let Some(stem) = file.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if stem == "mod" || stem.starts_with('_') {
                continue;
            }
            println!("cargo:rerun-if-changed={}", file.display());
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

    fs::write(out_dir.join("discovered_slabs.rs"), code)
        .expect("failed to write discovered_slabs.rs");
}

fn normalize_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}
