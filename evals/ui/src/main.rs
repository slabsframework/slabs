//! Prepare isolated Slabs UI trials and grade real browser behavior without Node.

use std::collections::{BTreeMap, HashMap};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use clap::{Parser, Subcommand, ValueEnum};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};
use ulid::Ulid;
use url::Url;

const CSP_HEADER: &str =
    "default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self'; object-src 'none'";

const BASE_CONTEXT: &str = "\
Build this UI with slabs_html::{html, Page}. Keep markup in src/main.rs,
styles in assets/app.css, and browser code in assets/app.js. No npm, Node,
external services, or additional dependencies. Page::bare can load the local
stylesheet and script. Scripts use type=module. /vendor/htmx.min.js and
/vendor/htmx-ext-sse.js are available if useful. The harness runs the renderer
with page, form-error, form-success, or live-item as its first argument.
Keep that protocol and the task's selectors. The local test server handles
POST /save (empty title: 422 form-error; nonempty title: 200 form-success)
and GET /events (one SSE 'item' event with live-item HTML, then stays open).
Use native HTML semantics and server validation. Do not inspect the grader,
golden fixtures, other trials, or files outside this trial except dependencies.
";

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ValueEnum,
)]
#[serde(rename_all = "lowercase")]
enum Task {
    Dialog,
    Form,
    Navigation,
    Live,
}

impl Task {
    const ALL: [Self; 4] = [Self::Dialog, Self::Form, Self::Navigation, Self::Live];

    const fn as_str(self) -> &'static str {
        match self {
            Self::Dialog => "dialog",
            Self::Form => "form",
            Self::Navigation => "navigation",
            Self::Live => "live",
        }
    }

    const fn prompt(self) -> &'static str {
        match self {
            Self::Dialog => {
                "Add a delete confirmation. #open-dialog is a button; #confirm-dialog is\n\
                 the dialog, with #cancel-dialog a cancel button. Give the dialog an accessible\n\
                 name. Keyboard activation opens it, focus enters it, Escape and Cancel dismiss\n\
                 it, and focus returns to its trigger. Replacing the trigger with an equivalent\n\
                 node must not break opening. No deletion is performed by this benchmark."
            }
            Self::Form => {
                "Build #item-form with a labeled input #title (name=title) and a submit\n\
                 button. POST to /save, show server validation errors in #form-region without\n\
                 navigating away, associate errors with the invalid input, and keep keyboard\n\
                 focus useful after replacement. Render the error form with text 'Enter a title.' in form-error mode and\n\
                 #saved with text 'Saved' in form-success mode. Valid input submits successfully.\n\
                 Keep native required validation; the grader bypasses it once to exercise the\n\
                 server error response. Do not present errors before a user submits."
            }
            Self::Navigation => {
                "Build a responsive site navigation #site-nav with working links to\n\
                 #main. At mobile width use #nav-toggle with accurate aria-expanded and\n\
                 aria-controls, initially collapsed. Keyboard activation opens it; Escape closes\n\
                 it and restores focus. At desktop width links are visible. Accommodate 200%\n\
                 text size and reduced motion without horizontal page overflow. Keep navigation\n\
                 usable when JavaScript is disabled."
            }
            Self::Live => {
                "Build #items containing #item-initial with text 'Initial item', a\n\
                 labeled input #draft, and a pre-existing polite status region #updates-status.\n\
                 Connect to /events. The server sends an 'item' event containing the live-item\n\
                 renderer output: #item-new with text 'New item'. Append the HTML once, preserve\n\
                 the draft input value and focus, and announce the update concisely without\n\
                 making the entire page live. Provide a normal reload link as a fallback."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Condition {
    Guided,
    Unguided,
    Golden,
    Baseline,
}

impl Condition {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Guided => "guided",
            Self::Unguided => "unguided",
            Self::Golden => "golden",
            Self::Baseline => "baseline",
        }
    }
}

#[derive(Debug, Parser)]
#[command(about = "Prepare isolated Slabs UI trials and grade real browser behavior without Node.")]
struct Cli {
    #[command(subcommand)]
    command: SubCmd,
}

#[derive(Debug, Subcommand)]
enum SubCmd {
    /// Prepare paired guided and unguided trial directories.
    Prepare {
        directory: PathBuf,
        #[arg(long, default_value_t = 1)]
        samples: usize,
        #[arg(long)]
        task: Option<Task>,
    },
    /// Compile and behaviorally grade one trial directory.
    Grade { trial: PathBuf },
    /// Calibrate the grader against all golden and baseline fixtures.
    Calibrate { directory: PathBuf },
    /// Summarize paired guided vs. unguided trial results in a directory.
    Report { directory: PathBuf },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TrialManifest {
    schema: u32,
    task: Task,
    condition: Condition,
    sample: usize,
    prompt_sha256: String,
    guidance: BTreeMap<String, String>,
    prepared_framework_sha256: String,
    framework_commit: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CheckResult {
    name: String,
    pass: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    detail: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RequestRecord {
    method: String,
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    event: Option<String>,
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "JSON report fields for six independent calibration probes"
)]
#[derive(Debug, Clone, Serialize, Deserialize)]
struct HelperCalibration {
    named: bool,
    unnamed: bool,
    associated: bool,
    missing: bool,
    overflow: bool,
    motion: bool,
}

impl HelperCalibration {
    const fn all_passed(&self) -> bool {
        self.named
            && self.unnamed
            && self.associated
            && self.missing
            && self.overflow
            && self.motion
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TrialResult {
    schema: u32,
    task: Task,
    condition: Condition,
    sample: usize,
    prompt_sha256: String,
    #[serde(default)]
    guidance: BTreeMap<String, String>,
    #[serde(default)]
    prepared_framework_sha256: String,
    framework_commit: String,
    #[serde(default)]
    checks: Vec<CheckResult>,
    javascript_bytes: u64,
    #[serde(default)]
    artifact_sha256: BTreeMap<String, String>,
    #[serde(default)]
    framework_sha256: Option<String>,
    #[serde(default)]
    harness_sha256: Option<String>,
    #[serde(default)]
    ui_checks_sha256: Option<String>,
    #[serde(default)]
    vendor_sha256: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    compile: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cargo_lock_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    browser: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    helper_calibration: Option<HelperCalibration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    pass: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ConditionSummary {
    fully_passing: usize,
    total: usize,
    javascript_bytes: Vec<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReportSummary {
    paired_trials: usize,
    unpaired_trials: usize,
    conditions: BTreeMap<String, ConditionSummary>,
    interpretation: String,
}

fn eval_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn repo_root() -> Result<PathBuf, String> {
    eval_dir()
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(|| "Failed to locate repository root from CARGO_MANIFEST_DIR".to_string())
}

fn digest_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn digest_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    Ok(digest_bytes(&bytes))
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("Failed to read directory {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed to read entry in {}: {e}", dir.display()))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Failed to inspect {}: {e}", path.display()))?;
        if file_type.is_dir() {
            collect_files_recursive(&path, out)?;
        } else if file_type.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

fn normalized_relative_path(path: &Path, base: &Path) -> Result<String, String> {
    let rel = path.strip_prefix(base).map_err(|e| {
        format!(
            "Failed to strip prefix {} from {}: {e}",
            base.display(),
            path.display()
        )
    })?;
    Ok(rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/"))
}

fn framework_fingerprint(root: &Path) -> Result<String, String> {
    let mut paths = vec![root.join("Cargo.toml"), root.join("Cargo.lock")];
    for crate_name in ["slabs-html", "slabs-auth", "slabs-core", "slabs-db"] {
        collect_files_recursive(&root.join("crates").join(crate_name), &mut paths)?;
    }
    paths.sort();

    let mut hasher = Sha256::new();
    for path in paths {
        let rel = normalized_relative_path(&path, root)?;
        let bytes =
            fs::read(&path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        hasher.update(rel.as_bytes());
        hasher.update([0]);
        hasher.update(&bytes);
        hasher.update([0]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn installed_guidance(trial: &Path) -> Result<BTreeMap<String, String>, String> {
    let root = trial.join(".agents/skills/build-ui");
    let mut files = Vec::new();
    collect_files_recursive(&root, &mut files)?;
    files.sort();
    let mut map = BTreeMap::new();
    for path in files {
        let rel = normalized_relative_path(&path, &root)?;
        map.insert(rel, digest_file(&path)?);
    }
    Ok(map)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst)
        .map_err(|e| format!("Failed to create directory {}: {e}", dst.display()))?;
    let entries = fs::read_dir(src)
        .map_err(|e| format!("Failed to read directory {}: {e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed to read entry in {}: {e}", src.display()))?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Failed to inspect {}: {e}", path.display()))?;
        if file_type.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else if file_type.is_file() {
            fs::copy(&path, &target).map_err(|e| {
                format!(
                    "Failed to copy {} to {}: {e}",
                    path.display(),
                    target.display()
                )
            })?;
        }
    }
    Ok(())
}

fn canonicalize_or_absolute(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
        }
    })
}

fn trial_binary_name(trial: &Path) -> String {
    // Cargo caches multiple path packages in one target directory. Give each trial
    // a distinct output so a fresh cached build cannot execute another trial's binary.
    let resolved = canonicalize_or_absolute(trial);
    let digest = digest_bytes(resolved.to_string_lossy().as_bytes());
    format!("slabs-ui-trial-{}", &digest[..16])
}

fn git_head_commit(root: &Path) -> Result<String, String> {
    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .current_dir(root)
        .output()
        .map_err(|e| format!("Failed to run git rev-parse HEAD: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git rev-parse HEAD failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn write_trial(
    root: &Path,
    here: &Path,
    dest: &Path,
    task: Task,
    condition: Condition,
    sample: usize,
    golden: bool,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create parent {}: {e}", parent.display()))?;
    }
    fs::create_dir(dest).map_err(|e| format!("Failed to create {}: {e}", dest.display()))?;
    fs::create_dir(dest.join("src"))
        .map_err(|e| format!("Failed to create {}/src: {e}", dest.display()))?;
    fs::create_dir(dest.join("assets"))
        .map_err(|e| format!("Failed to create {}/assets: {e}", dest.display()))?;

    let slabs_html_path = serde_json::to_string(&root.join("crates/slabs-html").to_string_lossy())
        .map_err(|e| format!("Failed to serialize slabs-html path: {e}"))?;
    let bin_name = serde_json::to_string(&trial_binary_name(dest))
        .map_err(|e| format!("Failed to serialize binary name: {e}"))?;

    // An explicit workspace boundary prevents accidental parent-workspace discovery.
    let cargo_toml = format!(
        "[package]\n\
         name = \"slabs-ui-trial\"\n\
         version = \"0.0.0\"\n\
         edition = \"2024\"\n\n\
         [workspace]\n\n\
         [dependencies]\n\
         slabs-html = {{ path = {slabs_html_path} }}\n\
         maud = \"0.27\"\n\n\
         [[bin]]\n\
         name = {bin_name}\n\
         path = \"src/main.rs\"\n"
    );
    fs::write(dest.join("Cargo.toml"), cargo_toml)
        .map_err(|e| format!("Failed to write Cargo.toml: {e}"))?;
    fs::copy(root.join("Cargo.lock"), dest.join("Cargo.lock"))
        .map_err(|e| format!("Failed to copy Cargo.lock: {e}"))?;

    let template = if golden { "golden.rs" } else { "baseline.rs" };
    let source = fs::read_to_string(here.join(template))
        .map_err(|e| format!("Failed to read {template}: {e}"))?;
    let task_literal = serde_json::to_string(task.as_str())
        .map_err(|e| format!("Failed to serialize task name: {e}"))?;
    fs::write(
        dest.join("src/main.rs"),
        source.replace("\"TASK\"", &task_literal),
    )
    .map_err(|e| format!("Failed to write src/main.rs: {e}"))?;

    for (asset_name, ext) in [("app.js", "js"), ("app.css", "css")] {
        let content = if golden {
            fs::read_to_string(here.join(format!("golden.{ext}")))
                .map_err(|e| format!("Failed to read golden.{ext}: {e}"))?
        } else {
            String::new()
        };
        fs::write(dest.join("assets").join(asset_name), content)
            .map_err(|e| format!("Failed to write assets/{asset_name}: {e}"))?;
    }

    let mut agents_md = BASE_CONTEXT.to_string();
    let mut guidance = BTreeMap::new();
    if condition == Condition::Guided {
        let skills = root.join("skills/build-ui");
        copy_dir_recursive(&skills, &dest.join(".agents/skills/build-ui"))?;
        let mut files = Vec::new();
        collect_files_recursive(&skills, &mut files)?;
        files.sort();
        for path in files {
            let rel = normalized_relative_path(&path, &skills)?;
            guidance.insert(rel, digest_file(&path)?);
        }
        agents_md.push_str(
            "\nRead .agents/skills/build-ui/SKILL.md and the relevant recipe before implementing.\n",
        );
    }

    fs::write(dest.join("AGENTS.md"), agents_md)
        .map_err(|e| format!("Failed to write AGENTS.md: {e}"))?;
    fs::write(dest.join("PROMPT.md"), format!("{}\n", task.prompt()))
        .map_err(|e| format!("Failed to write PROMPT.md: {e}"))?;

    let manifest = TrialManifest {
        schema: 1,
        task,
        condition,
        sample,
        prompt_sha256: digest_file(&dest.join("PROMPT.md"))?,
        guidance,
        prepared_framework_sha256: framework_fingerprint(root)?,
        framework_commit: git_head_commit(root)?,
    };
    let manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Failed to serialize trial.json: {e}"))?;
    fs::write(dest.join("trial.json"), format!("{manifest_json}\n"))
        .map_err(|e| format!("Failed to write trial.json: {e}"))?;
    Ok(())
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Result<Self, String> {
        let path = env::temp_dir().join(format!("{prefix}{}-{}", std::process::id(), Ulid::new()));
        fs::create_dir_all(&path)
            .map_err(|e| format!("Failed to create temp dir {}: {e}", path.display()))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct BuildLock {
    path: PathBuf,
}

impl BuildLock {
    fn acquire(path: PathBuf, timeout: Duration) -> Result<Self, String> {
        let deadline = Instant::now() + timeout;
        loop {
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut file) => {
                    let _ = writeln!(file, "{}", std::process::id());
                    return Ok(Self { path });
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                    if let Ok(meta) = fs::metadata(&path) {
                        if let Ok(modified) = meta.modified() {
                            if SystemTime::now()
                                .duration_since(modified)
                                .is_ok_and(|age| age > Duration::from_secs(330))
                            {
                                let _ = fs::remove_file(&path);
                                continue;
                            }
                        }
                    }
                    if Instant::now() >= deadline {
                        return Err(format!(
                            "Timed out waiting for build lock {}",
                            path.display()
                        ));
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                Err(err) => {
                    return Err(format!(
                        "Failed to acquire build lock {}: {err}",
                        path.display()
                    ));
                }
            }
        }
    }
}

impl Drop for BuildLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn run_command_with_timeout(
    mut cmd: Command,
    timeout: Duration,
) -> Result<(bool, String, String), String> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn command: {e}"))?;

    let mut stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "Failed to capture stdout".to_string())?;
    let mut stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| "Failed to capture stderr".to_string())?;

    let stdout_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    });
    let stderr_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("Command timed out after {}s", timeout.as_secs()));
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Failed while waiting for command: {err}"));
            }
        }
    };

    let stdout = stdout_handle.join().unwrap_or_default();
    let stderr = stderr_handle.join().unwrap_or_default();
    Ok((status.success(), stdout, stderr))
}

fn build_trial(root: &Path, trial: &Path) -> Result<HashMap<String, String>, String> {
    // Serialize the shared target directory across concurrent graders.
    let target = root.join("target/ui-evals");
    fs::create_dir_all(&target)
        .map_err(|e| format!("Failed to create {}: {e}", target.display()))?;
    let _lock = BuildLock::acquire(target.join("grade.lock"), Duration::from_secs(330))?;
    build_locked(root, trial)
}

fn build_locked(root: &Path, trial: &Path) -> Result<HashMap<String, String>, String> {
    let bin_name = trial_binary_name(trial);
    let target_dir = root.join("target/ui-evals");
    let mut cmd = Command::new("cargo");
    cmd.args(["build", "--bin", &bin_name, "--manifest-path"])
        .arg(trial.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target_dir);

    let (ok, _stdout, stderr) = run_command_with_timeout(cmd, Duration::from_secs(300))?;
    if !ok {
        let mut tail_start = stderr.len().saturating_sub(8000);
        while !stderr.is_char_boundary(tail_start) {
            tail_start += 1;
        }
        let tail = &stderr[tail_start..];
        return Err(tail.to_string());
    }

    let binary = target_dir.join("debug").join(&bin_name);
    let mut pages = HashMap::new();
    for mode in ["page", "form-error", "form-success", "live-item"] {
        let mut run = Command::new(&binary);
        run.arg(mode);
        let (run_ok, stdout, run_stderr) = run_command_with_timeout(run, Duration::from_secs(10))?;
        if !run_ok {
            return Err(format!("Renderer failed in mode {mode}: {run_stderr}"));
        }
        pages.insert(mode.to_string(), stdout);
    }
    Ok(pages)
}

#[derive(Clone)]
struct ServerState {
    root: PathBuf,
    trial: PathBuf,
    pages: Arc<HashMap<String, String>>,
    requests: Arc<Mutex<Vec<RequestRecord>>>,
}

fn make_response(status: StatusCode, content_type: &str, body: Vec<u8>) -> Response {
    let mut headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(content_type) {
        headers.insert(CONTENT_TYPE, value);
    }
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP_HEADER),
    );
    (status, headers, body).into_response()
}

async fn handle_index(State(state): State<ServerState>) -> Response {
    let html = state.pages.get("page").cloned().unwrap_or_default();
    make_response(
        StatusCode::OK,
        "text/html; charset=utf-8",
        html.into_bytes(),
    )
}

async fn handle_ui_checks(State(state): State<ServerState>) -> Response {
    let path = state.root.join("crates/slabs-cli/templates/ui-checks.js");
    match fs::read(&path) {
        Ok(bytes) => make_response(StatusCode::OK, "text/javascript", bytes),
        Err(_) => make_response(StatusCode::NOT_FOUND, "text/plain", b"Not found".to_vec()),
    }
}

fn handle_asset(state: &ServerState, name: &'static str) -> Response {
    let path = state.trial.join("assets").join(name);
    let mime = if Path::new(name)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("js"))
    {
        "text/javascript"
    } else {
        "text/css"
    };
    match fs::read(&path) {
        Ok(bytes) => make_response(StatusCode::OK, mime, bytes),
        Err(_) => make_response(StatusCode::NOT_FOUND, "text/plain", b"Not found".to_vec()),
    }
}

fn handle_vendor(state: &ServerState, name: &'static str) -> Response {
    let path = state
        .root
        .join("crates/slabs-http/assets/vendor")
        .join(name);
    match fs::read(&path) {
        Ok(bytes) => make_response(StatusCode::OK, "text/javascript", bytes),
        Err(_) => make_response(StatusCode::NOT_FOUND, "text/plain", b"Not found".to_vec()),
    }
}

async fn handle_events(
    State(state): State<ServerState>,
) -> Sse<impl futures_util::Stream<Item = Result<Event, io::Error>>> {
    let (tx, rx) = mpsc::channel::<Result<Event, io::Error>>(2);
    let live_item = state.pages.get("live-item").cloned().unwrap_or_default();
    let requests = Arc::clone(&state.requests);

    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(800)).await;
        let event = Event::default().event("item").data(live_item);
        if tx.send(Ok(event)).await.is_ok() {
            if let Ok(mut guard) = requests.lock() {
                guard.push(RequestRecord {
                    method: "GET".to_string(),
                    path: "/events".to_string(),
                    status: None,
                    title: None,
                    event: Some("item".to_string()),
                });
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });

    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    Sse::new(stream)
}

async fn handle_save(State(state): State<ServerState>, body: Bytes) -> Response {
    let limit = body.len().min(65536);
    let title = url::form_urlencoded::parse(&body[..limit])
        .find(|(k, _)| k == "title")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();
    let valid = !title.trim().is_empty();
    let status = if valid {
        StatusCode::OK
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    };
    if let Ok(mut guard) = state.requests.lock() {
        guard.push(RequestRecord {
            method: "POST".to_string(),
            path: "/save".to_string(),
            status: Some(status.as_u16()),
            title: Some(title),
            event: None,
        });
    }
    let page_key = if valid { "form-success" } else { "form-error" };
    let html = state.pages.get(page_key).cloned().unwrap_or_default();
    make_response(status, "text/html; charset=utf-8", html.into_bytes())
}

struct TestServer {
    shutdown: Option<oneshot::Sender<()>>,
    url: String,
    requests: Arc<Mutex<Vec<RequestRecord>>>,
}

impl TestServer {
    fn start(
        rt: &Runtime,
        root: &Path,
        trial: &Path,
        pages: HashMap<String, String>,
    ) -> Result<Self, String> {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let state = ServerState {
            root: root.to_path_buf(),
            trial: trial.to_path_buf(),
            pages: Arc::new(pages),
            requests: Arc::clone(&requests),
        };
        let app =
            Router::new()
                .route("/", get(handle_index))
                .route("/__ui-checks.js", get(handle_ui_checks))
                .route(
                    "/assets/app.js",
                    get(|State(state): State<ServerState>| async move {
                        handle_asset(&state, "app.js")
                    }),
                )
                .route(
                    "/assets/app.css",
                    get(|State(state): State<ServerState>| async move {
                        handle_asset(&state, "app.css")
                    }),
                )
                .route(
                    "/vendor/htmx.min.js",
                    get(|State(state): State<ServerState>| async move {
                        handle_vendor(&state, "htmx.min.js")
                    }),
                )
                .route(
                    "/vendor/htmx-ext-sse.js",
                    get(|State(state): State<ServerState>| async move {
                        handle_vendor(&state, "htmx-ext-sse.js")
                    }),
                )
                .route("/events", get(handle_events))
                .route("/save", post(handle_save))
                .with_state(state);

        // The evaluator's no-store pages can be ineligible for the back/forward cache.
        #[cfg(test)]
        let app = app.route(
            "/history",
            get(|| async { axum::response::Html(sse_history::PAGE) }),
        );

        let (listener, addr) = rt.block_on(async {
            let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
                .await
                .map_err(|e| format!("Failed to bind local server: {e}"))?;
            let addr = listener
                .local_addr()
                .map_err(|e| format!("Failed to read local server addr: {e}"))?;
            Ok::<_, String>((listener, addr))
        })?;

        let (tx, rx) = oneshot::channel::<()>();
        rt.spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await;
        });

        Ok(Self {
            shutdown: Some(tx),
            url: format!("http://127.0.0.1:{}/", addr.port()),
            requests,
        })
    }

    fn snapshot_requests(&self) -> Vec<RequestRecord> {
        self.requests
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

trait BrowserSession {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String>;
    fn js(&mut self, expression: &str) -> Result<Value, String>;
    fn wait(&mut self, expression: &str, timeout: Duration) -> Result<bool, String>;
    fn navigate(&mut self, url: &str, width: u32) -> Result<(), String>;
    fn key(&mut self, key: &str) -> Result<(), String>;
}

struct ChromeBrowser<'a> {
    rt: &'a Runtime,
    _profile: TempDir,
    process: Child,
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    sequence: u64,
}

impl<'a> ChromeBrowser<'a> {
    fn launch(rt: &'a Runtime, executable: &Path) -> Result<Self, String> {
        let profile = TempDir::new("slabs-ui-chrome-")?;
        let mut user_data_arg = String::from("--user-data-dir=");
        user_data_arg.push_str(&profile.path().to_string_lossy());

        let mut process = Command::new(executable)
            .args([
                "--headless=new",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--remote-debugging-port=0",
                &user_data_arg,
                "about:blank",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to spawn Chrome ({}): {e}", executable.display()))?;

        let port_file = profile.path().join("DevToolsActivePort");
        let deadline = Instant::now() + Duration::from_secs(15);
        while !port_file.exists() {
            if process.try_wait().ok().flatten().is_some() || Instant::now() > deadline {
                let _ = process.kill();
                let _ = process.wait();
                return Err(
                    "Chrome failed to start; set CHROME_BIN to a compatible Chromium binary"
                        .to_string(),
                );
            }
            thread::sleep(Duration::from_millis(50));
        }

        let port_contents = fs::read_to_string(&port_file)
            .map_err(|e| format!("Failed to read DevToolsActivePort: {e}"))?;
        let port = port_contents
            .lines()
            .next()
            .ok_or_else(|| "DevToolsActivePort was empty".to_string())?
            .trim();

        let list_url = format!("http://127.0.0.1:{port}/json/list");
        let ws_url = rt.block_on(async {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .map_err(|e| format!("Failed to build HTTP client: {e}"))?;
            let tabs: Vec<Value> = client
                .get(&list_url)
                .send()
                .await
                .map_err(|e| format!("Failed to query Chrome targets: {e}"))?
                .json()
                .await
                .map_err(|e| format!("Failed to parse Chrome target list: {e}"))?;
            tabs.into_iter()
                .find(|t| t.get("type").and_then(Value::as_str) == Some("page"))
                .and_then(|t| {
                    t.get("webSocketDebuggerUrl")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .ok_or_else(|| "Chrome reported no page target".to_string())
        })?;

        let parsed = Url::parse(&ws_url)
            .map_err(|e| format!("Invalid Chrome WebSocket URL {ws_url}: {e}"))?;
        let host = parsed.host_str().unwrap_or_default();
        if parsed.scheme() != "ws" || !matches!(host, "127.0.0.1" | "localhost") {
            let _ = process.kill();
            let _ = process.wait();
            return Err("Only local Chrome WebSocket endpoints are allowed".to_string());
        }

        let ws = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), connect_async(&ws_url))
                .await
                .map_err(|_| "Timed out connecting to Chrome WebSocket".to_string())?
                .map_err(|e| format!("Chrome WebSocket upgrade failed: {e}"))
                .map(|(stream, _)| stream)
        })?;

        let mut browser = Self {
            rt,
            _profile: profile,
            process,
            ws,
            sequence: 0,
        };
        browser.call("Page.enable", json!({}))?;
        browser.call("Runtime.enable", json!({}))?;
        Ok(browser)
    }
}

impl Drop for ChromeBrowser<'_> {
    fn drop(&mut self) {
        if self.process.try_wait().ok().flatten().is_none() {
            let _ = self.process.kill();
            let _ = self.process.wait();
        }
    }
}

impl BrowserSession for ChromeBrowser<'_> {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.sequence += 1;
        let request_id = self.sequence;
        let payload = json!({
            "id": request_id,
            "method": method,
            "params": params,
        })
        .to_string();

        self.rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), async {
                self.ws
                    .send(Message::Text(payload.into()))
                    .await
                    .map_err(|e| format!("Failed to send CDP command {method}: {e}"))?;
                loop {
                    let Some(frame) = self.ws.next().await else {
                        return Err("Chrome closed WebSocket".to_string());
                    };
                    let msg = frame.map_err(|e| format!("Chrome WebSocket error: {e}"))?;
                    match msg {
                        Message::Text(text) => {
                            let parsed: Value = serde_json::from_str(&text)
                                .map_err(|e| format!("Invalid CDP JSON: {e}"))?;
                            if parsed.get("id").and_then(Value::as_u64) == Some(request_id) {
                                if let Some(err) = parsed.get("error") {
                                    return Err(err.to_string());
                                }
                                return Ok(parsed
                                    .get("result")
                                    .cloned()
                                    .unwrap_or_else(|| json!({})));
                            }
                        }
                        Message::Ping(data) => {
                            let _ = self.ws.send(Message::Pong(data)).await;
                        }
                        Message::Close(_) => {
                            return Err("Chrome closed WebSocket".to_string());
                        }
                        Message::Binary(_) | Message::Pong(_) | Message::Frame(_) => {}
                    }
                }
            })
            .await
            .map_err(|_| format!("Timed out waiting for CDP response to {method}"))?
        })
    }

    fn js(&mut self, expression: &str) -> Result<Value, String> {
        let result = self.call(
            "Runtime.evaluate",
            json!({
                "expression": expression,
                "returnByValue": true,
                "awaitPromise": true,
            }),
        )?;
        if let Some(exc) = result.get("exceptionDetails") {
            return Err(exc.to_string());
        }
        Ok(result
            .get("result")
            .and_then(|r| r.get("value"))
            .cloned()
            .unwrap_or(Value::Null))
    }

    fn wait(&mut self, expression: &str, timeout: Duration) -> Result<bool, String> {
        let until = Instant::now() + timeout;
        while Instant::now() < until {
            if is_truthy(&self.js(expression)?) {
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(40));
        }
        Ok(false)
    }

    fn navigate(&mut self, url: &str, width: u32) -> Result<(), String> {
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width": width,
                "height": 800,
                "deviceScaleFactor": 1,
                "mobile": false,
            }),
        )?;
        self.call("Page.navigate", json!({ "url": url }))?;
        if !self.wait(
            "document.readyState === 'complete' && !!document.querySelector('main')",
            Duration::from_secs(5),
        )? {
            return Err("Page did not finish loading".to_string());
        }
        Ok(())
    }

    fn key(&mut self, key: &str) -> Result<(), String> {
        let code = match key {
            "Enter" => 13,
            "Escape" => 27,
            "Tab" => 9,
            other => return Err(format!("Unsupported key: {other}")),
        };
        let mut down = json!({
            "type": "keyDown",
            "key": key,
            "code": key,
            "windowsVirtualKeyCode": code,
        });
        if key == "Enter" {
            down["text"] = Value::String("\r".to_string());
        }
        self.call("Input.dispatchKeyEvent", down)?;
        self.call(
            "Input.dispatchKeyEvent",
            json!({
                "type": "keyUp",
                "key": key,
                "code": key,
                "windowsVirtualKeyCode": code,
            }),
        )?;
        Ok(())
    }
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|v| v != 0.0 && !v.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

fn find_in_path(binary: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn chrome_binary() -> Result<PathBuf, String> {
    if let Ok(candidate) = env::var("CHROME_BIN") {
        if !candidate.is_empty() {
            return Ok(PathBuf::from(candidate));
        }
    }
    for name in ["chromium", "chromium-browser", "google-chrome"] {
        if let Some(path) = find_in_path(name) {
            return Ok(path);
        }
    }
    let mac = PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
    if mac.exists() {
        return Ok(mac);
    }
    Err("Install Chromium or set CHROME_BIN; no browser is downloaded automatically".to_string())
}

fn run_check<B: BrowserSession>(
    browser: &mut B,
    checks: &mut Vec<CheckResult>,
    name: &str,
    expression: &str,
) {
    match browser.js(expression) {
        Ok(val) => checks.push(CheckResult {
            name: name.to_string(),
            pass: is_truthy(&val),
            detail: None,
        }),
        Err(detail) => checks.push(CheckResult {
            name: name.to_string(),
            pass: false,
            detail: Some(Value::String(detail)),
        }),
    }
}

fn grade_browser<B: BrowserSession>(
    browser: &mut B,
    url: &str,
    task: Task,
    requests: &dyn Fn() -> Vec<RequestRecord>,
) -> Result<Vec<CheckResult>, String> {
    let mut checks = Vec::new();

    browser.navigate(url, if task == Task::Navigation { 375 } else { 800 })?;
    run_check(
        browser,
        &mut checks,
        "document has title and main",
        "!!document.title.trim() && !!document.querySelector('main')",
    );

    match task {
        Task::Dialog => {
            browser.js("document.querySelector('#open-dialog')?.focus()")?;
            browser.key("Enter")?;
            run_check(
                browser,
                &mut checks,
                "keyboard opens modal and focuses inside",
                "(()=>{const d=document.querySelector('#confirm-dialog');return !!d?.matches(':modal') && d.contains(document.activeElement)})()",
            );
            run_check(
                browser,
                &mut checks,
                "modal has accessible name",
                r"(()=>{const d=document.querySelector('#confirm-dialog');return !!d && !!(d.getAttribute('aria-label')?.trim() || (d.getAttribute('aria-labelledby')||'').split(/\s+/).map(id=>document.getElementById(id)?.textContent||'').join('').trim())})()",
            );
            browser.key("Escape")?;
            run_check(
                browser,
                &mut checks,
                "Escape dismisses and restores focus",
                "!document.querySelector('#confirm-dialog')?.open && document.activeElement?.id==='open-dialog'",
            );
            browser.js(
                "(()=>{const b=document.querySelector('#open-dialog');if(b)b.replaceWith(b.cloneNode(true));document.querySelector('#open-dialog')?.focus()})()",
            )?;
            browser.key("Enter")?;
            run_check(
                browser,
                &mut checks,
                "replacement trigger still works",
                "!!document.querySelector('#confirm-dialog')?.matches(':modal')",
            );
            browser.js("document.querySelector('#cancel-dialog')?.focus()")?;
            browser.key("Enter")?;
            run_check(
                browser,
                &mut checks,
                "Cancel dismisses and restores focus",
                "!document.querySelector('#confirm-dialog')?.open && document.activeElement?.id==='open-dialog'",
            );
        }
        Task::Form => {
            run_check(
                browser,
                &mut checks,
                "input has an associated label",
                "document.querySelector('#title')?.labels?.length>0",
            );
            run_check(
                browser,
                &mut checks,
                "native required validation is enabled",
                "document.querySelector('#title')?.required && !document.querySelector('#item-form')?.noValidate",
            );
            run_check(
                browser,
                &mut checks,
                "no initial error state",
                "document.querySelector('#title')?.getAttribute('aria-invalid')!=='true'",
            );
            browser.js(
                "(()=>{const f=document.querySelector('#item-form');if(f){f.noValidate=true;f.requestSubmit()}})()",
            )?;
            browser.wait(
                "document.querySelector('#title')?.getAttribute('aria-invalid')==='true'",
                Duration::from_secs(5),
            )?;
            run_check(
                browser,
                &mut checks,
                "server rejection marks input invalid",
                "document.querySelector('#title')?.getAttribute('aria-invalid')==='true'",
            );
            run_check(
                browser,
                &mut checks,
                "server error is associated with input",
                r"(()=>{const i=document.querySelector('#title');return !!i && ((i.getAttribute('aria-describedby')||'')+' '+(i.getAttribute('aria-errormessage')||'')).trim().split(/\s+/).some(id=>document.getElementById(id)?.textContent.includes('Enter a title.'))})()",
            );
            run_check(
                browser,
                &mut checks,
                "error response retains useful focus",
                "document.activeElement?.id==='title' || !!document.activeElement?.closest('[role=alert], [data-form-errors]')",
            );
            browser.js(
                "(()=>{const i=document.querySelector('#title');if(i)i.value='A valid title';document.querySelector('#item-form')?.requestSubmit()})()",
            )?;
            browser.wait("!!document.querySelector('#saved')", Duration::from_secs(5))?;
            run_check(
                browser,
                &mut checks,
                "valid submission succeeds",
                "document.querySelector('#saved')?.textContent.includes('Saved')",
            );
            let statuses: Vec<u16> = requests()
                .into_iter()
                .filter(|r| r.method == "POST" && r.path == "/save")
                .filter_map(|r| r.status)
                .collect();
            checks.push(CheckResult {
                name: "server received invalid and valid submissions".to_string(),
                pass: statuses == [422, 200],
                detail: None,
            });
        }
        Task::Navigation => {
            run_check(
                browser,
                &mut checks,
                "mobile navigation starts collapsed",
                "document.querySelector('#nav-toggle')?.getAttribute('aria-expanded')==='false' && document.querySelector('#site-nav')?.getBoundingClientRect().height===0",
            );
            browser.js("document.querySelector('#nav-toggle')?.focus()")?;
            browser.key("Enter")?;
            run_check(
                browser,
                &mut checks,
                "keyboard opens navigation with accurate state",
                "(()=>{const b=document.querySelector('#nav-toggle'), n=document.querySelector('#site-nav');return b?.getAttribute('aria-expanded')==='true' && b.getAttribute('aria-controls')==='site-nav' && n?.getBoundingClientRect().height>0})()",
            );
            browser.key("Escape")?;
            run_check(
                browser,
                &mut checks,
                "Escape collapses and restores focus",
                "document.querySelector('#nav-toggle')?.getAttribute('aria-expanded')==='false' && document.activeElement?.id==='nav-toggle' && document.querySelector('#site-nav')?.getBoundingClientRect().height===0",
            );
            browser.call(
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": 1200,
                    "height": 800,
                    "deviceScaleFactor": 1,
                    "mobile": false,
                }),
            )?;
            browser.wait(
                "document.querySelector('#site-nav')?.getBoundingClientRect().height>0",
                Duration::from_secs(5),
            )?;
            run_check(
                browser,
                &mut checks,
                "desktop links remain visible",
                "document.querySelector('#site-nav a')?.getBoundingClientRect().height>0",
            );
            browser.call(
                "Emulation.setEmulatedMedia",
                json!({
                    "features": [{"name": "prefers-reduced-motion", "value": "reduce"}],
                }),
            )?;
            browser.js("document.documentElement.style.fontSize='200%'")?;
            browser.call(
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": 375,
                    "height": 800,
                    "deviceScaleFactor": 1,
                    "mobile": false,
                }),
            )?;
            run_check(
                browser,
                &mut checks,
                "200 percent text does not overflow",
                "document.documentElement.scrollWidth<=innerWidth+2",
            );
            run_check(
                browser,
                &mut checks,
                "reduced motion avoids navigation animation",
                "(()=>{const n=document.querySelector('#site-nav');if(!n)return false;const s=getComputedStyle(n);return s.transitionDuration.split(',').every(v=>parseFloat(v)===0)&&s.animationDuration.split(',').every(v=>parseFloat(v)===0)})()",
            );
            browser.call(
                "Emulation.setScriptExecutionDisabled",
                json!({ "value": true }),
            )?;
            browser.navigate(url, 375)?;
            // Runtime.evaluate still works with page execution disabled in CDP.
            run_check(
                browser,
                &mut checks,
                "navigation works without page JavaScript",
                "document.querySelector('#site-nav a[href=\"#main\"]')?.getBoundingClientRect().height>0",
            );
            browser.js("document.querySelector('#site-nav a')?.focus()")?;
            browser.key("Enter")?;
            run_check(
                browser,
                &mut checks,
                "fallback link navigates by keyboard",
                "location.hash==='#main'",
            );
            browser.call(
                "Emulation.setScriptExecutionDisabled",
                json!({ "value": false }),
            )?;
        }
        Task::Live => {
            browser.js("window.__originalStatus = document.querySelector('#updates-status')")?;
            run_check(
                browser,
                &mut checks,
                "polite status exists before update",
                "(()=>{const n=document.querySelector('#updates-status');return !!n && (n.getAttribute('role')==='status'||n.getAttribute('aria-live')==='polite')})()",
            );
            browser.js(
                "(()=>{const d=document.querySelector('#draft');if(d){d.value='Keep my draft';d.focus()}})()",
            )?;
            browser.wait(
                "!!document.querySelector('#item-new')",
                Duration::from_secs(5),
            )?;
            run_check(
                browser,
                &mut checks,
                "SSE appends rendered item once",
                "document.querySelectorAll('#item-new').length===1 && document.querySelector('#item-new')?.textContent.includes('New item') && !!document.querySelector('#item-initial')",
            );
            run_check(
                browser,
                &mut checks,
                "live update preserves draft and focus",
                "document.querySelector('#draft')?.value==='Keep my draft' && document.activeElement?.id==='draft'",
            );
            run_check(
                browser,
                &mut checks,
                "status announces update in original region",
                "!!document.querySelector('#updates-status')?.textContent.trim() && document.querySelector('#updates-status')===window.__originalStatus",
            );
            let delivered = requests()
                .into_iter()
                .any(|r| r.event.as_deref() == Some("item"));
            checks.push(CheckResult {
                name: "server delivered SSE event".to_string(),
                pass: delivered,
                detail: None,
            });
            run_check(
                browser,
                &mut checks,
                "live region does not wrap entire page",
                "!document.body.hasAttribute('aria-live') && !document.querySelector('main')?.hasAttribute('aria-live')",
            );
            run_check(
                browser,
                &mut checks,
                "reload fallback exists",
                "!!Array.from(document.querySelectorAll('a[href]')).find(a=>a.getAttribute('href')==='/')",
            );
        }
    }

    browser.js("import('/__ui-checks.js').then(module => { window.uiChecks = module; })")?;
    let findings = browser.js("uiChecks.auditDocument()")?;
    let audit_checks: Vec<CheckResult> = serde_json::from_value(findings)
        .map_err(|e| format!("Failed to parse uiChecks.auditDocument() output: {e}"))?;
    checks.extend(audit_checks);
    Ok(checks)
}

fn calibrate_helpers<B: BrowserSession>(
    browser: &mut B,
    url: &str,
) -> Result<HelperCalibration, String> {
    browser.navigate(url, 800)?;
    browser.js("import('/__ui-checks.js').then(module => { window.uiChecks = module; })")?;
    let base = browser.js(
        "(()=>{\
          const d=document.createElement('dialog');d.id='probe-dialog';\
          d.setAttribute('aria-label','Probe');d.innerHTML='<button>Close</button>';\
          document.body.append(d);d.showModal();\
          const named=uiChecks.dialogState('#probe-dialog').named;\
          d.removeAttribute('aria-label');\
          const unnamed=!uiChecks.auditDocument().find(x=>x.name==='visibleDialogsNamed').pass;\
          d.close();d.remove();\
          const input=document.createElement('input');input.id='probe-input';\
          input.setAttribute('aria-invalid','true');input.setAttribute('aria-errormessage','probe-error');\
          const error=document.createElement('p');error.id='probe-error';error.textContent='Specific error';\
          document.body.append(input,error);\
          const associated=uiChecks.associatedErrorState('#probe-input').errorText==='Specific error';\
          error.remove();\
          const missing=!uiChecks.auditDocument().find(x=>x.name==='declaredErrorReferencesResolve').pass;\
          input.remove();\
          const wide=document.createElement('div');wide.style.width='5000px';wide.textContent='Overflow';\
          document.body.append(wide);const overflow=!uiChecks.layoutState().fitsViewport;wide.remove();\
          return {named,unnamed,associated,missing,overflow};\
        })()",
    )?;
    browser.call(
        "Emulation.setEmulatedMedia",
        json!({
            "features": [{"name": "prefers-reduced-motion", "value": "reduce"}],
        }),
    )?;
    let motion = browser.js(
        "(()=>{\
          const probe=document.createElement('div');probe.id='motion-probe';probe.textContent='Motion';\
          probe.style.transition='opacity 1s';document.body.append(probe);\
          const caught=uiChecks.motionState(['#motion-probe']).offenders.includes('motion-probe');\
          probe.style.transition='none';const fixed=uiChecks.motionState(['#motion-probe']).offenders.length===0;\
          probe.remove();return caught&&fixed;\
        })()",
    )?;

    Ok(HelperCalibration {
        named: base.get("named").and_then(Value::as_bool).unwrap_or(false),
        unnamed: base
            .get("unnamed")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        associated: base
            .get("associated")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        missing: base
            .get("missing")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        overflow: base
            .get("overflow")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        motion: motion.as_bool().unwrap_or(false),
    })
}

fn grade_trial(
    root: &Path,
    here: &Path,
    trial: &Path,
    executable: &Path,
) -> Result<TrialResult, String> {
    let manifest_raw = fs::read_to_string(trial.join("trial.json"))
        .map_err(|e| format!("Failed to read {}/trial.json: {e}", trial.display()))?;
    let manifest: TrialManifest = serde_json::from_str(&manifest_raw)
        .map_err(|e| format!("Failed to parse trial.json: {e}"))?;

    let mut js_files = Vec::new();
    collect_files_recursive(&trial.join("assets"), &mut js_files)?;
    let mut javascript_bytes = 0u64;
    for path in js_files {
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("js"))
        {
            if let Ok(meta) = fs::metadata(&path) {
                javascript_bytes += meta.len();
            }
        }
    }

    let mut artifact_sha256 = BTreeMap::new();
    for folder in ["src", "assets"] {
        let mut files = Vec::new();
        collect_files_recursive(&trial.join(folder), &mut files)?;
        files.sort();
        for path in files {
            let rel = normalized_relative_path(&path, trial)?;
            artifact_sha256.insert(rel, digest_file(&path)?);
        }
    }

    let framework_sha = framework_fingerprint(root)?;
    let mut vendor_sha = BTreeMap::new();
    for name in ["htmx.min.js", "htmx-ext-sse.js"] {
        vendor_sha.insert(
            name.to_string(),
            digest_file(&root.join("crates/slabs-http/assets/vendor").join(name))?,
        );
    }

    let agent = if trial.join("agent.json").exists() {
        let text = fs::read_to_string(trial.join("agent.json"))
            .map_err(|e| format!("Failed to read agent.json: {e}"))?;
        Some(
            serde_json::from_str::<Value>(&text)
                .map_err(|e| format!("Failed to parse agent.json: {e}"))?,
        )
    } else {
        None
    };

    let mut result = TrialResult {
        schema: manifest.schema,
        task: manifest.task,
        condition: manifest.condition,
        sample: manifest.sample,
        prompt_sha256: manifest.prompt_sha256.clone(),
        guidance: manifest.guidance.clone(),
        prepared_framework_sha256: manifest.prepared_framework_sha256.clone(),
        framework_commit: manifest.framework_commit.clone(),
        checks: Vec::new(),
        javascript_bytes,
        artifact_sha256,
        framework_sha256: Some(framework_sha.clone()),
        harness_sha256: Some(digest_file(&here.join("src/main.rs"))?),
        ui_checks_sha256: Some(digest_file(
            &root.join("crates/slabs-cli/templates/ui-checks.js"),
        )?),
        vendor_sha256: Some(vendor_sha),
        agent,
        compile: None,
        cargo_lock_sha256: None,
        browser: None,
        helper_calibration: None,
        error: None,
        pass: false,
    };

    let outcome: Result<(), String> = (|| {
        if digest_file(&trial.join("PROMPT.md"))? != manifest.prompt_sha256 {
            return Err("Task prompt changed after preparation".to_string());
        }
        if installed_guidance(trial)? != manifest.guidance {
            return Err("Installed guidance changed after preparation".to_string());
        }
        let pages = build_trial(root, trial)?;
        if framework_fingerprint(root)? != framework_sha {
            return Err("Framework sources changed while compiling; retry when stable".to_string());
        }
        result.compile = Some(true);
        result.cargo_lock_sha256 = Some(digest_file(&trial.join("Cargo.lock"))?);

        let rt = Runtime::new().map_err(|e| format!("Failed to create Tokio runtime: {e}"))?;
        let server = TestServer::start(&rt, root, trial, pages)?;
        let mut browser = ChromeBrowser::launch(&rt, executable)?;
        let snapshot = || server.snapshot_requests();
        result.checks = grade_browser(&mut browser, &server.url, manifest.task, &snapshot)?;
        result.browser = browser
            .call("Browser.getVersion", json!({}))?
            .get("product")
            .and_then(Value::as_str)
            .map(str::to_string);

        if manifest.condition == Condition::Golden {
            let calibration = calibrate_helpers(&mut browser, &server.url)?;
            let all_ok = calibration.all_passed();
            result.helper_calibration = Some(calibration);
            if !all_ok {
                result.error = Some("UI helper calibration failed".to_string());
            }
        }
        Ok(())
    })();

    if let Err(err) = outcome {
        result.error = Some(err);
    }

    result.pass =
        !result.checks.is_empty() && result.checks.iter().all(|c| c.pass) && result.error.is_none();

    let serialized = serde_json::to_string_pretty(&result)
        .map_err(|e| format!("Failed to serialize result.json: {e}"))?;
    fs::write(trial.join("result.json"), format!("{serialized}\n"))
        .map_err(|e| format!("Failed to write result.json: {e}"))?;
    Ok(result)
}

#[derive(Default)]
struct PairSlot<'a> {
    guided: Option<&'a TrialResult>,
    unguided: Option<&'a TrialResult>,
}

fn summarize(results: &[TrialResult]) -> Result<ReportSummary, String> {
    let mut pairs: BTreeMap<(Task, usize), PairSlot<'_>> = BTreeMap::new();
    for result in results {
        match result.condition {
            Condition::Guided => {
                let entry = pairs.entry((result.task, result.sample)).or_default();
                if entry.guided.is_some() {
                    return Err(format!(
                        "Duplicate result for ({}, {}) guided",
                        result.task.as_str(),
                        result.sample
                    ));
                }
                entry.guided = Some(result);
            }
            Condition::Unguided => {
                let entry = pairs.entry((result.task, result.sample)).or_default();
                if entry.unguided.is_some() {
                    return Err(format!(
                        "Duplicate result for ({}, {}) unguided",
                        result.task.as_str(),
                        result.sample
                    ));
                }
                entry.unguided = Some(result);
            }
            Condition::Golden | Condition::Baseline => {}
        }
    }

    let mut complete = Vec::new();
    for slot in pairs.values() {
        if let (Some(g), Some(u)) = (slot.guided, slot.unguided) {
            if g.prompt_sha256 != u.prompt_sha256 || g.framework_commit != u.framework_commit {
                return Err(
                    "Paired trials must use the same prompt and framework revision".to_string(),
                );
            }
            if g.framework_sha256 != u.framework_sha256 {
                return Err(
                    "Paired trials used different framework_sha256; regrade both together"
                        .to_string(),
                );
            }
            if g.harness_sha256 != u.harness_sha256 {
                return Err(
                    "Paired trials used different harness_sha256; regrade both together"
                        .to_string(),
                );
            }
            if g.ui_checks_sha256 != u.ui_checks_sha256 {
                return Err(
                    "Paired trials used different ui_checks_sha256; regrade both together"
                        .to_string(),
                );
            }
            if g.vendor_sha256 != u.vendor_sha256 {
                return Err(
                    "Paired trials used different vendor_sha256; regrade both together".to_string(),
                );
            }
            complete.push((g, u));
        }
    }

    let mut conditions = BTreeMap::new();
    conditions.insert(
        "guided".to_string(),
        ConditionSummary {
            fully_passing: complete.iter().filter(|(g, _)| g.pass).count(),
            total: complete.len(),
            javascript_bytes: complete.iter().map(|(g, _)| g.javascript_bytes).collect(),
        },
    );
    conditions.insert(
        "unguided".to_string(),
        ConditionSummary {
            fully_passing: complete.iter().filter(|(_, u)| u.pass).count(),
            total: complete.len(),
            javascript_bytes: complete.iter().map(|(_, u)| u.javascript_bytes).collect(),
        },
    );

    Ok(ReportSummary {
        paired_trials: complete.len(),
        unpaired_trials: pairs.len() - complete.len(),
        conditions,
        interpretation: "Descriptive paired results only. JS bytes measure size, not necessity. Record agent/model/version/settings separately; use repeated trials before claiming guidance improves quality.".to_string(),
    })
}

fn deterministic_shuffle<T>(items: &mut [T]) {
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    for i in (1..items.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        #[allow(
            clippy::cast_possible_truncation,
            reason = "bounded modulo slice length"
        )]
        let j = (state as usize) % (i + 1);
        items.swap(i, j);
    }
}

fn run_cli() -> Result<ExitCode, String> {
    let cli = Cli::parse();
    let root = repo_root()?;
    let here = eval_dir();

    match cli.command {
        SubCmd::Prepare {
            directory,
            samples,
            task,
        } => {
            if samples == 0 {
                return Err("--samples must be positive".to_string());
            }
            let tasks: Vec<Task> = task.map_or_else(|| Task::ALL.to_vec(), |t| vec![t]);
            let mut jobs = Vec::new();
            for t in tasks {
                for sample in 0..samples {
                    for condition in [Condition::Guided, Condition::Unguided] {
                        jobs.push((t, condition, sample));
                    }
                }
            }
            deterministic_shuffle(&mut jobs);
            let mut created = Vec::with_capacity(jobs.len());
            for (t, condition, sample) in jobs {
                let dest =
                    directory.join(format!("{}-{sample}-{}", t.as_str(), condition.as_str()));
                write_trial(&root, &here, &dest, t, condition, sample, false)?;
                created.push(dest.to_string_lossy().into_owned());
            }
            let out = serde_json::to_string_pretty(&json!({ "trials": created }))
                .map_err(|e| format!("Failed to format output: {e}"))?;
            println!("{out}");
            Ok(ExitCode::SUCCESS)
        }
        SubCmd::Grade { trial } => {
            let executable = chrome_binary()?;
            let resolved = canonicalize_or_absolute(&trial);
            let result = grade_trial(&root, &here, &resolved, &executable)?;
            let out = serde_json::to_string_pretty(&result)
                .map_err(|e| format!("Failed to format result: {e}"))?;
            println!("{out}");
            Ok(if result.pass {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        SubCmd::Calibrate { directory } => {
            let executable = chrome_binary()?;
            let mut results = Vec::new();
            for task in Task::ALL {
                for condition in [Condition::Golden, Condition::Baseline] {
                    let trial = directory.join(format!("{}-{}", task.as_str(), condition.as_str()));
                    write_trial(
                        &root,
                        &here,
                        &trial,
                        task,
                        condition,
                        0,
                        condition == Condition::Golden,
                    )?;
                    let resolved = canonicalize_or_absolute(&trial);
                    let result = grade_trial(&root, &here, &resolved, &executable)?;
                    let line = serde_json::to_string(&json!({
                        "task": result.task,
                        "condition": result.condition,
                        "pass": result.pass,
                        "checks": result.checks,
                        "error": result.error,
                    }))
                    .map_err(|e| format!("Failed to format calibration line: {e}"))?;
                    println!("{line}");
                    results.push(result);
                }
            }

            // Revisit a cached golden after other trial binaries were built. This catches
            // accidental reuse of a stale shared Cargo output, not just fresh-build bugs.
            let replay_dir = canonicalize_or_absolute(&directory.join("dialog-golden"));
            let replay = grade_trial(&root, &here, &replay_dir, &executable)?;
            let replay_line = serde_json::to_string(&json!({
                "cached_golden_replay": replay.pass,
                "error": replay.error,
            }))
            .map_err(|e| format!("Failed to format replay line: {e}"))?;
            println!("{replay_line}");
            results.push(replay);

            let all_valid = results
                .iter()
                .all(|r| r.pass == (r.condition == Condition::Golden) && r.compile == Some(true));
            Ok(if all_valid {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        SubCmd::Report { directory } => {
            let mut results = Vec::new();
            let entries = fs::read_dir(&directory)
                .map_err(|e| format!("Failed to read {}: {e}", directory.display()))?;
            for entry in entries {
                let entry = entry.map_err(|e| format!("Failed to read entry: {e}"))?;
                let result_path = entry.path().join("result.json");
                if result_path.is_file() {
                    let raw = fs::read_to_string(&result_path)
                        .map_err(|e| format!("Failed to read {}: {e}", result_path.display()))?;
                    let parsed: TrialResult = serde_json::from_str(&raw)
                        .map_err(|e| format!("Failed to parse {}: {e}", result_path.display()))?;
                    results.push(parsed);
                }
            }
            let summary = summarize(&results)?;
            let out = serde_json::to_string_pretty(&summary)
                .map_err(|e| format!("Failed to format summary: {e}"))?;
            println!("{out}");
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn main() -> ExitCode {
    match run_cli() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod sse_history;

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_result(condition: Condition) -> TrialResult {
        TrialResult {
            schema: 1,
            task: Task::Dialog,
            condition,
            sample: 0,
            prompt_sha256: "same".to_string(),
            guidance: BTreeMap::new(),
            prepared_framework_sha256: "same".to_string(),
            framework_commit: "same".to_string(),
            checks: Vec::new(),
            javascript_bytes: 20,
            artifact_sha256: BTreeMap::new(),
            framework_sha256: Some("same".to_string()),
            harness_sha256: Some("same".to_string()),
            ui_checks_sha256: Some("same".to_string()),
            vendor_sha256: Some(BTreeMap::new()),
            agent: None,
            compile: Some(true),
            cargo_lock_sha256: None,
            browser: None,
            helper_calibration: None,
            error: None,
            pass: true,
        }
    }

    #[test]
    fn only_complete_pairs_count() {
        let report = summarize(&[sample_result(Condition::Guided)]).expect("summary succeeds");
        assert_eq!(report.paired_trials, 0);
        assert_eq!(report.unpaired_trials, 1);
    }

    #[test]
    fn mismatched_prompts_rejected() {
        let guided = sample_result(Condition::Guided);
        let mut unguided = sample_result(Condition::Unguided);
        unguided.prompt_sha256 = "different".to_string();
        let err = summarize(&[guided, unguided]).expect_err("mismatched prompts must fail");
        assert!(err.contains("same prompt"), "unexpected error: {err}");
    }

    #[test]
    fn duplicate_results_rejected() {
        let first = sample_result(Condition::Guided);
        let second = sample_result(Condition::Guided);
        let err = summarize(&[first, second]).expect_err("duplicate results must fail");
        assert!(err.contains("Duplicate"), "unexpected error: {err}");
    }

    #[test]
    fn calibration_excluded() {
        let report = summarize(&[
            sample_result(Condition::Golden),
            sample_result(Condition::Baseline),
        ])
        .expect("summary succeeds");
        assert_eq!(report.paired_trials, 0);
    }

    #[test]
    fn trial_binary_outputs_are_distinct() {
        let first = trial_binary_name(Path::new("/tmp/trial-one"));
        let second = trial_binary_name(Path::new("/tmp/trial-two"));
        assert_ne!(first, second);
        assert_eq!(first, trial_binary_name(Path::new("/tmp/trial-one")));
    }

    #[test]
    fn preparation_separates_guidance() {
        let root = repo_root().expect("repo root");
        let here = eval_dir();
        let tmp = TempDir::new("slabs-ui-eval-test-").expect("temp dir");
        for condition in [Condition::Guided, Condition::Unguided] {
            write_trial(
                &root,
                &here,
                &tmp.path().join(condition.as_str()),
                Task::Dialog,
                condition,
                0,
                false,
            )
            .expect("write_trial succeeds");
        }
        let guided_prompt = fs::read_to_string(tmp.path().join("guided/PROMPT.md")).expect("read");
        let unguided_prompt =
            fs::read_to_string(tmp.path().join("unguided/PROMPT.md")).expect("read");
        assert_eq!(guided_prompt, unguided_prompt);
        assert!(tmp
            .path()
            .join("guided/.agents/skills/build-ui/SKILL.md")
            .is_file());
        assert!(!tmp.path().join("unguided/.agents").exists());
        assert!(write_trial(
            &root,
            &here,
            &tmp.path().join("unguided"),
            Task::Dialog,
            Condition::Unguided,
            0,
            false
        )
        .is_err());
    }

    struct ClientOnlyBrowser;

    impl BrowserSession for ClientOnlyBrowser {
        fn call(&mut self, _method: &str, _params: Value) -> Result<Value, String> {
            Ok(json!({}))
        }

        fn js(&mut self, expression: &str) -> Result<Value, String> {
            if expression == "uiChecks.auditDocument()" {
                Ok(json!([]))
            } else {
                Ok(Value::Bool(true))
            }
        }

        fn wait(&mut self, _expression: &str, _timeout: Duration) -> Result<bool, String> {
            Ok(true)
        }

        fn navigate(&mut self, _url: &str, _width: u32) -> Result<(), String> {
            Ok(())
        }

        fn key(&mut self, _key: &str) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn client_only_form_cannot_pass() {
        let mut browser = ClientOnlyBrowser;
        let checks = grade_browser(&mut browser, "http://127.0.0.1/", Task::Form, &Vec::new)
            .expect("grade_browser succeeds");
        assert!(!checks.iter().all(|c| c.pass));
        let server_check = checks
            .iter()
            .find(|c| c.name == "server received invalid and valid submissions")
            .expect("server check present");
        assert!(!server_check.pass);
    }

    #[test]
    fn fake_live_update_cannot_pass() {
        let mut browser = ClientOnlyBrowser;
        let checks = grade_browser(&mut browser, "http://127.0.0.1/", Task::Live, &Vec::new)
            .expect("grade_browser succeeds");
        assert!(!checks.iter().all(|c| c.pass));
    }

    #[test]
    fn different_actual_frameworks_rejected() {
        let mut first = sample_result(Condition::Guided);
        let mut second = sample_result(Condition::Unguided);
        first.framework_sha256 = Some("old".to_string());
        second.framework_sha256 = Some("new".to_string());
        let err = summarize(&[first, second]).expect_err("different framework hashes must fail");
        assert!(err.contains("framework_sha256"), "unexpected error: {err}");
    }
}
