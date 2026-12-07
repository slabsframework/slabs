//! Command-line interface (`slabs`) for creating, checking, diagnosing, migrating, deploying,
//! and running Slabs apps.
//!
//! Pass `--app-dir <PATH>` before any subcommand to target an app outside the current directory.
//!
//! # Subcommands
//!
//! - `slabs new app <name> [--dir <path>]`: create a starter Slabs application with Clippy lints,
//!   multi-stage `cargo-chef` + `Litestream` `Dockerfile`, `.dockerignore`, bundled agent skills,
//!   CI workflow, `build.rs` discovery, and initial slabs.
//! - `slabs new slab <feature> <name> [--method <verb>] [--path <route>]`: create
//!   `slabs/<feature>/<name>.rs` without editing any shared file.
//! - `slabs new bug-report [--feature <feature>] [--name <name>]`: create an editable, zero-JS
//!   multipart bug-report slab (`slabs/<feature>/<name>.rs`) without editing any shared file.
//! - `slabs new job <name>`: create `jobs/<name>.rs` without editing any shared file.
//! - `slabs new migration <name>`: create a UTC-timestamped `migrations/<YYYYMMDDHHMMSS>_<slug>.sql`
//!   migration without editing any shared file.
//! - `slabs fmt [--check]`: format the crate and every `.rs` file in `slabs/` and `jobs/`.
//! - `slabs check [--workspace] [--no-docs] [--changed [--base <ref>]] [--slab <feature>/<action>] [--explain] [--strict-explain] [--verbose]`:
//!   run the full CI suite (formatting, static `[security]` scan, offline `[sql]` schema
//!   validation, optional `SQLite` `EXPLAIN QUERY PLAN` check, Clippy with `-D warnings`, Rustdoc
//!   with `-D warnings`, doctests, and `cargo nextest` or `cargo test`), or run sub-second
//!   selective verification on a single slab or git-modified slabs.
//! - `slabs manifest [--json] [--write <path>] [--diff <snapshot_or_git_ref>] [--fail-on-auth-downgrade]`:
//!   deterministically parse discovered slabs and jobs into a route, auth, table, and job contract
//!   table or JSON snapshot, and diff against a saved snapshot or git ref with `[SECURITY]`
//!   auth-weakening flags (exiting non-zero with `--fail-on-auth-downgrade` if auth weakens,
//!   `skip_csrf` is newly enabled, or a slab stops verifying a CSRF token).
//! - `slabs doctor`: check the local Rust toolchain, `unsafe_code = "forbid"`, `schema.sql`,
//!   `.dockerignore`, `SLABS_ENV`/`SLABS_SECRET_KEY`, and run the static security scan summary.
//! - `slabs deploy init --target <kamal|fly|vps>`: generate zero-downtime `SQLite` + `Litestream`
//!   deployment templates for `Kamal` 2, `Fly.io`, or a bare Linux VPS with `Caddy` and hardened
//!   `systemd`. The `Fly.io` target also writes a GitHub Actions workflow that builds the image
//!   on the runner and releases it on `Fly.io`.
//! - `slabs db migrate --database-url <url> [--no-dump]`: apply SQL migrations in
//!   `<app_dir>/migrations` for `SQLite` and refresh `<app_dir>/schema.sql` locally.
//! - `slabs db dump-schema [--database-url <url>]`: write `<app_dir>/schema.sql` deterministically
//!   from `<app_dir>/migrations` (or from a live `SQLite` database when `--database-url` is given).
//! - `slabs db seed --database-url <url> [--file <path>]`: execute an idempotent SQL seed file
//!   (defaults to `<app_dir>/seeds.sql`) against `SQLite`.
//! - `slabs db prepare [--database-url <url>] [--package <name>]`: generate offline `.sqlx/` query
//!   metadata using an ephemeral migrated `SQLite` database when `DATABASE_URL` is omitted.
//! - `slabs list`: print all auto-discovered slabs and background jobs in the app directory.
//! - `slabs css [--watch]`: compile `assets/input.css` into `assets/styles/app.css` via the
//!   standalone `tailwindcss` binary.
//! - `slabs dev [--package <name>] [--bind <addr>] [--ephemeral] [--no-seed]`: compile Tailwind CSS, start
//!   `tailwindcss --watch`, and run `cargo watch` (or `cargo run` when `cargo-watch` is absent),
//!   or boot an isolated ephemeral seeded preview sandbox with `--ephemeral` (pass `--no-seed` to skip `seeds.sql`).
//! - `slabs incidents list [--url <base_url>] [--token <token>] [--status active|open|reopened|resolved|all] [--limit 50] [--json]`:
//!   query `GET /_slabs/incidents` and print active, open, reopened, resolved, or all incidents.
//! - `slabs incidents show <id> [--url <base_url>] [--token <token>] [--json]`:
//!   query `GET /_slabs/incidents/{id}` and print full incident metadata, context, detail, repro
//!   hint, and ready-to-paste `repro_test` skeleton.
//! - `slabs incidents resolve <id> [--sha <git_sha>] [--url <base_url>] [--token <token>]`:
//!   mark an incident resolved via `POST /_slabs/incidents/{id}/resolve`.
//! - `slabs incidents perf [--url <base_url>] [--token <token>] [--json]`:
//!   query `GET /_slabs/metrics` (`Accept: application/json`) and print per-route latency percentiles
//!   ranked slowest first alongside job queue stats and active incident count.
//! - `slabs docs path`: print the directory containing offline version-matched Markdown
//!   documentation for the `slabs-framework` version in `Cargo.lock`.
//! - `slabs docs list`: list all bundled Markdown documentation topics for the installed
//!   `slabs-framework` version.
//! - `slabs docs read [topic]`: print `INDEX.md` (when `topic` is omitted) or the matching bundled
//!   Markdown guide to stdout.
//! - `slabs verify init [--force]`: scaffold a Bombadil LTL browser UI specification in
//!   `tests/bombadil/app.ts` and the `verify-ui` agent skill.
//! - `slabs verify ui [--spec <path>] [--time-limit <dur>] [--url <origin>] [--trace <path>] [--package <name>] [--env KEY=VALUE]... [--no-seed] [--headed]`:
//!   boot an isolated ephemeral instance of the app (unless `--url` is passed) and run autonomous
//!   browser UI property-based testing with the standalone `bombadil` binary (zero Node.js).
//! - `slabs verify model [--model <name>] [--package <name>]`:
//!   discover and run Stateright formal state-machine model integration tests (`tests/formal_*.rs`).
//! - `slabs skills sync [--check]`: refresh framework-owned agent skills under `.agents/skills/`
//!   (and `.claude/skills`) without touching app-owned specs or custom skills.
//!
//! # Why `slabs fmt` exists
//!
//! `slabs_build::discover()` generates `OUT_DIR/discovered_slabs.rs` at build time with
//! `#[path = "..."]` module entries for `slabs/` and `jobs/`.
//! Because `cargo fmt` only walks modules reachable from `src/` without inspecting `OUT_DIR`, it
//! skips every file under `slabs/` and `jobs/`.
//! `slabs fmt` runs `cargo fmt` on the crate and then runs `rustfmt --edition 2021` on all
//! discovered `.rs` files in `slabs/` and `jobs/`.

use clap::{Parser, Subcommand, ValueEnum};
use serde_json::{json, Value};
use slabs_db::{Db, DbEngine};
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;

#[derive(Parser, Debug)]
#[command(
    name = "slabs",
    about = "Batteries-included, agent-first Transaction Script web framework CLI"
)]
struct Cli {
    /// Path to the Slabs application directory (defaults to current directory)
    #[arg(long, global = true, default_value = ".")]
    app_dir: PathBuf,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Create a new Slabs app, Transaction Script, or Background Job
    New {
        #[command(subcommand)]
        kind: NewKind,
    },
    /// Database commands (`SQLite`)
    Db {
        #[command(subcommand)]
        action: DbAction,
    },
    /// Format the app crate and auto-discovered `slabs/` and `jobs/` files with `rustfmt`
    Fmt {
        /// Check formatting without modifying files (exits non-zero on diffs)
        #[arg(long)]
        check: bool,
    },
    /// Run the full CI verification suite (fmt, security scan, SQL schema check, clippy, rustdoc, doctests, tests)
    Check {
        /// Check every crate in the Cargo workspace (auto-detected if `Cargo.toml` has `[workspace]`)
        #[arg(long)]
        workspace: bool,
        /// Skip `cargo doc` and `cargo test --doc` steps
        #[arg(long)]
        no_docs: bool,
        /// Only check slabs modified in git working tree (or since `--base`), falling back to full suite if shared files changed
        #[arg(long)]
        changed: bool,
        /// Optional git ref to diff against when using `--changed` (for example `origin/main` or `HEAD~1`)
        #[arg(long)]
        base: Option<String>,
        /// Check and test a single slab (`<feature>/<action>`, for example `rooms/send_message`)
        #[arg(long)]
        slab: Option<String>,
        /// Run `SQLite` `EXPLAIN QUERY PLAN` on static read queries in `slabs/` and `jobs/`
        #[arg(long)]
        explain: bool,
        /// Fail `slabs check` on unannotated full-table `SCAN`s (implies `--explain`)
        #[arg(long)]
        strict_explain: bool,
        /// Show every `[WARN ]` finding individually instead of grouping repeated warning rules
        #[arg(short, long)]
        verbose: bool,
    },
    /// Generate or diff a deterministic route, auth, table, and job contract manifest
    Manifest {
        /// Output deterministic JSON instead of an aligned architectural table
        #[arg(long)]
        json: bool,
        /// Write a deterministic sorted JSON snapshot to `<path>`
        #[arg(long)]
        write: Option<PathBuf>,
        /// Diff the current manifest against a JSON snapshot file or a git ref (for example `HEAD` or `origin/main`)
        #[arg(long)]
        diff: Option<String>,
        /// Exit non-zero if `--diff` reports any `[SECURITY]` auth guard downgrade, newly enabled `skip_csrf`, or removed `csrf_token` check
        #[arg(long)]
        fail_on_auth_downgrade: bool,
    },
    /// Diagnose local toolchain, security posture, schema, and production environment settings
    Doctor,
    /// Generate zero-downtime deployment templates (`kamal`, `fly`, or `vps`)
    Deploy {
        #[command(subcommand)]
        action: DeployAction,
    },
    /// List all discovered Transaction Scripts and Background Jobs in an app directory
    List,
    /// Compile Tailwind CSS v4 (via standalone `tailwindcss` binary) for an app directory
    Css {
        /// Watch for changes instead of one-shot minified build
        #[arg(long)]
        watch: bool,
    },
    /// Start live dev server with Tailwind v4 `--watch` and `cargo watch` (or `cargo run`)
    Dev {
        /// Cargo package name (inferred from `<app_dir>/Cargo.toml` if omitted)
        #[arg(long, short)]
        package: Option<String>,
        /// Bind address override (sets `SLABS_BIND`)
        #[arg(long)]
        bind: Option<String>,
        /// Boot an isolated, migrated, seeded ephemeral preview sandbox and clean it up on exit
        #[arg(long)]
        ephemeral: bool,
        /// Skip applying `seeds.sql` when booting an `--ephemeral` sandbox (for apps that seed fixtures in Rust boot hooks)
        #[arg(long)]
        no_seed: bool,
    },
    /// Inspect production incidents and per-route performance metrics
    Incidents {
        #[command(subcommand)]
        action: IncidentsAction,
    },
    /// Read offline version-matched framework Markdown documentation bundled in `slabs-framework`
    Docs {
        #[command(subcommand)]
        action: DocsAction,
    },
    /// List or execute discovered background jobs (`jobs/*.rs`) as one-off CLI tasks
    Job {
        #[command(subcommand)]
        action: JobAction,
    },
    /// Autonomous UI property-based verification with Bombadil (zero Node.js)
    Verify {
        #[command(subcommand)]
        action: VerifyAction,
    },
    /// Manage framework-owned agent skills under `.agents/skills/`
    Skills {
        #[command(subcommand)]
        action: SkillsAction,
    },
}

#[derive(Subcommand, Debug)]
enum SkillsAction {
    /// Refresh framework-owned skills in `.agents/skills/` and `.claude/skills` without overwriting app-owned specs or custom skills
    Sync {
        /// Check whether bundled skills are present and up to date without modifying files
        #[arg(long)]
        check: bool,
    },
}

#[derive(Subcommand, Debug)]
enum VerifyAction {
    /// Scaffold a Bombadil LTL UI specification in `tests/bombadil/app.ts` and the `verify-ui` skill
    Init {
        /// Overwrite `tests/bombadil/app.ts` if it already exists
        #[arg(long)]
        force: bool,
    },
    /// Run Bombadil browser property-based testing against an ephemeral (or running) Slabs app
    Ui {
        /// Path to a Bombadil TypeScript spec (defaults to `tests/bombadil/app.ts` or first `tests/bombadil/*.ts`)
        #[arg(long)]
        spec: Option<PathBuf>,
        /// Exploration duration passed to `bombadil browser test --time-limit` (for example `25s`, `1m`)
        #[arg(long, default_value = "25s")]
        time_limit: String,
        /// Target an already-running server URL instead of booting an ephemeral sandbox
        #[arg(long)]
        url: Option<String>,
        /// Optional path to save the Bombadil `.trace` file (preserved automatically on failure)
        #[arg(long)]
        trace: Option<PathBuf>,
        /// Cargo package name (inferred from `<app_dir>/Cargo.toml` if omitted)
        #[arg(long, short)]
        package: Option<String>,
        /// Extra environment variable(s) (`KEY=VALUE`) passed to the ephemeral app process (repeatable)
        #[arg(long = "env", value_name = "KEY=VALUE")]
        env: Vec<String>,
        /// Skip applying `seeds.sql` in the ephemeral sandbox (for apps that seed fixtures in Rust boot hooks)
        #[arg(long)]
        no_seed: bool,
        /// Show the browser window instead of running headless
        #[arg(long)]
        headed: bool,
        /// Skip the crawl that checks canonical links, noindex directives, robots.txt, and sitemap.xml for conflicts
        #[arg(long)]
        skip_seo_check: bool,
    },
    /// Run Stateright formal state-machine model tests (`tests/formal_*.rs`)
    Model {
        /// Optional formal model test target name (for example `formal_incident_lifecycle`)
        #[arg(long)]
        model: Option<String>,
        /// Cargo package name (inferred from `<app_dir>/Cargo.toml` if omitted)
        #[arg(long, short)]
        package: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
enum JobAction {
    /// List discovered jobs under `jobs/*.rs`
    List,
    /// Execute a single discovered job once with full `AppCtx` and exit
    Run {
        /// Registered job name (for example `cleanup_sessions`)
        name: String,
        /// Optional JSON payload passed to the job handler (defaults to `{}`)
        #[arg(long, default_value = "{}")]
        payload: String,
        /// Cargo package name (inferred from `<app_dir>/Cargo.toml` if omitted)
        #[arg(long, short)]
        package: Option<String>,
    },
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum HttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl HttpMethod {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Post => "post",
            Self::Put => "put",
            Self::Patch => "patch",
            Self::Delete => "delete",
        }
    }

    const fn axum_const(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum CssMode {
    /// Standalone Tailwind CSS v4 + Basecoat UI (default)
    Tailwind,
    /// Plain native CSS in `assets/styles/app.css` with `html::Page::bare` (zero Tailwind/Basecoat)
    Plain,
}

#[derive(Subcommand, Debug)]
enum NewKind {
    /// Create a starter Slabs application with Clippy defaults, `Dockerfile`, skills, and CI
    App {
        /// Package and directory name (for example `my_app`)
        name: String,
        /// Optional target directory (defaults to `./<name>`)
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Frontend CSS setup (`tailwind` or `plain`)
        #[arg(long, value_enum, default_value_t = CssMode::Tailwind)]
        css: CssMode,
    },
    /// Create `slabs/<feature>/<name>.rs` without editing shared files
    Slab {
        feature: String,
        name: String,
        #[arg(long, value_enum, default_value_t = HttpMethod::Post)]
        method: HttpMethod,
        #[arg(long)]
        path: Option<String>,
        /// Generate a Maud + HTMX server-rendered HTML slab instead of a JSON endpoint
        #[arg(long)]
        html: bool,
    },
    /// Create a zero-JS, user-owned multipart bug-report slab (`slabs/<feature>/<name>.rs`)
    BugReport {
        /// Feature folder under `slabs/` (defaults to `support`)
        #[arg(long, default_value = "support")]
        feature: String,
        /// Slab file name stem (defaults to `report_bug`)
        #[arg(long, default_value = "report_bug")]
        name: String,
    },
    /// Create `jobs/<name>.rs` without editing shared files
    Job { name: String },
    /// Create a UTC-timestamped SQL migration `migrations/<YYYYMMDDHHMMSS>_<slug>.sql` without editing shared files
    Migration {
        /// Descriptive migration name (for example `add_card_labels`)
        name: String,
    },
}

#[derive(Subcommand, Debug)]
enum DeployAction {
    /// Generate `SQLite` + `Litestream` deployment configuration files for `kamal`, `fly`, or `vps`
    /// (`fly` also writes `.github/workflows/deploy.yml`)
    Init {
        /// Deployment target platform
        #[arg(long, value_enum)]
        target: DeployTarget,
        /// Application name override (inferred from `<app_dir>/Cargo.toml` if omitted; for `fly`,
        /// underscores in the inferred name become dashes)
        #[arg(long)]
        app: Option<String>,
        /// Overwrite existing deployment files if they already exist
        #[arg(long)]
        force: bool,
    },
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum DeployTarget {
    Kamal,
    Fly,
    Vps,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum IncidentStatusFilter {
    Active,
    Open,
    Reopened,
    Resolved,
    All,
}

impl IncidentStatusFilter {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Open => "open",
            Self::Reopened => "reopened",
            Self::Resolved => "resolved",
            Self::All => "all",
        }
    }
}

#[derive(Subcommand, Debug)]
enum IncidentsAction {
    /// List incidents from `/_slabs/incidents`
    List {
        /// Base URL of the Slabs application
        #[arg(long, env = "SLABS_URL", default_value = "http://127.0.0.1:3000")]
        url: String,
        /// Optional Bearer token for `/_slabs/incidents`
        #[arg(long, env = "SLABS_METRICS_TOKEN")]
        token: Option<String>,
        /// Filter by status (`active`, `open`, `reopened`, `resolved`, or `all`)
        #[arg(long, value_enum, default_value_t = IncidentStatusFilter::Active)]
        status: IncidentStatusFilter,
        /// Maximum number of incidents to return
        #[arg(long, default_value_t = 50)]
        limit: u32,
        /// Output raw JSON for AI agents and scripts
        #[arg(long)]
        json: bool,
    },
    /// Show full detail for a single incident from `/_slabs/incidents/{id}`
    Show {
        /// Incident ID (for example `inc_...`)
        id: String,
        /// Base URL of the Slabs application
        #[arg(long, env = "SLABS_URL", default_value = "http://127.0.0.1:3000")]
        url: String,
        /// Optional Bearer token for `/_slabs/incidents`
        #[arg(long, env = "SLABS_METRICS_TOKEN")]
        token: Option<String>,
        /// Output raw JSON for AI agents and scripts
        #[arg(long)]
        json: bool,
    },
    /// Mark an incident resolved via `POST /_slabs/incidents/{id}/resolve`
    Resolve {
        /// Incident ID (for example `inc_...`)
        id: String,
        /// Optional git commit SHA that fixed the incident
        #[arg(long)]
        sha: Option<String>,
        /// Base URL of the Slabs application
        #[arg(long, env = "SLABS_URL", default_value = "http://127.0.0.1:3000")]
        url: String,
        /// Optional Bearer token for `/_slabs/incidents`
        #[arg(long, env = "SLABS_METRICS_TOKEN")]
        token: Option<String>,
    },
    /// Print per-route latency percentiles, job queue stats, and active incident count from `/_slabs/metrics`
    Perf {
        /// Base URL of the Slabs application
        #[arg(long, env = "SLABS_URL", default_value = "http://127.0.0.1:3000")]
        url: String,
        /// Optional Bearer token for `/_slabs/metrics`
        #[arg(long, env = "SLABS_METRICS_TOKEN")]
        token: Option<String>,
        /// Output raw JSON for AI agents and scripts
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand, Debug)]
enum DocsAction {
    /// Print the directory containing offline Markdown docs for the `slabs-framework` version in `Cargo.lock`
    Path,
    /// List all bundled Markdown documentation topics for the installed `slabs-framework` version
    List,
    /// Print `INDEX.md` (when `topic` is omitted) or the matching bundled Markdown guide to stdout
    Read {
        /// Optional topic name, stem, or relative path (for example `authentication` or `database/sqlite-wal`)
        topic: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
enum DbAction {
    /// Run all SQL migrations in `<app_dir>/migrations` (`sqlite://`)
    Migrate {
        #[arg(long, env = "DATABASE_URL")]
        database_url: String,
        /// Skip automatic regeneration of `<app_dir>/schema.sql` after applying migrations
        #[arg(long)]
        no_dump: bool,
    },
    /// Dump the `SQLite` schema into `<app_dir>/schema.sql` (deterministically from `migrations/` by default)
    DumpSchema {
        /// Optional live `SQLite` database URL (when omitted and `<app_dir>/migrations` has `.sql` files, dumps deterministically from an ephemeral migrated in-memory database)
        #[arg(long)]
        database_url: Option<String>,
    },
    /// Apply an idempotent SQL seed script (defaults to `<app_dir>/seeds.sql`)
    Seed {
        #[arg(long, env = "DATABASE_URL")]
        database_url: String,
        /// Optional path to a SQL seed file (defaults to `<app_dir>/seeds.sql`)
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Generate offline `.sqlx/` metadata for compile-time `sqlx::query!` and `sqlx::query_as!` checks
    Prepare {
        /// Optional database URL (defaults to an ephemeral `SQLite` DB migrated from `<app_dir>/migrations`)
        #[arg(long, env = "DATABASE_URL")]
        database_url: Option<String>,
        /// Cargo package name (inferred from `<app_dir>/Cargo.toml` if omitted)
        #[arg(long, short)]
        package: Option<String>,
    },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    match cli.command {
        Commands::New { kind } => match kind {
            NewKind::App { name, dir, css } => {
                validate_app_name(&name)?;
                let target_dir = dir.unwrap_or_else(|| PathBuf::from(&name));
                scaffold_app_with_css(&name, &target_dir, css)?;
                println!("Created Slabs app `{name}` in {}", target_dir.display());
            }
            NewKind::Slab {
                feature,
                name,
                method,
                path,
                html,
            } => {
                validate_rust_ident(&feature)?;
                validate_rust_ident(&name)?;
                let route_path = path.unwrap_or_else(|| {
                    if html {
                        format!("/{feature}/{name}")
                    } else {
                        format!("/api/{feature}/{name}")
                    }
                });
                validate_route_path(&route_path)?;
                let dir = cli.app_dir.join("slabs").join(&feature);
                fs::create_dir_all(&dir)?;
                let target = dir.join(format!("{name}.rs"));
                if target.exists() {
                    return Err(format!("slab already exists: {}", target.display()).into());
                }

                let template = if html {
                    render_html_slab_template(&feature, &name, method, &route_path)
                } else {
                    render_slab_template(&feature, &name, method, &route_path)
                };
                fs::write(&target, template)?;
                println!("Created slab: {}", target.display());
            }
            NewKind::BugReport { feature, name } => {
                validate_rust_ident(&feature)?;
                validate_rust_ident(&name)?;
                let dir = cli.app_dir.join("slabs").join(&feature);
                fs::create_dir_all(&dir)?;
                let target = dir.join(format!("{name}.rs"));
                if target.exists() {
                    return Err(format!("slab already exists: {}", target.display()).into());
                }

                let template = render_bug_report_template(&feature, &name);
                fs::write(&target, template)?;
                println!("Created bug-report slab: {}", target.display());
            }
            NewKind::Job { name } => {
                validate_rust_ident(&name)?;
                let dir = cli.app_dir.join("jobs");
                fs::create_dir_all(&dir)?;
                let target = dir.join(format!("{name}.rs"));
                if target.exists() {
                    return Err(format!("job already exists: {}", target.display()).into());
                }

                let template = render_job_template(&name);
                fs::write(&target, template)?;
                println!("Created job: {}", target.display());
            }
            NewKind::Migration { name } => {
                let target = scaffold_migration(&cli.app_dir, &name)?;
                println!("Created migration: {}", target.display());
            }
        },
        Commands::Db { action } => match action {
            DbAction::Migrate {
                database_url,
                no_dump,
            } => {
                let migrations_dir = cli.app_dir.join("migrations");
                match DbEngine::detect(&database_url) {
                    DbEngine::Sqlite => {
                        let db = Db::connect(&database_url).await?;
                        db.migrate_dir(&migrations_dir).await?;
                        println!(
                            "SQLite migrations applied from {}",
                            migrations_dir.display()
                        );
                        if !no_dump && !is_deployed_slabs_env() {
                            let schema_sql = dump_schema_from_migrations(&cli.app_dir).await?;
                            let target = cli.app_dir.join("schema.sql");
                            fs::write(&target, schema_sql)?;
                            println!("Updated schema snapshot: {}", target.display());
                        }
                    }
                    DbEngine::Postgres => {
                        return Err(
                            "PostgreSQL adapter is not enabled in this Slabs release; configure a sqlite:// DATABASE_URL"
                                .into(),
                        );
                    }
                }
            }
            DbAction::DumpSchema { database_url } => {
                let schema_sql = if let Some(url) = database_url {
                    dump_schema_from_url(&url).await?
                } else if dir_has_sql_files(&cli.app_dir.join("migrations")) {
                    dump_schema_from_migrations(&cli.app_dir).await?
                } else {
                    let fallback_url = match std::env::var("DATABASE_URL") {
                        Ok(url) if !url.trim().is_empty() => url,
                        _ => {
                            let pkg = infer_package_name(&cli.app_dir)?;
                            format!("sqlite://{pkg}.db?mode=rwc")
                        }
                    };
                    dump_schema_from_url(&fallback_url).await?
                };
                let target = cli.app_dir.join("schema.sql");
                fs::write(&target, schema_sql)?;
                println!("Wrote schema snapshot to {}", target.display());
            }
            DbAction::Seed { database_url, file } => {
                let seed_file = file.unwrap_or_else(|| cli.app_dir.join("seeds.sql"));
                match DbEngine::detect(&database_url) {
                    DbEngine::Sqlite => {
                        let db = Db::connect(&database_url).await?;
                        db.execute_sql_file(&seed_file).await?;
                        println!("Applied SQLite seed script from {}", seed_file.display());
                    }
                    DbEngine::Postgres => {
                        return Err(
                            "PostgreSQL adapter is not enabled in this Slabs release; configure a sqlite:// DATABASE_URL"
                                .into(),
                        );
                    }
                }
            }
            DbAction::Prepare {
                database_url,
                package,
            } => {
                let pkg = match package {
                    Some(p) => {
                        validate_app_name(&p)?;
                        p
                    }
                    None => infer_package_name(&cli.app_dir)?,
                };
                let (url, temp_file) = if let Some(u) = database_url {
                    (u, None)
                } else {
                    let tmp = std::env::temp_dir().join(format!(
                        "slabs_prepare_{pkg}_{}.db",
                        slabs_core::id::new("tmp")
                    ));
                    let u = format!("sqlite://{}", tmp.display());
                    let db = Db::connect(&u).await?;
                    db.migrate_dir(&cli.app_dir.join("migrations")).await?;
                    (u, Some(tmp))
                };

                let status = Command::new("cargo")
                    .args(["sqlx", "prepare", "--", "-p", &pkg, "--all-targets"])
                    .current_dir(&cli.app_dir)
                    .env("DATABASE_URL", &url)
                    .status()
                    .await;

                if let Some(tmp) = temp_file {
                    let _ = fs::remove_file(&tmp);
                    let _ = fs::remove_file(format!("{}-wal", tmp.display()));
                    let _ = fs::remove_file(format!("{}-shm", tmp.display()));
                }

                match status {
                    Ok(s) if s.success() => {
                        println!("Prepared compile-time SQLx metadata (.sqlx/) for `{pkg}`");
                    }
                    _ => {
                        return Err(
                            "cargo sqlx prepare failed. Install sqlx-cli via: `cargo install sqlx-cli --no-default-features --features sqlite`"
                                .into(),
                        );
                    }
                }
            }
        },
        Commands::Fmt { check } => {
            run_fmt(&cli.app_dir, check).await?;
        }
        Commands::Check {
            workspace,
            no_docs,
            changed,
            base,
            slab,
            explain,
            strict_explain,
            verbose,
        } => {
            if slab.is_some() && (changed || base.is_some()) {
                return Err("cannot combine `--slab` with `--changed` or `--base`".into());
            }
            let target = if let Some(spec) = slab {
                CheckTarget::Slab(spec)
            } else if changed || base.is_some() {
                CheckTarget::Changed { base }
            } else {
                CheckTarget::Full
            };
            let explain_mode = if strict_explain {
                ExplainMode::Strict
            } else if explain {
                ExplainMode::Warn
            } else {
                ExplainMode::Off
            };
            let opts = CheckOptions {
                workspace,
                no_docs,
                target,
                explain: explain_mode,
                verbose,
            };
            run_check(&cli.app_dir, &opts).await?;
        }
        Commands::Manifest {
            json,
            write,
            diff,
            fail_on_auth_downgrade,
        } => {
            run_manifest(
                &cli.app_dir,
                json,
                write.as_deref(),
                diff.as_deref(),
                fail_on_auth_downgrade,
            )?;
        }
        Commands::Doctor => {
            run_doctor(&cli.app_dir).await?;
        }
        Commands::Deploy { action } => match action {
            DeployAction::Init { target, app, force } => {
                let app_name = deploy_app_name(&cli.app_dir, target, app)?;
                let created = scaffold_deploy(&cli.app_dir, &app_name, target, force)?;
                for path in created {
                    println!("Created deployment template: {}", path.display());
                }
                if target == DeployTarget::Fly {
                    println!(
                        "Next: run `fly tokens create deploy --app {app_name}` and save the token as the FLY_API_TOKEN repository secret so .github/workflows/deploy.yml can deploy."
                    );
                }
            }
        },
        Commands::List => {
            list_dir(&cli.app_dir)?;
        }
        Commands::Css { watch } => {
            run_tailwind(&cli.app_dir, watch).await?;
        }
        Commands::Dev {
            package,
            bind,
            ephemeral,
            no_seed,
        } => {
            if ephemeral {
                run_dev_ephemeral(&cli.app_dir, package, bind, !no_seed).await?;
            } else {
                run_dev(&cli.app_dir, package, bind).await?;
            }
        }
        Commands::Incidents { action } => match action {
            IncidentsAction::List {
                url,
                token,
                status,
                limit,
                json,
            } => {
                run_incidents_list(&url, token.as_deref(), status, limit, json).await?;
            }
            IncidentsAction::Show {
                id,
                url,
                token,
                json,
            } => {
                run_incidents_show(&url, token.as_deref(), &id, json).await?;
            }
            IncidentsAction::Resolve {
                id,
                sha,
                url,
                token,
            } => {
                run_incidents_resolve(&url, token.as_deref(), &id, sha.as_deref()).await?;
            }
            IncidentsAction::Perf { url, token, json } => {
                run_incidents_perf(&url, token.as_deref(), json).await?;
            }
        },
        Commands::Docs { action } => match action {
            DocsAction::Path => {
                let docs_dir = resolve_bundled_docs_dir(&cli.app_dir)?;
                println!("{}", docs_dir.display());
            }
            DocsAction::List => {
                let docs_dir = resolve_bundled_docs_dir(&cli.app_dir)?;
                for (rel, title) in list_bundled_doc_topics(&docs_dir)? {
                    println!("{rel}\t{title}");
                }
            }
            DocsAction::Read { topic } => {
                let docs_dir = resolve_bundled_docs_dir(&cli.app_dir)?;
                let target = find_bundled_doc_file(&docs_dir, topic.as_deref())?;
                let content = fs::read_to_string(&target)?;
                print!("{content}");
            }
        },
        Commands::Job { action } => match action {
            JobAction::List => {
                let jobs = discover_cli_jobs(&cli.app_dir)?;
                if jobs.is_empty() {
                    println!("No jobs found under {}/jobs/", cli.app_dir.display());
                } else {
                    for job in jobs {
                        let rel = job
                            .file
                            .strip_prefix(&cli.app_dir)
                            .unwrap_or(&job.file)
                            .display()
                            .to_string();
                        if job.scheduled {
                            println!("{}\t{rel}\t[scheduled]", job.name);
                        } else {
                            println!("{}\t{rel}", job.name);
                        }
                    }
                }
            }
            JobAction::Run {
                name,
                payload,
                package,
            } => {
                run_job_cli(&cli.app_dir, &name, &payload, package).await?;
            }
        },
        Commands::Verify { action } => match action {
            VerifyAction::Init { force } => {
                let spec_path = scaffold_bombadil_spec(&cli.app_dir, force)?;
                println!("Created {}", spec_path.display());
                println!("Next: run `slabs verify ui` to explore your app with Bombadil.");
            }
            VerifyAction::Ui {
                spec,
                time_limit,
                url,
                trace,
                package,
                env,
                no_seed,
                headed,
                skip_seo_check,
            } => {
                run_verify_ui(
                    &cli.app_dir,
                    &VerifyUiOptions {
                        spec: spec.as_deref(),
                        time_limit: &time_limit,
                        url: url.as_deref(),
                        trace: trace.as_deref(),
                        package,
                        extra_env: &env,
                        seed: !no_seed,
                        headed,
                        seo_check: !skip_seo_check,
                    },
                )
                .await?;
            }
            VerifyAction::Model { model, package } => {
                run_verify_model(&cli.app_dir, model.as_deref(), package).await?;
            }
        },
        Commands::Skills { action } => match action {
            SkillsAction::Sync { check } => {
                run_skills_sync(&cli.app_dir, check)?;
            }
        },
    }

    Ok(())
}

const RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "abstract", "become", "box", "do", "final", "gen", "macro",
    "override", "priv", "try", "typeof", "unsized", "virtual", "yield", "union",
];

fn validate_rust_ident(value: &str) -> Result<(), String> {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return Err("identifier must not be empty".to_string());
    };
    if !first.is_ascii_lowercase() {
        return Err(format!(
            "invalid Rust identifier `{value}`: must match ^[a-z][a-z0-9_]*$"
        ));
    }
    if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return Err(format!(
            "invalid Rust identifier `{value}`: must match ^[a-z][a-z0-9_]*$"
        ));
    }
    if RUST_KEYWORDS.contains(&value) {
        return Err(format!(
            "invalid Rust identifier `{value}`: reserved Rust keyword"
        ));
    }
    Ok(())
}

fn validate_app_name(value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 64 {
        return Err(format!(
            "invalid app name `{value}`: must be 1 to 64 characters matching ^[a-z][a-z0-9_-]*$"
        ));
    }
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return Err("app name must not be empty".to_string());
    };
    if !first.is_ascii_lowercase()
        || !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(format!(
            "invalid app name `{value}`: must match ^[a-z][a-z0-9_-]*$"
        ));
    }
    Ok(())
}

fn validate_route_path(value: &str) -> Result<(), String> {
    if !value.starts_with('/') {
        return Err(format!("invalid route path `{value}`: must start with `/`"));
    }
    if value.chars().any(|c| {
        c.is_whitespace() || c == '"' || c == '\\' || c == '\r' || c == '\n' || c.is_control()
    }) {
        return Err(format!(
            "invalid route path `{value}`: must not contain whitespace, quotes, backslashes, or control characters"
        ));
    }
    Ok(())
}

fn render_slab_template(feature: &str, name: &str, method: HttpMethod, route_path: &str) -> String {
    let method_lower = method.as_str();
    let axum_method = method.axum_const();

    if method == HttpMethod::Get {
        format!(
            r#"use axum::{{extract::State, http::StatusCode, Json}};
use axum_extra::extract::CookieJar;
use serde::Serialize;
use slabs::prelude::*;

pub fn slab() -> SlabDef {{
    SlabDef::get("{route_path}", handle)
        .name("{feature}.{name}")
        .summary("TODO: describe {feature}.{name}")
}}

#[derive(Debug, Serialize)]
pub struct Output {{
    pub ok: bool,
}}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
) -> SlabResult<(StatusCode, Json<Output>)> {{
    let session = ctx.auth.require_session(&jar).await?;
    // Enforce resource ownership or role checks against `session.user_id` before returning data.
    tracing::debug!(user_id = %session.user_id, "handling {feature}.{name}");
    let _reader = ctx.db.reader();

    Ok((StatusCode::OK, Json(Output {{ ok: true }})))
}}

#[cfg(test)]
mod tests {{
    use axum::http::StatusCode;

    #[tokio::test]
    async fn requires_authentication() {{
        let app = crate::test_app().await;
        let res = app.get("{route_path}").await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    }}
}}
"#
        )
    } else {
        format!(
            r#"use axum::{{extract::State, http::StatusCode, Json}};
use axum_extra::extract::CookieJar;
use serde::{{Deserialize, Serialize}};
use slabs::prelude::*;

pub fn slab() -> SlabDef {{
    SlabDef::{method_lower}("{route_path}", handle)
        .name("{feature}.{name}")
        .summary("TODO: describe {feature}.{name}")
}}

#[derive(Debug, Deserialize)]
pub struct Input {{
    // Define request fields here, owned locally by this slab.
}}

#[derive(Debug, Serialize)]
pub struct Output {{
    pub ok: bool,
}}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    Json(_input): Json<Input>,
) -> SlabResult<(StatusCode, Json<Output>)> {{
    let session = ctx.auth.require_session(&jar).await?;
    // Enforce resource ownership or role checks against `session.user_id` before mutating state.
    tracing::debug!(user_id = %session.user_id, "handling {feature}.{name}");
    let mut tx = ctx.db.begin().await?;

    // Write self-contained parameterized SQL here using `sqlx::query` / `sqlx::query_as`.
    tx.commit().await?;

    Ok((StatusCode::OK, Json(Output {{ ok: true }})))
}}

#[cfg(test)]
mod tests {{
    use axum::{{
        body::Body,
        http::{{header, Method, Request, StatusCode}},
    }};

    #[tokio::test]
    async fn requires_authentication() {{
        let app = crate::test_app().await;
        let req = Request::builder()
            .method(Method::{axum_method})
            .uri("{route_path}")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{{}}"))
            .unwrap();
        let res = app.request(req).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    }}
}}
"#
        )
    }
}

fn render_html_slab_template(
    feature: &str,
    name: &str,
    method: HttpMethod,
    route_path: &str,
) -> String {
    let method_lower = method.as_str();
    let axum_method = method.axum_const();

    if method == HttpMethod::Get {
        format!(
            r#"use axum::{{
    extract::State,
    http::HeaderMap,
    response::{{IntoResponse, Response}},
}};
use axum_extra::extract::CookieJar;
use slabs::prelude::*;

pub fn slab() -> SlabDef {{
    SlabDef::get("{route_path}", handle)
        .name("{feature}.{name}")
        .summary("TODO: describe {feature}.{name}")
}}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    headers: HeaderMap,
) -> SlabResult<Response> {{
    let session = ctx.auth.require_session(&jar).await?;
    // Enforce resource ownership or role checks against `session.user_id` before returning data.
    tracing::debug!(user_id = %session.user_id, "handling {feature}.{name}");
    let _reader = ctx.db.reader();

    let fragment = maud! {{
        section id="{feature}-{name}" class="space-y-4" {{
            h1 class="text-xl sm:text-2xl font-bold tracking-tight" {{ "{name}" }}
            p class="text-muted-foreground" {{ "TODO: render {feature}.{name} content." }}
        }}
    }};

    if htmx::is_htmx(&headers) {{
        return Ok(fragment.into_response());
    }}

    let page = html::Page::new(
        "{name}",
        maud! {{
            main class="mx-auto w-full max-w-3xl px-4 sm:px-6 py-8 sm:py-10 space-y-6" {{
                (fragment)
            }}
        }},
    )
    .theme(ctx.config.default_theme)
    .icon(ctx.assets.url("icon.svg"))
    .apple_touch_icon(ctx.assets.url("icon-512.png"))
    .stylesheets(ctx.assets.stylesheet_urls_slice())
    .scripts(ctx.assets.behavior_urls_slice());

    Ok(page.into_response())
}}

#[cfg(test)]
mod tests {{
    #[tokio::test]
    async fn requires_authentication() {{
        let app = crate::test_app().await;
        app.get("{route_path}").await.assert_unauthorized();
    }}
}}
"#
        )
    } else if method == HttpMethod::Delete {
        format!(
            r#"use axum::{{extract::State, http::StatusCode}};
use axum_extra::extract::CookieJar;
use slabs::prelude::*;

pub fn slab() -> SlabDef {{
    SlabDef::delete("{route_path}", handle)
        .name("{feature}.{name}")
        .summary("TODO: describe {feature}.{name}")
}}

async fn handle(State(ctx): State<AppCtx>, jar: CookieJar) -> SlabResult<(StatusCode, Markup)> {{
    let session = ctx.auth.require_session(&jar).await?;
    // Enforce resource ownership or role checks against `session.user_id` before mutating state.
    tracing::debug!(user_id = %session.user_id, "handling {feature}.{name}");
    let mut tx = ctx.db.begin().await?;

    // Write self-contained parameterized SQL here using `sqlx::query` / `sqlx::query_as`.
    tx.commit().await?;

    Ok((StatusCode::OK, maud! {{}}))
}}

#[cfg(test)]
mod tests {{
    #[tokio::test]
    async fn requires_authentication() {{
        let app = crate::test_app().await;
        app.delete_with_cookie("{route_path}", "")
            .await
            .assert_unauthorized();
    }}
}}
"#
        )
    } else {
        let success_status = if method == HttpMethod::Post {
            "StatusCode::CREATED"
        } else {
            "StatusCode::OK"
        };
        format!(
            r#"use axum::{{extract::State, http::StatusCode, Form}};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use slabs::prelude::*;

pub fn slab() -> SlabDef {{
    SlabDef::{method_lower}("{route_path}", handle)
        .name("{feature}.{name}")
        .summary("TODO: describe {feature}.{name}")
}}

#[derive(Debug, Deserialize)]
pub struct Input {{
    pub title: String,
}}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    Form(input): Form<Input>,
) -> SlabResult<(StatusCode, Markup)> {{
    let session = ctx.auth.require_session(&jar).await?;
    // Enforce resource ownership or role checks against `session.user_id` before mutating state.
    tracing::debug!(user_id = %session.user_id, "handling {feature}.{name}");

    let title = input.title.trim().to_string();
    let mut v = Validate::new();
    v.required("title", &title);
    v.finish()?;

    let mut tx = ctx.db.begin().await?;
    // Write self-contained parameterized SQL here using `sqlx::query` / `sqlx::query_as`.
    tx.commit().await?;

    Ok((
        {success_status},
        maud! {{
            article class="card p-4" {{
                p class="font-medium" {{ (title) }}
            }}
        }},
    ))
}}

#[cfg(test)]
mod tests {{
    use axum::{{
        body::Body,
        http::{{header, Method, Request, StatusCode}},
    }};

    #[tokio::test]
    async fn requires_authentication() {{
        let app = crate::test_app().await;
        let req = Request::builder()
            .method(Method::{axum_method})
            .uri("{route_path}")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from("title=Test"))
            .unwrap();
        let res = app.request(req).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    }}
}}
"#
        )
    }
}

fn render_job_template(name: &str) -> String {
    format!(
        r#"use serde::Deserialize;
use serde_json::Value;
use slabs::prelude::*;

pub fn job() -> JobDef {{
    JobDef::new("{name}", run).summary("TODO: describe {name}")
}}

#[derive(Debug, Deserialize)]
struct Payload {{
    // Define job payload fields here.
}}

async fn run(ctx: AppCtx, raw: Value) -> SlabResult<()> {{
    let payload: Payload = serde_json::from_value(raw)
        .map_err(|e| SlabError::bad_request(format!("invalid job payload: {{e}}")))?;
    tracing::debug!(?payload, "running job {name}");
    let mut tx = ctx.db.begin().await?;

    // Execute idempotent SQL updates inside this transaction.
    tx.commit().await?;
    Ok(())
}}
"#
    )
}

fn render_bug_report_template(feature: &str, name: &str) -> String {
    let route_path = format!("/{feature}/{name}");
    format!(
        r#"use axum::{{
    body::Bytes,
    extract::{{Multipart, State}},
    http::{{header, HeaderMap, StatusCode, Uri}},
    response::{{IntoResponse, Response}},
    Json,
}};
use axum_extra::extract::CookieJar;
use serde::Serialize;
use serde_json::json;
use slabs::prelude::*;

const MIN_DESCRIPTION_CHARS: usize = 3;
const MAX_DESCRIPTION_CHARS: usize = 4_000;
const MAX_TITLE_CHARS: usize = 200;
const MAX_ATTACHMENTS: usize = 3;
const MAX_ATTACHMENT_BYTES: usize = 5 * 1024 * 1024;
const MAX_TOTAL_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;
const RATE_LIMIT_MAX_REPORTS: u32 = 5;
const RATE_LIMIT_WINDOW_SECS: u64 = 900;

pub fn slab() -> SlabDef {{
    SlabDef::post("{route_path}", handle)
        .name("{feature}.{name}")
        .summary("Submit a user bug report with optional attachments")
        .max_body_bytes(11 * 1024 * 1024)
}}

#[derive(Debug, Serialize)]
pub struct Output {{
    pub id: String,
    pub status: String,
    pub attachments: usize,
}}

#[derive(Debug, Serialize)]
struct StoredAttachment {{
    blob_id: String,
    filename: String,
    content_type: String,
    byte_size: i64,
}}

struct PendingAttachment {{
    filename: String,
    content_type: &'static str,
    bytes: Bytes,
}}

/// Render a zero-JS, responsive Basecoat bug-report form posting multipart data to `{route_path}`.
pub fn bug_report_form(source_file: &str) -> Markup {{
    maud! {{
        form
            method="post"
            action="{route_path}"
            enctype="multipart/form-data"
            class="form grid gap-4 w-full max-w-2xl"
        {{
            input type="hidden" name="source_file" value=(source_file);
            div class="grid gap-1.5" {{
                label for="bug-report-title" class="label" {{ "Summary (optional)" }}
                input
                    id="bug-report-title"
                    name="title"
                    type="text"
                    maxlength="200"
                    placeholder="Short summary of what went wrong"
                    class="input w-full";
            }}
            div class="grid gap-1.5" {{
                label for="bug-report-description" class="label" {{ "What happened?" }}
                textarea
                    id="bug-report-description"
                    name="description"
                    required
                    minlength="3"
                    maxlength="4000"
                    rows="5"
                    placeholder="Describe what you expected and what happened instead."
                    class="textarea w-full" {{}}
            }}
            div class="grid gap-1.5" {{
                label for="bug-report-attachments" class="label" {{
                    "Attachments (optional)"
                }}
                input
                    id="bug-report-attachments"
                    name="attachments"
                    type="file"
                    multiple
                    accept="image/png,image/jpeg,image/webp,image/gif,text/plain,.txt,.log"
                    aria-describedby="bug-report-attachments-hint"
                    class="input w-full";
                p id="bug-report-attachments-hint" class="text-xs text-muted-foreground" {{
                    "Up to 3 files (max 5 MiB each, 10 MiB total): PNG, JPEG, WebP, GIF, TXT, or LOG."
                }}
            }}
            button type="submit" class="btn w-full sm:w-auto justify-self-start" {{ "Submit bug report" }}
        }}
    }}
}}

fn resolve_attachment_content_type(
    content_type: Option<&str>,
    filename: &str,
) -> SlabResult<&'static str> {{
    let essence = content_type
        .and_then(|ct| ct.split(';').next())
        .map(|ct| ct.trim().to_ascii_lowercase())
        .filter(|ct| !ct.is_empty() && ct != "application/octet-stream");

    if let Some(ct) = essence {{
        return match ct.as_str() {{
            "image/png" => Ok("image/png"),
            "image/jpeg" | "image/jpg" => Ok("image/jpeg"),
            "image/webp" => Ok("image/webp"),
            "image/gif" => Ok("image/gif"),
            "text/plain" => Ok("text/plain"),
            _ => Err(SlabError::bad_request(
                "unsupported attachment type; allowed: png, jpeg, webp, gif, txt, log",
            )),
        }};
    }}

    let ext = std::path::Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);

    match ext.as_deref() {{
        Some("png") => Ok("image/png"),
        Some("jpg" | "jpeg") => Ok("image/jpeg"),
        Some("webp") => Ok("image/webp"),
        Some("gif") => Ok("image/gif"),
        Some("txt" | "log") => Ok("text/plain"),
        _ => Err(SlabError::bad_request(
            "unsupported attachment type; allowed: png, jpeg, webp, gif, txt, log",
        )),
    }}
}}

fn verify_attachment_magic_bytes(content_type: &str, bytes: &[u8]) -> SlabResult<()> {{
    let matches = match content_type {{
        "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
        "image/gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        "image/webp" => {{
            bytes.len() >= 12 && bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
        }}
        "text/plain" => std::str::from_utf8(bytes).is_ok() && !bytes.contains(&0),
        _ => false,
    }};
    if !matches {{
        return Err(SlabError::bad_request(format!(
            "attachment contents do not match declared type {{content_type}}"
        )));
    }}
    Ok(())
}}

fn sanitize_referer_path(headers: &HeaderMap) -> Option<String> {{
    let raw = headers.get(header::REFERER)?.to_str().ok()?.trim();
    if raw.is_empty() {{
        return None;
    }}
    let path_only = if raw.starts_with("http://") || raw.starts_with("https://") {{
        raw.parse::<Uri>()
            .ok()
            .map_or_else(|| "/".to_string(), |uri| uri.path().to_string())
    }} else {{
        raw.split(['?', '#']).next().unwrap_or("/").to_string()
    }};
    let clean: String = path_only
        .trim()
        .chars()
        .filter(|&c| !c.is_control())
        .take(256)
        .collect();
    if clean.is_empty() {{
        None
    }} else {{
        Some(clean)
    }}
}}

fn sanitize_source_file(raw: Option<&str>) -> String {{
    let Some(value) = raw else {{
        return "browser".to_string();
    }};
    let clean: String = value
        .trim()
        .chars()
        .filter(|&c| !c.is_ascii_control() && c != '\\')
        .take(200)
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() || trimmed.contains("..") {{
        "browser".to_string()
    }} else {{
        trimmed.to_string()
    }}
}}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    headers: HeaderMap,
    ClientIp(ip): ClientIp,
    mut multipart: Multipart,
) -> SlabResult<Response> {{
    let session = ctx.auth.require_session(&jar).await?;
    ctx.rate_limit.check_pair(
        &format!("bug_report:ip:{{ip}}"),
        RATE_LIMIT_MAX_REPORTS,
        &format!("bug_report:user:{{}}", session.user_id),
        RATE_LIMIT_MAX_REPORTS,
        RATE_LIMIT_WINDOW_SECS,
    )?;

    let mut title: Option<String> = None;
    let mut description = String::new();
    let mut source_file: Option<String> = None;
    let mut pending_attachments: Vec<PendingAttachment> = Vec::new();
    let mut total_attachment_bytes: usize = 0;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| SlabError::bad_request(format!("invalid multipart payload: {{e}}")))?
    {{
        let field_name = field.name().unwrap_or("").to_string();
        match field_name.as_str() {{
            "title" => {{
                let val = field
                    .text()
                    .await
                    .map_err(|e| SlabError::bad_request(format!("invalid title field: {{e}}")))?;
                let trimmed = val.trim();
                if !trimmed.is_empty() {{
                    title = Some(trimmed.to_string());
                }}
            }}
            "description" => {{
                let val = field.text().await.map_err(|e| {{
                    SlabError::bad_request(format!("invalid description field: {{e}}"))
                }})?;
                description = val.trim().to_string();
            }}
            "source_file" => {{
                let val = field.text().await.map_err(|e| {{
                    SlabError::bad_request(format!("invalid source_file field: {{e}}"))
                }})?;
                let trimmed = val.trim();
                if !trimmed.is_empty() {{
                    source_file = Some(trimmed.to_string());
                }}
            }}
            "attachments" | "attachment" => {{
                let raw_filename = field.file_name().unwrap_or("").to_string();
                let raw_ct = field.content_type().map(ToOwned::to_owned);
                let bytes = field.bytes().await.map_err(|e| {{
                    SlabError::bad_request(format!("failed to read attachment: {{e}}"))
                }})?;
                if bytes.is_empty() && raw_filename.is_empty() {{
                    continue;
                }}
                if pending_attachments.len() >= MAX_ATTACHMENTS {{
                    return Err(SlabError::bad_request("at most 3 attachments are allowed"));
                }}
                if bytes.len() > MAX_ATTACHMENT_BYTES {{
                    return Err(SlabError::bad_request(
                        "each attachment must be at most 5 MiB",
                    ));
                }}
                total_attachment_bytes = total_attachment_bytes
                    .checked_add(bytes.len())
                    .ok_or_else(|| SlabError::bad_request("attachment size overflow"))?;
                if total_attachment_bytes > MAX_TOTAL_ATTACHMENT_BYTES {{
                    return Err(SlabError::bad_request(
                        "total attachments size must be at most 10 MiB",
                    ));
                }}
                let filename = if raw_filename.is_empty() {{
                    "attachment.bin".to_string()
                }} else {{
                    raw_filename
                }};
                let content_type = resolve_attachment_content_type(raw_ct.as_deref(), &filename)?;
                verify_attachment_magic_bytes(content_type, &bytes)?;
                pending_attachments.push(PendingAttachment {{
                    filename,
                    content_type,
                    bytes,
                }});
            }}
            _ => {{}}
        }}
    }}

    let mut v = Validate::new();
    v.required("description", &description)
        .min_len("description", &description, MIN_DESCRIPTION_CHARS)
        .max_len("description", &description, MAX_DESCRIPTION_CHARS);
    if let Some(ref t) = title {{
        v.max_len("title", t, MAX_TITLE_CHARS);
    }}
    v.finish()?;

    let mut stored_attachments = Vec::with_capacity(pending_attachments.len());
    for att in pending_attachments {{
        let meta = ctx
            .storage
            .put_scoped(
                "bug_report",
                &att.filename,
                Some(att.content_type),
                &att.bytes,
            )
            .await?;
        stored_attachments.push(StoredAttachment {{
            blob_id: meta.id,
            filename: meta.filename,
            content_type: meta.content_type,
            byte_size: meta.byte_size,
        }});
    }}

    let referer_path = sanitize_referer_path(&headers);
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|h| h.to_str().ok())
        .map(|s| {{
            s.trim()
                .chars()
                .filter(|&c| !c.is_control())
                .take(256)
                .collect::<String>()
        }})
        .filter(|s| !s.is_empty());

    let resolved_source_file = sanitize_source_file(source_file.as_deref());
    let summary = title
        .clone()
        .unwrap_or_else(|| description.chars().take(120).collect());

    let (record, _) = ctx
        .incidents
        .record(IncidentInput {{
            kind: "user_bug_report".to_string(),
            source_file: resolved_source_file,
            route_pattern: referer_path.clone(),
            status_code: None,
            error_message: summary,
            detail: Some(description),
            context_json: json!({{
                "title": title,
                "reporter_user_id": session.user_id,
                "reporter_role": session.role,
                "referer_path": referer_path,
                "user_agent": user_agent,
                "git_sha": ctx.config.git_sha,
                "app_env": ctx.config.env.as_str(),
                "attachments": stored_attachments,
            }}),
            git_sha: ctx.config.git_sha.clone(),
            custom_fingerprint: None,
        }})
        .await?;

    tracing::info!(
        incident_id = %record.id,
        user_id = %session.user_id,
        attachments = stored_attachments.len(),
        "recorded user bug report"
    );

    if htmx::wants_json(&headers) {{
        return Ok((
            StatusCode::CREATED,
            Json(Output {{
                id: record.id,
                status: record.status,
                attachments: stored_attachments.len(),
            }}),
        )
            .into_response());
    }}

    let return_href = referer_path.as_deref().unwrap_or("/");
    let confirmation = maud! {{
        section class="mx-auto w-full max-w-xl px-4 sm:px-6 py-10 sm:py-12 space-y-4" {{
            h1 class="text-xl sm:text-2xl font-semibold tracking-tight" {{ "Bug report submitted" }}
            p class="text-muted-foreground" {{
                "Reference ID: " code {{ (record.id) }}
            }}
            a href=(return_href) class="btn-outline" {{ "Back" }}
        }}
    }};

    if htmx::is_htmx(&headers) {{
        return Ok((StatusCode::CREATED, confirmation).into_response());
    }}

    Ok((
        StatusCode::CREATED,
        html::Page::new("Bug report submitted", confirmation)
            .theme(ctx.config.default_theme)
            .icon(ctx.assets.url("icon.svg"))
            .apple_touch_icon(ctx.assets.url("icon-512.png"))
            .stylesheets(&ctx.assets.stylesheet_urls())
            .scripts(&ctx.assets.behavior_urls())
            .render(),
    )
        .into_response())
}}

#[cfg(test)]
mod tests {{
    use super::{{verify_attachment_magic_bytes, MAX_ATTACHMENT_BYTES}};
    use axum::{{
        body::Body,
        http::{{header, Method, Request, StatusCode}},
    }};
    use slabs::prelude::SESSION_COOKIE_NAME;

    fn build_multipart_request(
        cookie_value: &str,
        description: &str,
        attachments: &[(&str, &str, &[u8])],
    ) -> Request<Body> {{
        let boundary = "SLABSBUGBOUNDARY";
        let mut body = Vec::new();
        body.extend_from_slice(
            format!(
                "--{{boundary}}\r\nContent-Disposition: form-data; name=\"description\"\r\n\r\n{{description}}\r\n"
            )
            .as_bytes(),
        );
        for (filename, content_type, data) in attachments {{
            body.extend_from_slice(
                format!(
                    "--{{boundary}}\r\nContent-Disposition: form-data; name=\"attachments\"; filename=\"{{filename}}\"\r\nContent-Type: {{content_type}}\r\n\r\n"
                )
                .as_bytes(),
            );
            body.extend_from_slice(data);
            body.extend_from_slice(b"\r\n");
        }}
        body.extend_from_slice(format!("--{{boundary}}--\r\n").as_bytes());

        Request::builder()
            .method(Method::POST)
            .uri("{route_path}")
            .header(
                header::COOKIE,
                format!("{{SESSION_COOKIE_NAME}}={{cookie_value}}"),
            )
            .header(header::ACCEPT, "application/json")
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={{boundary}}"),
            )
            .body(Body::from(body))
            .unwrap()
    }}

    #[test]
    fn verifies_attachment_magic_bytes() {{
        assert!(verify_attachment_magic_bytes("image/png", b"\x89PNG\r\n\x1a\npayload").is_ok());
        assert!(verify_attachment_magic_bytes("image/png", b"not-a-png").is_err());

        assert!(verify_attachment_magic_bytes("image/jpeg", &[0xFF, 0xD8, 0xFF, 0xE0]).is_ok());
        assert!(verify_attachment_magic_bytes("image/jpeg", b"JFIF").is_err());

        assert!(verify_attachment_magic_bytes("image/gif", b"GIF87a...").is_ok());
        assert!(verify_attachment_magic_bytes("image/gif", b"GIF89a...").is_ok());
        assert!(verify_attachment_magic_bytes("image/gif", b"GIF99a...").is_err());

        assert!(
            verify_attachment_magic_bytes("image/webp", b"RIFF\x00\x00\x00\x00WEBPdata").is_ok()
        );
        assert!(verify_attachment_magic_bytes("image/webp", b"RIFFshort").is_err());
        assert!(
            verify_attachment_magic_bytes("image/webp", b"RIFF\x00\x00\x00\x00AVI data").is_err()
        );

        assert!(verify_attachment_magic_bytes("text/plain", b"error log line\n").is_ok());
        assert!(verify_attachment_magic_bytes("text/plain", b"nul\x00byte").is_err());
        assert!(verify_attachment_magic_bytes("text/plain", &[0xFF, 0xFE]).is_err());
    }}

    #[tokio::test]
    async fn requires_authentication() {{
        let app = crate::test_app().await;
        let req = Request::builder()
            .method(Method::POST)
            .uri("{route_path}")
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=BOUND")
            .body(Body::from("--BOUND--\r\n"))
            .unwrap();
        let res = app.request(req).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    }}

    #[tokio::test]
    async fn records_bug_report_with_attachment() {{
        let app = crate::test_app().await;
        let (_session, cookie) = app
            .ctx
            .auth
            .create_session("usr_reporter", "member", 1)
            .await
            .unwrap();

        let boundary = "SLABSBUGBOUNDARY";
        let mut body = Vec::new();
        body.extend_from_slice(
            format!(
                "--{{boundary}}\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nBroken button\r\n\
                 --{{boundary}}\r\nContent-Disposition: form-data; name=\"description\"\r\n\r\nClicking save does nothing on mobile.\r\n\
                 --{{boundary}}\r\nContent-Disposition: form-data; name=\"source_file\"\r\n\r\nslabs/pages/show_home.rs\r\n\
                 --{{boundary}}\r\nContent-Disposition: form-data; name=\"attachments\"; filename=\"shot.png\"\r\nContent-Type: image/png\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(b"\x89PNG\r\n\x1a\nfake-png-bytes");
        body.extend_from_slice(format!("\r\n--{{boundary}}--\r\n").as_bytes());

        let req = Request::builder()
            .method(Method::POST)
            .uri("{route_path}")
            .header(
                header::COOKIE,
                format!("{{SESSION_COOKIE_NAME}}={{}}", cookie.value()),
            )
            .header(header::ACCEPT, "application/json")
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={{boundary}}"),
            )
            .header(
                header::REFERER,
                "https://app.example.com/settings/profile?token=secret",
            )
            .header(header::USER_AGENT, "SlabsTest/1.0")
            .body(Body::from(body))
            .unwrap();

        let res = app.request(req).await;
        assert_eq!(res.status, StatusCode::CREATED);

        let payload: serde_json::Value = serde_json::from_slice(&res.bytes).unwrap();
        let incident_id = payload["id"].as_str().unwrap();
        assert_eq!(payload["attachments"], 1);

        let inc = app.ctx.incidents.get(incident_id).await.unwrap().unwrap();
        assert_eq!(inc.kind, "user_bug_report");
        assert_eq!(inc.source_file, "slabs/pages/show_home.rs");
        assert_eq!(inc.route_pattern.as_deref(), Some("/settings/profile"));

        let ctx_val: serde_json::Value = serde_json::from_str(&inc.context_json).unwrap();
        assert_eq!(ctx_val["reporter_user_id"], "usr_reporter");
        assert_eq!(ctx_val["referer_path"], "/settings/profile");
        let blob_id = ctx_val["attachments"][0]["blob_id"].as_str().unwrap();

        assert!(app
            .ctx
            .storage
            .get_scoped(blob_id, Some("bug_report"))
            .await
            .unwrap()
            .is_some());
        assert!(app
            .ctx
            .storage
            .get_scoped(blob_id, None)
            .await
            .unwrap()
            .is_none());
    }}

    #[tokio::test]
    async fn rejects_spoofed_magic_bytes_and_video_attachments() {{
        let app = crate::test_app().await;
        let (_session, cookie) = app
            .ctx
            .auth
            .create_session("usr_validator", "member", 1)
            .await
            .unwrap();

        let spoofed = build_multipart_request(
            cookie.value(),
            "Spoofed image upload",
            &[("fake.png", "image/png", b"<html>not a png</html>")],
        );
        let res = app.request(spoofed).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST);

        let mp4 = build_multipart_request(
            cookie.value(),
            "Video upload rejected",
            &[("clip.mp4", "video/mp4", b"\x00\x00\x00\x18ftypmp42")],
        );
        let res = app.request(mp4).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST);

        let webm = build_multipart_request(
            cookie.value(),
            "WebM upload rejected",
            &[("clip.webm", "video/webm", b"\x1a\x45\xdf\xa3webm")],
        );
        let res = app.request(webm).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST);
    }}

    #[tokio::test]
    async fn enforces_attachment_size_caps() {{
        let app = crate::test_app().await;
        let (_session, cookie) = app
            .ctx
            .auth
            .create_session("usr_sizes", "member", 1)
            .await
            .unwrap();

        let mut oversized = vec![b'a'; MAX_ATTACHMENT_BYTES + 1];
        oversized[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        let req = build_multipart_request(
            cookie.value(),
            "Single file exceeds 5 MiB",
            &[("huge.png", "image/png", &oversized)],
        );
        let res = app.request(req).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST);

        let mut part_a = vec![b'a'; 4 * 1024 * 1024];
        part_a[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut part_b = vec![b'b'; 4 * 1024 * 1024];
        part_b[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut part_c = vec![b'c'; 2_500_000];
        part_c[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        let req = build_multipart_request(
            cookie.value(),
            "Combined files exceed 10 MiB",
            &[
                ("a.png", "image/png", &part_a),
                ("b.png", "image/png", &part_b),
                ("c.png", "image/png", &part_c),
            ],
        );
        let res = app.request(req).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST);
    }}

    #[tokio::test]
    async fn enforces_rate_limit() {{
        let app = crate::test_app().await;
        let (_session, cookie) = app
            .ctx
            .auth
            .create_session("usr_limited", "member", 1)
            .await
            .unwrap();

        for idx in 0..5 {{
            let req =
                build_multipart_request(cookie.value(), &format!("Rate limit check #{{idx}}"), &[]);
            let res = app.request(req).await;
            assert_eq!(res.status, StatusCode::CREATED);
        }}

        let blocked = build_multipart_request(cookie.value(), "Sixth report hits limit", &[]);
        let res = app.request(blocked).await;
        assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS);
    }}
}}
"#
    )
}

fn format_utc_timestamp_secs(epoch_secs: u64) -> String {
    let days = epoch_secs / 86_400;
    let secs_of_day = epoch_secs % 86_400;
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil_from_days algorithm (proleptic Gregorian UTC for Unix epoch >= 0).
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + u64::from(month <= 2);

    format!("{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}")
}

fn slugify_migration_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' '))
    {
        return Err(format!(
            "invalid migration name `{raw}`: use ASCII letters, digits, underscores, hyphens, or spaces"
        ));
    }

    let mut slug = String::new();
    let mut prev_underscore = true;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore {
            slug.push('_');
            prev_underscore = true;
        }
    }
    while slug.ends_with('_') {
        slug.pop();
    }

    if slug.is_empty() {
        return Err(format!(
            "invalid migration name `{raw}`: must contain at least one letter or digit"
        ));
    }
    Ok(slug)
}

fn next_unique_migration_timestamp(
    migrations_dir: &Path,
    now_secs: u64,
) -> Result<String, std::io::Error> {
    let mut existing_prefixes = BTreeSet::new();
    if migrations_dir.is_dir() {
        for entry in fs::read_dir(migrations_dir)? {
            let entry = entry?;
            if let Some(file_name) = entry.file_name().to_str() {
                if file_name.len() >= 14
                    && file_name.as_bytes()[..14].iter().all(u8::is_ascii_digit)
                {
                    existing_prefixes.insert(file_name[..14].to_string());
                }
            }
        }
    }

    let mut secs = now_secs;
    loop {
        let ts = format_utc_timestamp_secs(secs);
        if !existing_prefixes.contains(&ts) {
            return Ok(ts);
        }
        secs = secs.saturating_add(1);
    }
}

fn scaffold_migration(app_dir: &Path, name: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let slug = slugify_migration_name(name)?;
    let migrations_dir = app_dir.join("migrations");
    fs::create_dir_all(&migrations_dir)?;

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let timestamp = next_unique_migration_timestamp(&migrations_dir, now_secs)?;
    let target = migrations_dir.join(format!("{timestamp}_{slug}.sql"));
    let template = format!(
        "-- Migration: {slug}\n-- Design for expand-and-contract rollbacks; after applying run `slabs db dump-schema`.\n\n"
    );
    fs::write(&target, template)?;
    Ok(target)
}

const APP_CLIPPY_TOML: &str = r#"# Slabs mechanical agent guardrails
# Exempt co-located #[cfg(test)] modules from panic/print restrictions while keeping
# runtime slab and job code panic-free and non-blocking.
allow-unwrap-in-tests = true
allow-expect-in-tests = true
allow-panic-in-tests = true
allow-indexing-slicing-in-tests = true
allow-dbg-in-tests = true
allow-print-in-tests = true

disallowed-types = [
    { path = "sqlx::sqlite::SqlitePoolOptions", reason = "Do not open ad-hoc SQLite pools in app code; they bypass WAL split pools and graceful SIGTERM checkpoints. Use `ctx.db.reader()`, `ctx.db.writer()`, or `ctx.db.begin().await?`. Run: slabs docs read sqlite-wal" },
]

disallowed-methods = [
    { path = "std::thread::sleep", reason = "Do not block a Tokio worker thread inside handlers or jobs. Use `tokio::time::sleep` or enqueue a delayed background job via `ctx.jobs.enqueue_with_options_in_tx`. Run: slabs docs read transactions-and-jobs" },
    { path = "std::fs::read", reason = "Do not perform blocking filesystem I/O in endpoints or jobs. Use `tokio::fs::read` or streaming blob storage via `ctx.storage.get_stream`. Run: slabs docs read transactions-and-jobs" },
    { path = "std::fs::read_to_string", reason = "Do not perform blocking filesystem I/O in endpoints or jobs. Use `tokio::fs::read_to_string` or `ctx.storage`. Run: slabs docs read transactions-and-jobs" },
    { path = "std::fs::write", reason = "Do not perform blocking filesystem I/O in endpoints or jobs. Use `ctx.storage.put_stream` / `put_scoped_stream` for user files or `tokio::fs::write`. Run: slabs docs read transactions-and-jobs" },
    { path = "std::fs::create_dir_all", reason = "Do not perform blocking filesystem I/O in endpoints or jobs. Use `tokio::fs::create_dir_all` or `ctx.storage`. Run: slabs docs read transactions-and-jobs" },
    { path = "std::fs::remove_file", reason = "Do not perform blocking filesystem I/O in endpoints or jobs. Use `ctx.storage.delete` or `tokio::fs::remove_file`. Run: slabs docs read transactions-and-jobs" },
    { path = "std::fs::File::open", reason = "Do not perform blocking filesystem I/O in endpoints or jobs. Use `tokio::fs::File::open` or `ctx.storage.get_stream`. Run: slabs docs read transactions-and-jobs" },
    { path = "std::fs::File::create", reason = "Do not perform blocking filesystem I/O in endpoints or jobs. Use `tokio::fs::File::create` or `ctx.storage.put_stream`. Run: slabs docs read transactions-and-jobs" },
    { path = "std::fs::OpenOptions::open", reason = "Do not perform blocking filesystem I/O in endpoints or jobs. Use `tokio::fs::OpenOptions::open` or `ctx.storage`. Run: slabs docs read transactions-and-jobs" },
    { path = "tokio::task::spawn", reason = "Do not spawn detached background tasks in route handlers; they drop on shutdown and bypass transactional outbox guarantees. Enqueue a durable job via `ctx.jobs.enqueue_in_tx(&mut tx, ...)` or drive WebSockets with `ctx.realtime.ws_stream(ws, topic)`. Run: slabs docs read transactions-and-jobs" },
    { path = "sqlx::Pool::connect", reason = "Do not open raw SQLx pools in app code; they bypass Slabs WAL split pools and shutdown checkpoints. Use `ctx.db.reader()`, `ctx.db.writer()`, or `ctx.db.begin().await?`. Run: slabs docs read sqlite-wal" },
    { path = "sqlx::Pool::connect_with", reason = "Do not open raw SQLx pools in app code; they bypass Slabs WAL split pools and shutdown checkpoints. Use `ctx.db.reader()`, `ctx.db.writer()`, or `ctx.db.begin().await?`. Run: slabs docs read sqlite-wal" },
    { path = "sqlx::Pool::begin", reason = "Do not call `.begin()` directly on a raw SQLx pool; SQLite defaults to `BEGIN DEFERRED`, which deadlocks on write upgrades (`SQLITE_BUSY_SNAPSHOT`). Use `ctx.db.begin().await?` for `BEGIN IMMEDIATE`. Run: slabs docs read sqlite-wal" },
    { path = "slabs_db::Db::pool", reason = "Avoid ambiguous `ctx.db.pool()`. Use `ctx.db.reader()` for concurrent SELECTs, `ctx.db.writer()` for single-statement writes, or `ctx.db.begin().await?` for multi-step `BEGIN IMMEDIATE` transactions. Run: slabs docs read sqlite-wal" },
    { path = "core::result::Result::unwrap_or_default", reason = "Do not silently swallow errors with `.unwrap_or_default()`. Propagate failures with `?` returning `SlabResult` or handle the `Err` explicitly. Run: slabs docs read principles" },
]
"#;

// Actions in the CI workflow that `slabs new app` writes, each pinned to a full
// commit hash so its owner cannot change what runs in a new app's CI. Refresh
// them to the newest tag before every release, as RELEASING.md describes. An
// action that this repository's own workflows also use stays on their major.
// rust-toolchain has no release tags, so its pin is the head of its stable
// branch.
const CI_USES_CHECKOUT: &str = "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1";
const CI_USES_RUST_TOOLCHAIN: &str =
    "dtolnay/rust-toolchain@39008827e6b4319a349e9a42dfc90579dd25f1ca # stable";
const CI_USES_INSTALL_ACTION: &str =
    "taiki-e/install-action@ba5e746c23a7afe3397118297613968c6e2d46e6 # v2.90.16";
const CI_USES_UPLOAD_ARTIFACT: &str =
    "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2";
// The Fly.io deploy workflow that `slabs deploy init --target fly` writes uses
// CI_USES_CHECKOUT and these, pinned and refreshed the same way.
const CI_USES_SETUP_FLYCTL: &str =
    "superfly/flyctl-actions/setup-flyctl@ed8efb33836e8b2096c7fd3ba1c8afe303ebbff1 # 1.6";
const CI_USES_SETUP_BUILDX: &str =
    "docker/setup-buildx-action@f87e5991a6d7451dcb8d9637bfbc97413f497069 # v4.4.1";
const CI_USES_BUILD_PUSH: &str =
    "docker/build-push-action@c3c9e263c25d99ce0380d002d59b67737d91b0dc # v7.4.0";

// Binaries that the generated Dockerfile and CI workflow download, and that
// `slabs verify ui` tells people to install. Each download is checked against
// its SHA-256 before it runs, so a replaced release asset fails the build
// instead of running. Change a version and its hashes together, as
// RELEASING.md describes. Tailwind CSS publishes sha256sums.txt with each
// release. Litestream v0.3.13 publishes no checksums; its hashes match the ones
// unrelated projects have recorded for the same archives since January 2025.
const TAILWIND_VERSION: &str = "v4.1.4";
const TAILWIND_SHA256_LINUX_X64: &str =
    "0fa8bbb8beca7242f6455bf01bbe35d3083878f6308ec4a4cec30aed16bca46d";
const TAILWIND_SHA256_LINUX_ARM64: &str =
    "a14537ef51a99c1a55c3764b73b81681d84ff75197ad766f9a6628d610cf274f";
const LITESTREAM_VERSION: &str = "v0.3.13";
const LITESTREAM_SHA256_LINUX_AMD64: &str =
    "eb75a3de5cab03875cdae9f5f539e6aedadd66607003d9b1e7a9077948818ba0";
const LITESTREAM_SHA256_LINUX_ARM64: &str =
    "9585f5a508516bd66af2b2376bab4de256a5ef8e2b73ec760559e679628f2d59";
const BOMBADIL_VERSION: &str = "v0.8.1";
const BOMBADIL_SHA256_X86_64_LINUX: &str =
    "5a776ff47bf7408dda3878abd13b8e7757bdf05ec3a7249fcb95b9764181023f";
const BOMBADIL_SHA256_AARCH64_DARWIN: &str =
    "9ecba2e924612e403701975580e1f61b4cae1e2c1521aaa3a4d65c2ffda78d89";

// Builder image for the Dockerfile that `slabs new app` writes. A floating tag
// such as `latest-rust-1-slim-bookworm` moves with every Rust or cargo-chef
// release, which changes the toolchain and empties every cached layer without
// any change to the app. Refresh it before every release, as RELEASING.md
// describes, keeping the Rust version at or above the workspace `rust-version`.
const CARGO_CHEF_IMAGE: &str = "lukemathwalker/cargo-chef:0.1.78-rust-1.100.1-slim-bookworm";

const APP_DEPENDABOT_YML: &str = r#"version: 2
updates:
  # Every workflow action is pinned to a commit hash. This opens a pull
  # request with the new hash and changelog when an action releases.
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    # Wait a week after a release before proposing it, so a compromised
    # release has time to be noticed and pulled.
    cooldown:
      default-days: 7
    groups:
      github-actions:
        patterns: ["*"]
        update-types: [minor, patch]
"#;

#[cfg(test)]
fn scaffold_app(name: &str, dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    scaffold_app_with_css(name, dir, CssMode::Tailwind)
}

fn scaffold_app_with_css(
    name: &str,
    dir: &Path,
    css_mode: CssMode,
) -> Result<(), Box<dyn std::error::Error>> {
    validate_app_name(name)?;
    if dir.exists() && fs::read_dir(dir)?.next().is_some() {
        return Err(format!("target directory is not empty: {}", dir.display()).into());
    }

    fs::create_dir_all(dir.join("src"))?;
    fs::create_dir_all(dir.join("slabs/pages"))?;
    fs::create_dir_all(dir.join("slabs/pwa"))?;
    fs::create_dir_all(dir.join("jobs"))?;
    fs::create_dir_all(dir.join("migrations"))?;
    fs::create_dir_all(dir.join("assets/styles"))?;
    fs::create_dir_all(dir.join(".github/workflows"))?;
    fs::create_dir_all(dir.join(".agents/skills/add-slab"))?;
    fs::create_dir_all(dir.join(".agents/skills/add-migration"))?;
    fs::create_dir_all(dir.join(".agents/skills/review-slab"))?;
    fs::create_dir_all(dir.join(".agents/skills/deploy-app"))?;
    fs::create_dir_all(dir.join(".agents/skills/fix-incident"))?;
    fs::create_dir_all(dir.join(".agents/skills/verify-ui"))?;
    fs::create_dir_all(dir.join(".agents/skills/verify-model"))?;
    fs::create_dir_all(dir.join(".claude"))?;
    fs::create_dir_all(dir.join("tests/bombadil"))?;

    let dep_ver = env!("CARGO_PKG_VERSION");
    let cargo_toml = format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2021"

[profile.dev]
debug = "line-tables-only"

[profile.dev.package."*"]
debug = false

[profile.release]
lto = "thin"
codegen-units = 1
strip = "symbols"

[dependencies]
axum = {{ version = "0.8", features = ["ws", "multipart"] }}
axum-extra = {{ version = "0.10", features = ["cookie"] }}
maud = {{ version = "0.27", features = ["axum"] }}
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1.0.157"
slabs-framework = "{dep_ver}"
sqlx = {{ version = "0.9", default-features = false, features = ["runtime-tokio", "tls-rustls", "sqlite", "migrate", "time", "json", "macros"] }}
tokio = {{ version = "1", features = ["full"] }}
tracing = "0.1"

[build-dependencies]
slabs-build = "{dep_ver}"

[lints.rust]
unsafe_code = "forbid"

[lints.clippy]
# Crash & panic paths (co-located #[cfg(test)] modules are exempted via clippy.toml)
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
unimplemented = "deny"
indexing_slicing = "deny"

# Debug leftovers & silent lint escape hatches
dbg_macro = "deny"
print_stdout = "deny"
print_stderr = "deny"
allow_attributes_without_reason = "deny"

# Silent error-swallowing patterns
let_underscore_must_use = "deny"
unused_result_ok = "deny"

# Async runtime safety & clippy.toml disallowed-* enforcement
await_holding_lock = "deny"
await_holding_refcell_ref = "deny"
disallowed_methods = "deny"
disallowed_types = "deny"
"#
    );

    let clippy_toml = APP_CLIPPY_TOML;

    let build_rs = "fn main() {\n    slabs_build::discover();\n}\n";

    let test_boot_line =
        format!("    slabs::test::TestApp::boot(\"{name}\", &MIGRATOR, collect_slabs(), collect_jobs()).await");
    let test_boot_expr = if test_boot_line.len() <= 100 {
        test_boot_line
    } else {
        format!(
            "    slabs::test::TestApp::boot(\n        \"{name}\",\n        &MIGRATOR,\n        collect_slabs(),\n        collect_jobs(),\n    )\n    .await"
        )
    };
    let lib_rs = format!(
        r#"use slabs::SlabsApp;
use sqlx::migrate::Migrator;

slabs::discover_slabs!();

pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

pub async fn boot(config: slabs::AppConfig) -> slabs::SlabResult<SlabsApp> {{
    let app = SlabsApp::boot(config, &MIGRATOR, collect_slabs(), collect_jobs()).await?;
    Ok(app.with_schedules(collect_schedules()))
}}

#[cfg(test)]
pub async fn test_app() -> slabs::test::TestApp {{
{test_boot_expr}
}}
"#
    );

    let pkg_ident = name.replace('-', "_");
    let main_rs = format!(
        r#"#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {{
    slabs::init_tracing();
    let config = slabs::AppConfig::from_env("{name}");
    let app = {pkg_ident}::boot(config).await?;
    app.serve().await?;
    Ok(())
}}
"#
    );

    let show_home_rs = match css_mode {
        CssMode::Tailwind => format!(
            r#"use axum::extract::State;
use slabs::prelude::*;

pub fn slab() -> SlabDef {{
    SlabDef::get("/", handle)
        .name("pages.show_home")
        .summary("Render the {name} home page")
        .public()
}}

async fn handle(State(ctx): State<AppCtx>) -> Markup {{
    html::Page::new(
        "{name}",
        maud! {{
            main class="mx-auto w-full max-w-2xl px-4 sm:px-6 py-10 sm:py-16 space-y-4" {{
                h1 class="text-2xl sm:text-3xl font-bold tracking-tight" {{ "{name}" }}
                p class="text-muted-foreground" {{
                    "Built with Slabs Transaction Scripts, raw SQL, Tailwind v4, Basecoat, HTMX, and Alpine."
                }}
            }}
        }},
    )
    .theme(ctx.config.default_theme)
    .icon(ctx.assets.url("icon.svg"))
    .apple_touch_icon(ctx.assets.url("icon-512.png"))
    .stylesheets(&ctx.assets.stylesheet_urls())
    .scripts(&ctx.assets.behavior_urls())
    .render()
}}

#[cfg(test)]
mod tests {{
    use axum::http::StatusCode;

    #[tokio::test]
    async fn home_page_renders() {{
        let app = crate::test_app().await;
        let res = app.get("/").await;
        assert_eq!(res.status, StatusCode::OK);
        assert!(res.text().contains("{name}"));
    }}
}}
"#
        ),
        CssMode::Plain => format!(
            r#"use axum::extract::State;
use slabs::prelude::*;

pub fn slab() -> SlabDef {{
    SlabDef::get("/", handle)
        .name("pages.show_home")
        .summary("Render the {name} home page")
        .public()
}}

async fn handle(State(ctx): State<AppCtx>) -> Markup {{
    html::Page::bare(
        "{name}",
        maud! {{
            main class="shell" {{
                h1 {{ "{name}" }}
                p class="lead" {{
                    "Built with Slabs Transaction Scripts, raw SQL, and plain native CSS — zero Tailwind or unused vendor assets."
                }}
            }}
        }},
    )
    .theme(ctx.config.default_theme)
    .icon(ctx.assets.url("icon.svg"))
    .apple_touch_icon(ctx.assets.url("icon-512.png"))
    .with_htmx(true)
    .with_manifest(true)
    .stylesheets(&ctx.assets.stylesheet_urls())
    .scripts(&ctx.assets.behavior_urls())
    .render()
}}

#[cfg(test)]
mod tests {{
    use axum::http::StatusCode;

    #[tokio::test]
    async fn home_page_renders() {{
        let app = crate::test_app().await;
        let res = app.get("/").await;
        assert_eq!(res.status, StatusCode::OK);
        let body = res.text();
        assert!(body.contains("{name}"));
        assert!(!body.contains("basecoat.min.css"));
    }}
}}
"#
        ),
    };

    let pwa_manifest_rs = format!(
        r##"use axum::{{
    extract::State,
    http::{{header, HeaderValue, StatusCode}},
    response::IntoResponse,
}};
use serde_json::json;
use slabs::prelude::*;

pub fn slab() -> SlabDef {{
    SlabDef::get("/manifest.webmanifest", handle)
        .name("pwa.manifest")
        .summary("Serve the Progressive Web App manifest")
        .public()
}}

async fn handle(State(ctx): State<AppCtx>) -> impl IntoResponse {{
    let icon_url = ctx.assets.url("icon.svg");
    let png_icon_url = ctx.assets.url("icon-512.png");
    let body = json!({{
        "id": "/",
        "name": "{name}",
        "short_name": "{name}",
        // Replace with one sentence about what the app does. Install prompts show it.
        "description": "{name}, built with Slabs.",
        "start_url": "/",
        "scope": "/",
        "display": "standalone",
        "background_color": "#1a1b26",
        "theme_color": "#D34516",
        "icons": [
            {{
                "src": icon_url,
                "sizes": "any",
                "type": "image/svg+xml",
                "purpose": "any maskable"
            }},
            {{
                "src": png_icon_url,
                "sizes": "512x512",
                "type": "image/png",
                "purpose": "any"
            }}
        ]
    }})
    .to_string();

    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/manifest+json; charset=utf-8"),
        )],
        body,
    )
}}

#[cfg(test)]
mod tests {{
    use axum::http::StatusCode;

    #[tokio::test]
    async fn serves_pwa_manifest() {{
        let app = crate::test_app().await;
        let res = app.get("/manifest.webmanifest").await;
        assert_eq!(res.status, StatusCode::OK);
        let manifest: serde_json::Value = serde_json::from_str(&res.text()).unwrap();
        assert_eq!(manifest["id"], "/");
        assert_eq!(manifest["scope"], "/");
        assert_eq!(manifest["display"], "standalone");
        assert!(manifest["description"]
            .as_str()
            .is_some_and(|d| !d.is_empty()));
        let icons = manifest["icons"].as_array().unwrap();
        assert!(icons
            .iter()
            .any(|icon| icon["type"] == "image/png" && icon["sizes"] == "512x512"));
    }}
}}
"##
    );

    let pwa_service_worker_rs = format!(
        r##"use axum::{{
    http::{{header, HeaderName, HeaderValue, StatusCode}},
    response::IntoResponse,
}};
use slabs::prelude::*;

pub fn slab() -> SlabDef {{
    SlabDef::get("/sw.js", handle)
        .name("pwa.service_worker")
        .summary("Serve the Progressive Web App service worker")
        .public()
}}

const SW_JS: &str = r#"const CACHE_NAME = "{name}-v1";

self.addEventListener("install", () => {{
  self.skipWaiting();
}});

self.addEventListener("activate", (event) => {{
  event.waitUntil(
    caches.keys().then((keys) =>
      Promise.all(keys.filter((k) => k !== CACHE_NAME).map((k) => caches.delete(k)))
    )
  );
  self.clients.claim();
}});

self.addEventListener("fetch", (event) => {{
  const req = event.request;
  if (req.method !== "GET") return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;

  if (url.pathname.startsWith("/assets/")) {{
    event.respondWith(
      caches.open(CACHE_NAME).then((cache) =>
        cache.match(req).then((cached) =>
          cached ||
          fetch(req).then((res) => {{
            if (res.ok) cache.put(req, res.clone());
            return res;
          }})
        )
      )
    );
    return;
  }}

  if (url.pathname.startsWith("/_slabs/vendor/")) {{
    event.respondWith(
      caches.open(CACHE_NAME).then((cache) =>
        cache.match(req).then((cached) => {{
          const network = fetch(req).then((res) => {{
            if (res.ok) cache.put(req, res.clone());
            return res;
          }});
          return cached || network;
        }})
      )
    );
    return;
  }}

  if (req.mode === "navigate") {{
    event.respondWith(
      fetch(req).catch(() =>
        new Response("<h1>Offline</h1><p>Reconnect to continue using {name}.</p>", {{
          status: 503,
          headers: {{ "Content-Type": "text/html; charset=utf-8" }},
        }})
      )
    );
  }}
}});

self.addEventListener("push", (event) => {{
  let data = {{ title: "{name}", body: "New update", url: "/" }};
  if (event.data) {{
    try {{
      const parsed = event.data.json();
      if (parsed && typeof parsed === "object") {{
        data = parsed;
      }}
    }} catch (_err) {{
      data = {{ title: "{name}", body: event.data.text() || "New update", url: "/" }};
    }}
  }}
  event.waitUntil(
    self.registration.showNotification(data.title || "{name}", {{
      body: data.body || "",
      data: {{ url: data.url || "/" }},
    }})
  );
}});

self.addEventListener("notificationclick", (event) => {{
  event.notification.close();
  const rawTarget = (event.notification.data && event.notification.data.url) || "/";
  let safeTarget = "/";
  try {{
    const resolved = new URL(rawTarget, self.location.origin);
    if (resolved.origin === self.location.origin) {{
      safeTarget = resolved.pathname + resolved.search + resolved.hash;
    }}
  }} catch (_err) {{
    safeTarget = "/";
  }}
  event.waitUntil(clients.openWindow(safeTarget));
}});
"#;

async fn handle() -> impl IntoResponse {{
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/javascript; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
            (
                HeaderName::from_static("service-worker-allowed"),
                HeaderValue::from_static("/"),
            ),
        ],
        SW_JS,
    )
}}

#[cfg(test)]
mod tests {{
    use axum::http::StatusCode;

    #[tokio::test]
    async fn serves_service_worker() {{
        let app = crate::test_app().await;
        let res = app.get("/sw.js").await;
        assert_eq!(res.status, StatusCode::OK);
        assert!(res.text().contains("url.origin !== self.location.origin"));
    }}
}}
"##
    );

    let icon_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 112 112" fill="none">
  <defs>
    <mask id="slabs-mark-cuts">
      <rect x="0" y="0" width="112" height="112" fill="white"/>
      <rect x="40" y="0" width="6" height="112" fill="black"/>
      <rect x="66" y="0" width="6" height="112" fill="black"/>
    </mask>
    <path id="slabs-mark-s" d="M26,10 L86,10 C94,10 98,14 98,22 L98,42 L76,42 L76,27 L37,27 L37,46 L84,56 C93,58 98,64 98,73 L98,90 C98,98 94,102 86,102 L26,102 C18,102 14,98 14,90 L14,69 L36,69 L36,85 L76,85 L76,68 L29,58 C20,56 14,50 14,41 L14,22 C14,14 18,10 26,10 Z"/>
  </defs>
  <g mask="url(#slabs-mark-cuts)">
    <use href="#slabs-mark-s" x="-5" y="4" fill="#8C2A0B"/>
    <use href="#slabs-mark-s" x="-2.5" y="2" fill="#A6330E"/>
    <use href="#slabs-mark-s" x="0" y="0" fill="#D34516"/>
  </g>
</svg>
"##;

    // Both modes install Litestream. The case exits on any architecture that
    // has no pinned hash, so the Tailwind CSS case after it needs no fallback.
    let litestream_install = r#"RUN apt-get update && apt-get install -y --no-install-recommends \
      pkg-config libssl-dev curl ca-certificates tar gzip \
    && rm -rf /var/lib/apt/lists/* \
    && ARCH="${TARGETARCH:-amd64}" \
    && case "${ARCH}" in \
         amd64) LS_SHA256="${LITESTREAM_SHA256_AMD64}" ;; \
         arm64) LS_SHA256="${LITESTREAM_SHA256_ARM64}" ;; \
         *) echo "No pinned Litestream download for ${ARCH}" >&2; exit 1 ;; \
       esac \
    && curl -fsSL -o /tmp/litestream.tar.gz \
      "https://github.com/benbjohnson/litestream/releases/download/${LITESTREAM_VERSION}/litestream-${LITESTREAM_VERSION}-linux-${ARCH}.tar.gz" \
    && echo "${LS_SHA256}  /tmp/litestream.tar.gz" | sha256sum -c - \
    && tar -xzf /tmp/litestream.tar.gz -C /usr/local/bin litestream \
    && rm /tmp/litestream.tar.gz \
    && chmod +x /usr/local/bin/litestream"#;
    let (tailwind_arg_and_install, tailwind_build_step) = match css_mode {
        CssMode::Tailwind => (
            format!(
                r#"ARG TAILWIND_VERSION={TAILWIND_VERSION}
ARG TAILWIND_SHA256_X64={TAILWIND_SHA256_LINUX_X64}
ARG TAILWIND_SHA256_ARM64={TAILWIND_SHA256_LINUX_ARM64}
{litestream_install} \
    && case "${{ARCH}}" in \
         amd64) TW_ARCH="x64" TW_SHA256="${{TAILWIND_SHA256_X64}}" ;; \
         arm64) TW_ARCH="arm64" TW_SHA256="${{TAILWIND_SHA256_ARM64}}" ;; \
       esac \
    && curl -fsSL -o /usr/local/bin/tailwindcss \
      "https://github.com/tailwindlabs/tailwindcss/releases/download/${{TAILWIND_VERSION}}/tailwindcss-linux-${{TW_ARCH}}" \
    && echo "${{TW_SHA256}}  /usr/local/bin/tailwindcss" | sha256sum -c - \
    && chmod +x /usr/local/bin/tailwindcss"#
            ),
            r"RUN mkdir -p /app/assets/styles \
    && /usr/local/bin/tailwindcss -i /app/assets/input.css -o /app/assets/styles/app.css --minify
",
        ),
        CssMode::Plain => (litestream_install.to_owned(), ""),
    };

    let dockerfile = format!(
        r#"# Pinned to exact cargo-chef and Rust versions, so the toolchain changes only
# when this line does. To upgrade, pick a newer
# `<cargo-chef>-rust-<rust>-slim-bookworm` tag from
# https://hub.docker.com/r/lukemathwalker/cargo-chef/tags and keep `bookworm`
# so the builder's glibc matches the runtime image.
FROM {CARGO_CHEF_IMAGE} AS chef
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
ARG TARGETARCH
# Each download is checked against its SHA-256 before it runs. Change a
# version and its hashes together.
ARG LITESTREAM_VERSION={LITESTREAM_VERSION}
ARG LITESTREAM_SHA256_AMD64={LITESTREAM_SHA256_LINUX_AMD64}
ARG LITESTREAM_SHA256_ARM64={LITESTREAM_SHA256_LINUX_ARM64}
{tailwind_arg_and_install}
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json
COPY . .
{tailwind_build_step}RUN mkdir -p /app/public \
    && cargo build --release --locked \
    && strip /app/target/release/{name}

FROM debian:bookworm-slim AS runtime
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd -r -g 10001 slabs \
    && useradd -r -u 10001 -g slabs -m slabs
COPY --from=builder /app/target/release/{name} /usr/local/bin/{name}
COPY --from=builder /usr/local/bin/litestream /usr/local/bin/litestream
COPY --from=builder /app/litestream.yml /etc/litestream.yml
COPY --from=builder /app/docker-entrypoint.sh /usr/local/bin/docker-entrypoint.sh
COPY --from=builder --chown=root:root /app/assets /app/assets
COPY --from=builder --chown=root:root /app/public /app/public
RUN chmod +x /usr/local/bin/docker-entrypoint.sh \
    && chmod -R a-w /app/assets /app/public \
    && mkdir -p /data /data/storage \
    && chown -R slabs:slabs /data

# Entrypoint fixes root-owned mounted volumes (Fly.io, Railway, Docker) on boot
# and immediately drops privileges to `slabs` (10001:10001) via `setpriv`.
ARG SLABS_GIT_SHA=""
ENV HOME=/home/slabs
ENV SLABS_ENV=production
ENV SLABS_COOKIE_SECURE=true
ENV SLABS_TRUST_PROXY=true
ENV PORT=3000
ENV DATABASE_URL=sqlite:///data/{name}.db?mode=rwc
ENV SLABS_STORAGE_DIR=/data/storage
ENV SLABS_ASSETS_DIR=/app/assets
ENV SLABS_PUBLIC_DIR=/app/public
ENV SLABS_LOG_FORMAT=json
ENV SLABS_GIT_SHA=${{SLABS_GIT_SHA}}
EXPOSE 3000
HEALTHCHECK --interval=15s --timeout=3s --start-period=10s --retries=3 \
  CMD curl -fsS "http://127.0.0.1:${{PORT:-3000}}/health/ready" || exit 1
ENTRYPOINT ["/usr/local/bin/docker-entrypoint.sh"]
"#
    );

    let entrypoint_sh = format!(
        r#"#!/bin/sh
set -eu

DATA_DIR="/data"
STORAGE_DIR="${{SLABS_STORAGE_DIR:-/data/storage}}"

# Fresh persistent volumes on Fly.io, Railway, and Docker hosts mount as root:root.
# Fix ownership once at boot and immediately drop privileges to `slabs` (10001:10001).
if [ "$(id -u)" = "0" ]; then
  mkdir -p "$DATA_DIR" "$STORAGE_DIR"
  chown -R 10001:10001 "$DATA_DIR" "$STORAGE_DIR"
  exec setpriv --reuid=10001 --regid=10001 --clear-groups "$0" "$@"
fi

mkdir -p "$DATA_DIR" "$STORAGE_DIR"
export SLABS_BIND="${{SLABS_BIND:-0.0.0.0:${{PORT:-3000}}}}"

if [ -n "${{LITESTREAM_BUCKET:-}}" ]; then
  litestream restore -if-db-not-exists -if-replica-exists -config /etc/litestream.yml "/data/{name}.db"
  exec litestream replicate -config /etc/litestream.yml -exec "/usr/local/bin/{name}"
fi

exec /usr/local/bin/{name}
"#
    );

    let gitignore = match css_mode {
        CssMode::Tailwind => {
            "/target\n.env\n.env.*\n*.db\n*.db-wal\n*.db-shm\nstorage/\nassets/styles/app.css\n"
        }
        CssMode::Plain => "/target\n.env\n.env.*\n*.db\n*.db-wal\n*.db-shm\nstorage/\n",
    };
    let dockerignore = ".git\ntarget\n.env\n.env.*\n*.db\n*.db-wal\n*.db-shm\nstorage/\n";

    let litestream_yml = format!(
        r"dbs:
  - path: /data/{name}.db
    replicas:
      - type: s3
        bucket: ${{LITESTREAM_BUCKET}}
        path: {name}/db
        endpoint: ${{LITESTREAM_ENDPOINT}}
        region: ${{LITESTREAM_REGION:-auto}}
"
    );

    let seeds_sql = "-- Idempotent development seed data applied via `slabs db seed`.\nSELECT 1;\n";

    let init_sql = "-- Add your domain tables here. Slabs manages sessions, jobs, mail, cache, blobs, webhooks, idempotency keys, and audit logs automatically.\n";
    let starter_schema_sql = "-- Auto-generated by slabs-db (SQLite). Single-file schema truth for humans and agents.\n\n-- Managed framework system tables (created automatically by slabs-db):\n-- slabs_access_tokens, slabs_audit_log, slabs_blobs, slabs_cache, slabs_idempotency_keys, slabs_incidents, slabs_jobs, slabs_magic_links, slabs_mail_outbox, slabs_sessions, slabs_webhook_deliveries, slabs_webhooks\n";
    let input_css = "@import \"tailwindcss\";\n@source \"../slabs\";\n";
    let plain_app_css = r":root {
  --bg: #ffffff;
  --fg: #111827;
  --muted: #6b7280;
}

@media (prefers-color-scheme: dark) {
  html[data-theme='system'] {
    --bg: #0b0f17;
    --fg: #f3f4f6;
    --muted: #9ca3af;
  }
}

html.dark {
  --bg: #0b0f17;
  --fg: #f3f4f6;
  --muted: #9ca3af;
}

* {
  box-sizing: border-box;
}

body {
  margin: 0;
  min-height: 100vh;
  background: var(--bg);
  color: var(--fg);
  font-family: system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif;
  line-height: 1.5;
  -webkit-font-smoothing: antialiased;
}

.shell {
  max-width: 44rem;
  margin: 0 auto;
  padding: 4rem 1.5rem;
}

.lead {
  color: var(--muted);
}
";

    let tailwind_ci_step = match css_mode {
        CssMode::Tailwind => format!(
            r#"      - name: Build Tailwind CSS v4
        run: |
          mkdir -p "$HOME/.local/bin"
          curl -fsSL -o "$HOME/.local/bin/tailwindcss" \
            https://github.com/tailwindlabs/tailwindcss/releases/download/{TAILWIND_VERSION}/tailwindcss-linux-x64
          echo "{TAILWIND_SHA256_LINUX_X64}  $HOME/.local/bin/tailwindcss" | sha256sum -c -
          chmod +x "$HOME/.local/bin/tailwindcss"
          mkdir -p assets/styles
          "$HOME/.local/bin/tailwindcss" -i assets/input.css -o assets/styles/app.css --minify
"#
        ),
        CssMode::Plain => String::new(),
    };

    let ci_yml = format!(
        r#"name: CI

permissions:
  contents: read

on:
  push:
    branches: [main]
  pull_request:

jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: {CI_USES_CHECKOUT}
      # This action has no release tags. The pin is the head of its stable
      # branch, so Dependabot cannot bump it; update it by hand.
      - uses: {CI_USES_RUST_TOOLCHAIN}
        with:
          components: rustfmt, clippy
      - uses: {CI_USES_INSTALL_ACTION}
        with:
          tool: nextest
      - name: Check formatting (crate + slabs/ + jobs/)
        run: |
          cargo fmt --all -- --check
          find slabs jobs -name '*.rs' -print0 2>/dev/null | xargs -0 -r rustfmt --edition 2021 --check
      - name: Clippy
        run: cargo clippy --all-targets -- -D warnings
      - name: Tests
        run: cargo nextest run
{tailwind_ci_step}      - name: UI property-based tests (Bombadil)
        env:
          BOMBADIL_TRACE: ${{{{ runner.temp }}}}/bombadil.trace
        run: |
          mkdir -p "$HOME/.local/bin"
          curl -fsSL -o "$HOME/.local/bin/bombadil" \
            https://github.com/antithesishq/bombadil/releases/download/{BOMBADIL_VERSION}/bombadil-x86_64-linux
          echo "{BOMBADIL_SHA256_X86_64_LINUX}  $HOME/.local/bin/bombadil" | sha256sum -c -
          chmod +x "$HOME/.local/bin/bombadil"
          export PATH="$HOME/.local/bin:$PATH"
          # Install the slabs CLI release that matches slabs-framework in Cargo.lock.
          slabs_version="$(cargo metadata --locked --format-version 1 | jq -r '.packages[] | select(.name == "slabs-framework") | .version')"
          cargo install --locked slabs-cli --version "$slabs_version"
          slabs verify ui --time-limit 20s --trace "$BOMBADIL_TRACE"
      - name: Upload Bombadil failure trace
        if: failure()
        uses: {CI_USES_UPLOAD_ARTIFACT}
        with:
          name: bombadil-trace
          path: ${{{{ runner.temp }}}}/bombadil.trace
          if-no-files-found: ignore
"#
    );

    let agents_md = format!(
        r"# AGENTS.md: {name} (Slabs App)

- One use case is one self-contained slab in `slabs/<feature>/<action>.rs` (auto-discovered at compile time).
- Background jobs live in `jobs/<name>.rs`.
- Read `schema.sql` before writing raw parameterized SQL inside explicit transactions (`ctx.db.begin().await?`).
- Read version-matched offline framework documentation for your `Cargo.lock` with `slabs docs list` and `slabs docs read <topic>` (or `slabs docs path`).
- Bundled agent skills live in `.agents/skills/` (`add-slab`, `add-migration`, `review-slab`, `deploy-app`, `fix-incident`, `verify-ui`, `verify-model`, `build-ui`), with `.claude/skills` linked to `.agents/skills` for Claude Code. Refresh framework skills after upgrades with `slabs skills sync`.
- Browser support: essential interactions use Baseline Widely Available features. Newer capabilities require feature detection and a usable fallback; honor an explicit application browser policy. Read `.agents/skills/build-ui/SKILL.md` for UI recipes and verify keyboard, focus, form errors, and reduced motion.
- Run `slabs doctor`, `slabs fmt --check`, `slabs check --no-docs`, `slabs verify model` (when formal models exist), and `slabs verify ui` (after UI changes) before finishing changes.
- Browser error pages are the static files `public/404.html`, `public/422.html`, and `public/500.html`. Edit a file to customize that page. Add `public/403.html` (or any other status) to override that code. `public/500.html` also covers other 5xx responses that have no file of their own. Delete a file to restore the built-in page.
"
    );

    fs::write(dir.join("Cargo.toml"), cargo_toml)?;
    fs::write(dir.join("clippy.toml"), clippy_toml)?;
    fs::write(dir.join("build.rs"), build_rs)?;
    fs::write(dir.join("src/lib.rs"), lib_rs)?;
    fs::write(dir.join("src/main.rs"), main_rs)?;
    fs::write(dir.join("slabs/pages/show_home.rs"), show_home_rs)?;
    fs::write(dir.join("slabs/pwa/manifest.rs"), pwa_manifest_rs)?;
    fs::write(
        dir.join("slabs/pwa/service_worker.rs"),
        pwa_service_worker_rs,
    )?;
    fs::write(dir.join("migrations/0001_init.sql"), init_sql)?;
    fs::write(dir.join("schema.sql"), starter_schema_sql)?;
    fs::write(dir.join("seeds.sql"), seeds_sql)?;
    match css_mode {
        CssMode::Tailwind => {
            fs::write(dir.join("assets/input.css"), input_css)?;
        }
        CssMode::Plain => {
            fs::write(dir.join("assets/styles/app.css"), plain_app_css)?;
        }
    }
    fs::write(dir.join("assets/icon.svg"), icon_svg)?;
    fs::write(dir.join("assets/icon-512.png"), STARTER_ICON_PNG)?;
    fs::create_dir_all(dir.join("public"))?;
    fs::write(dir.join("public/404.html"), ERROR_PAGE_404)?;
    fs::write(dir.join("public/422.html"), ERROR_PAGE_422)?;
    fs::write(dir.join("public/500.html"), ERROR_PAGE_500)?;
    fs::write(dir.join("Dockerfile"), dockerfile)?;
    let entrypoint_path = dir.join("docker-entrypoint.sh");
    fs::write(&entrypoint_path, entrypoint_sh)?;
    set_executable_if_unix(&entrypoint_path)?;
    fs::write(dir.join(".gitignore"), gitignore)?;
    fs::write(dir.join(".dockerignore"), dockerignore)?;
    fs::write(dir.join("litestream.yml"), litestream_yml)?;
    fs::write(dir.join(".github/workflows/ci.yml"), ci_yml)?;
    fs::write(dir.join(".github/dependabot.yml"), APP_DEPENDABOT_YML)?;
    fs::write(dir.join("AGENTS.md"), agents_md)?;
    fs::write(dir.join("CLAUDE.md"), "@AGENTS.md\n")?;
    fs::write(dir.join("tests/bombadil/app.ts"), STARTER_BOMBADIL_SPEC)?;
    fs::write(dir.join("tests/bombadil/ui-checks.js"), UI_CHECKS)?;
    write_bundled_skills(dir)?;

    Ok(())
}

const ERROR_PAGE_404: &str = include_str!("../templates/errors/404.html");
const ERROR_PAGE_422: &str = include_str!("../templates/errors/422.html");
const ERROR_PAGE_500: &str = include_str!("../templates/errors/500.html");

const BUNDLED_SKILLS: &[(&str, &str)] = &[
    ("add-slab", SKILL_ADD_SLAB),
    ("add-migration", SKILL_ADD_MIGRATION),
    ("review-slab", SKILL_REVIEW_SLAB),
    ("deploy-app", SKILL_DEPLOY_APP),
    ("fix-incident", SKILL_FIX_INCIDENT),
    ("verify-ui", SKILL_VERIFY_UI),
    ("verify-model", SKILL_VERIFY_MODEL),
    ("build-ui", include_str!("../skills/build-ui/SKILL.md")),
];

// Keep resources inside the CLI package so published binaries work offline.
const BUNDLED_SKILL_RESOURCES: &[(&str, &str, &str)] = &[
    (
        "build-ui",
        "references/browser-support.md",
        include_str!("../skills/build-ui/references/browser-support.md"),
    ),
    (
        "build-ui",
        "references/dialogs.md",
        include_str!("../skills/build-ui/references/dialogs.md"),
    ),
    (
        "build-ui",
        "references/forms.md",
        include_str!("../skills/build-ui/references/forms.md"),
    ),
    (
        "build-ui",
        "references/menus.md",
        include_str!("../skills/build-ui/references/menus.md"),
    ),
    (
        "build-ui",
        "references/navigation.md",
        include_str!("../skills/build-ui/references/navigation.md"),
    ),
    (
        "build-ui",
        "references/tables.md",
        include_str!("../skills/build-ui/references/tables.md"),
    ),
    (
        "build-ui",
        "references/live-updates.md",
        include_str!("../skills/build-ui/references/live-updates.md"),
    ),
];

fn bundled_skill_files() -> impl Iterator<Item = (String, &'static str)> {
    BUNDLED_SKILLS
        .iter()
        .map(|(name, contents)| (format!("{name}/SKILL.md"), *contents))
        .chain(
            BUNDLED_SKILL_RESOURCES
                .iter()
                .map(|(name, path, contents)| (format!("{name}/{path}"), *contents)),
        )
}

fn write_skill_files(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    for (relative, contents) in bundled_skill_files() {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, contents)?;
    }
    Ok(())
}

fn write_bundled_skills(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    write_skill_files(&dir.join(".agents/skills"))?;

    ensure_claude_skills_link(dir)?;
    Ok(())
}

fn ensure_claude_skills_link(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let claude_dir = dir.join(".claude");
    fs::create_dir_all(&claude_dir)?;
    let claude_skills = claude_dir.join("skills");

    #[cfg(unix)]
    {
        if let Ok(meta) = fs::symlink_metadata(&claude_skills) {
            if meta.file_type().is_symlink() {
                let target = fs::read_link(&claude_skills)?;
                if target == Path::new("../.agents/skills") {
                    return Ok(());
                }
                fs::remove_file(&claude_skills)?;
            } else if meta.is_dir() {
                // Keep existing concrete directory synced if the user replaced the symlink.
                write_skill_files(&claude_skills)?;
                return Ok(());
            } else {
                fs::remove_file(&claude_skills)?;
            }
        }
        std::os::unix::fs::symlink("../.agents/skills", &claude_skills)?;
    }

    #[cfg(not(unix))]
    {
        write_skill_files(&claude_skills)?;
    }

    Ok(())
}

#[derive(Debug, Default, PartialEq, Eq)]
struct SkillsAudit {
    missing: Vec<&'static str>,
    stale: Vec<&'static str>,
    claude_link_missing: bool,
}

impl SkillsAudit {
    fn is_clean(&self) -> bool {
        self.missing.is_empty() && self.stale.is_empty() && !self.claude_link_missing
    }
}

fn audit_bundled_skills(app_dir: &Path) -> SkillsAudit {
    let mut audit = SkillsAudit::default();
    for (skill_name, expected) in BUNDLED_SKILLS {
        let path = app_dir
            .join(".agents/skills")
            .join(skill_name)
            .join("SKILL.md");
        match fs::read_to_string(&path) {
            Ok(actual) if actual == *expected => {}
            Ok(_) => audit.stale.push(skill_name),
            Err(_) => audit.missing.push(skill_name),
        }
    }

    for (name, relative, expected) in BUNDLED_SKILL_RESOURCES {
        let path = app_dir.join(".agents/skills").join(name).join(relative);
        match fs::read_to_string(path) {
            Ok(actual) if actual == *expected => {}
            Ok(_) if !audit.stale.contains(name) => audit.stale.push(name),
            Err(_) if !audit.missing.contains(name) => audit.missing.push(name),
            _ => {}
        }
    }

    let claude_skills = app_dir.join(".claude/skills");
    #[cfg(unix)]
    {
        let linked = fs::symlink_metadata(&claude_skills).is_ok_and(|m| {
            if m.file_type().is_symlink() {
                fs::read_link(&claude_skills).ok().as_deref()
                    == Some(Path::new("../.agents/skills"))
            } else {
                m.is_dir()
                    && bundled_skill_files().all(|(relative, expected)| {
                        fs::read_to_string(claude_skills.join(relative))
                            .is_ok_and(|c| c == expected)
                    })
            }
        });
        if !linked {
            audit.claude_link_missing = true;
        }
    }
    #[cfg(not(unix))]
    {
        let synced = bundled_skill_files().all(|(relative, expected)| {
            fs::read_to_string(claude_skills.join(relative)).is_ok_and(|c| c == expected)
        });
        if !synced {
            audit.claude_link_missing = true;
        }
    }

    audit
}

fn run_skills_sync(app_dir: &Path, check: bool) -> Result<(), Box<dyn std::error::Error>> {
    if check {
        let audit = audit_bundled_skills(app_dir);
        if audit.is_clean() {
            println!(
                "All {} bundled Slabs skills in {} are present and up to date.",
                BUNDLED_SKILLS.len(),
                app_dir.join(".agents/skills").display()
            );
            return Ok(());
        }
        let mut details = Vec::new();
        if !audit.missing.is_empty() {
            details.push(format!("missing: {}", audit.missing.join(", ")));
        }
        if !audit.stale.is_empty() {
            details.push(format!("out of date: {}", audit.stale.join(", ")));
        }
        if audit.claude_link_missing {
            details.push(".claude/skills link/copy out of sync".to_string());
        }
        return Err(format!(
            "bundled Slabs skills need syncing ({}); run `slabs skills sync`",
            details.join("; ")
        )
        .into());
    }

    let mut created = 0usize;
    let mut updated = 0usize;
    let mut unchanged = 0usize;

    for (relative, expected) in bundled_skill_files() {
        let path = app_dir.join(".agents/skills").join(relative);
        let skill_dir = path.parent().ok_or("skill file has no parent directory")?;
        match fs::read_to_string(&path) {
            Ok(actual) if actual == expected => {
                unchanged += 1;
            }
            Ok(_) => {
                fs::create_dir_all(skill_dir)?;
                fs::write(&path, expected)?;
                updated += 1;
                println!("Updated skill: {}", path.display());
            }
            Err(_) => {
                fs::create_dir_all(skill_dir)?;
                fs::write(&path, expected)?;
                created += 1;
                println!("Created skill: {}", path.display());
            }
        }
    }

    ensure_claude_skills_link(app_dir)?;
    println!(
        "Synced {} bundled Slabs skills ({created} files created, {updated} updated, {unchanged} unchanged). App-owned specs and custom skills were left untouched.",
        BUNDLED_SKILLS.len()
    );
    Ok(())
}

#[cfg(unix)]
fn set_executable_if_unix(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)?.permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
fn set_executable_if_unix(_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

/// Returns `--app` when given, or else the Cargo package name. Fly.io app names cannot contain
/// underscores, so for `fly` a package such as `demo_app` becomes `demo-app`, the name
/// `fly launch` would pick.
fn deploy_app_name(
    app_dir: &Path,
    target: DeployTarget,
    app: Option<String>,
) -> Result<String, Box<dyn std::error::Error>> {
    match app {
        Some(app) => Ok(app),
        None if target == DeployTarget::Fly => Ok(infer_package_name(app_dir)?.replace('_', "-")),
        None => infer_package_name(app_dir),
    }
}

/// Fly.io app names become `<app>.fly.dev` hostnames, so they allow lowercase letters, digits,
/// and dashes, and no underscores.
fn validate_fly_app_name(app: &str) -> Result<(), String> {
    if app.contains('_') {
        return Err(format!(
            "invalid Fly.io app name `{app}`: Fly.io allows only lowercase letters, digits, and dashes; pass `--app {}`",
            app.replace('_', "-")
        ));
    }
    Ok(())
}

/// Fly.io volume names allow lowercase letters, digits, and underscores, up to 30 characters.
/// Names that fit stay `<app>_data`, so regenerating `fly.toml` keeps pointing at the existing
/// volume; longer app names are cut to fit.
fn fly_volume_name(app: &str) -> String {
    const MAX_LEN: usize = 30;
    const SUFFIX: &str = "_data";
    let stem: String = app
        .replace('-', "_")
        .chars()
        .take(MAX_LEN - SUFFIX.len())
        .collect();
    format!("{}{SUFFIX}", stem.trim_end_matches('_'))
}

fn scaffold_deploy(
    app_dir: &Path,
    app_name: &str,
    target: DeployTarget,
    force: bool,
) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    validate_app_name(app_name)?;
    if target == DeployTarget::Fly {
        validate_fly_app_name(app_name)?;
    }
    let db_name = infer_package_name(app_dir).unwrap_or_else(|_| app_name.to_string());
    let files = match target {
        DeployTarget::Kamal => vec![(
            app_dir.join("config/deploy.yml"),
            render_kamal_config(app_name, &db_name),
        )],
        DeployTarget::Fly => vec![
            (
                app_dir.join("fly.toml"),
                render_fly_config(app_name, &db_name),
            ),
            (
                app_dir.join(".github/workflows/deploy.yml"),
                render_fly_deploy_workflow(app_name),
            ),
        ],
        DeployTarget::Vps => vec![
            (
                app_dir.join("deploy/Caddyfile"),
                render_vps_caddyfile(app_name),
            ),
            (
                app_dir.join(format!("deploy/{app_name}.service")),
                render_vps_systemd_unit(app_name, &db_name),
            ),
        ],
    };
    // Check every file before writing any, so a refusal never leaves a half-written set.
    if !force {
        if let Some((path, _)) = files.iter().find(|(path, _)| path.exists()) {
            return Err(format!(
                "deployment file already exists (pass `--force` to overwrite): {}",
                path.display()
            )
            .into());
        }
    }
    let mut created = Vec::with_capacity(files.len());
    for (path, content) in files {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, content)?;
        created.push(path);
    }
    Ok(created)
}

fn render_kamal_config(app: &str, db_name: &str) -> String {
    format!(
        r#"# Kamal 2 deployment configuration for `{app}` (SQLite).
#
# Rollbacks:
#   Kamal tags images with the git SHA by default. Roll back in seconds with:
#     kamal rollback <version>
#
# Zero-downtime single-writer SQLite rollout:
#   Single-volume SQLite + Litestream runs one active writer at a time. Keep
#   `boot.limit: 1` and `proxy.buffering` enabled so kamal-proxy holds incoming
#   requests with zero dropped connections while the old container drains on
#   SIGTERM (`drain_timeout: 20`), runs `PRAGMA wal_checkpoint(TRUNCATE)`, and
#   the replacement container passes `/health/ready`.

service: {app}
image: {app}

# Kamal 2.8 and later run this registry on the server and push the image to it
# over SSH, so no registry account is needed. To push to a hosted registry
# instead, see https://kamal-deploy.org/docs/configuration/docker-registry/
registry:
  server: localhost:5555

# Kamal 2 requires `builder.arch` (use arm64 for ARM servers). Kamal builds
# from a clean checkout of HEAD, and the build arg records that commit as
# SLABS_GIT_SHA so incidents and error logs report it.
builder:
  arch: amd64
  args:
    SLABS_GIT_SHA: "<%= `git rev-parse HEAD`.strip %>"

servers:
  web:
    - 192.0.2.10

proxy:
  ssl: true
  host: {app}.example.com
  app_port: 3000
  buffering:
    requests: true
    responses: true
  healthcheck:
    path: /health/ready
    interval: 2
    timeout: 3

drain_timeout: 20

boot:
  limit: 1
  wait: 5

volumes:
  - /var/lib/{app}/data:/data

env:
  clear:
    SLABS_ENV: production
    SLABS_COOKIE_SECURE: "true"
    SLABS_TRUST_PROXY: "true"
    SLABS_BIND: 0.0.0.0:3000
    DATABASE_URL: sqlite:///data/{db_name}.db?mode=rwc
    SLABS_STORAGE_DIR: /data/storage
    SLABS_LOG_FORMAT: json
  secret:
    - SLABS_SECRET_KEY
    - LITESTREAM_BUCKET
    - LITESTREAM_ENDPOINT
    - AWS_ACCESS_KEY_ID
    - AWS_SECRET_ACCESS_KEY
"#
    )
}

fn render_fly_config(app: &str, db_name: &str) -> String {
    let volume_source = fly_volume_name(app);
    format!(
        r#"# Fly.io deployment configuration for `{app}` (SQLite).
#
# Set required secrets before deploying:
#   fly secrets set SLABS_SECRET_KEY="$(openssl rand -hex 32)"
#
# On SIGTERM (`kill_timeout = "20s"`), Slabs drains in-flight requests and runs
# `PRAGMA wal_checkpoint(TRUNCATE)` before exiting so the replacement machine
# mounts `/data` cleanly.
#
# Roll back to a previous release with:
#   fly releases rollback <version>

app = "{app}"
primary_region = "iad"

kill_signal = "SIGTERM"
kill_timeout = "20s"

[deploy]
  # Single-volume SQLite allows only one active writer at a time.
  strategy = "immediate"

[env]
  SLABS_ENV = "production"
  SLABS_COOKIE_SECURE = "true"
  SLABS_TRUST_PROXY = "true"
  SLABS_TRUSTED_PROXY_HEADER = "fly-client-ip"
  SLABS_BIND = "0.0.0.0:3000"
  DATABASE_URL = "sqlite:///data/{db_name}.db?mode=rwc"
  SLABS_STORAGE_DIR = "/data/storage"
  SLABS_LOG_FORMAT = "json"

[[mounts]]
  source = "{volume_source}"
  destination = "/data"

[http_service]
  internal_port = 3000
  force_https = true
  auto_stop_machines = "off"
  auto_start_machines = true
  min_machines_running = 1

  [[http_service.checks]]
    grace_period = "10s"
    interval = "15s"
    method = "GET"
    timeout = "3s"
    path = "/health/ready"
"#
    )
}

/// GitHub Actions workflow that builds the image on the runner and releases it on Fly.io.
/// The template lives in its own file because its `${{ }}` expressions would need doubled
/// braces inside `format!`.
const FLY_DEPLOY_WORKFLOW: &str = include_str!("../templates/fly-deploy.yml");

fn render_fly_deploy_workflow(app: &str) -> String {
    FLY_DEPLOY_WORKFLOW
        .replace("{app}", app)
        .replace("{CI_USES_CHECKOUT}", CI_USES_CHECKOUT)
        .replace("{CI_USES_SETUP_FLYCTL}", CI_USES_SETUP_FLYCTL)
        .replace("{CI_USES_SETUP_BUILDX}", CI_USES_SETUP_BUILDX)
        .replace("{CI_USES_BUILD_PUSH}", CI_USES_BUILD_PUSH)
}

fn render_vps_caddyfile(app: &str) -> String {
    format!(
        r"# Caddy auto-HTTPS reverse proxy configuration for `{app}` (SQLite).
# Copy to `/etc/caddy/Caddyfile` and reload with `systemctl reload caddy`.

{app}.example.com {{
    encode zstd gzip

    reverse_proxy 127.0.0.1:3000 {{
        health_uri /health/ready
        health_interval 5s
        health_timeout 3s
        header_up X-Forwarded-Proto {{scheme}}
    }}
}}
"
    )
}

fn render_vps_systemd_unit(app: &str, bin_name: &str) -> String {
    format!(
        r"# Hardened systemd unit for `{app}` (SQLite).
# Copy to `/etc/systemd/system/{app}.service`, then run:
#   systemctl daemon-reload && systemctl enable --now {app}
#
# On SIGTERM (`TimeoutStopSec=20s`), Slabs drains active requests and runs
# `PRAGMA wal_checkpoint(TRUNCATE)` on `/data/{bin_name}.db` before exiting.
#
# Atomic deploy / fast rollback:
#   echo SLABS_GIT_SHA=<git-sha> > /opt/{app}/releases/<git-sha>/release.env
#   ln -sfn /opt/{app}/releases/<git-sha> /opt/{app}/current
#   systemctl restart {app}
#
# Each release carries its own `release.env`, so incidents and error logs
# report the running commit, including after a rollback.

[Unit]
Description={app} (Slabs web application - SQLite)
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=slabs
Group=slabs
WorkingDirectory=/opt/{app}/current
EnvironmentFile=/etc/{app}/env
EnvironmentFile=-/opt/{app}/current/release.env
ExecStart=/opt/{app}/current/{bin_name}
KillSignal=SIGTERM
TimeoutStopSec=20s
Restart=on-failure
RestartSec=2s

# Hardening
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
ReadWritePaths=/data

[Install]
WantedBy=multi-user.target
"
    )
}

async fn run_fmt(app_dir: &Path, check: bool) -> Result<(), Box<dyn std::error::Error>> {
    let manifest_path = app_dir.join("Cargo.toml");
    let mut cargo_cmd = Command::new("cargo");
    cargo_cmd.arg("fmt");
    if manifest_path.exists() {
        cargo_cmd.arg("--manifest-path").arg(&manifest_path);
    }
    if check {
        cargo_cmd.args(["--", "--check"]);
    }

    let cargo_status = cargo_cmd.status().await?;
    if !cargo_status.success() {
        return Err(format!("cargo fmt failed with status {cargo_status}").into());
    }

    let discovered_files = collect_workspace_discovered_rs_files(app_dir)?;
    if !discovered_files.is_empty() {
        let mut rustfmt_cmd = Command::new("rustfmt");
        rustfmt_cmd.args(["--edition", "2021"]);
        if check {
            rustfmt_cmd.arg("--check");
        }
        rustfmt_cmd.args(&discovered_files);

        let rustfmt_status = rustfmt_cmd.status().await?;
        if !rustfmt_status.success() {
            return Err(
                format!("rustfmt failed on slabs/jobs files with status {rustfmt_status}").into(),
            );
        }
    }

    if check {
        println!(
            "Formatting OK ({} discovered slab/job files checked)",
            discovered_files.len()
        );
    } else {
        println!(
            "Formatted crate + {} discovered slab/job files",
            discovered_files.len()
        );
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExplainMode {
    Off,
    Warn,
    Strict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CheckTarget {
    Full,
    Changed { base: Option<String> },
    Slab(String),
}

#[derive(Debug, Clone)]
struct CheckOptions {
    workspace: bool,
    no_docs: bool,
    target: CheckTarget,
    explain: ExplainMode,
    verbose: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SelectedSlab {
    feature: String,
    action: String,
    file: PathBuf,
    crate_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ChangedSelection {
    NoChanges,
    OnlySlabs(Vec<SelectedSlab>),
    SharedFilesChanged(Vec<PathBuf>),
}

fn parse_slab_selector(spec: &str) -> Result<(String, String), String> {
    let trimmed = spec.trim().trim_end_matches(".rs");
    let mut parts = trimmed.split('/');
    let Some(feature) = parts.next() else {
        return Err(format!(
            "invalid `--slab` value `{spec}`: expected `<feature>/<action>`"
        ));
    };
    let Some(action) = parts.next() else {
        return Err(format!(
            "invalid `--slab` value `{spec}`: expected `<feature>/<action>`"
        ));
    };
    if parts.next().is_some() {
        return Err(format!(
            "invalid `--slab` value `{spec}`: expected `<feature>/<action>`"
        ));
    }
    validate_rust_ident(feature)?;
    validate_rust_ident(action)?;
    Ok((feature.to_string(), action.to_string()))
}

fn build_nextest_slab_filter(slabs: &[(String, String)]) -> String {
    let mut unique: BTreeSet<(&str, &str)> = BTreeSet::new();
    for (feature, action) in slabs {
        unique.insert((feature.as_str(), action.as_str()));
    }
    unique
        .into_iter()
        .map(|(f, a)| format!("test(discovered_slabs::{f}::{a})"))
        .collect::<Vec<_>>()
        .join(" | ")
}

fn validate_git_ref(git_ref: &str) -> Result<(), String> {
    let trimmed = git_ref.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!("invalid git ref `{git_ref}`"));
    }
    Ok(())
}

fn extract_slab_from_path(path: &Path) -> Option<(String, String, PathBuf)> {
    if path.extension().and_then(|e| e.to_str()) != Some("rs") {
        return None;
    }
    let stem = path.file_stem().and_then(|s| s.to_str())?;
    if stem == "mod" || stem.starts_with('_') || validate_rust_ident(stem).is_err() {
        return None;
    }
    let feature_dir = path.parent()?;
    let feature = feature_dir.file_name().and_then(|s| s.to_str())?;
    if feature.starts_with('_') || feature.starts_with('.') || validate_rust_ident(feature).is_err()
    {
        return None;
    }
    let slabs_dir = feature_dir.parent()?;
    if slabs_dir.file_name().and_then(|s| s.to_str()) != Some("slabs") {
        return None;
    }
    let crate_dir = slabs_dir.parent()?.to_path_buf();
    Some((feature.to_string(), stem.to_string(), crate_dir))
}

fn locate_single_slab(
    app_dir: &Path,
    is_workspace: bool,
    feature: &str,
    action: &str,
) -> Result<SelectedSlab, Box<dyn std::error::Error>> {
    let direct = app_dir
        .join("slabs")
        .join(feature)
        .join(format!("{action}.rs"));
    if direct.is_file() {
        return Ok(SelectedSlab {
            feature: feature.to_string(),
            action: action.to_string(),
            file: direct,
            crate_dir: app_dir.to_path_buf(),
        });
    }

    if is_workspace {
        for member in discover_workspace_member_dirs(app_dir) {
            let candidate = member
                .join("slabs")
                .join(feature)
                .join(format!("{action}.rs"));
            if candidate.is_file() {
                return Ok(SelectedSlab {
                    feature: feature.to_string(),
                    action: action.to_string(),
                    file: candidate,
                    crate_dir: member,
                });
            }
        }
    }

    Err(format!("slab not found: slabs/{feature}/{action}.rs").into())
}

fn parse_git_porcelain_paths(output: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in output.lines() {
        if line.len() < 4 {
            continue;
        }
        let raw = &line[3..];
        let target = raw.rsplit(" -> ").next().unwrap_or(raw).trim();
        let unquoted = target
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(target);
        if !unquoted.is_empty() {
            paths.push(PathBuf::from(unquoted));
        }
    }
    paths
}

fn collect_git_changed_paths(
    app_dir: &Path,
    base: Option<&str>,
) -> Result<(PathBuf, Vec<PathBuf>), Box<dyn std::error::Error>> {
    let top_out = std::process::Command::new("git")
        .arg("-C")
        .arg(app_dir)
        .args(["rev-parse", "--show-toplevel"])
        .output()?;
    if !top_out.status.success() {
        return Err("`slabs check --changed` requires a git repository".into());
    }
    let repo_root = PathBuf::from(String::from_utf8_lossy(&top_out.stdout).trim());

    let status_out = std::process::Command::new("git")
        .arg("-C")
        .arg(app_dir)
        .args(["status", "--porcelain"])
        .output()?;
    if !status_out.status.success() {
        return Err("`git status --porcelain` failed".into());
    }

    let mut changed: BTreeSet<PathBuf> =
        parse_git_porcelain_paths(&String::from_utf8_lossy(&status_out.stdout))
            .into_iter()
            .collect();

    if let Some(git_ref) = base {
        validate_git_ref(git_ref)?;
        let diff_out = std::process::Command::new("git")
            .arg("-C")
            .arg(app_dir)
            .args(["diff", "--name-only", git_ref])
            .output()?;
        if !diff_out.status.success() {
            return Err(format!(
                "`git diff --name-only {git_ref}` failed: {}",
                String::from_utf8_lossy(&diff_out.stderr).trim()
            )
            .into());
        }
        for line in String::from_utf8_lossy(&diff_out.stdout).lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                changed.insert(PathBuf::from(trimmed));
            }
        }
    }

    Ok((repo_root, changed.into_iter().collect()))
}

fn classify_changed_paths(repo_root: &Path, rel_paths: &[PathBuf]) -> ChangedSelection {
    if rel_paths.is_empty() {
        return ChangedSelection::NoChanges;
    }

    let mut slabs = Vec::new();
    let mut shared = Vec::new();

    for rel in rel_paths {
        let abs = repo_root.join(rel);
        if abs.is_file() {
            if let Some((feature, action, crate_dir)) = extract_slab_from_path(&abs) {
                slabs.push(SelectedSlab {
                    feature,
                    action,
                    file: abs,
                    crate_dir,
                });
                continue;
            }
        }
        shared.push(rel.clone());
    }

    if !shared.is_empty() {
        ChangedSelection::SharedFilesChanged(shared)
    } else if slabs.is_empty() {
        ChangedSelection::NoChanges
    } else {
        slabs.sort_by(|a, b| a.file.cmp(&b.file));
        slabs.dedup_by(|a, b| a.file == b.file);
        ChangedSelection::OnlySlabs(slabs)
    }
}

async fn has_cargo_nextest() -> bool {
    Command::new("cargo")
        .args(["nextest", "--version"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await
        .is_ok_and(|s| s.success())
}

fn slab_source_has_colocated_test(content: &str) -> bool {
    let code_lines = strip_rust_file_code_lines(content);
    let has_cfg_test = code_lines.iter().any(|l| l.contains("#[cfg(test)]"));
    if !has_cfg_test {
        return false;
    }
    let test_lines = compute_cfg_test_lines(content);
    code_lines
        .iter()
        .zip(test_lines.iter())
        .any(|(code, &in_test)| {
            in_test
                && (code.contains("#[test]")
                    || code.contains("#[tokio::test]")
                    || code.contains("#[tokio::test("))
        })
}

fn find_untested_selected_slabs(slabs: &[SelectedSlab]) -> Result<Vec<PathBuf>, std::io::Error> {
    let mut untested = Vec::new();
    for slab in slabs {
        let content = fs::read_to_string(&slab.file)?;
        if !slab_source_has_colocated_test(&content) {
            untested.push(slab.file.clone());
        }
    }
    Ok(untested)
}

async fn run_selective_slabs_check(
    app_dir: &Path,
    is_workspace: bool,
    slabs: &[SelectedSlab],
    explain: ExplainMode,
    verbose: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let manifest_path = app_dir.join("Cargo.toml");
    let files: Vec<PathBuf> = slabs.iter().map(|s| s.file.clone()).collect();
    let run_sql = has_sql_schema(app_dir, &files);
    let total_steps = 3 + usize::from(run_sql) + usize::from(explain != ExplainMode::Off);
    let mut step = 1usize;

    // 1. rustfmt --check ONLY on selected slab files
    println!(
        "[{step}/{total_steps}] Checking formatting on {} slab file(s)...",
        files.len()
    );
    let mut rustfmt_cmd = Command::new("rustfmt");
    rustfmt_cmd
        .args(["--edition", "2021", "--check"])
        .args(&files);
    run_checked_command(&mut rustfmt_cmd, "rustfmt --edition 2021 --check").await?;
    step += 1;

    // 2. [security] scan ONLY on selected slab files
    println!(
        "[{step}/{total_steps}] [security] Scanning {} slab file(s)...",
        files.len()
    );
    let mut report = SecurityReport::default();
    for slab in slabs {
        let pkg_name = infer_package_name_raw(&slab.crate_dir.join("Cargo.toml"));
        let tenancy = TenancyConfig::load(&slab.crate_dir);
        scan_rust_file_with_tenancy(
            &slab.file,
            FileArea::Slabs,
            pkg_name.as_deref(),
            tenancy.as_ref(),
            &mut report,
        )?;
    }
    print_security_report(&report, verbose);
    if report.error_count() > 0 {
        return Err(format!(
            "[security] static analyzer failed with {} error(s) and {} warning(s) (hint: run `slabs docs read authentication`)",
            report.error_count(),
            report.warning_count()
        )
        .into());
    }
    step += 1;

    // Offline SQL syntax & schema validation (default whenever migrations/ or schema.sql exists)
    if run_sql {
        println!("[{step}/{total_steps}] [sql] Validating static SQL queries against schema...");
        run_sql_schema_check(app_dir, &files).await?;
        step += 1;
    }

    // Optional SQLite EXPLAIN QUERY PLAN gate
    if explain != ExplainMode::Off {
        println!("[{step}/{total_steps}] [explain] Checking SQLite query plans...");
        run_explain_check(app_dir, &files, explain == ExplainMode::Strict).await?;
        step += 1;
    }

    // Require every targeted slab to contain at least one co-located test before invoking tests
    let untested = find_untested_selected_slabs(slabs)?;
    if !untested.is_empty() {
        let listed = untested
            .iter()
            .map(|p| format!("  - {}", p.display()))
            .collect::<Vec<_>>()
            .join("\n");
        return Err(format!(
            "selective check failed: {} targeted slab(s) lack a co-located test (`#[cfg(test)]` with at least one `#[test]` or `#[tokio::test]`):\n{listed}",
            untested.len()
        )
        .into());
    }

    // 3/4. Targeted tests
    let pairs: Vec<(String, String)> = slabs
        .iter()
        .map(|s| (s.feature.clone(), s.action.clone()))
        .collect();
    let filter_expr = build_nextest_slab_filter(&pairs);

    let mut pkg_names: BTreeSet<String> = BTreeSet::new();
    for slab in slabs {
        if let Some(pkg) = infer_package_name_raw(&slab.crate_dir.join("Cargo.toml")) {
            pkg_names.insert(pkg);
        }
    }

    if has_cargo_nextest().await {
        println!("[{step}/{total_steps}] Running targeted nextest: `{filter_expr}`...");
        let mut test_cmd = Command::new("cargo");
        test_cmd.args(["nextest", "run", "--no-tests=fail"]);
        if manifest_path.exists() {
            test_cmd.arg("--manifest-path").arg(&manifest_path);
        }
        if is_workspace {
            if pkg_names.len() == 1 {
                if let Some(pkg) = pkg_names.iter().next() {
                    test_cmd.args(["-p", pkg]);
                }
            } else {
                test_cmd.arg("--workspace");
            }
        }
        test_cmd.args(["-E", &filter_expr]);
        run_checked_command(&mut test_cmd, "cargo nextest run").await?;
    } else {
        println!(
            "[{step}/{total_steps}] Running targeted cargo test for {} slab(s)...",
            pairs.len()
        );
        for (feature, action) in &pairs {
            let mut test_cmd = Command::new("cargo");
            test_cmd.arg("test");
            if manifest_path.exists() {
                test_cmd.arg("--manifest-path").arg(&manifest_path);
            }
            if is_workspace {
                if pkg_names.len() == 1 {
                    if let Some(pkg) = pkg_names.iter().next() {
                        test_cmd.args(["-p", pkg]);
                    }
                } else {
                    test_cmd.arg("--workspace");
                }
            }
            test_cmd.arg(format!("discovered_slabs::{feature}::{action}"));
            run_checked_command(&mut test_cmd, "cargo test").await?;
        }
    }

    println!(
        "Selective verification passed ({} slab(s) checked).",
        slabs.len()
    );
    Ok(())
}

async fn run_check(app_dir: &Path, opts: &CheckOptions) -> Result<(), Box<dyn std::error::Error>> {
    let manifest_path = app_dir.join("Cargo.toml");
    let is_workspace = opts.workspace || manifest_is_workspace(&manifest_path);

    match &opts.target {
        CheckTarget::Slab(spec) => {
            let (feature, action) = parse_slab_selector(spec)?;
            let selected = locate_single_slab(app_dir, is_workspace, &feature, &action)?;
            return run_selective_slabs_check(
                app_dir,
                is_workspace,
                &[selected],
                opts.explain,
                opts.verbose,
            )
            .await;
        }
        CheckTarget::Changed { base } => {
            let (repo_root, rel_paths) = collect_git_changed_paths(app_dir, base.as_deref())?;
            match classify_changed_paths(&repo_root, &rel_paths) {
                ChangedSelection::NoChanges => {
                    println!("[check --changed] No modified files detected; nothing to verify.");
                    return Ok(());
                }
                ChangedSelection::OnlySlabs(slabs) => {
                    println!(
                        "[check --changed] Only {} slab file(s) changed; running selective verification.",
                        slabs.len()
                    );
                    return run_selective_slabs_check(
                        app_dir,
                        is_workspace,
                        &slabs,
                        opts.explain,
                        opts.verbose,
                    )
                    .await;
                }
                ChangedSelection::SharedFilesChanged(shared) => {
                    let preview: Vec<String> = shared
                        .iter()
                        .take(5)
                        .map(|p| p.display().to_string())
                        .collect();
                    let suffix = if shared.len() > 5 {
                        format!(" (+{} more)", shared.len() - 5)
                    } else {
                        String::new()
                    };
                    println!(
                        "[check --changed] Shared file(s) changed ({}{suffix}); running full check suite.",
                        preview.join(", ")
                    );
                }
            }
        }
        CheckTarget::Full => {}
    }

    let discovered_files = collect_workspace_discovered_rs_files(app_dir)?;
    let run_sql = has_sql_schema(app_dir, &discovered_files);
    let extra_sql = usize::from(run_sql);
    let extra_explain = usize::from(opts.explain != ExplainMode::Off);
    let total_steps = (if opts.no_docs { 4 } else { 6 }) + extra_sql + extra_explain;
    let mut step = 1usize;

    // 1. Formatting (crate/workspace + discovered slabs/ and jobs/)
    println!("[{step}/{total_steps}] Checking formatting...");
    if is_workspace {
        let mut fmt_cmd = Command::new("cargo");
        fmt_cmd.args(["fmt", "--all"]);
        if manifest_path.exists() {
            fmt_cmd.arg("--manifest-path").arg(&manifest_path);
        }
        fmt_cmd.args(["--", "--check"]);
        run_checked_command(&mut fmt_cmd, "cargo fmt --all -- --check").await?;

        if !discovered_files.is_empty() {
            let mut rustfmt_cmd = Command::new("rustfmt");
            rustfmt_cmd
                .args(["--edition", "2021", "--check"])
                .args(&discovered_files);
            run_checked_command(&mut rustfmt_cmd, "rustfmt on discovered slabs/jobs").await?;
        }
    } else {
        run_fmt(app_dir, true).await?;
    }
    step += 1;

    // 2. Static security scan
    println!("[{step}/{total_steps}] [security] Running static security analyzer...");
    let report = scan_security(app_dir, is_workspace)?;
    print_security_report(&report, opts.verbose);
    if report.error_count() > 0 {
        return Err(format!(
            "[security] static analyzer failed with {} error(s) and {} warning(s) (hint: run `slabs docs read authentication`)",
            report.error_count(),
            report.warning_count()
        )
        .into());
    }
    step += 1;

    // Offline SQL syntax & schema validation (default whenever migrations/ or schema.sql exists)
    if run_sql {
        println!("[{step}/{total_steps}] [sql] Validating static SQL queries against schema...");
        run_sql_schema_check(app_dir, &discovered_files).await?;
        step += 1;
    }

    // Optional SQLite EXPLAIN QUERY PLAN check
    if opts.explain != ExplainMode::Off {
        println!("[{step}/{total_steps}] [explain] Checking SQLite query plans...");
        run_explain_check(
            app_dir,
            &discovered_files,
            opts.explain == ExplainMode::Strict,
        )
        .await?;
        step += 1;
    }

    // 3. Clippy
    println!("[{step}/{total_steps}] Running clippy...");
    let mut clippy_cmd = Command::new("cargo");
    clippy_cmd.arg("clippy");
    if manifest_path.exists() {
        clippy_cmd.arg("--manifest-path").arg(&manifest_path);
    }
    if is_workspace {
        clippy_cmd.arg("--workspace");
    }
    clippy_cmd.args(["--all-targets", "--", "-D", "warnings"]);
    run_checked_command(&mut clippy_cmd, "cargo clippy").await?;
    step += 1;

    if !opts.no_docs {
        // 4. Rustdoc
        println!("[{step}/{total_steps}] Building rustdoc...");
        let mut doc_cmd = Command::new("cargo");
        doc_cmd.arg("doc").env("RUSTDOCFLAGS", "-D warnings");
        if manifest_path.exists() {
            doc_cmd.arg("--manifest-path").arg(&manifest_path);
        }
        if is_workspace {
            doc_cmd.arg("--workspace");
        }
        doc_cmd.arg("--no-deps");
        run_checked_command(&mut doc_cmd, "cargo doc").await?;
        step += 1;

        // 5. Doctests
        println!("[{step}/{total_steps}] Running doctests...");
        let mut doctest_cmd = Command::new("cargo");
        doctest_cmd.args(["test", "--doc"]);
        if manifest_path.exists() {
            doctest_cmd.arg("--manifest-path").arg(&manifest_path);
        }
        if is_workspace {
            doctest_cmd.arg("--workspace");
        }
        run_checked_command(&mut doctest_cmd, "cargo test --doc").await?;
        step += 1;
    }

    // 6. Test suite (prefer cargo-nextest when available)
    if has_cargo_nextest().await {
        println!("[{step}/{total_steps}] Running tests with cargo-nextest...");
        let mut test_cmd = Command::new("cargo");
        test_cmd.args(["nextest", "run"]);
        if manifest_path.exists() {
            test_cmd.arg("--manifest-path").arg(&manifest_path);
        }
        if is_workspace {
            test_cmd.arg("--workspace");
        }
        run_checked_command(&mut test_cmd, "cargo nextest run").await?;
    } else {
        println!("[{step}/{total_steps}] Running tests with cargo test...");
        let mut test_cmd = Command::new("cargo");
        test_cmd.arg("test");
        if manifest_path.exists() {
            test_cmd.arg("--manifest-path").arg(&manifest_path);
        }
        if is_workspace {
            test_cmd.arg("--workspace");
        }
        run_checked_command(&mut test_cmd, "cargo test").await?;
    }

    println!("All {total_steps} checks passed.");
    Ok(())
}

// ============================================================================
// CI-time offline SQL schema validator & EXPLAIN QUERY PLAN analyzer
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExtractedSqlQuery {
    line: usize,
    sql: String,
    allow_scan: bool,
    allow_sql: bool,
    chained_binds: Option<usize>,
    executor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SqlSchemaFinding {
    file: PathBuf,
    line: usize,
    error: String,
    query_snippet: String,
}

#[derive(Debug, Default)]
struct SqlSchemaReport {
    queries_checked: usize,
    files_checked: usize,
    findings: Vec<SqlSchemaFinding>,
    schema_drift: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExplainFinding {
    file: PathBuf,
    line: usize,
    plan_detail: String,
    query_snippet: String,
    index_hint: String,
}

#[derive(Debug, Default)]
struct ExplainReport {
    queries_checked: usize,
    files_checked: usize,
    findings: Vec<ExplainFinding>,
}

fn compute_cfg_test_lines(content: &str) -> Vec<bool> {
    let code_lines = strip_rust_file_code_lines(content);
    let mut in_test = Vec::with_capacity(code_lines.len());
    let mut in_cfg_test = false;
    let mut pending_cfg_test = false;
    let mut test_brace_depth: i32 = 0;

    for code in &code_lines {
        if code.contains("#[cfg(test)]") && !in_cfg_test {
            pending_cfg_test = true;
        }
        if pending_cfg_test {
            let (opens, closes, saw_semi) = count_braces_and_semi(code);
            if opens > 0 {
                in_cfg_test = true;
                pending_cfg_test = false;
                test_brace_depth = opens - closes;
                if test_brace_depth <= 0 {
                    in_cfg_test = false;
                    test_brace_depth = 0;
                }
            } else if saw_semi {
                pending_cfg_test = false;
            }
            in_test.push(true);
            continue;
        }
        if in_cfg_test {
            in_test.push(true);
            let (opens, closes, _) = count_braces_and_semi(code);
            test_brace_depth += opens - closes;
            if test_brace_depth <= 0 {
                in_cfg_test = false;
                test_brace_depth = 0;
            }
        } else {
            in_test.push(false);
        }
    }
    in_test
}

fn parse_rust_string_literal(chars: &[char], start: usize) -> Option<(String, usize)> {
    if start >= chars.len() {
        return None;
    }

    // Raw string literal: `r"..."`, `r#"..."#`
    if chars[start] == 'r' {
        let mut hashes = 0usize;
        let mut j = start + 1;
        while j < chars.len() && chars[j] == '#' {
            hashes += 1;
            j += 1;
        }
        if j < chars.len() && chars[j] == '"' {
            let mut out = String::new();
            let mut k = j + 1;
            while k < chars.len() {
                if chars[k] == '"' {
                    let mut matched = 0usize;
                    while matched < hashes
                        && k + 1 + matched < chars.len()
                        && chars[k + 1 + matched] == '#'
                    {
                        matched += 1;
                    }
                    if matched == hashes {
                        return Some((out, k + 1 + hashes));
                    }
                }
                out.push(chars[k]);
                k += 1;
            }
            return None;
        }
    }

    // Normal string literal: `"..."`
    if chars[start] != '"' {
        return None;
    }
    let mut out = String::new();
    let mut i = start + 1;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\\' {
            i += 1;
            if i >= chars.len() {
                return None;
            }
            match chars[i] {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                '\'' => out.push('\''),
                '0' => out.push('\0'),
                '\n' => {
                    while i + 1 < chars.len() && matches!(chars[i + 1], ' ' | '\t') {
                        i += 1;
                    }
                }
                '\r' => {
                    if i + 1 < chars.len() && chars[i + 1] == '\n' {
                        i += 1;
                    }
                    while i + 1 < chars.len() && matches!(chars[i + 1], ' ' | '\t') {
                        i += 1;
                    }
                }
                other => out.push(other),
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            return Some((out, i + 1));
        }
        out.push(ch);
        i += 1;
    }
    None
}

fn skip_rust_ws_and_comments(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() {
        if chars[i].is_whitespace() {
            i += 1;
        } else if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            let mut depth = 1usize;
            i += 2;
            while i < chars.len() && depth > 0 {
                if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
        } else {
            break;
        }
    }
    i
}

fn skip_turbofish(chars: &[char], start: usize) -> usize {
    let i = skip_rust_ws_and_comments(chars, start);
    if i + 2 >= chars.len() || chars[i] != ':' || chars[i + 1] != ':' || chars[i + 2] != '<' {
        return start;
    }
    let mut j = i + 3;
    let mut depth = 1usize;
    while j < chars.len() && depth > 0 {
        match chars[j] {
            '<' => depth += 1,
            '>' => depth -= 1,
            _ => {}
        }
        j += 1;
    }
    j
}

fn skip_first_macro_arg_to_comma(chars: &[char], mut i: usize) -> Option<usize> {
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut brace = 0usize;
    let mut angle = 0usize;
    while i < chars.len() {
        match chars[i] {
            ',' if paren == 0 && bracket == 0 && brace == 0 && angle == 0 => {
                return Some(i + 1);
            }
            ')' if paren == 0 => return None,
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            '{' => brace += 1,
            '}' => brace = brace.saturating_sub(1),
            '<' => angle += 1,
            '>' => angle = angle.saturating_sub(1),
            _ => {}
        }
        i += 1;
    }
    None
}

fn chars_match_prefix(chars: &[char], pos: usize, pattern: &str) -> bool {
    let pat_chars: Vec<char> = pattern.chars().collect();
    if pos + pat_chars.len() > chars.len() {
        return false;
    }
    chars[pos..pos + pat_chars.len()] == pat_chars[..]
}

fn line_has_marker(lines: &[&str], line_no_1based: usize, marker: &str) -> bool {
    let idx = line_no_1based.saturating_sub(1);
    let here = lines.get(idx).is_some_and(|l| l.contains(marker));
    let prev = idx > 0 && lines.get(idx - 1).is_some_and(|l| l.contains(marker));
    here || prev
}

fn line_has_allow_scan(lines: &[&str], line_no_1based: usize) -> bool {
    line_has_marker(lines, line_no_1based, "// slabs:allow-scan:")
}

fn skip_balanced_parens(chars: &[char], open_idx: usize) -> Option<usize> {
    if open_idx >= chars.len() || chars[open_idx] != '(' {
        return None;
    }
    let mut i = open_idx + 1;
    let mut depth = 1usize;
    let mut block_comment_depth = 0usize;
    let mut in_string = false;
    let mut string_escaped = false;
    let mut raw_string_hashes: Option<usize> = None;

    while i < chars.len() && depth > 0 {
        let ch = chars[i];

        if block_comment_depth > 0 {
            if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                block_comment_depth += 1;
                i += 2;
            } else if ch == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                block_comment_depth -= 1;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }

        if let Some(hashes) = raw_string_hashes {
            if ch == '"' {
                let mut matched = 0usize;
                while matched < hashes
                    && i + 1 + matched < chars.len()
                    && chars[i + 1 + matched] == '#'
                {
                    matched += 1;
                }
                if matched == hashes {
                    raw_string_hashes = None;
                    i += 1 + hashes;
                    continue;
                }
            }
            i += 1;
            continue;
        }

        if in_string {
            if string_escaped {
                string_escaped = false;
            } else if ch == '\\' {
                string_escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }

        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }

        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            block_comment_depth = 1;
            i += 2;
            continue;
        }

        if ch == '\'' {
            if i + 2 < chars.len() && chars[i + 1] == '\\' {
                if let Some(end) = chars[i + 2..].iter().position(|&c| c == '\'') {
                    if end <= 6 {
                        i += end + 3;
                        continue;
                    }
                }
            } else if i + 2 < chars.len() && chars[i + 2] == '\'' && chars[i + 1] != '\n' {
                i += 3;
                continue;
            }
        }

        if ch == 'r'
            && (i == 0
                || (!chars[i - 1].is_alphanumeric() && chars[i - 1] != '_')
                || (chars[i - 1] == 'b'
                    && (i == 1 || (!chars[i - 2].is_alphanumeric() && chars[i - 2] != '_'))))
        {
            let mut hashes = 0usize;
            let mut j = i + 1;
            while j < chars.len() && chars[j] == '#' {
                hashes += 1;
                j += 1;
            }
            if j < chars.len() && chars[j] == '"' {
                raw_string_hashes = Some(hashes);
                i = j + 1;
                continue;
            }
        }

        if ch == '"' {
            in_string = true;
            i += 1;
            continue;
        }

        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        i += 1;
    }

    if depth == 0 {
        Some(i)
    } else {
        None
    }
}

fn count_sql_placeholders(sql: &str) -> Option<usize> {
    let chars: Vec<char> = sql.chars().collect();
    let mut i = 0usize;
    let mut positional_count = 0usize;
    let mut max_numbered: Option<usize> = None;

    while i < chars.len() {
        let ch = chars[i];

        // Single-quoted SQL literal `'...'` (with `''` escapes)
        if ch == '\'' {
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if i + 1 < chars.len() && chars[i + 1] == '\'' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }

        // Double-quoted SQL identifier `"..."` (with `""` escapes)
        if ch == '"' {
            i += 1;
            while i < chars.len() {
                if chars[i] == '"' {
                    if i + 1 < chars.len() && chars[i + 1] == '"' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }

        // Backtick-quoted SQL identifier `` `...` ``
        if ch == '`' {
            i += 1;
            while i < chars.len() {
                if chars[i] == '`' {
                    if i + 1 < chars.len() && chars[i + 1] == '`' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }

        // Line comment `-- ...\n`
        if ch == '-' && i + 1 < chars.len() && chars[i + 1] == '-' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }

        // Block comment `/* ... */`
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i < chars.len() {
                if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                    i += 2;
                    break;
                }
                i += 1;
            }
            continue;
        }

        // Named parameters (`:name`, `@name`, `$name` / `$1`), skipping `::` casts
        if matches!(ch, ':' | '@' | '$') {
            if ch == ':' && i + 1 < chars.len() && chars[i + 1] == ':' {
                i += 2;
                continue;
            }
            if i + 1 < chars.len()
                && (chars[i + 1].is_ascii_alphabetic()
                    || chars[i + 1] == '_'
                    || (ch == '$' && chars[i + 1].is_ascii_digit()))
            {
                return None;
            }
            i += 1;
            continue;
        }

        // Positional `?` or numbered `?1`, `?2`, ...
        if ch == '?' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 {
                let digits: String = chars[i + 1..j].iter().collect();
                let idx = digits.parse::<usize>().ok()?;
                if idx == 0 {
                    return None;
                }
                max_numbered = Some(max_numbered.map_or(idx, |m| m.max(idx)));
                i = j;
            } else {
                positional_count += 1;
                i += 1;
            }
            continue;
        }

        i += 1;
    }

    match (max_numbered, positional_count) {
        (Some(_), n) if n > 0 => None,
        (Some(max_idx), 0) => Some(max_idx),
        (None, count) => Some(count),
        _ => None,
    }
}

fn inspect_sql_chain(chars: &[char], query_call_end_idx: usize) -> (Option<usize>, Option<String>) {
    let mut pos = query_call_end_idx;
    let mut bind_count = 0usize;

    loop {
        pos = skip_rust_ws_and_comments(chars, pos);
        if pos >= chars.len() || chars[pos] != '.' {
            return (None, None);
        }
        pos = skip_rust_ws_and_comments(chars, pos + 1);
        let ident_start = pos;
        while pos < chars.len() && (chars[pos].is_ascii_alphanumeric() || chars[pos] == '_') {
            pos += 1;
        }
        if pos == ident_start {
            return (None, None);
        }
        let method: String = chars[ident_start..pos].iter().collect();
        if matches!(
            method.as_str(),
            "if" | "match" | "for" | "while" | "bind_all" | "bind_with"
        ) {
            return (None, None);
        }

        pos = skip_turbofish(chars, pos);
        pos = skip_rust_ws_and_comments(chars, pos);
        if pos >= chars.len() || chars[pos] != '(' {
            return (None, None);
        }
        let open_paren = pos;
        let Some(after_close) = skip_balanced_parens(chars, open_paren) else {
            return (None, None);
        };
        pos = after_close;

        if method == "bind" {
            bind_count += 1;
        } else if matches!(
            method.as_str(),
            "fetch_one" | "fetch_optional" | "fetch_all" | "fetch" | "fetch_many" | "execute"
        ) {
            let executor: String = chars[open_paren + 1..after_close - 1]
                .iter()
                .collect::<String>()
                .trim()
                .to_string();
            let executor = (!executor.is_empty()).then_some(executor);
            return (Some(bind_count), executor);
        }
    }
}

fn line_has_allow_sql(lines: &[&str], line_no_1based: usize) -> bool {
    line_has_marker(lines, line_no_1based, "// slabs:allow-sql:")
}

fn extract_sql_queries_from_source(
    content: &str,
    include_builders: bool,
) -> Vec<ExtractedSqlQuery> {
    let lines: Vec<&str> = content.lines().collect();
    let test_lines = compute_cfg_test_lines(content);
    let chars: Vec<char> = content.chars().collect();
    let mut out = Vec::new();

    let mut i = 0usize;
    let mut line_no = 1usize;
    let mut block_comment_depth = 0usize;
    let mut in_string = false;
    let mut string_escaped = false;
    let mut raw_string_hashes: Option<usize> = None;

    while i < chars.len() {
        let ch = chars[i];
        if ch == '\n' {
            line_no += 1;
            i += 1;
            continue;
        }

        if block_comment_depth > 0 {
            if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                block_comment_depth += 1;
                i += 2;
            } else if ch == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                block_comment_depth -= 1;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }

        if let Some(hashes) = raw_string_hashes {
            if ch == '"' {
                let mut matched = 0usize;
                while matched < hashes
                    && i + 1 + matched < chars.len()
                    && chars[i + 1 + matched] == '#'
                {
                    matched += 1;
                }
                if matched == hashes {
                    raw_string_hashes = None;
                    i += 1 + hashes;
                    continue;
                }
            }
            i += 1;
            continue;
        }

        if in_string {
            if string_escaped {
                string_escaped = false;
            } else if ch == '\\' {
                string_escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }

        // Line comment
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }

        // Block comment start
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            block_comment_depth = 1;
            i += 2;
            continue;
        }

        // Char literal
        if ch == '\'' {
            if i + 2 < chars.len() && chars[i + 1] == '\\' {
                if let Some(end) = chars[i + 2..].iter().position(|&c| c == '\'') {
                    if end <= 6 {
                        i += end + 3;
                        continue;
                    }
                }
            } else if i + 2 < chars.len() && chars[i + 2] == '\'' && chars[i + 1] != '\n' {
                i += 3;
                continue;
            }
        }

        // Raw string start
        if ch == 'r'
            && (i == 0
                || (!chars[i - 1].is_alphanumeric() && chars[i - 1] != '_')
                || (chars[i - 1] == 'b'
                    && (i == 1 || (!chars[i - 2].is_alphanumeric() && chars[i - 2] != '_'))))
        {
            let mut hashes = 0usize;
            let mut j = i + 1;
            while j < chars.len() && chars[j] == '#' {
                hashes += 1;
                j += 1;
            }
            if j < chars.len() && chars[j] == '"' {
                raw_string_hashes = Some(hashes);
                i = j + 1;
                continue;
            }
        }

        // Normal string start
        if ch == '"' {
            in_string = true;
            i += 1;
            continue;
        }

        let in_test = test_lines
            .get(line_no.saturating_sub(1))
            .copied()
            .unwrap_or(false);
        if !in_test {
            let word_start = i == 0 || (!chars[i - 1].is_alphanumeric() && chars[i - 1] != '_');
            if word_start {
                let mut targets: Vec<(&str, bool)> = vec![
                    ("sqlx::query_scalar!", false),
                    ("sqlx::query_scalar", false),
                    ("sqlx::query_as!", true),
                    ("sqlx::query_as", false),
                    ("sqlx::query!", false),
                    ("sqlx::query", false),
                ];
                if include_builders {
                    targets.push(("sqlx::raw_sql", false));
                    targets.push(("QueryBuilder::new", false));
                }

                let mut matched_target: Option<(&str, bool)> = None;
                for (pat, skip_type_arg) in targets {
                    if chars_match_prefix(&chars, i, pat) {
                        let after_idx = i + pat.chars().count();
                        let next_ok = after_idx >= chars.len()
                            || (!chars[after_idx].is_alphanumeric()
                                && chars[after_idx] != '_'
                                && chars[after_idx] != '!');
                        if next_ok {
                            matched_target = Some((pat, skip_type_arg));
                            break;
                        }
                    }
                }

                if let Some((pat, skip_type_arg)) = matched_target {
                    let call_line = line_no;
                    let mut pos = i + pat.chars().count();
                    if !pat.ends_with('!') {
                        pos = skip_turbofish(&chars, pos);
                    }
                    pos = skip_rust_ws_and_comments(&chars, pos);
                    if pos < chars.len() && chars[pos] == '(' {
                        let call_open_paren = pos;
                        pos = skip_rust_ws_and_comments(&chars, pos + 1);
                        if skip_type_arg {
                            if let Some(after_comma) = skip_first_macro_arg_to_comma(&chars, pos) {
                                pos = skip_rust_ws_and_comments(&chars, after_comma);
                            } else {
                                i += pat.chars().count();
                                continue;
                            }
                        }
                        if let Some((sql, end_pos)) = parse_rust_string_literal(&chars, pos) {
                            let literal_newlines =
                                chars[i..pos].iter().filter(|&&c| c == '\n').count();
                            let literal_line = call_line + literal_newlines;
                            let allow_scan = line_has_allow_scan(&lines, call_line)
                                || line_has_allow_scan(&lines, literal_line);
                            let allow_sql = line_has_allow_sql(&lines, call_line)
                                || line_has_allow_sql(&lines, literal_line);
                            let after_lit = skip_rust_ws_and_comments(&chars, end_pos);
                            let after_comma = if after_lit < chars.len() && chars[after_lit] == ','
                            {
                                skip_rust_ws_and_comments(&chars, after_lit + 1)
                            } else {
                                after_lit
                            };
                            let (chained_binds, executor) = if !pat.ends_with('!')
                                && pat.starts_with("sqlx::query")
                                && after_comma < chars.len()
                                && chars[after_comma] == ')'
                            {
                                inspect_sql_chain(&chars, after_comma + 1)
                            } else if let Some(call_end) =
                                skip_balanced_parens(&chars, call_open_paren)
                            {
                                let (_, exec) = inspect_sql_chain(&chars, call_end);
                                (None, exec)
                            } else {
                                (None, None)
                            };
                            out.push(ExtractedSqlQuery {
                                line: call_line,
                                sql,
                                allow_scan,
                                allow_sql,
                                chained_binds,
                                executor,
                            });
                            line_no += chars[i..end_pos].iter().filter(|&&c| c == '\n').count();
                            i = end_pos;
                            continue;
                        }
                    }
                }
            }
        }

        i += 1;
    }

    out
}

fn starts_with_sql_keyword(trimmed: &str, keyword: &str) -> bool {
    let kw_len = keyword.len();
    trimmed.len() > kw_len
        && trimmed
            .get(..kw_len)
            .is_some_and(|p| p.eq_ignore_ascii_case(keyword))
        && trimmed
            .as_bytes()
            .get(kw_len)
            .is_some_and(u8::is_ascii_whitespace)
}

fn strip_leading_sql_line_comments(mut sql: &str) -> &str {
    loop {
        sql = sql.trim_start();
        if let Some(rest) = sql.strip_prefix("--") {
            if let Some(newline_pos) = rest.find('\n') {
                sql = &rest[newline_pos + 1..];
                continue;
            }
            return "";
        }
        return sql;
    }
}

fn normalize_validatable_dml_sql(sql: &str) -> Option<&str> {
    const DML_KEYWORDS: &[&str] = &["SELECT", "WITH", "INSERT", "UPDATE", "DELETE", "REPLACE"];
    let trimmed = sql.trim().trim_end_matches(';').trim();
    if trimmed.is_empty() || trimmed.contains(';') {
        return None;
    }
    let body = strip_leading_sql_line_comments(trimmed);
    if DML_KEYWORDS
        .iter()
        .any(|kw| starts_with_sql_keyword(body, kw))
    {
        Some(trimmed)
    } else {
        None
    }
}

fn is_explainable_read_sql(sql: &str) -> bool {
    let trimmed = sql.trim();
    if trimmed.is_empty() || trimmed.contains(';') {
        return false;
    }
    let body = strip_leading_sql_line_comments(trimmed);
    starts_with_sql_keyword(body, "SELECT") || starts_with_sql_keyword(body, "WITH")
}

fn extract_ephemeral_plan_sources(plan_lines: &[String]) -> BTreeSet<String> {
    let mut ephemeral = BTreeSet::new();
    for line in plan_lines {
        for marker in ["MATERIALIZE ", "CO-ROUTINE "] {
            if let Some((_, rest)) = line.split_once(marker) {
                if let Some(name) = rest.split_whitespace().next() {
                    let clean = name
                        .trim_matches(|c| c == '"' || c == '`' || c == ',' || c == ')')
                        .to_ascii_lowercase();
                    if !clean.is_empty() {
                        ephemeral.insert(clean);
                    }
                }
            }
        }
    }
    ephemeral
}

fn extract_scanned_table(plan_detail: &str) -> Option<String> {
    plan_detail
        .split_once("SCAN ")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .map(|t| {
            t.trim_matches(|c| c == '"' || c == '`' || c == ',' || c == ')')
                .to_ascii_lowercase()
        })
        .filter(|t| !t.is_empty())
}

fn is_full_table_scan(plan_detail: &str, ephemeral_sources: &BTreeSet<String>) -> bool {
    if !plan_detail.contains("SCAN ")
        || plan_detail.contains("USING INDEX")
        || plan_detail.contains("USING COVERING INDEX")
        || plan_detail.contains("USING INTEGER PRIMARY KEY")
        || plan_detail.contains("CONSTANT")
        || plan_detail.contains("SUBQUERY")
    {
        return false;
    }
    if let Some(scanned) = extract_scanned_table(plan_detail) {
        if ephemeral_sources.contains(&scanned) {
            return false;
        }
    }
    true
}

fn suggest_index_hint(plan_detail: &str, sql: &str) -> String {
    let table = plan_detail
        .split_once("SCAN ")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .map(|t| t.trim_matches(|c| c == '"' || c == '`' || c == ',' || c == ')'))
        .filter(|t| !t.is_empty())
        .unwrap_or("<table>");

    let cols = extract_where_columns(sql);
    if cols.is_empty() {
        format!("CREATE INDEX idx_{table}_lookup ON {table}(<columns>);")
    } else {
        let joined_name = cols.join("_");
        let joined_cols = cols.join(", ");
        format!("CREATE INDEX idx_{table}_{joined_name} ON {table}({joined_cols});")
    }
}

fn extract_where_columns(sql: &str) -> Vec<String> {
    let upper = sql.to_ascii_uppercase();
    let Some(where_pos) = find_sql_keyword(&upper, "WHERE") else {
        return Vec::new();
    };
    let rest = &sql[where_pos + 5..];
    let rest_upper = &upper[where_pos + 5..];
    let mut end = rest.len();
    for stop_kw in ["GROUP BY", "ORDER BY", "LIMIT", "HAVING", "UNION"] {
        if let Some(pos) = find_sql_keyword(rest_upper, stop_kw) {
            end = end.min(pos);
        }
    }
    let clause = &rest[..end];
    let tokens = tokenize_sql_words(clause);
    let mut cols = Vec::new();

    for idx in 0..tokens.len() {
        let next = tokens.get(idx + 1).map(String::as_str);
        if matches!(
            next,
            Some("=" | ">" | "<" | ">=" | "<=" | "!=" | "<>" | "IN" | "LIKE" | "IS" | "BETWEEN")
        ) {
            let raw_col = tokens[idx]
                .rsplit('.')
                .next()
                .unwrap_or(&tokens[idx])
                .trim_matches(|c| c == '"' || c == '`');
            let upper_col = raw_col.to_ascii_uppercase();
            if is_valid_sql_identifier(raw_col)
                && !is_sql_keyword(&upper_col)
                && !cols.iter().any(|c: &String| c == raw_col)
            {
                cols.push(raw_col.to_string());
                if cols.len() >= 3 {
                    break;
                }
            }
        }
    }
    cols
}

fn find_sql_keyword(upper_sql: &str, kw: &str) -> Option<usize> {
    let bytes = upper_sql.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = upper_sql[start..].find(kw) {
        let pos = start + rel;
        let before_ok =
            pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric() && bytes[pos - 1] != b'_';
        let after_pos = pos + kw.len();
        let after_ok = after_pos >= bytes.len()
            || (!bytes[after_pos].is_ascii_alphanumeric() && bytes[after_pos] != b'_');
        if before_ok && after_ok {
            return Some(pos);
        }
        start = pos + kw.len();
    }
    None
}

fn tokenize_sql_words(sql: &str) -> Vec<String> {
    let chars: Vec<char> = sql.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() || matches!(ch, ',' | ';') {
            i += 1;
            continue;
        }
        if ch == '\'' {
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if i + 1 < chars.len() && chars[i + 1] == '\'' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            tokens.push("?STR?".to_string());
            continue;
        }
        if matches!(ch, '(' | ')') {
            tokens.push(ch.to_string());
            i += 1;
            continue;
        }
        if matches!(ch, '=' | '<' | '>' | '!') {
            let mut op = String::new();
            op.push(ch);
            if i + 1 < chars.len() && matches!(chars[i + 1], '=' | '>') {
                op.push(chars[i + 1]);
                i += 2;
            } else {
                i += 1;
            }
            tokens.push(op);
            continue;
        }
        if ch.is_alphanumeric() || matches!(ch, '_' | '.' | '"' | '`') {
            let mut word = String::new();
            while i < chars.len()
                && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '.' | '"' | '`'))
            {
                word.push(chars[i]);
                i += 1;
            }
            tokens.push(word);
            continue;
        }
        i += 1;
    }
    tokens
}

fn is_valid_sql_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_sql_keyword(upper: &str) -> bool {
    matches!(
        upper,
        "SELECT"
            | "FROM"
            | "WHERE"
            | "JOIN"
            | "INNER"
            | "LEFT"
            | "RIGHT"
            | "OUTER"
            | "CROSS"
            | "NATURAL"
            | "ON"
            | "AS"
            | "AND"
            | "OR"
            | "NOT"
            | "IN"
            | "IS"
            | "NULL"
            | "TRUE"
            | "FALSE"
            | "ORDER"
            | "GROUP"
            | "BY"
            | "LIMIT"
            | "OFFSET"
            | "HAVING"
            | "UNION"
            | "ALL"
            | "DISTINCT"
            | "INSERT"
            | "INTO"
            | "VALUES"
            | "UPDATE"
            | "SET"
            | "DELETE"
            | "CREATE"
            | "TABLE"
            | "INDEX"
            | "IGNORE"
            | "REPLACE"
            | "ABORT"
            | "ROLLBACK"
            | "FAIL"
            | "CASE"
            | "WHEN"
            | "THEN"
            | "ELSE"
            | "END"
            | "EXISTS"
            | "WITH"
            | "RECURSIVE"
            | "BETWEEN"
            | "LIKE"
            | "RETURNING"
            | "CONFLICT"
            | "DO"
            | "NOTHING"
            | "COALESCE"
            | "COUNT"
            | "LOWER"
            | "UPPER"
            | "LENGTH"
            | "MAX"
            | "MIN"
            | "SUM"
            | "AVG"
    )
}

fn dir_has_sql_files(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.path().is_file() && e.path().extension().and_then(|s| s.to_str()) == Some("sql")
        })
    })
}

fn app_root_for_file(file: &Path, candidate_roots: &[PathBuf]) -> Option<PathBuf> {
    let canonical_file = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let mut best: Option<(usize, PathBuf)> = None;
    for root in candidate_roots {
        let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        if canonical_file.starts_with(&canonical_root) {
            let depth = canonical_root.components().count();
            if best.as_ref().is_none_or(|(d, _)| depth > *d) {
                best = Some((depth, root.clone()));
            }
        }
    }
    if let Some((_, root)) = best {
        return Some(root);
    }
    for ancestor in file.ancestors().skip(1) {
        if dir_has_sql_files(&ancestor.join("migrations")) || ancestor.join("schema.sql").is_file()
        {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}

fn candidate_schema_roots(app_dir: &Path) -> Vec<PathBuf> {
    let mut candidate_roots: Vec<PathBuf> = discover_workspace_member_dirs(app_dir);
    if !candidate_roots.iter().any(|r| r == app_dir) {
        candidate_roots.push(app_dir.to_path_buf());
    }
    candidate_roots.retain(|root| {
        dir_has_sql_files(&root.join("migrations")) || root.join("schema.sql").is_file()
    });
    candidate_roots
}

fn group_files_by_schema_root(
    app_dir: &Path,
    files: &[PathBuf],
) -> BTreeMap<PathBuf, Vec<PathBuf>> {
    let candidate_roots = candidate_schema_roots(app_dir);
    let mut grouped: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for file in files {
        if !file.is_file() {
            continue;
        }
        if let Some(root) = app_root_for_file(file, &candidate_roots) {
            grouped.entry(root).or_default().push(file.clone());
        }
    }
    grouped
}

fn has_sql_schema(app_dir: &Path, files: &[PathBuf]) -> bool {
    !candidate_schema_roots(app_dir).is_empty()
        || !group_files_by_schema_root(app_dir, files).is_empty()
}

fn is_deployed_slabs_env() -> bool {
    std::env::var("SLABS_ENV").is_ok_and(|env| {
        let lower = env.trim().to_ascii_lowercase();
        lower == "staging" || lower == "production"
    })
}

async fn dump_schema_from_migrations(app_dir: &Path) -> Result<String, Box<dyn std::error::Error>> {
    let migrations_dir = app_dir.join("migrations");
    let db = Db::connect("sqlite::memory:").await?;
    db.migrate_dir(&migrations_dir).await?;
    Ok(db.dump_schema_sql().await?)
}

async fn dump_schema_from_url(database_url: &str) -> Result<String, Box<dyn std::error::Error>> {
    match DbEngine::detect(database_url) {
        DbEngine::Sqlite => {
            let db = Db::connect(database_url).await?;
            Ok(db.dump_schema_sql().await?)
        }
        DbEngine::Postgres => Err(
            "PostgreSQL adapter is not enabled in this Slabs release; configure a sqlite:// DATABASE_URL"
                .into(),
        ),
    }
}

async fn open_in_memory_schema_db(root: &Path) -> Result<Option<Db>, Box<dyn std::error::Error>> {
    let migrations_dir = root.join("migrations");
    let schema_path = root.join("schema.sql");

    let db = Db::connect("sqlite::memory:").await?;
    if dir_has_sql_files(&migrations_dir) {
        db.migrate_dir(&migrations_dir).await?;
        Ok(Some(db))
    } else if schema_path.is_file() {
        db.execute_sql_file(&schema_path).await?;
        db.init_system_tables().await?;
        Ok(Some(db))
    } else {
        Ok(None)
    }
}

async fn evaluate_sql_schema_check(
    app_dir: &Path,
    files: &[PathBuf],
) -> Result<SqlSchemaReport, Box<dyn std::error::Error>> {
    let mut report = SqlSchemaReport::default();
    let mut grouped = group_files_by_schema_root(app_dir, files);
    if grouped.is_empty() && files.is_empty() {
        for root in candidate_schema_roots(app_dir) {
            grouped.entry(root).or_default();
        }
    }

    for (root, root_files) in grouped {
        let Some(db) = open_in_memory_schema_db(&root).await? else {
            continue;
        };

        let migrations_dir = root.join("migrations");
        let schema_path = root.join("schema.sql");
        if dir_has_sql_files(&migrations_dir) && schema_path.is_file() {
            let expected = db.dump_schema_sql().await?;
            let actual = fs::read_to_string(&schema_path)?;
            if expected.replace("\r\n", "\n").trim() != actual.replace("\r\n", "\n").trim() {
                report.schema_drift.push(schema_path);
            }
        }

        for file in root_files {
            let content = fs::read_to_string(&file)?;
            report.files_checked += 1;

            let queries = extract_sql_queries_from_source(&content, false);
            for extracted in queries {
                if extracted.allow_sql {
                    continue;
                }
                let Some(sql) = normalize_validatable_dml_sql(&extracted.sql) else {
                    continue;
                };
                report.queries_checked += 1;

                if let Err(err) = db.validate_sql(sql).await {
                    report.findings.push(SqlSchemaFinding {
                        file: file.clone(),
                        line: extracted.line,
                        error: err.to_string(),
                        query_snippet: truncate_str(sql, 96),
                    });
                }

                if let (Some(expected), Some(actual)) =
                    (count_sql_placeholders(sql), extracted.chained_binds)
                {
                    if expected != actual {
                        report.findings.push(SqlSchemaFinding {
                            file: file.clone(),
                            line: extracted.line,
                            error: format!(
                                "SQL query has {expected} placeholder(s) (`?`) but {actual} chained `.bind(...)` call(s)"
                            ),
                            query_snippet: truncate_str(sql, 96),
                        });
                    }
                }
            }
        }
    }

    Ok(report)
}

async fn run_sql_schema_check(
    app_dir: &Path,
    files: &[PathBuf],
) -> Result<(), Box<dyn std::error::Error>> {
    let report = evaluate_sql_schema_check(app_dir, files).await?;

    for finding in &report.findings {
        println!("  [SQL ERR] {}:{}", finding.file.display(), finding.line);
        println!("            error: {}", finding.error);
        println!("            query: {}", finding.query_snippet);
        println!(
            "            fix:   fix the SQL query or schema migration (or add `// slabs:allow-sql: <reason>`)"
        );
        println!("            doc:   Run: slabs docs read sql-and-migrations");
    }

    for drifted in &report.schema_drift {
        println!(
            "  [SCHEMA] {}: out of date with migrations/",
            drifted.display()
        );
        println!("           fix:   run `slabs db dump-schema` to regenerate schema.sql");
        println!("           doc:   Run: slabs docs read sql-and-migrations");
    }

    let total_errors = report.findings.len() + report.schema_drift.len();
    println!(
        "[sql] Validated {} query(ies) across {} file(s): {} error(s)",
        report.queries_checked, report.files_checked, total_errors
    );

    if total_errors > 0 {
        return Err(
            format!(
                "[sql] offline schema validation failed with {total_errors} error(s) (hint: run `slabs docs read sql-and-migrations`)"
            )
            .into(),
        );
    }

    Ok(())
}

async fn evaluate_explain_check(
    app_dir: &Path,
    files: &[PathBuf],
) -> Result<ExplainReport, Box<dyn std::error::Error>> {
    let mut report = ExplainReport::default();
    let grouped = group_files_by_schema_root(app_dir, files);

    for (root, root_files) in grouped {
        let Some(db) = open_in_memory_schema_db(&root).await? else {
            continue;
        };

        for file in root_files {
            let content = fs::read_to_string(&file)?;
            report.files_checked += 1;

            let queries = extract_sql_queries_from_source(&content, false);
            for extracted in queries {
                if !is_explainable_read_sql(&extracted.sql) {
                    continue;
                }
                if extracted.allow_scan {
                    continue;
                }
                report.queries_checked += 1;

                match db.explain_query_plan(&extracted.sql).await {
                    Ok(plan_lines) => {
                        let ephemeral_sources = extract_ephemeral_plan_sources(&plan_lines);
                        for detail in plan_lines {
                            if is_full_table_scan(&detail, &ephemeral_sources) {
                                let hint = suggest_index_hint(&detail, &extracted.sql);
                                report.findings.push(ExplainFinding {
                                    file: file.clone(),
                                    line: extracted.line,
                                    plan_detail: detail,
                                    query_snippet: truncate_str(extracted.sql.trim(), 96),
                                    index_hint: hint,
                                });
                            }
                        }
                    }
                    Err(_err) => {
                        // Skip queries that cannot be explained against the local SQLite schema
                        // (schema errors are reported by `run_sql_schema_check`).
                    }
                }
            }
        }
    }

    Ok(report)
}

async fn run_explain_check(
    app_dir: &Path,
    files: &[PathBuf],
    strict: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let report = evaluate_explain_check(app_dir, files).await?;

    for finding in &report.findings {
        println!("  [SCAN] {}:{}", finding.file.display(), finding.line);
        println!("         plan:  {}", finding.plan_detail);
        println!("         query: {}", finding.query_snippet);
        println!(
            "         fix:   {} (or add `// slabs:allow-scan: <reason>`)",
            finding.index_hint
        );
        println!("         doc:   Run: slabs docs read sqlite-wal");
    }

    println!(
        "[explain] Checked {} read query(ies) across {} file(s): {} full-table SCAN warning(s)",
        report.queries_checked,
        report.files_checked,
        report.findings.len()
    );

    if strict && !report.findings.is_empty() {
        return Err(format!(
            "[explain] failed with {} unannotated full-table SCAN warning(s) (`--strict-explain`; hint: run `slabs docs read sqlite-wal`)",
            report.findings.len()
        )
        .into());
    }

    Ok(())
}

async fn run_doctor(app_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut passed = 0usize;
    let mut warned = 0usize;
    let mut failed = 0usize;

    let mut record = |status: &str, label: &str, detail: &str| {
        println!("[{status}] {label}: {detail}");
        match status {
            "PASS" => passed += 1,
            "WARN" => warned += 1,
            _ => failed += 1,
        }
    };

    // 1. Rust toolchain checks
    match command_first_line("rustc", &["--version"]).await {
        Some(ver) => record("PASS", "rustc", &ver),
        None => record("FAIL", "rustc", "not found in PATH"),
    }

    match command_first_line("cargo", &["nextest", "--version"]).await {
        Some(ver) => record("PASS", "cargo-nextest", &ver),
        None => record(
            "WARN",
            "cargo-nextest",
            "not installed (optional; install via `cargo install cargo-nextest`)",
        ),
    }

    let sqlx_ver = match command_first_line("sqlx", &["--version"]).await {
        Some(ver) => Some(ver),
        None => command_first_line("cargo", &["sqlx", "--version"]).await,
    };
    match sqlx_ver {
        Some(ver) => record("PASS", "sqlx-cli", &ver),
        None => record(
            "WARN",
            "sqlx-cli",
            "not installed (optional; needed only for `slabs db prepare`)",
        ),
    }

    // 2. Cargo.toml unsafe_code = "forbid"
    let manifest_path = app_dir.join("Cargo.toml");
    let is_workspace = manifest_is_workspace(&manifest_path);
    if manifest_path.exists() {
        let workspace_forbids = cargo_toml_forbids_unsafe(&manifest_path);
        if workspace_forbids {
            record(
                "PASS",
                "Cargo.toml unsafe_code",
                "unsafe_code = \"forbid\" configured",
            );
        } else {
            record(
                "FAIL",
                "Cargo.toml unsafe_code",
                "missing `unsafe_code = \"forbid\"` in Cargo.toml",
            );
        }
    } else {
        record(
            "FAIL",
            "Cargo.toml",
            &format!("not found at {}", manifest_path.display()),
        );
    }

    // 3. schema.sql present and non-empty
    let schema_path = app_dir.join("schema.sql");
    if schema_path.is_file() {
        let content = fs::read_to_string(&schema_path).unwrap_or_default();
        if content.trim().is_empty() {
            record("FAIL", "schema.sql", "file exists but is empty");
        } else {
            record(
                "PASS",
                "schema.sql",
                &format!("present ({} bytes)", content.len()),
            );
        }
    } else if is_workspace && !app_dir.join("slabs").is_dir() {
        record(
            "WARN",
            "schema.sql",
            "not present at workspace root (expected inside individual app directories)",
        );
    } else {
        record("FAIL", "schema.sql", "missing; run `slabs db dump-schema`");
    }

    // 4. .dockerignore present
    let dockerignore_path = app_dir.join(".dockerignore");
    if dockerignore_path.is_file() {
        record("PASS", ".dockerignore", "present");
    } else {
        record(
            "WARN",
            ".dockerignore",
            "missing; add `.dockerignore` excluding `.git`, `target`, `.env`, and `*.db`",
        );
    }

    // 4b. Dockerfile hardening check (when Dockerfile exists)
    let dockerfile_path = app_dir.join("Dockerfile");
    if dockerfile_path.is_file() {
        let content = fs::read_to_string(&dockerfile_path).unwrap_or_default();
        let entrypoint_content = fs::read_to_string(app_dir.join("docker-entrypoint.sh")).ok();
        let missing = missing_dockerfile_hardening_tokens(&content, entrypoint_content.as_deref());
        if missing.is_empty() {
            record(
                "PASS",
                "dockerfile-hardening",
                "Dockerfile sets SLABS_ENV=production, SLABS_COOKIE_SECURE=true, --locked, non-root execution, and /health/ready",
            );
        } else {
            record(
                "WARN",
                "dockerfile-hardening",
                &format!(
                    "Dockerfile is missing required hardening settings: {}",
                    missing.join(", ")
                ),
            );
        }
    }

    // 5. SLABS_ENV and SLABS_SECRET_KEY check
    let slabs_env = std::env::var("SLABS_ENV").unwrap_or_else(|_| "development".to_string());
    let env_lower = slabs_env.to_ascii_lowercase();
    if env_lower == "staging" || env_lower == "production" {
        let dev_sentinel = concat!("dev-only-change-me-", "in-production");
        match std::env::var("SLABS_SECRET_KEY") {
            Ok(key) if key.len() >= 32 && !key.contains(dev_sentinel) => record(
                "PASS",
                "SLABS_ENV / SLABS_SECRET_KEY",
                &format!("SLABS_ENV={slabs_env} with valid secret key (>= 32 bytes)"),
            ),
            Ok(key) => record(
                "FAIL",
                "SLABS_ENV / SLABS_SECRET_KEY",
                &format!(
                    "SLABS_ENV={slabs_env} requires a non-default SLABS_SECRET_KEY of at least 32 bytes (got {} bytes)",
                    key.len()
                ),
            ),
            Err(_) => record(
                "FAIL",
                "SLABS_ENV / SLABS_SECRET_KEY",
                &format!("SLABS_ENV={slabs_env} requires SLABS_SECRET_KEY (>= 32 random bytes)"),
            ),
        }
        if let Ok(raw_prev) = std::env::var("SLABS_PREVIOUS_SECRET_KEYS") {
            let prev_keys: Vec<&str> = raw_prev
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            let invalid = prev_keys
                .iter()
                .any(|k| k.len() < 32 || k.contains(dev_sentinel));
            if invalid {
                record(
                    "FAIL",
                    "SLABS_PREVIOUS_SECRET_KEYS",
                    &format!(
                        "SLABS_ENV={slabs_env} requires every SLABS_PREVIOUS_SECRET_KEYS entry to be a non-default secret of at least 32 bytes"
                    ),
                );
            } else if !prev_keys.is_empty() {
                record(
                    "PASS",
                    "SLABS_PREVIOUS_SECRET_KEYS",
                    &format!(
                        "{} previous secret key(s) configured for rotation (>= 32 bytes each)",
                        prev_keys.len()
                    ),
                );
            }
        }
        match std::env::var("SLABS_PUBLIC_URL") {
            Ok(url) if !url.trim().is_empty() => record(
                "PASS",
                "SLABS_PUBLIC_URL",
                &format!("absolute URLs use {}", url.trim()),
            ),
            _ => record(
                "WARN",
                "SLABS_PUBLIC_URL",
                &format!(
                    "not set with SLABS_ENV={slabs_env}: absolute URLs in emails, sitemaps, and canonical links come from each request's Host header, and responses that embed them skip shared caches. Set it to the public origin, such as https://example.com"
                ),
            ),
        }
    } else {
        record(
            "PASS",
            "SLABS_ENV / SLABS_SECRET_KEY",
            &format!(
                "SLABS_ENV={slabs_env} (set SLABS_SECRET_KEY >= 32 bytes in staging/production)"
            ),
        );
    }

    // 5b. Unknown SLABS_* environment variables
    let unknown_env = slabs_core::AppConfig::unknown_slabs_env_vars();
    if unknown_env.is_empty() {
        record(
            "PASS",
            "SLABS_* env vars",
            "no unknown SLABS_* environment variables set",
        );
    } else if env_lower == "staging" || env_lower == "production" {
        record(
            "FAIL",
            "SLABS_* env vars",
            &format!(
                "unknown SLABS_* variable(s) set in {slabs_env}: {} (run `slabs docs read cli-and-env`)",
                unknown_env.join(", ")
            ),
        );
    } else {
        record(
            "WARN",
            "SLABS_* env vars",
            &format!(
                "unknown SLABS_* variable(s) set: {} (will fail boot in staging/production; run `slabs docs read cli-and-env`)",
                unknown_env.join(", ")
            ),
        );
    }

    // 5c. AGENTS.md offline docs discovery tip
    let agents_md_path = app_dir.join("AGENTS.md");
    if agents_md_path.is_file() {
        let agents_md = fs::read_to_string(&agents_md_path).unwrap_or_default();
        if agents_md.contains("slabs docs") {
            record(
                "PASS",
                "AGENTS.md offline docs",
                "references `slabs docs` for version-matched offline documentation",
            );
        } else {
            record(
                "WARN",
                "AGENTS.md offline docs",
                "AGENTS.md does not mention `slabs docs read <topic>`; add it so coding agents discover offline docs",
            );
        }
    }

    // 5d. Mechanical agent guardrails (`clippy.toml` + strict `[lints.clippy]`)
    if app_dir.join("slabs").is_dir() {
        let has_clippy_toml = app_dir.join("clippy.toml").is_file();
        let cargo_toml = fs::read_to_string(app_dir.join("Cargo.toml")).unwrap_or_default();
        let has_strict_lints =
            cargo_toml.contains("unwrap_used") && cargo_toml.contains("disallowed_methods");
        if has_clippy_toml && has_strict_lints {
            record(
                "PASS",
                "clippy guardrails",
                "clippy.toml and strict [lints.clippy] guardrails configured",
            );
        } else {
            record(
                "WARN",
                "clippy guardrails",
                "missing clippy.toml or strict [lints.clippy] guardrails (unwrap_used / disallowed_methods); Run: slabs docs read development",
            );
        }

        // 5e. Bundled agent skills freshness
        let skills_audit = audit_bundled_skills(app_dir);
        if skills_audit.is_clean() {
            record(
                "PASS",
                "agent skills",
                &format!(
                    "all {} bundled skills in .agents/skills/ are present and up to date",
                    BUNDLED_SKILLS.len()
                ),
            );
        } else {
            let mut notes = Vec::new();
            if !skills_audit.missing.is_empty() {
                notes.push(format!("missing: {}", skills_audit.missing.join(", ")));
            }
            if !skills_audit.stale.is_empty() {
                notes.push(format!("out of date: {}", skills_audit.stale.join(", ")));
            }
            if skills_audit.claude_link_missing {
                notes.push(".claude/skills out of sync".to_string());
            }
            record(
                "WARN",
                "agent skills",
                &format!("{}; run `slabs skills sync`", notes.join("; ")),
            );
        }

        // 5f. Bombadil UI property-based spec presence
        let bombadil_specs = list_bombadil_specs(app_dir);
        if bombadil_specs.is_empty() {
            record(
                "WARN",
                "bombadil UI spec",
                "missing tests/bombadil/*.ts; run `slabs verify init` to scaffold browser UI property checks",
            );
        } else {
            record(
                "PASS",
                "bombadil UI spec",
                &format!("found {}", bombadil_specs.join(", ")),
            );
        }

        // 5f2. Stateright formal model presence
        let formal_models = list_formal_models(app_dir);
        if formal_models.is_empty() {
            record(
                "WARN",
                "formal models",
                "no tests/formal_*.rs found (optional; see .agents/skills/verify-model/SKILL.md and run `slabs verify model`)",
            );
        } else {
            let paths: Vec<String> = formal_models
                .iter()
                .map(|m| format!("tests/{m}.rs"))
                .collect();
            record(
                "PASS",
                "formal models",
                &format!("found {}", paths.join(", ")),
            );
        }
    }

    // 5g. Standalone Bombadil binary availability (optional; used by `slabs verify ui`)
    match find_bombadil_binary() {
        Ok(bin) => {
            let ver = command_first_line(&bin.to_string_lossy(), &["--version"])
                .await
                .unwrap_or_else(|| bin.display().to_string());
            record("PASS", "bombadil", &ver);
        }
        Err(_) => record(
            "WARN",
            "bombadil",
            "not installed (optional; needed for `slabs verify ui`; install standalone binary from github.com/antithesishq/bombadil)",
        ),
    }

    // 6. Static security scan summary
    let report = scan_security(app_dir, is_workspace)?;
    let errors = report.error_count();
    let warnings = report.warning_count();
    if errors > 0 {
        record(
            "FAIL",
            "[security] static scan",
            &format!(
                "{errors} error(s), {warnings} warning(s) across {} file(s)",
                report.files_scanned
            ),
        );
        print_security_report(&report, false);
    } else if warnings > 0 {
        record(
            "WARN",
            "[security] static scan",
            &format!(
                "0 errors, {warnings} warning(s) across {} file(s)",
                report.files_scanned
            ),
        );
        print_security_report(&report, false);
    } else {
        record(
            "PASS",
            "[security] static scan",
            &format!(
                "0 errors, 0 warnings across {} file(s)",
                report.files_scanned
            ),
        );
    }

    println!("Doctor summary: {passed} passed, {warned} warnings, {failed} failed.");
    if failed > 0 {
        return Err(format!("slabs doctor found {failed} failing check(s)").into());
    }
    Ok(())
}

async fn command_first_line(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().await.ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .next()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
}

// ============================================================================
// Static security analyzer
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SecurityFinding {
    severity: Severity,
    rule: &'static str,
    file: PathBuf,
    line: usize,
    message: String,
}

#[derive(Debug, Default)]
struct SecurityReport {
    findings: Vec<SecurityFinding>,
    files_scanned: usize,
}

impl SecurityReport {
    fn error_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .count()
    }

    fn warning_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Warning)
            .count()
    }
}

fn rule_guidance(rule: &str) -> (&'static str, &'static str) {
    match rule {
        "sql-injection" => (
            "use parameterized `sqlx::query(...).bind(...)` (or `slabs::db::fts5_query` for FTS5)",
            "sql-and-migrations",
        ),
        "raw-html" => (
            "render untrusted content via `maud!` or `html::render_markdown(&text)` (or annotate `// slabs:allow-raw-html: <reason>`)",
            "html-and-frontend",
        ),
        "assert-sql-safe" => (
            "bind values with `.bind(...)` or build optional clauses with `QueryBuilder`; wrap only SQL assembled from fixed fragments and annotate `// slabs:allow-dynamic-sql: <reason>`",
            "sql-and-migrations",
        ),
        "unsafe-code" => (
            "remove `unsafe` / `allow(unsafe_code)` and set `unsafe_code = \"forbid\"` under `[lints.rust]`",
            "principles",
        ),
        "hardcoded-secret" => (
            "load secrets from environment variables via `AppConfig::from_env` instead of literals",
            "configuration",
        ),
        "panic-hazard" => (
            "propagate failures with `?` returning `SlabResult<T>` instead of `.unwrap()` / `.expect()`",
            "principles",
        ),
        "missing-test" => (
            "add a co-located `#[cfg(test)] mod tests` block using `crate::test_app().await` at the bottom of this slab",
            "development",
        ),
        "master-key-reuse" => (
            "pass a per-endpoint webhook signing secret from config/DB instead of `ctx.config.secret_key`",
            "authentication",
        ),
        "ws-missing-origin-check" => (
            "call `validate_ws_origin(&headers, &ctx.config)?` before upgrading the WebSocket",
            "realtime",
        ),
        "unsafe-blob-response" => (
            "return `blob_meta.into_safe_response(stream)` instead of setting `CONTENT_DISPOSITION` manually",
            "transactions-and-jobs",
        ),
        "template-attr-injection" => (
            "replace dynamic `style=(format!(...))` / `hx-vals=(format!(...))` with static Tailwind classes or serialized JSON",
            "html-and-frontend",
        ),
        "service-worker-origin" => (
            "guard the `fetch` listener with `if (url.origin !== self.location.origin) return;`",
            "deployment",
        ),
        "password-timing-enum" => (
            "call `ctx.auth.verify_password_constant_time(...)` so missing accounts match valid password timing",
            "authentication",
        ),
        "session-fixation" => (
            "call `ctx.auth.rotate_session(...)` or `rotate_session_in_tx(...)` when authenticating",
            "authentication",
        ),
        "possible-idor" => (
            "scope the query by `session.user_id` / tenant ownership (or add `// slabs:allow-unscoped: <reason>`)",
            "authentication",
        ),
        "unscoped-tenant-query" => (
            "filter this tenant-table query by the configured tenant column (or add `// slabs:allow-unscoped: <reason>` right above the query)",
            "multi-tenancy",
        ),
        "missing-auth-guard" => (
            "call `ctx.auth.require_session(&jar).await?` (or `require_admin` / `require_auth`) on line 1, or mark the route `.public()`",
            "authentication",
        ),
        "forbidden-mvc-layout" => (
            "remove MVC layers/registries and place self-contained Transaction Scripts in `slabs/<feature>/<action>.rs` and `jobs/<name>.rs`",
            "directory-structure",
        ),
        "cross-slab-import" => (
            "duplicate small read queries/DTOs locally, or move shared helpers into `slabs/<feature>/_helpers.rs` or `slabs/_layout.rs`",
            "directory-structure",
        ),
        "multi-route-slab" => (
            "split each HTTP endpoint into its own `slabs/<feature>/<action>.rs` file exporting one `SlabDef`",
            "routing-and-slabs",
        ),
        "bare-allow-in-slab" => (
            "fix the underlying lint warning, or if genuinely unavoidable use `#[expect(<lint>, reason = \"...\")]`",
            "principles",
        ),
        "write-on-reader-pool" => (
            "execute single writes on `ctx.db.writer()` or multi-step writes inside `let mut tx = ctx.db.begin().await?;` (`&mut *tx`)",
            "sqlite-wal",
        ),
        "select-on-writer-pool" => (
            "pass `ctx.db.reader()` so concurrent SELECT queries use the 16-connection read pool (or add `// slabs:allow-writer-read: <reason>`)",
            "sqlite-wal",
        ),
        "untransacted-multi-write" => (
            "open `let mut tx = ctx.db.begin().await?;`, run writes on `&mut *tx`, use `enqueue_in_tx`/`dispatch_in_tx`/`record_in_tx`, and commit",
            "transactions-and-jobs",
        ),
        "junk-drawer-module" => (
            "remove junk-drawer `utils`/`common`/`shared`/`misc` modules; duplicate small helpers inside each slab or use `slabs/<feature>/_helpers.rs` / `slabs/_layout.rs`",
            "directory-structure",
        ),
        "oversized-slab" => (
            "keep each slab focused on one HTTP use case (<= 600 non-test lines); split distinct actions into separate slabs or move pure view fragments into `_helpers.rs`",
            "directory-structure",
        ),
        "test-sleep" => (
            "replace fixed test sleeps with `app.advance_time(duration)` (for sessions/cache/delayed jobs) or `slabs::test::eventually(timeout, || async { ... })` (or add `// slabs:allow-test-sleep: <reason>`)",
            "development",
        ),
        "duplicate-route" => (
            "give each discovered slab a unique `(HTTP method, path)` or merge content negotiation (`HtmlOrJson`) into one slab",
            "routing-and-slabs",
        ),
        "sqlite-add-column-fk" => (
            "add the column with `NOT NULL DEFAULT` and no `REFERENCES`, or add a nullable column and backfill it in the same migration",
            "sql-and-migrations",
        ),
        "broken-htmx-target" => (
            "point the HTMX attribute to an existing discovered slab route (prefer typed `routes::<feature>::<action>(...)`) or add `// slabs:allow-htmx-target: <reason>`",
            "html-and-frontend",
        ),
        _ => (
            "review the rule violation and apply the recommended AppCtx helper",
            "principles",
        ),
    }
}

fn format_security_report(report: &SecurityReport, verbose: bool) -> String {
    let mut out = String::new();

    for finding in report
        .findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
    {
        let (fix, doc_topic) = rule_guidance(finding.rule);
        let _ = writeln!(
            out,
            "  [ERR  ] ({}) {}:{}: {}",
            finding.rule,
            finding.file.display(),
            finding.line,
            finding.message
        );
        let _ = writeln!(out, "          fix: {fix}");
        let _ = writeln!(out, "          doc: Run: slabs docs read {doc_topic}");
    }

    if verbose {
        for finding in report
            .findings
            .iter()
            .filter(|f| f.severity == Severity::Warning)
        {
            let (fix, doc_topic) = rule_guidance(finding.rule);
            let _ = writeln!(
                out,
                "  [WARN ] ({}) {}:{}: {}",
                finding.rule,
                finding.file.display(),
                finding.line,
                finding.message
            );
            let _ = writeln!(out, "          fix: {fix}");
            let _ = writeln!(out, "          doc: Run: slabs docs read {doc_topic}");
        }
    } else {
        let mut warnings_by_rule: BTreeMap<&'static str, Vec<&SecurityFinding>> = BTreeMap::new();
        for finding in report
            .findings
            .iter()
            .filter(|f| f.severity == Severity::Warning)
        {
            warnings_by_rule
                .entry(finding.rule)
                .or_default()
                .push(finding);
        }

        for (rule, list) in warnings_by_rule {
            let (fix, doc_topic) = rule_guidance(rule);
            if list.len() <= 3 {
                for finding in list {
                    let _ = writeln!(
                        out,
                        "  [WARN ] ({}) {}:{}: {}",
                        finding.rule,
                        finding.file.display(),
                        finding.line,
                        finding.message
                    );
                    let _ = writeln!(out, "          fix: {fix}");
                    let _ = writeln!(out, "          doc: Run: slabs docs read {doc_topic}");
                }
            } else {
                let examples = list
                    .iter()
                    .take(3)
                    .map(|f| format!("{}:{}", f.file.display(), f.line))
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = writeln!(
                    out,
                    "  [WARN ] ({rule}) {} finding(s) (e.g. {examples}; pass --verbose to list all)",
                    list.len()
                );
                let _ = writeln!(out, "          fix: {fix}");
                let _ = writeln!(out, "          doc: Run: slabs docs read {doc_topic}");
            }
        }
    }

    let _ = writeln!(
        out,
        "[security] Scanned {} file(s): {} error(s), {} warning(s).",
        report.files_scanned,
        report.error_count(),
        report.warning_count()
    );
    out
}

fn print_security_report(report: &SecurityReport, verbose: bool) {
    print!("{}", format_security_report(report, verbose));
}

fn scan_security(
    root: &Path,
    is_workspace: bool,
) -> Result<SecurityReport, Box<dyn std::error::Error>> {
    let mut report = SecurityReport::default();
    let root_manifest = root.join("Cargo.toml");
    let workspace_forbids_unsafe =
        root_manifest.is_file() && cargo_toml_forbids_unsafe(&root_manifest);

    let crate_dirs = if is_workspace {
        discover_workspace_member_dirs(root)
    } else {
        vec![root.to_path_buf()]
    };

    if is_workspace && root_manifest.is_file() {
        scan_cargo_toml(&root_manifest, true, &mut report)?;
    }

    for crate_dir in crate_dirs {
        let manifest = crate_dir.join("Cargo.toml");
        let pkg_name = infer_package_name_raw(&manifest);
        if manifest.is_file() {
            scan_cargo_toml(&manifest, workspace_forbids_unsafe, &mut report)?;
        }
        if crate_dir.join("slabs").is_dir() {
            scan_forbidden_mvc_layout(&crate_dir, &mut report);
            scan_junk_drawer_modules(&crate_dir, &mut report);
        }

        let mut scan_targets: Vec<(PathBuf, FileArea)> = Vec::new();
        for (subdir, area) in [
            ("slabs", FileArea::Slabs),
            ("jobs", FileArea::Jobs),
            ("src", FileArea::Src),
        ] {
            let dir = crate_dir.join(subdir);
            if dir.is_dir() {
                let mut rs_files = Vec::new();
                collect_rs_recursive(&dir, &mut rs_files)?;
                rs_files.sort();
                for path in rs_files {
                    scan_targets.push((path, area));
                }
            }
        }

        let mut slab_files: Vec<PathBuf> = Vec::new();
        let tenancy = TenancyConfig::load(&crate_dir);
        for (file, area) in scan_targets {
            if area == FileArea::Slabs {
                slab_files.push(file.clone());
            }
            scan_rust_file_with_tenancy(
                &file,
                area,
                pkg_name.as_deref(),
                tenancy.as_ref(),
                &mut report,
            )?;
        }
        if !slab_files.is_empty() {
            scan_route_contracts(&crate_dir, &slab_files, &mut report)?;
        }
        scan_migration_sql(&crate_dir, &mut report)?;
    }

    Ok(report)
}

fn scan_migration_sql(
    crate_dir: &Path,
    report: &mut SecurityReport,
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = crate_dir.join("migrations");
    if !dir.is_dir() {
        return Ok(());
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let path = entry?.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("sql") {
            files.push(path);
        }
    }
    files.sort();
    for path in files {
        let content = fs::read_to_string(&path)?;
        report.files_scanned += 1;
        for line in sqlite_add_column_fk_lines(&content) {
            report.findings.push(SecurityFinding {
                severity: Severity::Error,
                rule: "sqlite-add-column-fk",
                file: path.clone(),
                line,
                message: "ADD COLUMN combines REFERENCES with a non-NULL DEFAULT. SQLite 3.46 aborts that statement when the table already has rows and foreign_keys is ON (\"Cannot add a REFERENCES column with non-NULL default value\"). An empty test database hides it.".to_string(),
            });
        }
    }
    Ok(())
}

struct SqlWord<'a> {
    offset: usize,
    text: &'a str,
}

fn sqlite_add_column_fk_lines(sql: &str) -> Vec<usize> {
    let masked = mask_sql_literals_and_comments(sql);
    let mut hits = Vec::new();
    let mut start = 0usize;
    for (index, byte) in masked.bytes().enumerate() {
        if byte == b';' {
            if let Some(line) = forbidden_add_column_line(&masked, start, index) {
                hits.push(line);
            }
            start = index + 1;
        }
    }
    if let Some(line) = forbidden_add_column_line(&masked, start, masked.len()) {
        hits.push(line);
    }
    hits
}

fn forbidden_add_column_line(masked: &str, start: usize, end: usize) -> Option<usize> {
    let statement = &masked[start..end];
    let words = sql_words(statement);
    let mut index = 0;
    while index + 1 < words.len() {
        if words[index].text.eq_ignore_ascii_case("ALTER")
            && words[index + 1].text.eq_ignore_ascii_case("TABLE")
        {
            let add_at = words[index + 2..]
                .iter()
                .position(|word| word.text.eq_ignore_ascii_case("ADD"))?;
            let add_index = index + 2 + add_at;
            let mut column_index = add_index + 1;
            if words
                .get(column_index)
                .is_some_and(|word| word.text.eq_ignore_ascii_case("COLUMN"))
            {
                column_index += 1;
            }
            if references_with_non_null_default(&words[column_index..]) {
                let reference_at = words[column_index..]
                    .iter()
                    .find(|word| word.text.eq_ignore_ascii_case("REFERENCES"))
                    .map_or(words[index].offset, |word| word.offset);
                return Some(line_number_at(&masked[..start + reference_at]));
            }
            return None;
        }
        index += 1;
    }
    None
}

fn references_with_non_null_default(words: &[SqlWord<'_>]) -> bool {
    let has_references = words
        .iter()
        .any(|word| word.text.eq_ignore_ascii_case("REFERENCES"));
    if !has_references {
        return false;
    }
    words.iter().enumerate().any(|(idx, word)| {
        word.text.eq_ignore_ascii_case("DEFAULT")
            && words
                .get(idx + 1)
                .is_none_or(|next| !next.text.eq_ignore_ascii_case("NULL"))
    })
}

fn sql_words(statement: &str) -> Vec<SqlWord<'_>> {
    let bytes = statement.as_bytes();
    let mut words = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_' {
            let start = index;
            index += 1;
            while index < bytes.len()
                && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
            {
                index += 1;
            }
            words.push(SqlWord {
                offset: start,
                text: &statement[start..index],
            });
        } else {
            index += 1;
        }
    }
    words
}

fn line_number_at(prefix: &str) -> usize {
    prefix.bytes().filter(|byte| *byte == b'\n').count() + 1
}

fn mask_sql_literals_and_comments(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'-' && bytes.get(index + 1) == Some(&b'-') {
            while index < bytes.len() && bytes[index] != b'\n' {
                out.push(b' ');
                index += 1;
            }
            continue;
        }
        if bytes[index] == b'/' && bytes.get(index + 1) == Some(&b'*') {
            out.push(b' ');
            out.push(b' ');
            index += 2;
            while index < bytes.len() {
                if bytes[index] == b'*' && bytes.get(index + 1) == Some(&b'/') {
                    out.push(b' ');
                    out.push(b' ');
                    index += 2;
                    break;
                }
                out.push(if bytes[index] == b'\n' { b'\n' } else { b' ' });
                index += 1;
            }
            continue;
        }
        if bytes[index] == b'\'' || bytes[index] == b'"' {
            let quote = bytes[index];
            out.push(b' ');
            index += 1;
            while index < bytes.len() {
                if bytes[index] == quote {
                    if bytes.get(index + 1) == Some(&quote) {
                        out.push(b' ');
                        out.push(b' ');
                        index += 2;
                        continue;
                    }
                    out.push(b' ');
                    index += 1;
                    break;
                }
                out.push(if bytes[index] == b'\n' { b'\n' } else { b' ' });
                index += 1;
            }
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| sql.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileArea {
    Slabs,
    Jobs,
    Src,
}

fn scan_cargo_toml(
    path: &Path,
    workspace_forbids_unsafe: bool,
    report: &mut SecurityReport,
) -> Result<(), Box<dyn std::error::Error>> {
    let content = fs::read_to_string(path)?;
    report.files_scanned += 1;

    let inherits_workspace_lints = cargo_toml_inherits_workspace_lints(&content);
    let has_forbid = cargo_toml_content_forbids_unsafe(&content)
        || (inherits_workspace_lints && workspace_forbids_unsafe);

    if !has_forbid {
        report.findings.push(SecurityFinding {
            severity: Severity::Error,
            rule: "unsafe-code",
            file: path.to_path_buf(),
            line: 1,
            message: "Cargo.toml must set `unsafe_code = \"forbid\"` (or inherit workspace lints that forbid unsafe code)".to_string(),
        });
    }

    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        if let Some(secret_kind) = detect_hardcoded_secret(line, false) {
            report.findings.push(SecurityFinding {
                severity: Severity::Error,
                rule: "hardcoded-secret",
                file: path.to_path_buf(),
                line: idx + 1,
                message: format!("possible hardcoded secret ({secret_kind}) in Cargo.toml"),
            });
        }
    }

    Ok(())
}

const OVERSIZED_SLAB_LINE_LIMIT: usize = 600;

/// Opt-in row-level tenancy guardrail configuration parsed from `[package.metadata.slabs.tenancy]`
/// in an application's `Cargo.toml` paired with `schema.sql`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TenancyConfig {
    column: String,
    tenant_tables: BTreeSet<String>,
}

struct ParsedTenancyMetadata {
    column: String,
    explicit_tables: BTreeSet<String>,
    extra_tables: BTreeSet<String>,
    exempt_tables: BTreeSet<String>,
}

impl TenancyConfig {
    fn load(crate_dir: &Path) -> Option<Self> {
        let manifest_path = crate_dir.join("Cargo.toml");
        let manifest = fs::read_to_string(manifest_path).ok()?;
        let parsed = parse_tenancy_metadata(&manifest)?;

        let mut tenant_tables = if parsed.explicit_tables.is_empty() {
            let schema_path = crate_dir.join("schema.sql");
            fs::read_to_string(schema_path)
                .map(|sql| discover_tenant_tables_from_schema(&sql, &parsed.column))
                .unwrap_or_default()
        } else {
            parsed.explicit_tables
        };
        tenant_tables.extend(parsed.extra_tables);
        for exempt in &parsed.exempt_tables {
            tenant_tables.remove(exempt);
        }

        Some(Self {
            column: parsed.column,
            tenant_tables,
        })
    }
}

fn parse_toml_string_literal(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let quote = trimmed.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = &trimmed[1..];
    let end = rest.find(quote)?;
    Some(rest[..end].trim().to_ascii_lowercase())
}

fn parse_toml_string_array(raw: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '#' {
            for ch in chars.by_ref() {
                if ch == '\n' {
                    break;
                }
            }
            continue;
        }
        if c == '"' || c == '\'' {
            let quote = c;
            let mut buf = String::new();
            for ch in chars.by_ref() {
                if ch == quote {
                    break;
                }
                buf.push(ch);
            }
            let clean = buf.trim().to_ascii_lowercase();
            if !clean.is_empty() {
                out.insert(clean);
            }
        }
    }
    out
}

fn parse_tenancy_metadata(cargo_toml: &str) -> Option<ParsedTenancyMetadata> {
    let mut in_section = false;
    let mut column: Option<String> = None;
    let mut explicit_tables = BTreeSet::new();
    let mut extra_tables = BTreeSet::new();
    let mut exempt_tables = BTreeSet::new();

    let lines: Vec<&str> = cargo_toml.lines().collect();
    let mut idx = 0usize;
    while idx < lines.len() {
        let trimmed = lines[idx].trim();
        if trimmed.starts_with('[') && !trimmed.starts_with("[[") {
            let header = trimmed.split('#').next().unwrap_or("").trim();
            in_section = header == "[package.metadata.slabs.tenancy]";
            idx += 1;
            continue;
        }
        if !in_section || trimmed.is_empty() || trimmed.starts_with('#') {
            idx += 1;
            continue;
        }
        let Some((key, rhs)) = trimmed.split_once('=') else {
            idx += 1;
            continue;
        };
        let key = key.trim();
        let mut value = rhs.trim().to_string();
        if value.starts_with('[') && !value.contains(']') {
            while idx + 1 < lines.len() {
                idx += 1;
                value.push('\n');
                value.push_str(lines[idx]);
                if lines[idx].contains(']') {
                    break;
                }
            }
        }
        match key {
            "column" => {
                if let Some(parsed) = parse_toml_string_literal(&value) {
                    if !parsed.is_empty() {
                        column = Some(parsed);
                    }
                }
            }
            "tables" => explicit_tables.extend(parse_toml_string_array(&value)),
            "extra_tables" => extra_tables.extend(parse_toml_string_array(&value)),
            "exempt_tables" => exempt_tables.extend(parse_toml_string_array(&value)),
            _ => {}
        }
        idx += 1;
    }

    let column = column?;
    Some(ParsedTenancyMetadata {
        column,
        explicit_tables,
        extra_tables,
        exempt_tables,
    })
}

fn discover_tenant_tables_from_schema(schema_sql: &str, column: &str) -> BTreeSet<String> {
    let mut tables = BTreeSet::new();
    let col_lower = column.to_ascii_lowercase();
    for stmt in schema_sql.split(';') {
        let tokens = tokenize_sql_words(stmt);
        let upper: Vec<String> = tokens.iter().map(|t| t.to_ascii_uppercase()).collect();
        let Some(create_pos) = upper.iter().position(|t| t == "CREATE") else {
            continue;
        };
        let mut i = create_pos + 1;
        if upper.get(i).map(String::as_str) == Some("TEMP")
            || upper.get(i).map(String::as_str) == Some("TEMPORARY")
        {
            i += 1;
        }
        if upper.get(i).map(String::as_str) != Some("TABLE") {
            continue;
        }
        i += 1;
        if upper.get(i).map(String::as_str) == Some("IF")
            && upper.get(i + 1).map(String::as_str) == Some("NOT")
            && upper.get(i + 2).map(String::as_str) == Some("EXISTS")
        {
            i += 3;
        }
        let Some(table_name) = tokens.get(i).and_then(|t| clean_sql_table_ident(t)) else {
            continue;
        };
        let Some(open_paren) = stmt.find('(') else {
            continue;
        };
        let Some(close_paren) = stmt.rfind(')') else {
            continue;
        };
        if close_paren <= open_paren {
            continue;
        }
        let body = &stmt[open_paren + 1..close_paren];
        let has_col = body.lines().any(|line| {
            let line = line.split("--").next().unwrap_or("").trim();
            let first = line
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches(|c| matches!(c, '"' | '`' | '[' | ']'))
                .to_ascii_lowercase();
            first == col_lower
        });
        if has_col {
            tables.insert(table_name);
        }
    }
    tables
}

fn sql_mentions_column_ident(sql: &str, column: &str) -> bool {
    let col_lower = column.to_ascii_lowercase();
    tokenize_sql_words(sql).into_iter().any(|token| {
        token.split('.').any(|segment| {
            let clean = segment
                .trim_matches(|c| matches!(c, '"' | '`' | '[' | ']'))
                .to_ascii_lowercase();
            clean == col_lower
        })
    })
}

fn query_has_nearby_allow_unscoped(lines: &[&str], query_line: usize) -> bool {
    let end = query_line.min(lines.len());
    let start = end.saturating_sub(4);
    lines[start..end]
        .iter()
        .any(|line| line.contains("// slabs:allow-unscoped:"))
}

#[cfg(test)]
fn scan_rust_file(
    path: &Path,
    area: FileArea,
    pkg_name: Option<&str>,
    report: &mut SecurityReport,
) -> Result<(), Box<dyn std::error::Error>> {
    scan_rust_file_with_tenancy(path, area, pkg_name, None, report)
}

fn scan_rust_file_with_tenancy(
    path: &Path,
    area: FileArea,
    pkg_name: Option<&str>,
    tenancy: Option<&TenancyConfig>,
    report: &mut SecurityReport,
) -> Result<(), Box<dyn std::error::Error>> {
    let content = fs::read_to_string(path)?;
    report.files_scanned += 1;
    let lines: Vec<&str> = content.lines().collect();
    let code_lines = strip_rust_file_code_lines(&content);

    let is_slabs_html_crate = pkg_name == Some("slabs-html");
    let is_slabs_core_crate = pkg_name == Some("slabs-core");
    let is_service_worker_file =
        path.file_name().and_then(|s| s.to_str()) == Some("service_worker.rs");
    let is_auth_or_web = area == FileArea::Slabs && is_auth_or_web_slab(path);

    let mut in_cfg_test = false;
    let mut pending_cfg_test = false;
    let mut test_brace_depth: i32 = 0;
    let mut has_cfg_test = false;
    let mut non_test_lines: usize = 0;
    let mut ws_upgrade_line: Option<usize> = None;
    let mut has_validate_ws_origin = false;
    let mut has_storage_get = false;
    let mut content_disposition_line: Option<usize> = None;
    let mut has_into_safe_response = false;
    let mut sw_fetch_line: Option<usize> = None;
    let mut sw_has_origin_check = false;

    for (idx, &raw_line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        let code = code_lines.get(idx).map_or("", String::as_str);

        let line_started_in_test = in_cfg_test || pending_cfg_test;

        if code.contains("#[cfg(test)]") {
            has_cfg_test = true;
            if !in_cfg_test {
                pending_cfg_test = true;
            }
        }

        let code_no_comment = strip_line_comment(raw_line);

        if pending_cfg_test {
            let (opens, closes, saw_semi) = count_braces_and_semi(code);
            if opens > 0 {
                in_cfg_test = true;
                pending_cfg_test = false;
                test_brace_depth = opens - closes;
                if test_brace_depth <= 0 {
                    in_cfg_test = false;
                    test_brace_depth = 0;
                }
            } else if saw_semi {
                pending_cfg_test = false;
            }
        } else if in_cfg_test {
            let (opens, closes, _) = count_braces_and_semi(code);
            test_brace_depth += opens - closes;
            if test_brace_depth <= 0 {
                in_cfg_test = false;
                test_brace_depth = 0;
            }
        }

        if !(line_started_in_test || in_cfg_test || pending_cfg_test) {
            non_test_lines += 1;
        }

        if trimmed.starts_with("//") {
            continue;
        }

        // Rule 23: Fixed sleeps inside `#[cfg(test)]` in `slabs/` and `jobs/` (`test-sleep`)
        if in_cfg_test
            && matches!(area, FileArea::Slabs | FileArea::Jobs)
            && (code.contains("tokio::time::sleep(") || code.contains("std::thread::sleep("))
        {
            let allow_marker = "// slabs:allow-test-sleep:";
            let has_allow_here = raw_line.contains(allow_marker);
            let has_allow_prev = idx > 0 && lines[idx - 1].contains(allow_marker);
            if !has_allow_here && !has_allow_prev {
                report.findings.push(SecurityFinding {
                    severity: Severity::Warning,
                    rule: "test-sleep",
                    file: path.to_path_buf(),
                    line: line_no,
                    message: "avoid fixed sleeps in tests; use `app.advance_time(duration)` or `slabs::test::eventually(timeout, || async { ... })` (or add `// slabs:allow-test-sleep: <reason>`)".to_string(),
                });
            }
        }

        // Rule 1: SQL injection risk (`format!(` or `+` inside `sqlx::query*` / `sqlx::raw_sql`)
        for sql_fn in [
            "sqlx::query_scalar",
            "sqlx::query_as",
            "sqlx::query",
            "sqlx::raw_sql",
        ] {
            if let Some(open_paren_end) = find_sql_call_open_paren(code, sql_fn) {
                let arg_slice = extract_call_arg_slice(&code_lines, idx, open_paren_end);
                if has_sql_interpolation(&arg_slice) {
                    report.findings.push(SecurityFinding {
                        severity: Severity::Error,
                        rule: "sql-injection",
                        file: path.to_path_buf(),
                        line: line_no,
                        message: format!(
                            "dynamic SQL construction (`format!(` or `+`) inside `{sql_fn}(...)`; use parameterized `.bind(...)` instead"
                        ),
                    });
                }
            }
        }

        // Rule 2: Raw HTML XSS (`PreEscaped(` outside `#[cfg(test)]` without allow annotation)
        if !in_cfg_test && !is_slabs_html_crate && code.contains(concat!("Pre", "Escaped(")) {
            let allow_marker = "// slabs:allow-raw-html:";
            let has_allow_here = raw_line.contains(allow_marker);
            let has_allow_prev = idx > 0 && lines[idx - 1].contains(allow_marker);
            if !has_allow_here && !has_allow_prev {
                report.findings.push(SecurityFinding {
                    severity: Severity::Error,
                    rule: "raw-html",
                    file: path.to_path_buf(),
                    line: line_no,
                    message: "unannotated `PreEscaped(` outside `#[cfg(test)]`; prefer `html::render_markdown` or add `// slabs:allow-raw-html: <reason>`".to_string(),
                });
            }
        }

        // Rule 24: sqlx's dynamic SQL escape hatch (`AssertSqlSafe(` outside `#[cfg(test)]` without allow annotation)
        if !in_cfg_test && code.contains("AssertSqlSafe(") {
            let allow_marker = "// slabs:allow-dynamic-sql:";
            let has_allow_here = raw_line.contains(allow_marker);
            let has_allow_prev = idx > 0 && lines[idx - 1].contains(allow_marker);
            if !has_allow_here && !has_allow_prev {
                report.findings.push(SecurityFinding {
                    severity: Severity::Error,
                    rule: "assert-sql-safe",
                    file: path.to_path_buf(),
                    line: line_no,
                    message: "unannotated `AssertSqlSafe(` outside `#[cfg(test)]`; bind values with `.bind(...)`, build optional clauses with `QueryBuilder`, or add `// slabs:allow-dynamic-sql: <reason>`".to_string(),
                });
            }
        }

        // Rule 3: Unsafe code (`unsafe {`, `unsafe fn`, `#![allow(unsafe_code)]`)
        if contains_unsafe_pattern(code) {
            report.findings.push(SecurityFinding {
                severity: Severity::Error,
                rule: "unsafe-code",
                file: path.to_path_buf(),
                line: line_no,
                message: "unsafe Rust code or `allow(unsafe_code)` is forbidden in Slabs projects"
                    .to_string(),
            });
        }

        // Rule 4: Hardcoded secrets
        if let Some(secret_kind) = detect_hardcoded_secret(code_no_comment, is_slabs_core_crate) {
            let allow_marker = "// slabs:allow-secret:";
            let has_allow_here = raw_line.contains(allow_marker);
            let has_allow_prev = idx > 0 && lines[idx - 1].contains(allow_marker);
            if !has_allow_here && !has_allow_prev {
                report.findings.push(SecurityFinding {
                    severity: Severity::Error,
                    rule: "hardcoded-secret",
                    file: path.to_path_buf(),
                    line: line_no,
                    message: format!("possible hardcoded secret ({secret_kind})"),
                });
            }
        }

        // Rule 5: Panic hazards (`.unwrap()` or `.expect(` outside `#[cfg(test)]` in `slabs/` and `jobs/`)
        if !in_cfg_test
            && matches!(area, FileArea::Slabs | FileArea::Jobs)
            && (code.contains(".unwrap()") || code.contains(".expect("))
        {
            report.findings.push(SecurityFinding {
                severity: Severity::Error,
                rule: "panic-hazard",
                file: path.to_path_buf(),
                line: line_no,
                message: "avoid `.unwrap()` / `.expect()` outside `#[cfg(test)]` in `slabs/` and `jobs/`; return a `SlabError` with `?`".to_string(),
            });
        }

        // Rule 16: Bare `#[allow(...)]` escape hatches outside `#[cfg(test)]` in `slabs/` and `jobs/`
        if !in_cfg_test
            && matches!(area, FileArea::Slabs | FileArea::Jobs)
            && (code.contains("#[allow(") || code.contains("#![allow("))
            && !contains_unsafe_pattern(code)
        {
            report.findings.push(SecurityFinding {
                severity: Severity::Error,
                rule: "bare-allow-in-slab",
                file: path.to_path_buf(),
                line: line_no,
                message: "bare `#[allow(...)]` suppresses lints in product code instead of fixing the root cause".to_string(),
            });
        }

        // Rule 17: Cross-endpoint & cross-feature imports in discovered slabs
        if !in_cfg_test && area == FileArea::Slabs && is_discovered_slab_file(path) {
            if let Some(offending_path) = detect_cross_slab_import(code) {
                report.findings.push(SecurityFinding {
                    severity: Severity::Error,
                    rule: "cross-slab-import",
                    file: path.to_path_buf(),
                    line: line_no,
                    message: format!(
                        "slab imports `{offending_path}`, coupling endpoints across slabs and breaking parallel isolation"
                    ),
                });
            }
        }

        if !in_cfg_test {
            // Rule 7: Master key reuse in inbound webhook HMAC verification
            for hmac_call in [
                "verify_incoming_hmac_sha256(",
                "verify_signed_timestamped_webhook(",
            ] {
                if let Some(pos) = code.find(hmac_call) {
                    let arg_slice = extract_call_arg_slice(&code_lines, idx, pos + hmac_call.len());
                    if arg_slice.contains("config.secret_key") {
                        report.findings.push(SecurityFinding {
                            severity: Severity::Error,
                            rule: "master-key-reuse",
                            file: path.to_path_buf(),
                            line: line_no,
                            message: "do not pass `config.secret_key` to webhook HMAC verification; use a dedicated webhook signing secret".to_string(),
                        });
                    }
                }
            }

            // Track file-level slab checks
            if area == FileArea::Slabs {
                if ws_upgrade_line.is_none() && code.contains("WebSocketUpgrade") {
                    ws_upgrade_line = Some(line_no);
                }
                if code.contains("validate_ws_origin") {
                    has_validate_ws_origin = true;
                }
                if code.contains(".storage.get") {
                    has_storage_get = true;
                }
                if content_disposition_line.is_none() && code.contains("CONTENT_DISPOSITION") {
                    content_disposition_line = Some(line_no);
                }
                if code.contains("into_safe_response") {
                    has_into_safe_response = true;
                }

                // Rule 10: Template attribute injection (`style=(format!` or `hx-vals=(format!`)
                if code.contains("style=(format!") || code.contains("hx-vals=(format!") {
                    report.findings.push(SecurityFinding {
                        severity: Severity::Warning,
                        rule: "template-attr-injection",
                        file: path.to_path_buf(),
                        line: line_no,
                        message: "avoid `style=(format!(...))` or `hx-vals=(format!(...))` in Maud templates; use fixed CSS classes or JSON serialization".to_string(),
                    });
                }
            }

            // Track service worker fetch origin checks (inside raw JS string literals)
            if is_service_worker_file {
                if sw_fetch_line.is_none()
                    && (raw_line.contains("addEventListener(\"fetch\"")
                        || raw_line.contains("addEventListener('fetch'"))
                {
                    sw_fetch_line = Some(line_no);
                }
                if raw_line.contains("self.location.origin") {
                    sw_has_origin_check = true;
                }
            }

            // Rules 12 & 13: Auth slab password timing enumeration & session fixation warnings
            if is_auth_or_web {
                if code.contains(".verify_password(") {
                    report.findings.push(SecurityFinding {
                        severity: Severity::Warning,
                        rule: "password-timing-enum",
                        file: path.to_path_buf(),
                        line: line_no,
                        message: "prefer `verify_password_constant_time` over `.verify_password(` in auth handlers to prevent login timing enumeration".to_string(),
                    });
                }
                if code.contains(".create_session(") {
                    report.findings.push(SecurityFinding {
                        severity: Severity::Warning,
                        rule: "session-fixation",
                        file: path.to_path_buf(),
                        line: line_no,
                        message: "prefer `rotate_session` or `rotate_session_in_tx` over `.create_session(` in auth handlers to prevent session fixation".to_string(),
                    });
                }
            }
        }
    }

    // Rule 6: Missing co-located tests in `slabs/<feature>/*.rs`
    if area == FileArea::Slabs && is_discovered_slab_file(path) && !has_cfg_test {
        report.findings.push(SecurityFinding {
            severity: Severity::Warning,
            rule: "missing-test",
            file: path.to_path_buf(),
            line: 1,
            message: "slab file is missing a co-located `#[cfg(test)] mod tests` block".to_string(),
        });
    }

    // Rule 22: Oversized slab warning (`oversized-slab`, counts non-test lines only)
    if area == FileArea::Slabs
        && is_discovered_slab_file(path)
        && non_test_lines > OVERSIZED_SLAB_LINE_LIMIT
        && !lines
            .iter()
            .any(|l| l.contains("// slabs:allow-oversized:"))
    {
        report.findings.push(SecurityFinding {
            severity: Severity::Warning,
            rule: "oversized-slab",
            file: path.to_path_buf(),
            line: 1,
            message: format!(
                "slab has {non_test_lines} non-test lines (recommended max {OVERSIZED_SLAB_LINE_LIMIT}); split distinct actions into separate slabs or move pure view fragments into `_helpers.rs`"
            ),
        });
    }

    // Rule 8: WebSocket upgrade missing `validate_ws_origin`
    if area == FileArea::Slabs {
        if let Some(line_no) = ws_upgrade_line {
            if !has_validate_ws_origin {
                report.findings.push(SecurityFinding {
                    severity: Severity::Error,
                    rule: "ws-missing-origin-check",
                    file: path.to_path_buf(),
                    line: line_no,
                    message:
                        "WebSocket slab uses `WebSocketUpgrade` without calling `validate_ws_origin`"
                            .to_string(),
                });
            }
        }
    }

    // Rule 9: Manual `CONTENT_DISPOSITION` on `.storage.get` without `into_safe_response`
    if area == FileArea::Slabs && has_storage_get && !has_into_safe_response {
        if let Some(line_no) = content_disposition_line {
            report.findings.push(SecurityFinding {
                severity: Severity::Warning,
                rule: "unsafe-blob-response",
                file: path.to_path_buf(),
                line: line_no,
                message: "blob response sets `CONTENT_DISPOSITION` manually instead of using `BlobMeta::into_safe_response`".to_string(),
            });
        }
    }

    // Rule 11: Service worker fetch listener missing `self.location.origin` check
    if is_service_worker_file {
        if let Some(line_no) = sw_fetch_line {
            if !sw_has_origin_check {
                report.findings.push(SecurityFinding {
                    severity: Severity::Error,
                    rule: "service-worker-origin",
                    file: path.to_path_buf(),
                    line: line_no,
                    message: "service worker `fetch` listener must check `self.location.origin` before caching or intercepting requests".to_string(),
                });
            }
        }
    }

    // Rule 14 & Rule 15: IDOR ownership heuristic (`possible-idor`) and explicit auth guard or `.public()` (`missing-auth-guard`)
    if area == FileArea::Slabs {
        let route_calls = extract_call_first_string_arg(
            &content,
            &[
                "SlabDef::get",
                "SlabDef::post",
                "SlabDef::put",
                "SlabDef::patch",
                "SlabDef::delete",
            ],
        );
        if !route_calls.is_empty() {
            let non_test_code = non_test_code_string(&content);

            // Rule 14: IDOR ownership heuristic (`possible-idor`) on authenticated parameterized slabs
            if !lines.iter().any(|l| l.contains("// slabs:allow-unscoped:")) {
                let has_param_route = route_calls.iter().any(|(_, p)| route_has_path_param(p));
                if has_param_route {
                    let has_user_auth = non_test_code.contains("require_session")
                        || non_test_code.contains("require_auth");
                    let has_admin_auth = non_test_code.contains("require_admin");
                    if has_user_auth && !has_admin_auth {
                        let sql_queries = extract_sql_queries_from_source(&content, false);
                        if !sql_queries.is_empty() {
                            let (reads, writes) = extract_tables_from_sql_queries(&sql_queries);
                            let touches_domain_table =
                                reads.iter().chain(writes.iter()).any(|table| {
                                    !table.eq_ignore_ascii_case("users")
                                        && !table.to_ascii_lowercase().starts_with("slabs_")
                                });
                            let has_scoping_ident = sql_queries
                                .iter()
                                .any(|q| sql_mentions_scoping_ident(&q.sql));
                            if touches_domain_table && !has_scoping_ident {
                                report.findings.push(SecurityFinding {
                                    severity: Severity::Warning,
                                    rule: "possible-idor",
                                    file: path.to_path_buf(),
                                    line: sql_queries[0].line,
                                    message: "parameterized route queries a domain table without visible ownership/tenant scoping (for example `user_id`, `account_id`, `owner_id`, or `memberships`); verify access control or add `// slabs:allow-unscoped: <reason>`".to_string(),
                                });
                            }
                        }
                    }
                }
            }

            // Rule 16: Opt-in row-level tenancy scoping (`unscoped-tenant-query`)
            if let Some(tenancy) = tenancy {
                let is_explicit_public = non_test_code.contains(".public()");
                if !is_explicit_public && !tenancy.tenant_tables.is_empty() {
                    let sql_queries = extract_sql_queries_from_source(&content, false);
                    for query in &sql_queries {
                        let first_word = tokenize_sql_words(&query.sql)
                            .into_iter()
                            .next()
                            .map(|w| w.to_ascii_uppercase())
                            .unwrap_or_default();
                        if !matches!(first_word.as_str(), "SELECT" | "WITH" | "UPDATE" | "DELETE") {
                            continue;
                        }
                        if sql_mentions_column_ident(&query.sql, &tenancy.column)
                            || query_has_nearby_allow_unscoped(&lines, query.line)
                        {
                            continue;
                        }
                        let (reads, writes) =
                            extract_tables_from_sql_queries(std::slice::from_ref(query));
                        if let Some(table) = reads
                            .iter()
                            .chain(writes.iter())
                            .find(|t| tenancy.tenant_tables.contains(&t.to_ascii_lowercase()))
                        {
                            report.findings.push(SecurityFinding {
                                severity: Severity::Error,
                                rule: "unscoped-tenant-query",
                                file: path.to_path_buf(),
                                line: query.line,
                                message: format!(
                                    "authenticated slab queries tenant-scoped table `{table}` without `{}` predicate; scope the query or add `// slabs:allow-unscoped: <reason>` above it",
                                    tenancy.column
                                ),
                            });
                        }
                    }
                }
            }

            // Rule 15: Explicit auth guard or `.public()` opt-out (`missing-auth-guard`)
            if !lines.iter().any(|l| l.contains("// slabs:allow-public:")) {
                let has_auth_guard = non_test_code.contains("require_session(")
                    || non_test_code.contains("require_admin(")
                    || non_test_code.contains("require_auth(")
                    || non_test_code.contains("require_write_auth(");
                let is_explicit_public = non_test_code.contains(".public()");
                if !has_auth_guard && !is_explicit_public {
                    let line_num = lines
                        .iter()
                        .position(|l| l.contains("SlabDef::"))
                        .map_or(1, |i| i + 1);
                    report.findings.push(SecurityFinding {
                        severity: Severity::Error,
                        rule: "missing-auth-guard",
                        file: path.to_path_buf(),
                        line: line_num,
                        message: "slab neither calls an auth guard (`require_session`, `require_admin`, `require_auth`, `require_write_auth`) nor opts out explicitly with `.public()` (or `// slabs:allow-public: <reason>`)".to_string(),
                    });
                }
            }

            // Rule 18: Single-route-per-slab convention (`multi-route-slab`)
            if is_discovered_slab_file(path) && route_calls.len() > 1 {
                let line_num = lines
                    .iter()
                    .position(|l| l.contains("SlabDef::"))
                    .map_or(1, |i| i + 1);
                report.findings.push(SecurityFinding {
                    severity: Severity::Error,
                    rule: "multi-route-slab",
                    file: path.to_path_buf(),
                    line: line_num,
                    message: format!(
                        "slab file declares {} `SlabDef` routes; one file must own a single endpoint",
                        route_calls.len()
                    ),
                });
            }
        }
    }

    // Rules 19, 20 & 21: SQLite WAL pool & transaction discipline in `slabs/` and `jobs/`
    if matches!(area, FileArea::Slabs | FileArea::Jobs) {
        let sql_queries = extract_sql_queries_from_source(&content, false);
        let non_test_code = non_test_code_string(&content);
        let mut non_tx_write_lines: Vec<usize> = Vec::new();

        for q in &sql_queries {
            let Some(ref exec) = q.executor else {
                continue;
            };
            let uses_reader = exec.contains(".reader()");
            let uses_writer_pool = exec.contains(".writer()") || exec.contains(".pool()");

            if is_write_sql(&q.sql) {
                if uses_reader {
                    report.findings.push(SecurityFinding {
                        severity: Severity::Error,
                        rule: "write-on-reader-pool",
                        file: path.to_path_buf(),
                        line: q.line,
                        message: "SQL write statement executed on `ctx.db.reader()` (read-only SQLite WAL pool)".to_string(),
                    });
                }
                if uses_reader || uses_writer_pool {
                    non_tx_write_lines.push(q.line);
                }
            } else if is_pure_read_sql(&q.sql)
                && uses_writer_pool
                && !line_has_marker(&lines, q.line, "// slabs:allow-writer-read:")
            {
                report.findings.push(SecurityFinding {
                    severity: Severity::Warning,
                    rule: "select-on-writer-pool",
                    file: path.to_path_buf(),
                    line: q.line,
                    message: "read-only query executed on the 1-connection writer pool instead of `ctx.db.reader()`".to_string(),
                });
            }
        }

        let is_endpoint_or_job =
            area == FileArea::Jobs || (area == FileArea::Slabs && is_discovered_slab_file(path));
        if is_endpoint_or_job
            && !lines
                .iter()
                .any(|l| l.contains("// slabs:allow-untransacted:"))
        {
            let has_tx_begin = non_test_code.contains(".db.begin(");
            let has_non_tx_side_effect = non_test_code.contains(".jobs.enqueue(")
                || non_test_code.contains(".jobs.enqueue_with_options(")
                || non_test_code.contains(".webhooks.dispatch(")
                || non_test_code.contains(".audit.record(");

            if non_tx_write_lines.len() >= 2 {
                report.findings.push(SecurityFinding {
                    severity: Severity::Error,
                    rule: "untransacted-multi-write",
                    file: path.to_path_buf(),
                    line: non_tx_write_lines[0],
                    message: format!(
                        "{} SQL write statements execute directly on a pool without an explicit `ctx.db.begin()` `BEGIN IMMEDIATE` transaction",
                        non_tx_write_lines.len()
                    ),
                });
            } else if let Some(&first_write_line) = non_tx_write_lines.first() {
                if has_non_tx_side_effect && !has_tx_begin {
                    report.findings.push(SecurityFinding {
                        severity: Severity::Error,
                        rule: "untransacted-multi-write",
                        file: path.to_path_buf(),
                        line: first_write_line,
                        message: "SQL write runs alongside a non-transactional job/webhook/audit call outside `ctx.db.begin()`, risking split-brain state".to_string(),
                    });
                }
            }
        }
    }

    Ok(())
}

fn scan_forbidden_mvc_layout(crate_dir: &Path, report: &mut SecurityReport) {
    const FORBIDDEN_DIRS: &[&str] = &["models", "controllers", "repositories", "services"];
    for base in [crate_dir.to_path_buf(), crate_dir.join("src")] {
        for dir_name in FORBIDDEN_DIRS {
            let candidate = base.join(dir_name);
            if candidate.is_dir() {
                report.findings.push(SecurityFinding {
                    severity: Severity::Error,
                    rule: "forbidden-mvc-layout",
                    file: candidate,
                    line: 1,
                    message: format!(
                        "forbidden MVC directory `{dir_name}/` breaks Slabs' self-contained Transaction Script isolation"
                    ),
                });
            }
        }
    }
    let central_routes = crate_dir.join("src/routes.rs");
    if central_routes.is_file() {
        report.findings.push(SecurityFinding {
            severity: Severity::Error,
            rule: "forbidden-mvc-layout",
            file: central_routes,
            line: 1,
            message: "central `src/routes.rs` registry is forbidden; `slabs-build` discovers every `slabs/<feature>/<action>.rs` automatically".to_string(),
        });
    }
}

fn scan_junk_drawer_modules(crate_dir: &Path, report: &mut SecurityReport) {
    const JUNK_NAMES: &[&str] = &["utils", "util", "common", "shared", "misc"];

    for base in [crate_dir.join("src"), crate_dir.join("slabs")] {
        if !base.is_dir() {
            continue;
        }
        for name in JUNK_NAMES {
            let dir_candidate = base.join(name);
            if dir_candidate.is_dir() {
                let rel = dir_candidate
                    .strip_prefix(crate_dir)
                    .unwrap_or(&dir_candidate)
                    .display()
                    .to_string();
                report.findings.push(SecurityFinding {
                    severity: Severity::Error,
                    rule: "junk-drawer-module",
                    file: dir_candidate,
                    line: 1,
                    message: format!(
                        "junk-drawer directory `{rel}/` couples unrelated slabs; duplicate small helpers locally or use `slabs/<feature>/_helpers.rs` / `slabs/_layout.rs`"
                    ),
                });
            }
            let file_candidate = base.join(format!("{name}.rs"));
            if file_candidate.is_file() {
                let rel = file_candidate
                    .strip_prefix(crate_dir)
                    .unwrap_or(&file_candidate)
                    .display()
                    .to_string();
                report.findings.push(SecurityFinding {
                    severity: Severity::Error,
                    rule: "junk-drawer-module",
                    file: file_candidate,
                    line: 1,
                    message: format!(
                        "junk-drawer module `{rel}` couples unrelated slabs; duplicate small helpers locally or use `slabs/<feature>/_helpers.rs` / `slabs/_layout.rs`"
                    ),
                });
            }
        }
    }

    let slabs_dir = crate_dir.join("slabs");
    if let Ok(entries) = fs::read_dir(&slabs_dir) {
        let mut feature_dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        feature_dirs.sort();
        for feature_dir in feature_dirs {
            let feature_name = feature_dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            if JUNK_NAMES.contains(&feature_name) {
                continue;
            }
            for name in JUNK_NAMES {
                let dir_candidate = feature_dir.join(name);
                if dir_candidate.is_dir() {
                    let rel = dir_candidate
                        .strip_prefix(crate_dir)
                        .unwrap_or(&dir_candidate)
                        .display()
                        .to_string();
                    report.findings.push(SecurityFinding {
                        severity: Severity::Error,
                        rule: "junk-drawer-module",
                        file: dir_candidate,
                        line: 1,
                        message: format!(
                            "junk-drawer directory `{rel}/` couples unrelated slabs; duplicate small helpers locally or use `slabs/<feature>/_helpers.rs`"
                        ),
                    });
                }
                let file_candidate = feature_dir.join(format!("{name}.rs"));
                if file_candidate.is_file() {
                    let rel = file_candidate
                        .strip_prefix(crate_dir)
                        .unwrap_or(&file_candidate)
                        .display()
                        .to_string();
                    report.findings.push(SecurityFinding {
                        severity: Severity::Error,
                        rule: "junk-drawer-module",
                        file: file_candidate,
                        line: 1,
                        message: format!(
                            "junk-drawer module `{rel}` couples unrelated slabs; duplicate small helpers locally or use `slabs/<feature>/_helpers.rs`"
                        ),
                    });
                }
            }
        }
    }
}

fn normalize_route_for_collision(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed == "/" {
        return "/".to_string();
    }
    let segments: Vec<&str> = trimmed
        .trim_matches('/')
        .split('/')
        .map(|seg| {
            if seg.starts_with("{*") && seg.ends_with('}') {
                "{*}"
            } else if seg.starts_with('{') && seg.ends_with('}') {
                "{}"
            } else {
                seg
            }
        })
        .collect();
    format!("/{}", segments.join("/"))
}

fn route_matches_target(route_path: &str, target_path: &str) -> bool {
    let route_trimmed = route_path.trim().trim_matches('/');
    let target_trimmed = target_path.trim().trim_matches('/');
    if route_trimmed.is_empty() && target_trimmed.is_empty() {
        return true;
    }
    let route_segs: Vec<&str> = if route_trimmed.is_empty() {
        Vec::new()
    } else {
        route_trimmed.split('/').collect()
    };
    let target_segs: Vec<&str> = if target_trimmed.is_empty() {
        Vec::new()
    } else {
        target_trimmed.split('/').collect()
    };

    for (idx, r_seg) in route_segs.iter().enumerate() {
        if r_seg.starts_with("{*") && r_seg.ends_with('}') {
            return idx < target_segs.len();
        }
        let Some(t_seg) = target_segs.get(idx) else {
            return false;
        };
        if r_seg.starts_with('{') && r_seg.ends_with('}') {
            if t_seg.is_empty() {
                return false;
            }
        } else if r_seg != t_seg {
            return false;
        }
    }
    route_segs.len() == target_segs.len()
}

fn is_builtin_or_ignored_htmx_path(path: &str) -> bool {
    matches!(
        path,
        "/health/live" | "/health/ready" | "/manifest.webmanifest" | "/sw.js"
    ) || path.starts_with("/_slabs/")
        || path.starts_with("/assets/")
}

fn extract_static_htmx_targets_from_line(line: &str) -> Vec<(&'static str, &'static str, String)> {
    const ATTRS: &[(&str, &str)] = &[
        ("hx-get=\"", "GET"),
        ("hx-post=\"", "POST"),
        ("hx-put=\"", "PUT"),
        ("hx-patch=\"", "PATCH"),
        ("hx-delete=\"", "DELETE"),
    ];
    let mut found = Vec::new();
    for &(prefix, method) in ATTRS {
        let mut search_from = 0usize;
        while let Some(rel) = line[search_from..].find(prefix) {
            let start = search_from + rel + prefix.len();
            if let Some(end_rel) = line[start..].find('"') {
                let raw_val = &line[start..start + end_rel];
                if raw_val.starts_with('/')
                    && !raw_val.contains('{')
                    && !raw_val.contains('}')
                    && !raw_val.contains('$')
                    && !raw_val.contains('\\')
                {
                    let attr = prefix.trim_end_matches("=\"");
                    found.push((attr, method, raw_val.to_string()));
                }
                search_from = start + end_rel + 1;
            } else {
                break;
            }
        }
    }
    found
}

fn scan_route_contracts(
    crate_dir: &Path,
    slab_files: &[PathBuf],
    report: &mut SecurityReport,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut seen_routes: BTreeMap<(String, String), (PathBuf, String)> = BTreeMap::new();
    let mut registered_routes: Vec<(String, String)> = Vec::new();

    let mut file_contents: Vec<(&PathBuf, String)> = Vec::with_capacity(slab_files.len());
    for file in slab_files {
        let content = fs::read_to_string(file)?;
        if is_discovered_slab_file(file) {
            let calls = extract_call_first_string_arg(
                &content,
                &[
                    "SlabDef::get",
                    "SlabDef::post",
                    "SlabDef::put",
                    "SlabDef::patch",
                    "SlabDef::delete",
                ],
            );
            for (pat, raw_path) in calls {
                let method = match pat.as_str() {
                    "SlabDef::get" => "GET",
                    "SlabDef::post" => "POST",
                    "SlabDef::put" => "PUT",
                    "SlabDef::patch" => "PATCH",
                    "SlabDef::delete" => "DELETE",
                    _ => continue,
                };
                let normalized = normalize_route_for_collision(&raw_path);
                let key = (method.to_string(), normalized);
                if let Some((existing_path, _)) = seen_routes.get(&key) {
                    let existing_rel = existing_path
                        .strip_prefix(crate_dir)
                        .unwrap_or(existing_path)
                        .display()
                        .to_string();
                    let line_num = content
                        .lines()
                        .position(|l| l.contains(&pat))
                        .map_or(1, |i| i + 1);
                    report.findings.push(SecurityFinding {
                        severity: Severity::Error,
                        rule: "duplicate-route",
                        file: file.clone(),
                        line: line_num,
                        message: format!(
                            "duplicate route `{method} {raw_path}` conflicts with `{existing_rel}` and will panic at router startup"
                        ),
                    });
                } else {
                    seen_routes.insert(key, (file.clone(), raw_path.clone()));
                }
                registered_routes.push((method.to_string(), raw_path));
            }
        }
        file_contents.push((file, content));
    }

    if registered_routes.is_empty() {
        return Ok(());
    }

    for (file, content) in &file_contents {
        let test_lines = compute_cfg_test_lines(content);
        let lines: Vec<&str> = content.lines().collect();
        for (idx, &raw_line) in lines.iter().enumerate() {
            let line_no = idx + 1;
            if test_lines.get(idx).copied().unwrap_or(false) || raw_line.trim().starts_with("//") {
                continue;
            }
            let allow_marker = "// slabs:allow-htmx-target:";
            let has_allow = raw_line.contains(allow_marker)
                || (idx > 0 && lines[idx - 1].contains(allow_marker));
            if has_allow {
                continue;
            }
            for (attr, method, raw_url) in extract_static_htmx_targets_from_line(raw_line) {
                let target_path = raw_url.split(['?', '#']).next().unwrap_or(raw_url.as_str());
                if is_builtin_or_ignored_htmx_path(target_path) {
                    continue;
                }
                let matched = registered_routes
                    .iter()
                    .any(|(rm, rp)| rm == method && route_matches_target(rp, target_path));
                if !matched {
                    report.findings.push(SecurityFinding {
                        severity: Severity::Warning,
                        rule: "broken-htmx-target",
                        file: (*file).clone(),
                        line: line_no,
                        message: format!(
                            "HTMX target `{attr}=\"{raw_url}\"` does not match any discovered {method} slab route (prefer typed `routes::<feature>::<action>(...)` or add `// slabs:allow-htmx-target: <reason>`)"
                        ),
                    });
                }
            }
        }
    }

    Ok(())
}

fn detect_cross_slab_import(code: &str) -> Option<String> {
    // 1. Check `discovered_slabs::<segment>` — only `_`-prefixed top-level helpers (e.g. `_layout`) are allowed
    let mut search_from = 0usize;
    while let Some(rel_pos) = code[search_from..].find("discovered_slabs::") {
        let abs_pos = search_from + rel_pos;
        let after = &code[abs_pos + "discovered_slabs::".len()..];
        let trimmed = after.trim_start();
        if let Some(bad) = first_non_helper_import_segment(trimmed) {
            return Some(format!("discovered_slabs::{bad}"));
        }
        search_from = abs_pos + "discovered_slabs::".len();
    }

    // 2. Check `super::<segment>` — allow `super::_<helper>` and `super::super::_<helper>`, forbid sibling actions/features
    let mut pos = 0usize;
    while let Some(rel_pos) = code[pos..].find("super::") {
        let abs_pos = pos + rel_pos;
        let word_boundary = abs_pos == 0
            || !code.as_bytes()[abs_pos - 1].is_ascii_alphanumeric()
                && code.as_bytes()[abs_pos - 1] != b'_';
        pos = abs_pos + "super::".len();
        if !word_boundary {
            continue;
        }
        let mut rest = code[pos..].trim_start();
        let mut prefix = "super::".to_string();
        while let Some(next) = rest.strip_prefix("super::") {
            prefix.push_str("super::");
            rest = next.trim_start();
            pos = code.len().saturating_sub(rest.len());
        }
        if let Some(bad) = first_non_helper_import_segment(rest) {
            return Some(format!("{prefix}{bad}"));
        }
    }

    None
}

fn first_non_helper_import_segment(rest: &str) -> Option<String> {
    if let Some(braced) = rest.strip_prefix('{') {
        let inner = braced.split('}').next().unwrap_or(braced);
        for item in inner.split(',') {
            let seg = item.trim().split("::").next().unwrap_or("").trim();
            if !seg.is_empty() && !seg.starts_with('_') && seg != "self" {
                return Some(seg.to_string());
            }
        }
        return None;
    }

    let ident: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if ident.is_empty() || ident.starts_with('_') || ident == "self" {
        return None;
    }
    Some(ident)
}

fn leading_sql_keyword(sql: &str) -> Option<String> {
    let mut s = sql.trim_start();
    loop {
        if let Some(rest) = s.strip_prefix("--") {
            s = rest
                .split_once('\n')
                .map_or("", |(_, tail)| tail)
                .trim_start();
        } else if let Some(rest) = s.strip_prefix("/*") {
            s = rest
                .split_once("*/")
                .map_or("", |(_, tail)| tail)
                .trim_start();
        } else {
            break;
        }
    }
    let kw: String = s
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect::<String>()
        .to_ascii_uppercase();
    (!kw.is_empty()).then_some(kw)
}

fn is_write_sql(sql: &str) -> bool {
    match leading_sql_keyword(sql).as_deref() {
        Some("INSERT" | "UPDATE" | "DELETE" | "REPLACE") => true,
        Some("WITH") => tokenize_sql_words(sql).into_iter().any(|w| {
            matches!(
                w.to_ascii_uppercase().as_str(),
                "INSERT" | "UPDATE" | "DELETE" | "REPLACE"
            )
        }),
        _ => false,
    }
}

fn is_pure_read_sql(sql: &str) -> bool {
    match leading_sql_keyword(sql).as_deref() {
        Some("SELECT") => true,
        Some("WITH") => !is_write_sql(sql),
        _ => false,
    }
}

fn route_has_path_param(route_path: &str) -> bool {
    if let Some(open) = route_path.find('{') {
        if let Some(close) = route_path[open + 1..].find('}') {
            return close > 0;
        }
    }
    false
}

fn sql_mentions_scoping_ident(sql: &str) -> bool {
    const SCOPING_IDENTS: &[&str] = &[
        "user_id",
        "account_id",
        "organization_id",
        "workspace_id",
        "tenant_id",
        "owner_id",
        "creator_id",
        "author_id",
        "assignee_id",
        "member_id",
        "memberships",
        "organization_members",
        "accesses",
        "upload_owners",
    ];
    tokenize_sql_words(sql).into_iter().any(|token| {
        token.split('.').any(|segment| {
            let clean = segment
                .trim_matches(|c| c == '"' || c == '`')
                .to_ascii_lowercase();
            SCOPING_IDENTS.contains(&clean.as_str())
        })
    })
}

fn is_auth_or_web_slab(path: &Path) -> bool {
    let mut saw_slabs = false;
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp {
            if let Some(s) = os.to_str() {
                if saw_slabs && (s == "auth" || s == "web") {
                    return true;
                }
                if s == "slabs" {
                    saw_slabs = true;
                }
            }
        }
    }
    false
}

fn missing_dockerfile_hardening_tokens(
    content: &str,
    entrypoint_content: Option<&str>,
) -> Vec<&'static str> {
    let active_lines: Vec<&str> = content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let active = active_lines.join("\n");

    let mut missing: Vec<&'static str> = [
        "SLABS_ENV=production",
        "SLABS_COOKIE_SECURE=true",
        "--locked",
        "/health/ready",
    ]
    .into_iter()
    .filter(|token| !active.contains(token))
    .collect();

    let has_non_root_user = active_lines.iter().any(|line| {
        let mut parts = line.split_whitespace();
        let Some(cmd) = parts.next() else {
            return false;
        };
        if !cmd.eq_ignore_ascii_case("USER") {
            return false;
        }
        let Some(target) = parts.next() else {
            return false;
        };
        let user = target.split(':').next().unwrap_or("");
        !user.is_empty() && !user.eq_ignore_ascii_case("root") && user != "0"
    });

    let has_entrypoint_priv_drop = active.contains("docker-entrypoint.sh")
        && entrypoint_content.is_some_and(|script| {
            script.lines().any(|line| {
                let trimmed = line.trim();
                !trimmed.starts_with('#')
                    && (trimmed.contains("setpriv")
                        || trimmed.contains("gosu")
                        || trimmed.contains("su-exec"))
            })
        });

    if !has_non_root_user && !has_entrypoint_priv_drop {
        missing
            .push("non-root USER (or setpriv/gosu/su-exec privilege drop in docker-entrypoint.sh)");
    }

    missing
}

fn is_discovered_slab_file(path: &Path) -> bool {
    let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if file_name == "mod.rs" || file_name.starts_with('_') || file_name.starts_with('.') {
        return false;
    }
    let Some(parent_name) = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
    else {
        return false;
    };
    !parent_name.starts_with('_') && !parent_name.starts_with('.') && parent_name != "slabs"
}

fn cargo_toml_forbids_unsafe(manifest_path: &Path) -> bool {
    fs::read_to_string(manifest_path).is_ok_and(|c| cargo_toml_content_forbids_unsafe(&c))
}

fn cargo_toml_content_forbids_unsafe(content: &str) -> bool {
    let mut in_lints_rust = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') {
            in_lints_rust = trimmed == "[lints.rust]" || trimmed == "[workspace.lints.rust]";
            continue;
        }
        if in_lints_rust {
            if let Some(rest) = trimmed.strip_prefix("unsafe_code") {
                let rest = rest.trim_start();
                if let Some(val) = rest.strip_prefix('=') {
                    let val = val.split('#').next().unwrap_or("").trim();
                    if val == "\"forbid\"" || val == "'forbid'" {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn cargo_toml_inherits_workspace_lints(content: &str) -> bool {
    let mut in_lints = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') {
            in_lints = trimmed == "[lints]";
            continue;
        }
        if in_lints {
            if let Some(rest) = trimmed.strip_prefix("workspace") {
                let rest = rest.trim_start();
                if let Some(val) = rest.strip_prefix('=') {
                    let val = val.split('#').next().unwrap_or("").trim();
                    if val == "true" {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn strip_line_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_string = false;
    let mut escaped = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
        } else if b == b'"' {
            in_string = true;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return &line[..i];
        }
        i += 1;
    }
    line
}

/// Strips Rust comments (`//`, nested `/* ... */`), normal multi-line string literals (`"..."`),
/// and raw multi-line string literals (`r#*"..."#*`), returning one sanitized code string per line
/// so multi-line strings (such as SQL queries with `attempts + 1`) are never mistaken for Rust code.
fn strip_rust_file_code_lines(content: &str) -> Vec<String> {
    let chars: Vec<char> = content.chars().collect();
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut i = 0usize;
    let mut block_comment_depth = 0usize;
    let mut in_string = false;
    let mut string_escaped = false;
    let mut raw_string_hashes: Option<usize> = None;

    while i < chars.len() {
        let ch = chars[i];

        if ch == '\n' {
            lines.push(std::mem::take(&mut current));
            i += 1;
            continue;
        }
        if ch == '\r' {
            i += 1;
            continue;
        }

        if block_comment_depth > 0 {
            if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                block_comment_depth += 1;
                current.push_str("  ");
                i += 2;
            } else if ch == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                block_comment_depth -= 1;
                current.push_str("  ");
                i += 2;
            } else {
                current.push(' ');
                i += 1;
            }
            continue;
        }

        if let Some(hashes) = raw_string_hashes {
            if ch == '"' {
                let mut matched = 0usize;
                while matched < hashes
                    && i + 1 + matched < chars.len()
                    && chars[i + 1 + matched] == '#'
                {
                    matched += 1;
                }
                if matched == hashes {
                    raw_string_hashes = None;
                    for _ in 0..=hashes {
                        current.push(' ');
                    }
                    i += 1 + hashes;
                    continue;
                }
            }
            current.push(' ');
            i += 1;
            continue;
        }

        if in_string {
            if string_escaped {
                string_escaped = false;
            } else if ch == '\\' {
                string_escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            current.push(' ');
            i += 1;
            continue;
        }

        // Line comment
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }

        // Block comment start
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            block_comment_depth = 1;
            current.push_str("  ");
            i += 2;
            continue;
        }

        // Char literal (so '"' does not start a string literal)
        if ch == '\'' {
            if i + 2 < chars.len() && chars[i + 1] == '\\' {
                if let Some(end) = chars[i + 2..].iter().position(|&c| c == '\'') {
                    if end <= 6 {
                        for _ in 0..(end + 3) {
                            current.push(' ');
                        }
                        i += end + 3;
                        continue;
                    }
                }
            } else if i + 2 < chars.len() && chars[i + 2] == '\'' && chars[i + 1] != '\n' {
                current.push_str("   ");
                i += 3;
                continue;
            }
        }

        // Raw string literal start: `r"..."`, `r#"..."#`, `br#"..."#`
        if ch == 'r'
            && (i == 0
                || (!chars[i - 1].is_alphanumeric() && chars[i - 1] != '_')
                || (chars[i - 1] == 'b'
                    && (i == 1 || (!chars[i - 2].is_alphanumeric() && chars[i - 2] != '_'))))
        {
            let mut hashes = 0usize;
            let mut j = i + 1;
            while j < chars.len() && chars[j] == '#' {
                hashes += 1;
                j += 1;
            }
            if j < chars.len() && chars[j] == '"' {
                raw_string_hashes = Some(hashes);
                for _ in i..=j {
                    current.push(' ');
                }
                i = j + 1;
                continue;
            }
        }

        // Normal string literal start
        if ch == '"' {
            in_string = true;
            current.push(' ');
            i += 1;
            continue;
        }

        current.push(ch);
        i += 1;
    }

    if !current.is_empty() || content.ends_with('\n') || lines.is_empty() {
        lines.push(current);
    }
    lines
}

fn count_braces_and_semi(code: &str) -> (i32, i32, bool) {
    let mut opens = 0i32;
    let mut closes = 0i32;
    let mut saw_semi = false;
    for ch in code.chars() {
        match ch {
            '{' => opens += 1,
            '}' => closes += 1,
            ';' => saw_semi = true,
            _ => {}
        }
    }
    (opens, closes, saw_semi)
}

fn extract_call_arg_slice(code_lines: &[String], start_idx: usize, start_col: usize) -> String {
    let mut collected = String::new();
    let mut depth = 1i32;
    let end_idx = (start_idx + 20).min(code_lines.len());

    for (offset, code) in code_lines[start_idx..end_idx].iter().enumerate() {
        let segment = if offset == 0 {
            code.get(start_col..).unwrap_or("")
        } else {
            code.as_str()
        };
        for ch in segment.chars() {
            match ch {
                '(' => {
                    depth += 1;
                    collected.push(ch);
                }
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return collected;
                    }
                    collected.push(ch);
                }
                _ => collected.push(ch),
            }
        }
        collected.push(' ');
    }
    collected
}

fn has_sql_interpolation(code_arg: &str) -> bool {
    code_arg.contains("format!(") || code_arg.contains('+')
}

fn contains_unsafe_pattern(code: &str) -> bool {
    let allow_inner = concat!("#![allow(", "unsafe_code)]");
    let allow_outer = concat!("#[allow(", "unsafe_code)]");
    if code.contains(allow_inner) || code.contains(allow_outer) {
        return true;
    }

    let unsafe_kw = concat!("un", "safe");
    let bytes = code.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = code[start..].find(unsafe_kw) {
        let pos = start + rel;
        let before_ok =
            pos == 0 || !(bytes[pos - 1].is_ascii_alphanumeric() || bytes[pos - 1] == b'_');
        let after = &code[pos + unsafe_kw.len()..];
        if before_ok {
            let trimmed_after = after.trim_start();
            if trimmed_after.starts_with('{')
                || trimmed_after.starts_with("fn ")
                || trimmed_after.starts_with("fn\t")
            {
                return true;
            }
        }
        start = pos + unsafe_kw.len();
    }
    false
}

fn detect_hardcoded_secret(line: &str, skip_dev_sentinel: bool) -> Option<&'static str> {
    let stripe_live = concat!("sk_", "live_");
    let pem_begin = concat!("-----", "BEGIN ");
    let dev_sentinel = concat!("dev-only-change-me-", "in-production");

    if line.contains(stripe_live) {
        return Some("Stripe live secret key");
    }
    if line.contains(pem_begin) {
        return Some("PEM private key block");
    }
    if !skip_dev_sentinel && line.contains(dev_sentinel) {
        return Some("hardcoded development fallback secret");
    }
    if contains_resend_api_key(line) {
        return Some("Resend API key");
    }
    None
}

fn find_sql_call_open_paren(code: &str, sql_fn: &str) -> Option<usize> {
    let bytes = code.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = code[start..].find(sql_fn) {
        let pos = start + rel;
        let mut i = pos + sql_fn.len();
        // Ensure we didn't match a prefix of a longer identifier (e.g. `sqlx::query` inside `sqlx::query_as`)
        if i < bytes.len()
            && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'!')
        {
            start = i;
            continue;
        }
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        // Skip optional turbofish `::<...>`
        if bytes.get(i..i + 3) == Some(b"::<") {
            i += 3;
            let mut angle_depth = 1usize;
            while i < bytes.len() && angle_depth > 0 {
                match bytes[i] {
                    b'<' => angle_depth += 1,
                    b'>' => angle_depth -= 1,
                    _ => {}
                }
                i += 1;
            }
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
        }
        if bytes.get(i) == Some(&b'(') {
            return Some(i + 1);
        }
        start = pos + sql_fn.len();
    }
    None
}

fn contains_resend_api_key(line: &str) -> bool {
    let bytes = line.as_bytes();
    let prefix = concat!("re", "_");
    let mut start = 0usize;
    while let Some(rel) = line[start..].find(prefix) {
        let pos = start + rel;
        let quote_preceded = pos > 0 && (bytes[pos - 1] == b'"' || bytes[pos - 1] == b'\'');
        if quote_preceded {
            let tail = &bytes[pos + prefix.len()..];
            let token_len = tail
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_' || **b == b'-')
                .count();
            let token = &tail[..token_len];
            let has_upper_or_digit = token
                .iter()
                .any(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
            if token_len >= 20 && has_upper_or_digit {
                return true;
            }
        }
        start = pos + prefix.len();
    }
    false
}

async fn run_checked_command(
    cmd: &mut Command,
    label: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let status = cmd.status().await?;
    if !status.success() {
        return Err(format!("{label} failed with status {status}").into());
    }
    Ok(())
}

fn manifest_is_workspace(manifest_path: &Path) -> bool {
    fs::read_to_string(manifest_path)
        .is_ok_and(|content| content.lines().any(|line| line.trim() == "[workspace]"))
}

fn discover_workspace_member_dirs(root: &Path) -> Vec<PathBuf> {
    let manifest_path = root.join("Cargo.toml");
    if manifest_path.is_file() {
        let output = std::process::Command::new("cargo")
            .args([
                "metadata",
                "--no-deps",
                "--format-version",
                "1",
                "--manifest-path",
            ])
            .arg(&manifest_path)
            .output();
        if let Ok(out) = output {
            if out.status.success() {
                if let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                    if let Some(packages) = json.get("packages").and_then(|v| v.as_array()) {
                        let mut dirs: Vec<PathBuf> = packages
                            .iter()
                            .filter_map(|p| p.get("manifest_path").and_then(|m| m.as_str()))
                            .filter_map(|p| Path::new(p).parent().map(Path::to_path_buf))
                            .collect();
                        dirs.sort();
                        dirs.dedup();
                        if !dirs.is_empty() {
                            return dirs;
                        }
                    }
                }
            }
        }
    }

    // Fallback for directories outside a valid Cargo metadata environment
    let mut dirs = vec![root.to_path_buf()];
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if name.starts_with('.') || name == "target" {
                continue;
            }
            if path.join("Cargo.toml").exists() {
                dirs.push(path);
            }
        }
    }
    dirs.sort();
    dirs.dedup();
    dirs
}

fn collect_workspace_discovered_rs_files(
    root: &Path,
) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let mut files = collect_discovered_rs_files(root)?;
    for member_dir in discover_workspace_member_dirs(root) {
        files.extend(collect_discovered_rs_files(&member_dir)?);
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn collect_discovered_rs_files(app_dir: &Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let mut files = Vec::new();
    for root in [app_dir.join("slabs"), app_dir.join("jobs")] {
        if root.is_dir() {
            collect_rs_recursive(&root, &mut files)?;
        }
    }
    files.sort();
    Ok(files)
}

fn collect_rs_recursive(
    dir: &Path,
    out: &mut Vec<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_rs_recursive(&path, out)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(path);
        }
    }
    Ok(())
}

async fn run_tailwind(app_dir: &Path, watch: bool) -> Result<(), Box<dyn std::error::Error>> {
    let (input, output) = ensure_tailwind_paths(app_dir)?;
    let mut cmd = Command::new("tailwindcss");
    cmd.arg("-i").arg(&input).arg("-o").arg(&output);
    if watch {
        cmd.arg("--watch");
    } else {
        cmd.arg("--minify");
    }
    let status = cmd.status().await.map_err(|e| {
        format!(
            "failed to launch standalone `tailwindcss` binary ({e}). Install via `mise use github:tailwindlabs/tailwindcss`."
        )
    })?;
    if !status.success() {
        return Err(format!("tailwindcss exited with status {status}").into());
    }
    println!("Compiled Tailwind CSS -> {}", output.display());
    Ok(())
}

#[derive(Debug)]
struct DiscoveredCliJob {
    name: String,
    file: PathBuf,
    scheduled: bool,
}

fn discover_cli_jobs(app_dir: &Path) -> Result<Vec<DiscoveredCliJob>, Box<dyn std::error::Error>> {
    let jobs_dir = app_dir.join("jobs");
    if !jobs_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut files: Vec<PathBuf> = fs::read_dir(&jobs_dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension().and_then(|e| e.to_str()) == Some("rs")
                && p.file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s != "mod" && !s.starts_with('_'))
        })
        .collect();
    files.sort();

    let mut out = Vec::new();
    for file in files {
        let src = fs::read_to_string(&file)?;
        let stem = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        let registered_name = extract_call_first_string_arg(&src, &["JobDef::new"])
            .into_iter()
            .next()
            .map_or(stem, |(_, name)| name);
        let non_test = non_test_code_string(&src);
        let has_schedule = non_test.contains("pub fn schedule(");
        out.push(DiscoveredCliJob {
            name: registered_name,
            file,
            scheduled: has_schedule,
        });
    }
    Ok(out)
}

fn validate_job_run_request(
    app_dir: &Path,
    name: &str,
    payload: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("job name must not be empty".into());
    }
    let parsed: serde_json::Value =
        serde_json::from_str(payload).map_err(|e| format!("invalid --payload JSON: {e}"))?;
    let canonical_payload = serde_json::to_string(&parsed)?;

    let jobs = discover_cli_jobs(app_dir)?;
    if trimmed != "slabs.deliver_webhook"
        && !jobs.is_empty()
        && !jobs.iter().any(|j| j.name == trimmed)
    {
        let available = jobs
            .iter()
            .map(|j| j.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "unknown job `{trimmed}` under {}/jobs/ (available: {available})",
            app_dir.display()
        )
        .into());
    }
    Ok(canonical_payload)
}

async fn run_job_cli(
    app_dir: &Path,
    name: &str,
    payload: &str,
    package: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let canonical_payload = validate_job_run_request(app_dir, name, payload)?;
    let pkg = match package {
        Some(p) => {
            validate_app_name(&p)?;
            p
        }
        None => infer_package_name(app_dir)?,
    };

    let status = Command::new("cargo")
        .args(["run", "-p", &pkg])
        .current_dir(app_dir)
        .env("SLABS_RUN_JOB", name.trim())
        .env("SLABS_RUN_JOB_PAYLOAD", &canonical_payload)
        .status()
        .await?;

    if !status.success() {
        return Err(format!(
            "`slabs job run {}` failed with status {status}",
            name.trim()
        )
        .into());
    }
    Ok(())
}

async fn run_dev(
    app_dir: &Path,
    package: Option<String>,
    bind: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let pkg = match package {
        Some(p) => {
            validate_app_name(&p)?;
            p
        }
        None => infer_package_name(app_dir)?,
    };

    // 1. Only run Tailwind when the app uses `assets/input.css`; otherwise serve plain CSS directly
    let tw_child = if app_dir.join("assets/input.css").is_file() {
        let _ = run_tailwind(app_dir, false).await;
        let (input, output) = ensure_tailwind_paths(app_dir)?;
        let child = Command::new("tailwindcss")
            .arg("-i")
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .arg("--watch")
            .kill_on_drop(true)
            .spawn()
            .ok();

        if child.is_some() {
            println!(
                "[slabs dev] tailwind --watch running on {}",
                input.display()
            );
        } else {
            eprintln!("[slabs dev] warning: `tailwindcss` binary not found; skipping CSS watch");
        }
        child
    } else {
        println!(
            "[slabs dev] plain CSS mode (no assets/input.css); serving assets/styles/*.css directly"
        );
        None
    };
    let mut tw_child = tw_child;

    // 3. Prefer `cargo watch` if installed, otherwise `cargo run`
    let has_cargo_watch = Command::new("cargo")
        .args(["watch", "--version"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await
        .is_ok_and(|s| s.success());

    let mut app_cmd = Command::new("cargo");
    app_cmd.current_dir(app_dir);
    if has_cargo_watch {
        println!("[slabs dev] starting `{pkg}` with `cargo watch` (auto-reloads on .rs edits)");
        app_cmd.args([
            "watch",
            "-q",
            "-w",
            &app_dir.to_string_lossy(),
            "-x",
            &format!("run -p {pkg}"),
        ]);
    } else {
        println!(
            "[slabs dev] starting `{pkg}` with `cargo run` (install `cargo-watch` for Rust auto-reload)"
        );
        app_cmd.args(["run", "-p", &pkg]);
    }

    if let Some(addr) = bind {
        app_cmd.env("SLABS_BIND", addr);
    }

    let mut app_child = app_cmd.kill_on_drop(true).spawn()?;

    tokio::select! {
        status = app_child.wait() => {
            if let Ok(s) = status {
                println!("[slabs dev] app exited with {s}");
            }
        }
        _ = tokio::signal::ctrl_c() => {
            println!("\n[slabs dev] shutting down...");
        }
    }

    let _ = app_child.kill().await;
    if let Some(ref mut tw) = tw_child {
        let _ = tw.kill().await;
    }

    Ok(())
}

// ============================================================================
// Ephemeral seeded preview sandbox (`slabs dev --ephemeral`)
// ============================================================================

#[derive(Debug, Clone)]
struct EphemeralSandbox {
    root_dir: PathBuf,
    db_path: PathBuf,
    storage_dir: PathBuf,
    seeded: bool,
}

#[derive(Debug)]
struct SandboxDirGuard(PathBuf);

impl Drop for SandboxDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
fn set_dir_private_if_unix(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)?.permissions();
    perms.set_mode(0o700);
    fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
fn set_dir_private_if_unix(_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

fn new_ephemeral_sandbox_dir() -> PathBuf {
    let generated = slabs_core::id::new("e");
    let ulid_part = generated.strip_prefix("e_").unwrap_or(&generated);
    #[cfg(unix)]
    let base = PathBuf::from("/tmp");
    #[cfg(not(unix))]
    let base = std::env::temp_dir();
    base.join(format!("slabs-ephemeral-{ulid_part}"))
}

fn ephemeral_secret_key() -> String {
    let a = slabs_core::id::new("ephemeral");
    let b = slabs_core::id::new("secret");
    slabs_core::fingerprint(&[&a, &b])
}

fn pick_ephemeral_bind_addr(bind: Option<String>) -> Result<String, Box<dyn std::error::Error>> {
    if let Some(addr) = bind {
        return Ok(addr);
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(format!("127.0.0.1:{port}"))
}

async fn prepare_ephemeral_sandbox(
    app_dir: &Path,
    sandbox_dir: &Path,
    seed: bool,
) -> Result<EphemeralSandbox, Box<dyn std::error::Error>> {
    fs::create_dir_all(sandbox_dir)?;
    set_dir_private_if_unix(sandbox_dir)?;

    let storage_dir = sandbox_dir.join("storage");
    fs::create_dir_all(&storage_dir)?;

    let db_path = sandbox_dir.join("ephemeral.db");
    let db_url = format!("sqlite://{}?mode=rwc", db_path.display());
    let db = Db::connect(&db_url).await?;

    let migrations_dir = app_dir.join("migrations");
    if dir_has_sql_files(&migrations_dir) {
        db.migrate_dir(&migrations_dir).await?;
    } else {
        db.init_system_tables().await?;
    }

    let seeds_path = app_dir.join("seeds.sql");
    let seeded = if seed && seeds_path.is_file() {
        db.execute_sql_file(&seeds_path).await?;
        true
    } else {
        false
    };

    db.checkpoint_and_close().await;

    Ok(EphemeralSandbox {
        root_dir: sandbox_dir.to_path_buf(),
        db_path,
        storage_dir,
        seeded,
    })
}

fn resolve_cargo_manifest_path(app_dir: &Path) -> Option<PathBuf> {
    let manifest_path = app_dir.join("Cargo.toml");
    if !manifest_path.is_file() {
        return None;
    }
    Some(fs::canonicalize(&manifest_path).unwrap_or(manifest_path))
}

async fn run_dev_ephemeral(
    app_dir: &Path,
    package: Option<String>,
    bind: Option<String>,
    seed: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let pkg = match package {
        Some(p) => {
            validate_app_name(&p)?;
            p
        }
        None => infer_package_name(app_dir)?,
    };

    let sandbox_dir = new_ephemeral_sandbox_dir();
    let _cleanup_guard = SandboxDirGuard(sandbox_dir.clone());
    let sandbox = prepare_ephemeral_sandbox(app_dir, &sandbox_dir, seed).await?;

    let bind_addr = pick_ephemeral_bind_addr(bind)?;
    let secret_key = ephemeral_secret_key();
    let db_url = format!("sqlite://{}?mode=rwc", sandbox.db_path.display());

    // Best-effort CSS build before starting the app when compiled CSS is missing (e.g. gitignored)
    if app_dir.join("assets/input.css").is_file()
        && !app_dir.join("assets/styles/app.css").is_file()
    {
        let _ = run_tailwind(app_dir, false).await;
    }

    println!("SLABS_EPHEMERAL_URL=http://{bind_addr}");
    println!("SLABS_EPHEMERAL_DB={}", sandbox.db_path.display());
    println!("SLABS_EPHEMERAL_SEEDED={}", sandbox.seeded);

    let mut app_cmd = Command::new("cargo");
    app_cmd.args(["run", "-p", &pkg]);
    if let Some(manifest_path) = resolve_cargo_manifest_path(app_dir) {
        app_cmd.arg("--manifest-path").arg(&manifest_path);
    }
    app_cmd
        .current_dir(app_dir)
        .env("SLABS_ENV", "development")
        .env("SLABS_BIND", &bind_addr)
        .env("DATABASE_URL", &db_url)
        .env("SLABS_STORAGE_DIR", &sandbox.storage_dir)
        .env("SLABS_SECRET_KEY", &secret_key)
        .kill_on_drop(true);

    let mut app_child = app_cmd.spawn()?;

    tokio::select! {
        status = app_child.wait() => {
            if let Ok(s) = status {
                println!("[slabs dev --ephemeral] app exited with {s}");
            }
        }
        _ = tokio::signal::ctrl_c() => {
            println!("\n[slabs dev --ephemeral] shutting down and cleaning up {}...", sandbox.root_dir.display());
        }
    }

    let _ = app_child.kill().await;
    let _ = app_child.wait().await;
    Ok(())
}

fn find_bombadil_binary() -> Result<PathBuf, Box<dyn std::error::Error>> {
    if let Ok(raw) = std::env::var("BOMBADIL_BIN") {
        let p = PathBuf::from(raw.trim());
        if p.is_file() {
            return Ok(p);
        }
    }
    if let Some(found) = find_in_path("bombadil") {
        return Ok(found);
    }
    if let Ok(home) = std::env::var("HOME") {
        let candidate = PathBuf::from(home).join(".local/bin/bombadil");
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    let release =
        format!("https://github.com/antithesishq/bombadil/releases/download/{BOMBADIL_VERSION}");
    Err(format!(
        "bombadil binary not found (checked BOMBADIL_BIN, PATH, and ~/.local/bin/bombadil).\n\
         Install the standalone binary (zero Node.js required). Each command checks the SHA-256 before making it executable:\n  \
         macOS arm64:  mkdir -p ~/.local/bin && curl -fsSL -o ~/.local/bin/bombadil {release}/bombadil-aarch64-darwin && echo \"{BOMBADIL_SHA256_AARCH64_DARWIN}  $HOME/.local/bin/bombadil\" | shasum -a 256 -c - && chmod +x ~/.local/bin/bombadil\n  \
         Linux x86_64: mkdir -p ~/.local/bin && curl -fsSL -o ~/.local/bin/bombadil {release}/bombadil-x86_64-linux && echo \"{BOMBADIL_SHA256_X86_64_LINUX}  $HOME/.local/bin/bombadil\" | sha256sum -c - && chmod +x ~/.local/bin/bombadil"
    )
    .into())
}

fn find_in_path(binary_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{binary_name}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

fn resolve_bombadil_spec(
    app_dir: &Path,
    explicit: Option<&Path>,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    if let Some(path) = explicit {
        let candidate = if path.is_absolute() {
            path.to_path_buf()
        } else {
            app_dir.join(path)
        };
        if candidate.is_file() {
            return Ok(candidate);
        }
        return Err(format!(
            "Bombadil specification not found at {}",
            candidate.display()
        )
        .into());
    }

    let bombadil_dir = app_dir.join("tests/bombadil");
    let default_spec = bombadil_dir.join("app.ts");
    if default_spec.is_file() {
        return Ok(default_spec);
    }

    if bombadil_dir.is_dir() {
        let mut candidates: Vec<PathBuf> = fs::read_dir(&bombadil_dir)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("ts"))
            .collect();
        candidates.sort();
        if let Some(first) = candidates.into_iter().next() {
            return Ok(first);
        }
    }

    Err(format!(
        "No Bombadil specification found under {}.\nRun `slabs verify init` to scaffold tests/bombadil/app.ts.",
        bombadil_dir.display()
    )
    .into())
}

fn scaffold_bombadil_spec(
    app_dir: &Path,
    force: bool,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let bombadil_dir = app_dir.join("tests/bombadil");
    fs::create_dir_all(&bombadil_dir)?;
    let spec_path = bombadil_dir.join("app.ts");
    if spec_path.exists() && !force {
        return Err(format!(
            "{} already exists (pass --force to overwrite)",
            spec_path.display()
        )
        .into());
    }
    fs::write(&spec_path, STARTER_BOMBADIL_SPEC)?;
    // This helper becomes app-owned after scaffolding, just like the specification.
    let helpers = bombadil_dir.join("ui-checks.js");
    if !helpers.exists() {
        fs::write(helpers, UI_CHECKS)?;
    }

    let skill_dir = app_dir.join(".agents/skills/verify-ui");
    let skill_path = skill_dir.join("SKILL.md");
    if !skill_path.exists() {
        fs::create_dir_all(&skill_dir)?;
        fs::write(&skill_path, SKILL_VERIFY_UI)?;
    }

    Ok(spec_path)
}

async fn wait_for_health_ready(
    origin: &str,
    child: &mut tokio::process::Child,
    timeout: Duration,
) -> Result<(), Box<dyn std::error::Error>> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()?;
    let health_url = format!("{}/health/ready", origin.trim_end_matches('/'));
    let deadline = tokio::time::Instant::now() + timeout;

    loop {
        if let Some(status) = child.try_wait()? {
            return Err(format!(
                "ephemeral Slabs app exited with {status} before {health_url} became ready"
            )
            .into());
        }
        if let Ok(resp) = client.get(&health_url).send().await {
            if resp.status().is_success() {
                return Ok(());
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "timed out waiting for {health_url} after {}s",
                timeout.as_secs()
            )
            .into());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

fn list_bombadil_specs(app_dir: &Path) -> Vec<String> {
    let bombadil_dir = app_dir.join("tests/bombadil");
    if !bombadil_dir.is_dir() {
        return Vec::new();
    }
    let mut names: Vec<String> = fs::read_dir(&bombadil_dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("ts"))
        .filter_map(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| format!("tests/bombadil/{n}"))
        })
        .collect();
    names.sort();
    names
}

fn parse_env_pairs(raw: &[String]) -> Result<Vec<(String, String)>, Box<dyn std::error::Error>> {
    let mut pairs = Vec::with_capacity(raw.len());
    for entry in raw {
        let Some((key, val)) = entry.split_once('=') else {
            return Err(
                format!("invalid `--env` value `{entry}`: expected `KEY=VALUE` format").into(),
            );
        };
        let key = key.trim();
        if key.is_empty() || key.contains(char::is_whitespace) {
            return Err(format!(
                "invalid `--env` key in `{entry}`: key must be non-empty without whitespace"
            )
            .into());
        }
        pairs.push((key.to_string(), val.to_string()));
    }
    Ok(pairs)
}

fn tailwind_output_needs_build(app_dir: &Path) -> bool {
    let input = app_dir.join("assets/input.css");
    if !input.is_file() {
        return false;
    }
    let output = app_dir.join("assets/styles/app.css");
    let Ok(out_meta) = fs::metadata(&output) else {
        return true;
    };
    let Ok(in_meta) = fs::metadata(&input) else {
        return false;
    };
    match (in_meta.modified(), out_meta.modified()) {
        (Ok(in_mtime), Ok(out_mtime)) => in_mtime > out_mtime,
        _ => false,
    }
}

struct VerifyUiOptions<'a> {
    spec: Option<&'a Path>,
    time_limit: &'a str,
    url: Option<&'a str>,
    trace: Option<&'a Path>,
    package: Option<String>,
    extra_env: &'a [String],
    seed: bool,
    headed: bool,
    seo_check: bool,
}

async fn run_verify_ui(
    app_dir: &Path,
    opts: &VerifyUiOptions<'_>,
) -> Result<(), Box<dyn std::error::Error>> {
    let extra_env_pairs = parse_env_pairs(opts.extra_env)?;
    let bombadil_bin = find_bombadil_binary()?;
    let spec_path = resolve_bombadil_spec(app_dir, opts.spec)?;

    let mut sandbox_guard: Option<SandboxDirGuard> = None;
    let mut app_child: Option<tokio::process::Child> = None;

    let origin = if let Some(raw_url) = opts.url {
        normalize_base_url(raw_url)?
    } else {
        let pkg = match opts.package.as_deref() {
            Some(p) => {
                validate_app_name(p)?;
                p.to_string()
            }
            None => infer_package_name(app_dir)?,
        };
        let sandbox_dir = new_ephemeral_sandbox_dir();
        let sandbox = prepare_ephemeral_sandbox(app_dir, &sandbox_dir, opts.seed).await?;
        sandbox_guard = Some(SandboxDirGuard(sandbox_dir));

        let bind_addr = pick_ephemeral_bind_addr(None)?;
        let secret_key = ephemeral_secret_key();
        let db_url = format!("sqlite://{}?mode=rwc", sandbox.db_path.display());

        if tailwind_output_needs_build(app_dir) {
            let _ = run_tailwind(app_dir, false).await;
        }

        let origin = format!("http://{bind_addr}");
        println!("[slabs verify ui] starting ephemeral `{pkg}` on {origin}...");

        let mut app_cmd = Command::new("cargo");
        app_cmd.args(["run", "-p", &pkg]);
        if let Some(manifest_path) = resolve_cargo_manifest_path(app_dir) {
            app_cmd.arg("--manifest-path").arg(&manifest_path);
        }
        app_cmd
            .current_dir(app_dir)
            .env("SLABS_ENV", "development")
            .env("SLABS_BIND", &bind_addr)
            .env("DATABASE_URL", &db_url)
            .env("SLABS_STORAGE_DIR", &sandbox.storage_dir)
            .env("SLABS_SECRET_KEY", &secret_key)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::inherit())
            .kill_on_drop(true);
        for (key, val) in &extra_env_pairs {
            app_cmd.env(key, val);
        }

        let mut child = app_cmd.spawn()?;
        if let Err(err) = wait_for_health_ready(&origin, &mut child, Duration::from_secs(90)).await
        {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(err);
        }
        app_child = Some(child);
        origin
    };

    if opts.seo_check {
        let failure = match run_seo_consistency_check(&origin).await {
            Ok(report) => {
                let mut summary = format!(
                    "[slabs verify ui] SEO check: {} page(s) crawled",
                    report.pages_checked
                );
                if report.sitemap_urls_total > 0 {
                    let _ = write!(
                        summary,
                        ", {} of {} sitemap URL(s) checked",
                        report.sitemap_urls_checked, report.sitemap_urls_total
                    );
                }
                if let Some(reason) = &report.stopped_early {
                    let _ = write!(summary, " ({reason})");
                }
                println!("{summary}");
                (!report.problems.is_empty()).then(|| {
                    let mut message = format!(
                        "SEO check found {} conflicting crawler signal(s):",
                        report.problems.len()
                    );
                    for problem in &report.problems {
                        let _ = write!(message, "\n  - {problem}");
                    }
                    message.push_str("\nFix them, or pass --skip-seo-check to skip this check.");
                    message
                })
            }
            Err(err) => Some(format!(
                "SEO check could not crawl {origin}: {err}\nPass --skip-seo-check to skip this check."
            )),
        };
        if let Some(message) = failure {
            if let Some(mut child) = app_child.take() {
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
            drop(sandbox_guard);
            return Err(message.into());
        }
    }

    let (trace_path, user_requested_trace) = match opts.trace {
        Some(path) => (path.to_path_buf(), true),
        None => (
            std::env::temp_dir().join(format!(
                "slabs-bombadil-{}.trace",
                slabs_core::id::new("trc")
            )),
            false,
        ),
    };

    println!(
        "[slabs verify ui] running {} against {origin} (time-limit={}, spec={})",
        bombadil_bin.display(),
        opts.time_limit,
        spec_path.display()
    );

    let mut cmd = Command::new(&bombadil_bin);
    cmd.arg("browser").arg("test");
    if !opts.headed {
        cmd.arg("--headless");
    }
    cmd.arg("--exit-on-violation")
        .arg("--time-limit")
        .arg(opts.time_limit)
        .arg("--output-path")
        .arg(&trace_path)
        .arg("--output-path-overwrite")
        .arg(&origin)
        .arg(&spec_path);

    let status = cmd.status().await?;

    if let Some(mut child) = app_child {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    drop(sandbox_guard);

    if trace_path.is_file() {
        if let Ok(out) = Command::new(&bombadil_bin)
            .arg("trace")
            .arg(&trace_path)
            .output()
            .await
        {
            let state_count = String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter(|line| line.starts_with('#'))
                .count();
            println!("[slabs verify ui] explored {state_count} browser states (exit={status})");
        }
    }

    if !status.success() {
        return Err(format!(
            "Bombadil found UI property violations (exit={status}). Trace preserved at: {}\nInspect with:\n  {} trace {}\n  {} browser inspect {}",
            trace_path.display(),
            bombadil_bin.display(),
            trace_path.display(),
            bombadil_bin.display(),
            trace_path.display()
        )
        .into());
    }

    if !user_requested_trace {
        let _ = fs::remove_file(&trace_path);
    }
    println!("[slabs verify ui] PASS — zero property violations.");
    Ok(())
}

const SEO_MAX_PAGES: usize = 200;
const SEO_MAX_SITEMAP_URLS: usize = 100;
const SEO_MAX_SITEMAP_FILES: usize = 10;
const SEO_MAX_BODY_BYTES: usize = 5 * 1024 * 1024;

#[derive(Debug, Default)]
struct SeoCheckReport {
    pages_checked: usize,
    sitemap_urls_total: usize,
    sitemap_urls_checked: usize,
    stopped_early: Option<String>,
    problems: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct HtmlSeoSignals {
    noindex: bool,
    canonicals: Vec<String>,
    links: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RobotsTxtGroup {
    user_agents: Vec<String>,
    rules: Vec<(bool, String)>,
}

#[derive(Debug, Default)]
struct SeoPage {
    status: u16,
    location: Option<String>,
    noindex: bool,
    canonicals: Vec<String>,
}

type HtmlTag = (String, Vec<(String, String)>);

/// Crawl the public pages of a running app and report conflicting crawler signals: canonical
/// links on `noindex` pages, `robots.txt` rules that hide a `noindex` directive, and sitemap
/// entries that redirect, fail, carry `noindex`, are blocked, or name another canonical URL.
async fn run_seo_consistency_check(
    origin: &str,
) -> Result<SeoCheckReport, Box<dyn std::error::Error>> {
    let base = reqwest::Url::parse(&format!("{}/", origin.trim_end_matches('/')))?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .user_agent("slabs-verify-ui")
        .build()?;
    let mut report = SeoCheckReport::default();

    let robots_url = base.join("/robots.txt")?;
    let (robots_groups, robots_sitemaps) = match seo_fetch(&client, &robots_url).await? {
        (200, _, body) => parse_robots_txt(&String::from_utf8_lossy(&body)),
        _ => (Vec::new(), Vec::new()),
    };

    let listed_sitemaps = !robots_sitemaps.is_empty();
    let mut sitemap_queue: VecDeque<String> = if listed_sitemaps {
        robots_sitemaps
            .iter()
            .filter_map(|raw| seo_rebase(&base, raw))
            .collect()
    } else {
        VecDeque::from(["/sitemap.xml".to_string()])
    };
    let mut sitemap_files_seen = HashSet::new();
    let mut sitemap_pages: Vec<String> = Vec::new();
    while let Some(sitemap_key) = sitemap_queue.pop_front() {
        if sitemap_files_seen.len() >= SEO_MAX_SITEMAP_FILES
            || !sitemap_files_seen.insert(sitemap_key.clone())
        {
            continue;
        }
        let (status, _, body) = seo_fetch(&client, &base.join(&sitemap_key)?).await?;
        if status != 200 {
            if listed_sitemaps {
                report.problems.push(format!(
                    "robots.txt lists the sitemap {sitemap_key}, which returns HTTP {status}."
                ));
            }
            continue;
        }
        let xml = String::from_utf8_lossy(&body);
        let locs = sitemap_locs(&xml);
        if xml.contains("<sitemapindex") {
            sitemap_queue.extend(locs.iter().filter_map(|loc| seo_rebase(&base, loc)));
        } else {
            report.sitemap_urls_total += locs.len();
            sitemap_pages.extend(locs.iter().filter_map(|loc| seo_rebase(&base, loc)));
        }
    }
    let mut unique_sitemap_pages = HashSet::new();
    sitemap_pages.retain(|key| unique_sitemap_pages.insert(key.clone()));
    sitemap_pages.truncate(SEO_MAX_SITEMAP_URLS);
    report.sitemap_urls_checked = sitemap_pages.len();

    let mut queue: VecDeque<String> = sitemap_pages.iter().cloned().collect();
    queue.push_back("/".to_string());
    let mut seen: HashSet<String> = queue.iter().cloned().collect();
    let mut pages: BTreeMap<String, SeoPage> = BTreeMap::new();

    while let Some(key) = queue.pop_front() {
        if pages.len() >= SEO_MAX_PAGES {
            report.stopped_early = Some(format!("stopped after {SEO_MAX_PAGES} pages"));
            break;
        }
        let url = base.join(&key)?;
        let (status, headers, body) = seo_fetch(&client, &url).await?;
        if status == 429 {
            report.stopped_early = Some(format!("{key} returned HTTP 429"));
            break;
        }

        let mut page = SeoPage {
            status,
            noindex: headers
                .get_all("x-robots-tag")
                .iter()
                .filter_map(|v| v.to_str().ok())
                .any(robots_directives_include_noindex),
            ..SeoPage::default()
        };
        let mut discovered = Vec::new();
        if (300..400).contains(&status) {
            if let Some(location) = headers
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            {
                page.location = Some(location.to_string());
                discovered.push(location.to_string());
            }
        } else if status == 200
            && headers
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|ct| ct.to_ascii_lowercase().starts_with("text/html"))
        {
            let html = String::from_utf8_lossy(&body);
            let signals = scan_html_seo_signals(&html);
            page.noindex |= signals.noindex;
            page.canonicals = signals.canonicals;
            discovered = signals.links;
        }
        for href in discovered {
            if let Some(next) = url
                .join(&href)
                .ok()
                .and_then(|u| seo_same_origin_key(&base, &u))
            {
                if seen.insert(next.clone()) {
                    queue.push_back(next);
                }
            }
        }
        pages.insert(key, page);
    }
    report.pages_checked = pages.len();

    for (key, page) in &pages {
        if page.status != 200 || !page.noindex {
            continue;
        }
        if !page.canonicals.is_empty() {
            report.problems.push(format!(
                "{key} has a canonical link and a noindex directive. Remove the canonical link: it asks search engines to index the URL that noindex excludes."
            ));
        }
        if let Some(agents) = robots_txt_blocking_agents(&robots_groups, key) {
            report.problems.push(format!(
                "robots.txt blocks {key} for {agents}, so crawlers never read its noindex directive and can still list the URL. Remove the Disallow rule and keep the noindex."
            ));
        }
    }

    for key in &sitemap_pages {
        let Some(page) = pages.get(key) else {
            continue;
        };
        if let Some(location) = &page.location {
            report.problems.push(format!(
                "The sitemap lists {key}, which redirects to {location}. List the final URL instead."
            ));
        } else if page.status != 200 {
            report.problems.push(format!(
                "The sitemap lists {key}, which returns HTTP {}. List only public pages that return 200.",
                page.status
            ));
        } else if page.noindex {
            report.problems.push(format!(
                "The sitemap lists {key}, which has a noindex directive. Drop it from the sitemap or make the page indexable."
            ));
        } else if let Some(agents) = robots_txt_blocking_agents(&robots_groups, key) {
            report.problems.push(format!(
                "The sitemap lists {key}, which robots.txt blocks for {agents}."
            ));
        } else if let Some(canonical) = page.canonicals.first() {
            let page_url = base.join(key)?;
            let canonical_key = page_url.join(canonical).ok().map(|u| seo_path_key(&u));
            if canonical_key.as_deref() != Some(key.as_str()) {
                report.problems.push(format!(
                    "The sitemap lists {key}, but its canonical link points to {canonical}. List the canonical URL instead."
                ));
            }
        }
    }

    Ok(report)
}

async fn seo_fetch(
    client: &reqwest::Client,
    url: &reqwest::Url,
) -> Result<(u16, reqwest::header::HeaderMap, Vec<u8>), Box<dyn std::error::Error>> {
    let response = client
        .get(url.clone())
        .send()
        .await
        .map_err(|err| format!("GET {url} failed: {err}"))?;
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let mut body = response
        .bytes()
        .await
        .map_err(|err| format!("reading {url} failed: {err}"))?
        .to_vec();
    body.truncate(SEO_MAX_BODY_BYTES);
    Ok((status, headers, body))
}

/// Path and query of `url`, without the fragment, as the key for one crawled page.
fn seo_path_key(url: &reqwest::Url) -> String {
    match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_string(),
    }
}

fn seo_same_origin_key(base: &reqwest::Url, url: &reqwest::Url) -> Option<String> {
    (url.origin() == base.origin()).then(|| seo_path_key(url))
}

/// Map a URL from `robots.txt` or a sitemap onto the origin under test by keeping its path and
/// query. The app may build these URLs from `SLABS_PUBLIC_URL`, which names the production host.
fn seo_rebase(base: &reqwest::Url, raw: &str) -> Option<String> {
    base.join(raw.trim()).ok().map(|url| seo_path_key(&url))
}

fn robots_directives_include_noindex(value: &str) -> bool {
    value
        .split(|c: char| c == ',' || c == ':' || c.is_whitespace())
        .map(str::trim)
        .any(|token| token.eq_ignore_ascii_case("noindex") || token.eq_ignore_ascii_case("none"))
}

fn scan_html_seo_signals(html: &str) -> HtmlSeoSignals {
    let mut signals = HtmlSeoSignals::default();
    for (name, attrs) in html_start_tags(html) {
        let attr = |key: &str| {
            attrs
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str())
        };
        let rel_has = |token: &str| {
            attr("rel").is_some_and(|rel| {
                rel.split_ascii_whitespace()
                    .any(|t| t.eq_ignore_ascii_case(token))
            })
        };
        match name.as_str() {
            "meta" => {
                let robots_meta = attr("name").is_some_and(|n| {
                    n.eq_ignore_ascii_case("robots") || n.eq_ignore_ascii_case("googlebot")
                });
                if robots_meta && attr("content").is_some_and(robots_directives_include_noindex) {
                    signals.noindex = true;
                }
            }
            "link" if rel_has("canonical") => {
                if let Some(href) = attr("href") {
                    signals.canonicals.push(href.trim().to_string());
                }
            }
            "a" if !rel_has("nofollow") && attr("download").is_none() => {
                if let Some(href) = attr("href") {
                    let href = href.trim();
                    let lower = href.to_ascii_lowercase();
                    let skip = href.is_empty()
                        || href.starts_with('#')
                        || ["mailto:", "tel:", "javascript:", "data:"]
                            .iter()
                            .any(|scheme| lower.starts_with(scheme));
                    if !skip {
                        signals.links.push(href.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    signals
}

/// Start tags with lowercase names and lowercase attribute names, entity-decoded values. Skips
/// comments, end tags, declarations, and the contents of `<script>` and `<style>`.
fn html_start_tags(html: &str) -> Vec<HtmlTag> {
    let bytes = html.as_bytes();
    let mut tags = Vec::new();
    let mut i = 0;
    while let Some(offset) = html[i..].find('<') {
        let start = i + offset;
        let rest = &html[start..];
        if rest.starts_with("<!--") {
            i = rest.find("-->").map_or(html.len(), |end| start + end + 3);
            continue;
        }
        if rest.starts_with("</") || rest.starts_with("<!") || rest.starts_with("<?") {
            i = rest.find('>').map_or(html.len(), |end| start + end + 1);
            continue;
        }

        let mut j = start + 1;
        while j < bytes.len() && bytes[j].is_ascii_alphanumeric() {
            j += 1;
        }
        if j == start + 1 {
            i = start + 1;
            continue;
        }
        let name = html[start + 1..j].to_ascii_lowercase();
        let mut attrs = Vec::new();
        loop {
            while j < bytes.len() && (bytes[j].is_ascii_whitespace() || bytes[j] == b'/') {
                j += 1;
            }
            if j >= bytes.len() || bytes[j] == b'>' {
                j += 1;
                break;
            }
            let name_start = j;
            while j < bytes.len()
                && !bytes[j].is_ascii_whitespace()
                && !matches!(bytes[j], b'=' | b'>' | b'/')
            {
                j += 1;
            }
            let attr_name = html[name_start..j].to_ascii_lowercase();
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let mut value = String::new();
            if j < bytes.len() && bytes[j] == b'=' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && matches!(bytes[j], b'"' | b'\'') {
                    let quote = char::from(bytes[j]);
                    let value_start = j + 1;
                    let value_end = html[value_start..]
                        .find(quote)
                        .map_or(html.len(), |end| value_start + end);
                    value = decode_html_entities(&html[value_start..value_end]);
                    j = (value_end + 1).min(html.len());
                } else {
                    let value_start = j;
                    while j < bytes.len() && !bytes[j].is_ascii_whitespace() && bytes[j] != b'>' {
                        j += 1;
                    }
                    value = decode_html_entities(&html[value_start..j]);
                }
            }
            if !attr_name.is_empty() {
                attrs.push((attr_name, value));
            }
        }
        i = j.min(html.len());

        if name == "script" || name == "style" {
            let close = format!("</{name}");
            i = html[i..]
                .to_ascii_lowercase()
                .find(&close)
                .map_or(html.len(), |end| i + end);
        }
        tags.push((name, attrs));
    }
    tags
}

fn decode_html_entities(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let decoded = rest.find(';').filter(|&end| end <= 10).and_then(|end| {
            let entity = &rest[1..end];
            let ch = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                    .map_or_else(
                        || entity.strip_prefix('#').and_then(|n| n.parse().ok()),
                        |hex| u32::from_str_radix(hex, 16).ok(),
                    )
                    .and_then(char::from_u32),
            }?;
            Some((ch, end))
        });
        if let Some((ch, end)) = decoded {
            out.push(ch);
            rest = &rest[end + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

fn sitemap_locs(xml: &str) -> Vec<String> {
    let mut locs = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<loc>") {
        rest = &rest[start + 5..];
        let Some(end) = rest.find("</loc>") else {
            break;
        };
        locs.push(decode_html_entities(rest[..end].trim()));
        rest = &rest[end + 6..];
    }
    locs
}

/// Parse `robots.txt` groups and `Sitemap:` lines as RFC 9309 describes them.
fn parse_robots_txt(body: &str) -> (Vec<RobotsTxtGroup>, Vec<String>) {
    let mut groups: Vec<RobotsTxtGroup> = Vec::new();
    let mut sitemaps = Vec::new();
    let mut in_rules = true;
    for line in body.trim_start_matches('\u{feff}').lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "user-agent" => {
                if in_rules {
                    groups.push(RobotsTxtGroup {
                        user_agents: Vec::new(),
                        rules: Vec::new(),
                    });
                    in_rules = false;
                }
                if let Some(group) = groups.last_mut() {
                    group.user_agents.push(value.to_string());
                }
            }
            field @ ("allow" | "disallow") => {
                in_rules = true;
                if let Some(group) = groups.last_mut() {
                    if !value.is_empty() {
                        group.rules.push((field == "allow", value.to_string()));
                    }
                }
            }
            "sitemap" => sitemaps.push(value.to_string()),
            _ => {}
        }
    }
    (groups, sitemaps)
}

/// The `User-agent` lines of the groups whose rules disallow `path`, or `None` when every group
/// allows it. The longest matching rule wins, and `Allow` wins a tie.
fn robots_txt_blocking_agents(groups: &[RobotsTxtGroup], path: &str) -> Option<String> {
    let blocking: Vec<&RobotsTxtGroup> = groups
        .iter()
        .filter(|group| {
            group
                .rules
                .iter()
                .filter(|(_, pattern)| robots_pattern_matches(pattern, path))
                .max_by_key(|(allow, pattern)| (pattern.len(), *allow))
                .is_some_and(|(allow, _)| !allow)
        })
        .collect();
    let first = blocking.first()?;
    let agents = first
        .user_agents
        .iter()
        .map(|agent| format!("`User-agent: {agent}`"))
        .collect::<Vec<_>>()
        .join(", ");
    Some(match blocking.len() {
        1 => agents,
        n => format!("{agents} and {} other group(s)", n - 1),
    })
}

/// RFC 9309 path matching: `*` matches any run of characters and a trailing `$` anchors the end.
fn robots_pattern_matches(pattern: &str, path: &str) -> bool {
    let (pattern, anchored) = pattern
        .strip_suffix('$')
        .map_or((pattern, false), |p| (p, true));
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut rest = path;
    for (index, part) in parts.iter().enumerate() {
        if index == 0 {
            let Some(after) = rest.strip_prefix(part) else {
                return false;
            };
            rest = after;
        } else if index == parts.len() - 1 && anchored {
            return rest.ends_with(part);
        } else if let Some(found) = rest.find(part) {
            rest = &rest[found + part.len()..];
        } else {
            return false;
        }
    }
    !anchored || rest.is_empty()
}

fn list_formal_models(app_dir: &Path) -> Vec<String> {
    let tests_dir = app_dir.join("tests");
    if !tests_dir.is_dir() {
        return Vec::new();
    }
    let mut stems: Vec<String> = fs::read_dir(&tests_dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path.extension().and_then(|e| e.to_str()) == Some("rs")
                && path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.starts_with("formal_"))
        })
        .filter_map(|path| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .map(ToOwned::to_owned)
        })
        .collect();
    stems.sort();
    stems
}

fn normalize_formal_model_name(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches(".rs");
    let basename = trimmed.rsplit('/').next().unwrap_or(trimmed);
    if basename.starts_with("formal_") {
        basename.to_string()
    } else {
        format!("formal_{basename}")
    }
}

fn resolve_formal_model_targets(
    app_dir: &Path,
    model_filter: Option<&str>,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let discovered = list_formal_models(app_dir);
    if discovered.is_empty() {
        return Err(
            "no Stateright formal model tests found under `tests/formal_*.rs`. Add `stateright = \"0.31\"` under `[dev-dependencies]` and follow `.agents/skills/verify-model/SKILL.md`."
                .into(),
        );
    }

    if let Some(raw) = model_filter {
        let target = normalize_formal_model_name(raw);
        if discovered.iter().any(|stem| stem == &target) {
            return Ok(vec![target]);
        }
        return Err(format!(
            "formal model `{raw}` not found under `{}/tests/` (available: {})",
            app_dir.display(),
            discovered.join(", ")
        )
        .into());
    }

    Ok(discovered)
}

async fn run_verify_model(
    app_dir: &Path,
    model_filter: Option<&str>,
    package: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let targets = resolve_formal_model_targets(app_dir, model_filter)?;
    let manifest_path = resolve_cargo_manifest_path(app_dir);
    let use_nextest = command_first_line("cargo", &["nextest", "--version"])
        .await
        .is_some();

    println!(
        "[slabs verify model] running {} formal model target(s): {}",
        targets.len(),
        targets.join(", ")
    );

    let mut cmd = Command::new("cargo");
    if use_nextest {
        cmd.arg("nextest").arg("run");
    } else {
        cmd.arg("test");
    }
    if let Some(manifest) = &manifest_path {
        cmd.arg("--manifest-path").arg(manifest);
    }
    if let Some(pkg) = package {
        cmd.arg("--package").arg(pkg);
    }
    for target in &targets {
        cmd.arg("--test").arg(target);
    }
    cmd.current_dir(app_dir);

    let status = cmd.status().await?;
    if !status.success() {
        return Err(format!("Stateright formal model verification failed (exit={status})").into());
    }

    println!(
        "[slabs verify model] PASS — verified {} formal model target(s).",
        targets.len()
    );
    Ok(())
}

fn ensure_tailwind_paths(app_dir: &Path) -> Result<(PathBuf, PathBuf), Box<dyn std::error::Error>> {
    let input = app_dir.join("assets/input.css");
    let output = app_dir.join("assets/styles/app.css");
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)?;
    }
    if !input.exists() {
        fs::create_dir_all(app_dir.join("assets"))?;
        fs::write(&input, "@import \"tailwindcss\";\n@source \"../slabs\";\n")?;
    }
    Ok((input, output))
}

fn infer_package_name_raw(cargo_toml: &Path) -> Option<String> {
    let content = fs::read_to_string(cargo_toml).ok()?;
    let mut in_package = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') {
            in_package = trimmed == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("name") {
            let rest = rest.trim_start();
            if let Some(val) = rest.strip_prefix('=') {
                let raw_val = val.split('#').next().unwrap_or("").trim();
                let quoted = raw_val
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .or_else(|| {
                        raw_val
                            .strip_prefix('\'')
                            .and_then(|s| s.strip_suffix('\''))
                    });
                if let Some(name) = quoted {
                    if !name.is_empty() {
                        return Some(name.to_string());
                    }
                }
            }
        }
    }
    None
}

fn infer_package_name(app_dir: &Path) -> Result<String, Box<dyn std::error::Error>> {
    let cargo_toml = app_dir.join("Cargo.toml");
    if !cargo_toml.exists() {
        return Err(format!(
            "could not read {}; pass `--package <name>`",
            cargo_toml.display()
        )
        .into());
    }
    let name = infer_package_name_raw(&cargo_toml)
        .ok_or("could not infer `[package] name` from Cargo.toml; pass `--package <name>`")?;
    validate_app_name(&name)?;
    Ok(name)
}

fn list_dir(app_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    println!("Slabs in {}:", app_dir.display());
    let slabs_dir = app_dir.join("slabs");
    if slabs_dir.is_dir() {
        let mut features: Vec<_> = fs::read_dir(&slabs_dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_dir())
            .collect();
        features.sort();

        for feat in features {
            let Some(feat_name) = feat.file_name().map(|n| n.to_string_lossy()) else {
                continue;
            };
            let mut files: Vec<_> = fs::read_dir(&feat)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("rs"))
                .collect();
            files.sort();
            for file in files {
                let Some(stem) = file.file_stem().map(|n| n.to_string_lossy()) else {
                    continue;
                };
                println!("  slab  {feat_name}.{stem}  ({})", file.display());
            }
        }
    }

    let jobs_dir = app_dir.join("jobs");
    if jobs_dir.is_dir() {
        let mut files: Vec<_> = fs::read_dir(&jobs_dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("rs"))
            .collect();
        files.sort();
        for file in files {
            let Some(stem) = file.file_stem().map(|n| n.to_string_lossy()) else {
                continue;
            };
            println!("  job   {stem}  ({})", file.display());
        }
    }
    Ok(())
}

// ============================================================================
// Comprehension-first route & contract manifest (`slabs manifest`)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
struct SlabContract {
    file: String,
    feature: String,
    name: String,
    method: String,
    path: String,
    auth: String,
    skip_csrf: bool,
    csrf_token: bool,
    tables_read: Vec<String>,
    tables_written: Vec<String>,
    jobs_enqueued: Vec<String>,
    has_tests: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct JobContract {
    file: String,
    name: String,
    tables_read: Vec<String>,
    tables_written: Vec<String>,
    jobs_enqueued: Vec<String>,
    has_tests: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct StaticManifest {
    slabs: Vec<SlabContract>,
    jobs: Vec<JobContract>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChangedSlabEntry {
    file: String,
    changes: Vec<String>,
    security_warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChangedJobEntry {
    file: String,
    changes: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ManifestDiff {
    added_slabs: Vec<SlabContract>,
    removed_slabs: Vec<SlabContract>,
    changed_slabs: Vec<ChangedSlabEntry>,
    added_jobs: Vec<JobContract>,
    removed_jobs: Vec<JobContract>,
    changed_jobs: Vec<ChangedJobEntry>,
}

impl ManifestDiff {
    fn is_empty(&self) -> bool {
        self.added_slabs.is_empty()
            && self.removed_slabs.is_empty()
            && self.changed_slabs.is_empty()
            && self.added_jobs.is_empty()
            && self.removed_jobs.is_empty()
            && self.changed_jobs.is_empty()
    }
}

impl StaticManifest {
    fn to_json(&self) -> Value {
        let slabs_json: Vec<Value> = self
            .slabs
            .iter()
            .map(|s| {
                json!({
                    "file": s.file,
                    "feature": s.feature,
                    "name": s.name,
                    "method": s.method,
                    "path": s.path,
                    "auth": s.auth,
                    "skip_csrf": s.skip_csrf,
                    "csrf_token": s.csrf_token,
                    "tables_read": s.tables_read,
                    "tables_written": s.tables_written,
                    "jobs_enqueued": s.jobs_enqueued,
                    "has_tests": s.has_tests,
                })
            })
            .collect();
        let jobs_json: Vec<Value> = self
            .jobs
            .iter()
            .map(|j| {
                json!({
                    "file": j.file,
                    "name": j.name,
                    "tables_read": j.tables_read,
                    "tables_written": j.tables_written,
                    "jobs_enqueued": j.jobs_enqueued,
                    "has_tests": j.has_tests,
                })
            })
            .collect();
        json!({
            "slabs": slabs_json,
            "jobs": jobs_json,
        })
    }

    fn from_json(value: &Value) -> Result<Self, String> {
        let mut slabs = Vec::new();
        if let Some(arr) = value.get("slabs").and_then(Value::as_array) {
            for item in arr {
                slabs.push(SlabContract {
                    file: json_req_str(item, "file")?,
                    feature: json_opt_str(item, "feature"),
                    name: json_opt_str(item, "name"),
                    method: json_opt_str(item, "method"),
                    path: json_opt_str(item, "path"),
                    auth: json_opt_str(item, "auth"),
                    skip_csrf: item
                        .get("skip_csrf")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    csrf_token: item
                        .get("csrf_token")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    tables_read: json_str_vec(item, "tables_read"),
                    tables_written: json_str_vec(item, "tables_written"),
                    jobs_enqueued: json_str_vec(item, "jobs_enqueued"),
                    has_tests: item
                        .get("has_tests")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                });
            }
        }
        slabs.sort_by(|a, b| a.file.cmp(&b.file));

        let mut jobs = Vec::new();
        if let Some(arr) = value.get("jobs").and_then(Value::as_array) {
            for item in arr {
                jobs.push(JobContract {
                    file: json_req_str(item, "file")?,
                    name: json_opt_str(item, "name"),
                    tables_read: json_str_vec(item, "tables_read"),
                    tables_written: json_str_vec(item, "tables_written"),
                    jobs_enqueued: json_str_vec(item, "jobs_enqueued"),
                    has_tests: item
                        .get("has_tests")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                });
            }
        }
        jobs.sort_by(|a, b| a.file.cmp(&b.file));

        Ok(Self { slabs, jobs })
    }
}

fn json_req_str(obj: &Value, key: &str) -> Result<String, String> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("manifest JSON entry missing string field `{key}`"))
}

fn json_opt_str(obj: &Value, key: &str) -> String {
    obj.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn json_str_vec(obj: &Value, key: &str) -> Vec<String> {
    let mut vals: Vec<String> = obj
        .get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default();
    vals.sort();
    vals.dedup();
    vals
}

fn non_test_code_string(content: &str) -> String {
    let code_lines = strip_rust_file_code_lines(content);
    let test_lines = compute_cfg_test_lines(content);
    let mut out = String::new();
    for (idx, line) in code_lines.iter().enumerate() {
        if !test_lines.get(idx).copied().unwrap_or(false) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn extract_call_first_string_arg(content: &str, patterns: &[&str]) -> Vec<(String, String)> {
    let test_lines = compute_cfg_test_lines(content);
    let chars: Vec<char> = content.chars().collect();
    let mut results = Vec::new();

    let mut i = 0usize;
    let mut line_no = 1usize;
    let mut block_comment_depth = 0usize;
    let mut in_string = false;
    let mut string_escaped = false;
    let mut raw_string_hashes: Option<usize> = None;

    while i < chars.len() {
        let ch = chars[i];
        if ch == '\n' {
            line_no += 1;
            i += 1;
            continue;
        }
        if block_comment_depth > 0 {
            if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                block_comment_depth += 1;
                i += 2;
            } else if ch == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                block_comment_depth -= 1;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if let Some(hashes) = raw_string_hashes {
            if ch == '"' {
                let mut matched = 0usize;
                while matched < hashes
                    && i + 1 + matched < chars.len()
                    && chars[i + 1 + matched] == '#'
                {
                    matched += 1;
                }
                if matched == hashes {
                    raw_string_hashes = None;
                    i += 1 + hashes;
                    continue;
                }
            }
            i += 1;
            continue;
        }
        if in_string {
            if string_escaped {
                string_escaped = false;
            } else if ch == '\\' {
                string_escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            block_comment_depth = 1;
            i += 2;
            continue;
        }
        if ch == '\'' {
            if i + 2 < chars.len() && chars[i + 1] == '\\' {
                if let Some(end) = chars[i + 2..].iter().position(|&c| c == '\'') {
                    if end <= 6 {
                        i += end + 3;
                        continue;
                    }
                }
            } else if i + 2 < chars.len() && chars[i + 2] == '\'' && chars[i + 1] != '\n' {
                i += 3;
                continue;
            }
        }
        if ch == 'r'
            && (i == 0
                || (!chars[i - 1].is_alphanumeric() && chars[i - 1] != '_')
                || (chars[i - 1] == 'b'
                    && (i == 1 || (!chars[i - 2].is_alphanumeric() && chars[i - 2] != '_'))))
        {
            let mut hashes = 0usize;
            let mut j = i + 1;
            while j < chars.len() && chars[j] == '#' {
                hashes += 1;
                j += 1;
            }
            if j < chars.len() && chars[j] == '"' {
                raw_string_hashes = Some(hashes);
                i = j + 1;
                continue;
            }
        }
        if ch == '"' {
            in_string = true;
            i += 1;
            continue;
        }

        let in_test = test_lines
            .get(line_no.saturating_sub(1))
            .copied()
            .unwrap_or(false);
        if !in_test {
            let word_start = i == 0 || (!chars[i - 1].is_alphanumeric() && chars[i - 1] != '_');
            let mut advanced = false;
            for &pat in patterns {
                let starts_ok = pat.starts_with('.') || word_start;
                if starts_ok && chars_match_prefix(&chars, i, pat) {
                    let pat_len = pat.chars().count();
                    let pos = skip_rust_ws_and_comments(&chars, i + pat_len);
                    if pos < chars.len() && chars[pos] == '(' {
                        // Scan arguments up to matching ')' for the first string literal
                        let mut scan = skip_rust_ws_and_comments(&chars, pos + 1);
                        let mut depth = 1usize;
                        while scan < chars.len() && depth > 0 {
                            scan = skip_rust_ws_and_comments(&chars, scan);
                            if scan >= chars.len() {
                                break;
                            }
                            if let Some((lit, end_pos)) = parse_rust_string_literal(&chars, scan) {
                                results.push((pat.to_string(), lit));
                                line_no += chars[i..end_pos].iter().filter(|&&c| c == '\n').count();
                                i = end_pos;
                                advanced = true;
                                break;
                            }
                            match chars[scan] {
                                '(' => depth += 1,
                                ')' => depth = depth.saturating_sub(1),
                                _ => {}
                            }
                            scan += 1;
                        }
                        if !advanced {
                            line_no += chars[i..i + pat_len].iter().filter(|&&c| c == '\n').count();
                            i += pat_len;
                            advanced = true;
                        }
                        break;
                    }
                }
            }
            if advanced {
                continue;
            }
        }

        i += 1;
    }

    results
}

fn detect_auth_guard(non_test_code: &str) -> &'static str {
    if non_test_code.contains("require_admin(") {
        "require_admin"
    } else if non_test_code.contains("require_write_auth(") {
        "require_write_auth"
    } else if non_test_code.contains("require_session(") {
        "require_session"
    } else if non_test_code.contains("require_auth(") {
        "require_auth"
    } else if non_test_code.contains("optional_session(") {
        "optional_session"
    } else if non_test_code.contains("optional_auth(") {
        "optional_auth"
    } else {
        "public"
    }
}

fn auth_strength(auth: &str) -> u8 {
    match auth {
        "require_admin" => 4,
        "require_write_auth" => 3,
        "require_session" | "require_auth" => 2,
        "optional_session" | "optional_auth" => 1,
        _ => 0,
    }
}

fn extract_tables_from_sql_queries(queries: &[ExtractedSqlQuery]) -> (Vec<String>, Vec<String>) {
    let mut reads = BTreeSet::new();
    let mut writes = BTreeSet::new();

    for q in queries {
        let tokens = tokenize_sql_words(&q.sql);
        let upper: Vec<String> = tokens.iter().map(|t| t.to_ascii_uppercase()).collect();

        // Collect CTE names declared via `WITH [RECURSIVE] <cte> AS (` so they aren't reported as real tables.
        let mut ctes = BTreeSet::new();
        for idx in 0..upper.len() {
            if upper[idx] == "AS" && idx > 0 && upper.get(idx + 1).map(String::as_str) == Some("(")
            {
                let prev = clean_sql_table_ident(&tokens[idx - 1]);
                if let Some(cte_name) = prev {
                    // Confirm preceded by WITH, RECURSIVE, or closing paren of previous CTE
                    let is_cte =
                        idx >= 2 && matches!(upper[idx - 2].as_str(), "WITH" | "RECURSIVE" | ")");
                    if is_cte {
                        ctes.insert(cte_name);
                    }
                }
            }
        }

        let mut i = 0usize;
        while i < upper.len() {
            match upper[i].as_str() {
                "INSERT" => {
                    // INSERT [OR <conflict>] INTO <table>
                    let mut j = i + 1;
                    if upper.get(j).map(String::as_str) == Some("OR") {
                        j += 2;
                    }
                    if upper.get(j).map(String::as_str) == Some("INTO") {
                        if let Some(table) =
                            tokens.get(j + 1).and_then(|t| clean_sql_table_ident(t))
                        {
                            if !ctes.contains(&table) {
                                writes.insert(table);
                            }
                        }
                        i = j + 2;
                        continue;
                    }
                }
                "UPDATE" => {
                    // UPDATE [OR <conflict>] <table>
                    let mut j = i + 1;
                    if upper.get(j).map(String::as_str) == Some("OR") {
                        j += 2;
                    }
                    if let Some(table) = tokens.get(j).and_then(|t| clean_sql_table_ident(t)) {
                        if !ctes.contains(&table) {
                            writes.insert(table);
                        }
                    }
                    i = j + 1;
                    continue;
                }
                "DELETE" => {
                    if upper.get(i + 1).map(String::as_str) == Some("FROM") {
                        if let Some(table) =
                            tokens.get(i + 2).and_then(|t| clean_sql_table_ident(t))
                        {
                            if !ctes.contains(&table) {
                                writes.insert(table);
                            }
                        }
                        i += 3;
                        continue;
                    }
                }
                "FROM" | "JOIN" => {
                    if let Some(table) = tokens.get(i + 1).and_then(|t| clean_sql_table_ident(t)) {
                        if !ctes.contains(&table) {
                            reads.insert(table);
                        }
                    }
                    i += 2;
                    continue;
                }
                _ => {}
            }
            i += 1;
        }
    }

    (reads.into_iter().collect(), writes.into_iter().collect())
}

fn clean_sql_table_ident(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .trim_matches(|c| c == '"' || c == '`' || c == '(' || c == ')');
    let without_schema = trimmed.rsplit('.').next().unwrap_or(trimmed);
    let clean = without_schema.trim_matches(|c| c == '"' || c == '`');
    if !is_valid_sql_identifier(clean) {
        return None;
    }
    let upper = clean.to_ascii_uppercase();
    if is_sql_keyword(&upper)
        || clean.eq_ignore_ascii_case("sqlite_master")
        || clean.to_ascii_lowercase().starts_with("pragma_")
    {
        return None;
    }
    Some(clean.to_string())
}

fn parse_slab_contract(rel_file: &str, feature: &str, stem: &str, content: &str) -> SlabContract {
    let code_lines = strip_rust_file_code_lines(content);
    let has_tests = code_lines.iter().any(|l| l.contains("#[cfg(test)]"));
    let non_test_code = non_test_code_string(content);

    let route_calls = extract_call_first_string_arg(
        content,
        &[
            "SlabDef::get",
            "SlabDef::post",
            "SlabDef::put",
            "SlabDef::patch",
            "SlabDef::delete",
        ],
    );
    let (method, path) = route_calls.into_iter().next().map_or_else(
        || ("UNKNOWN".to_string(), String::new()),
        |(pat, route_path)| {
            let verb = pat
                .strip_prefix("SlabDef::")
                .unwrap_or("unknown")
                .to_ascii_uppercase();
            (verb, route_path)
        },
    );

    let name = extract_call_first_string_arg(content, &[".name"])
        .into_iter()
        .next()
        .map_or_else(|| format!("{feature}.{stem}"), |(_, n)| n);

    let auth = detect_auth_guard(&non_test_code).to_string();
    let skip_csrf = non_test_code.contains(".skip_csrf(");
    let csrf_token =
        non_test_code.contains("verify_action_token(") || non_test_code.contains("verify_csrf(");

    let sql_queries = extract_sql_queries_from_source(content, true);
    let (tables_read, tables_written) = extract_tables_from_sql_queries(&sql_queries);

    let mut jobs_set: BTreeSet<String> = extract_call_first_string_arg(
        content,
        &[
            "enqueue_in_tx",
            "enqueue_with_options_in_tx",
            "enqueue_with_options",
            ".enqueue",
        ],
    )
    .into_iter()
    .map(|(_, job_name)| job_name)
    .filter(|j| !j.is_empty())
    .collect();
    let jobs_enqueued: Vec<String> = std::mem::take(&mut jobs_set).into_iter().collect();

    SlabContract {
        file: rel_file.replace('\\', "/"),
        feature: feature.to_string(),
        name,
        method,
        path,
        auth,
        skip_csrf,
        csrf_token,
        tables_read,
        tables_written,
        jobs_enqueued,
        has_tests,
    }
}

fn parse_job_contract(rel_file: &str, stem: &str, content: &str) -> JobContract {
    let code_lines = strip_rust_file_code_lines(content);
    let has_tests = code_lines.iter().any(|l| l.contains("#[cfg(test)]"));

    let name = extract_call_first_string_arg(content, &["JobDef::new"])
        .into_iter()
        .next()
        .map_or_else(|| stem.to_string(), |(_, n)| n);

    let sql_queries = extract_sql_queries_from_source(content, true);
    let (tables_read, tables_written) = extract_tables_from_sql_queries(&sql_queries);

    let jobs_set: BTreeSet<String> = extract_call_first_string_arg(
        content,
        &[
            "enqueue_in_tx",
            "enqueue_with_options_in_tx",
            "enqueue_with_options",
            ".enqueue",
        ],
    )
    .into_iter()
    .map(|(_, job_name)| job_name)
    .filter(|j| !j.is_empty())
    .collect();

    JobContract {
        file: rel_file.replace('\\', "/"),
        name,
        tables_read,
        tables_written,
        jobs_enqueued: jobs_set.into_iter().collect(),
        has_tests,
    }
}

fn is_discovered_job_file(path: &Path) -> bool {
    if path.extension().and_then(|e| e.to_str()) != Some("rs") {
        return false;
    }
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    if stem == "mod" || stem.starts_with('_') {
        return false;
    }
    path.parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        == Some("jobs")
}

fn build_manifest(app_dir: &Path) -> Result<StaticManifest, Box<dyn std::error::Error>> {
    let mut manifest = StaticManifest::default();

    let dirs = if app_dir.join("slabs").is_dir() || app_dir.join("jobs").is_dir() {
        vec![app_dir.to_path_buf()]
    } else if manifest_is_workspace(&app_dir.join("Cargo.toml")) {
        discover_workspace_member_dirs(app_dir)
    } else {
        vec![app_dir.to_path_buf()]
    };

    let canonical_base = fs::canonicalize(app_dir).unwrap_or_else(|_| app_dir.to_path_buf());

    for dir in dirs {
        let slabs_root = dir.join("slabs");
        if slabs_root.is_dir() {
            let mut rs_files = Vec::new();
            collect_rs_recursive(&slabs_root, &mut rs_files)?;
            rs_files.sort();
            for file in rs_files {
                if !is_discovered_slab_file(&file) {
                    continue;
                }
                let Some((feature, stem, _)) = extract_slab_from_path(&file) else {
                    continue;
                };
                let canonical_file = fs::canonicalize(&file).unwrap_or_else(|_| file.clone());
                let rel = canonical_file
                    .strip_prefix(&canonical_base)
                    .unwrap_or(&file)
                    .to_string_lossy()
                    .replace('\\', "/");
                let content = fs::read_to_string(&file)?;
                manifest
                    .slabs
                    .push(parse_slab_contract(&rel, &feature, &stem, &content));
            }
        }

        let jobs_root = dir.join("jobs");
        if jobs_root.is_dir() {
            let mut rs_files = Vec::new();
            collect_rs_recursive(&jobs_root, &mut rs_files)?;
            rs_files.sort();
            for file in rs_files {
                if !is_discovered_job_file(&file) {
                    continue;
                }
                let Some(stem) = file.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                let canonical_file = fs::canonicalize(&file).unwrap_or_else(|_| file.clone());
                let rel = canonical_file
                    .strip_prefix(&canonical_base)
                    .unwrap_or(&file)
                    .to_string_lossy()
                    .replace('\\', "/");
                let content = fs::read_to_string(&file)?;
                manifest.jobs.push(parse_job_contract(&rel, stem, &content));
            }
        }
    }

    manifest.slabs.sort_by(|a, b| a.file.cmp(&b.file));
    manifest.jobs.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(manifest)
}

fn build_manifest_from_git_ref(
    app_dir: &Path,
    git_ref: &str,
) -> Result<StaticManifest, Box<dyn std::error::Error>> {
    validate_git_ref(git_ref)?;

    let prefix_out = std::process::Command::new("git")
        .arg("-C")
        .arg(app_dir)
        .args(["rev-parse", "--show-prefix"])
        .output()?;
    if !prefix_out.status.success() {
        return Err(format!(
            "`slabs manifest --diff {git_ref}` failed: not a git repository and file does not exist"
        )
        .into());
    }
    let prefix = String::from_utf8_lossy(&prefix_out.stdout)
        .trim()
        .to_string();

    let mut ls_cmd = std::process::Command::new("git");
    ls_cmd
        .arg("-C")
        .arg(app_dir)
        .args(["ls-tree", "-r", "--name-only", "--full-tree", git_ref]);
    if !prefix.is_empty() {
        ls_cmd.arg("--").arg(&prefix);
    }
    let ls_out = ls_cmd.output()?;
    if !ls_out.status.success() {
        return Err(format!(
            "`git ls-tree {git_ref}` failed: {}",
            String::from_utf8_lossy(&ls_out.stderr).trim()
        )
        .into());
    }

    let mut manifest = StaticManifest::default();
    for repo_path in String::from_utf8_lossy(&ls_out.stdout).lines() {
        let trimmed = repo_path.trim();
        if trimmed.is_empty()
            || !Path::new(trimmed)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
        {
            continue;
        }
        let rel_str = trimmed.strip_prefix(&prefix).unwrap_or(trimmed);
        let rel_path = Path::new(rel_str);

        if let Some((feature, stem, _)) =
            extract_slab_from_path(rel_path).filter(|_| is_discovered_slab_file(rel_path))
        {
            let show_out = std::process::Command::new("git")
                .arg("-C")
                .arg(app_dir)
                .args(["show", &format!("{git_ref}:{trimmed}")])
                .output()?;
            if show_out.status.success() {
                let content = String::from_utf8_lossy(&show_out.stdout);
                manifest
                    .slabs
                    .push(parse_slab_contract(rel_str, &feature, &stem, &content));
            }
        } else if is_discovered_job_file(rel_path) {
            if let Some(stem) = rel_path.file_stem().and_then(|s| s.to_str()) {
                let show_out = std::process::Command::new("git")
                    .arg("-C")
                    .arg(app_dir)
                    .args(["show", &format!("{git_ref}:{trimmed}")])
                    .output()?;
                if show_out.status.success() {
                    let content = String::from_utf8_lossy(&show_out.stdout);
                    manifest
                        .jobs
                        .push(parse_job_contract(rel_str, stem, &content));
                }
            }
        }
    }

    manifest.slabs.sort_by(|a, b| a.file.cmp(&b.file));
    manifest.jobs.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(manifest)
}

fn diff_manifests(baseline: &StaticManifest, current: &StaticManifest) -> ManifestDiff {
    let mut diff = ManifestDiff::default();

    let base_slabs: BTreeMap<&str, &SlabContract> = baseline
        .slabs
        .iter()
        .map(|s| (s.file.as_str(), s))
        .collect();
    let curr_slabs: BTreeMap<&str, &SlabContract> =
        current.slabs.iter().map(|s| (s.file.as_str(), s)).collect();

    for (file, curr) in &curr_slabs {
        match base_slabs.get(file) {
            None => diff.added_slabs.push((*curr).clone()),
            Some(base) => {
                let mut changes = Vec::new();
                let mut security_warnings = Vec::new();

                if base.method != curr.method {
                    changes.push(format!("method: {} -> {}", base.method, curr.method));
                }
                if base.path != curr.path {
                    changes.push(format!("path: {} -> {}", base.path, curr.path));
                }
                if base.auth != curr.auth {
                    if auth_strength(&curr.auth) < auth_strength(&base.auth) {
                        security_warnings.push(format!(
                            "[SECURITY] auth weakened: {} -> {}",
                            base.auth, curr.auth
                        ));
                    } else {
                        changes.push(format!("auth: {} -> {}", base.auth, curr.auth));
                    }
                }
                if base.skip_csrf != curr.skip_csrf {
                    if !base.skip_csrf && curr.skip_csrf {
                        security_warnings
                            .push("[SECURITY] skip_csrf enabled: false -> true".to_string());
                    } else {
                        changes.push(format!(
                            "skip_csrf: {} -> {}",
                            base.skip_csrf, curr.skip_csrf
                        ));
                    }
                }
                if base.csrf_token != curr.csrf_token {
                    if base.csrf_token && !curr.csrf_token {
                        security_warnings
                            .push("[SECURITY] csrf_token check removed: true -> false".to_string());
                    } else {
                        changes.push(format!(
                            "csrf_token: {} -> {}",
                            base.csrf_token, curr.csrf_token
                        ));
                    }
                }
                if base.tables_read != curr.tables_read {
                    changes.push(format!(
                        "tables_read: [{}] -> [{}]",
                        base.tables_read.join(", "),
                        curr.tables_read.join(", ")
                    ));
                }
                if base.tables_written != curr.tables_written {
                    changes.push(format!(
                        "tables_written: [{}] -> [{}]",
                        base.tables_written.join(", "),
                        curr.tables_written.join(", ")
                    ));
                }
                if base.jobs_enqueued != curr.jobs_enqueued {
                    changes.push(format!(
                        "jobs_enqueued: [{}] -> [{}]",
                        base.jobs_enqueued.join(", "),
                        curr.jobs_enqueued.join(", ")
                    ));
                }
                if base.has_tests != curr.has_tests {
                    changes.push(format!(
                        "has_tests: {} -> {}",
                        base.has_tests, curr.has_tests
                    ));
                }

                if !changes.is_empty() || !security_warnings.is_empty() {
                    diff.changed_slabs.push(ChangedSlabEntry {
                        file: (*file).to_string(),
                        changes,
                        security_warnings,
                    });
                }
            }
        }
    }

    for (file, base) in &base_slabs {
        if !curr_slabs.contains_key(file) {
            diff.removed_slabs.push((*base).clone());
        }
    }

    let base_jobs: BTreeMap<&str, &JobContract> =
        baseline.jobs.iter().map(|j| (j.file.as_str(), j)).collect();
    let curr_jobs: BTreeMap<&str, &JobContract> =
        current.jobs.iter().map(|j| (j.file.as_str(), j)).collect();

    for (file, curr) in &curr_jobs {
        match base_jobs.get(file) {
            None => diff.added_jobs.push((*curr).clone()),
            Some(base) => {
                let mut changes = Vec::new();
                if base.name != curr.name {
                    changes.push(format!("name: {} -> {}", base.name, curr.name));
                }
                if base.tables_read != curr.tables_read {
                    changes.push(format!(
                        "tables_read: [{}] -> [{}]",
                        base.tables_read.join(", "),
                        curr.tables_read.join(", ")
                    ));
                }
                if base.tables_written != curr.tables_written {
                    changes.push(format!(
                        "tables_written: [{}] -> [{}]",
                        base.tables_written.join(", "),
                        curr.tables_written.join(", ")
                    ));
                }
                if base.jobs_enqueued != curr.jobs_enqueued {
                    changes.push(format!(
                        "jobs_enqueued: [{}] -> [{}]",
                        base.jobs_enqueued.join(", "),
                        curr.jobs_enqueued.join(", ")
                    ));
                }
                if base.has_tests != curr.has_tests {
                    changes.push(format!(
                        "has_tests: {} -> {}",
                        base.has_tests, curr.has_tests
                    ));
                }
                if !changes.is_empty() {
                    diff.changed_jobs.push(ChangedJobEntry {
                        file: (*file).to_string(),
                        changes,
                    });
                }
            }
        }
    }

    for (file, base) in &base_jobs {
        if !curr_jobs.contains_key(file) {
            diff.removed_jobs.push((*base).clone());
        }
    }

    diff
}

fn format_tables_rw(reads: &[String], writes: &[String]) -> String {
    match (reads.is_empty(), writes.is_empty()) {
        (true, true) => "-".to_string(),
        (false, true) => format!("R: {}", reads.join(", ")),
        (true, false) => format!("W: {}", writes.join(", ")),
        (false, false) => format!("R: {} | W: {}", reads.join(", "), writes.join(", ")),
    }
}

fn format_manifest_table(manifest: &StaticManifest) -> String {
    let mut out = String::new();
    if manifest.slabs.is_empty() {
        out.push_str("No slabs discovered.\n");
    } else {
        let rows: Vec<Vec<String>> = manifest
            .slabs
            .iter()
            .map(|s| {
                let mut auth_col = s.auth.clone();
                if s.skip_csrf {
                    auth_col.push_str(" (skip_csrf)");
                }
                if s.csrf_token {
                    auth_col.push_str(" (csrf_token)");
                }
                let jobs_col = if s.jobs_enqueued.is_empty() {
                    "-".to_string()
                } else {
                    s.jobs_enqueued.join(", ")
                };
                vec![
                    s.method.clone(),
                    s.path.clone(),
                    auth_col,
                    format_tables_rw(&s.tables_read, &s.tables_written),
                    jobs_col,
                    if s.has_tests { "yes" } else { "no" }.to_string(),
                    s.file.clone(),
                ]
            })
            .collect();
        out.push_str(&render_table(
            &[
                "METHOD",
                "PATH",
                "AUTH",
                "TABLES (R/W)",
                "JOBS",
                "TESTS",
                "FILE",
            ],
            &rows,
            &[false, false, false, false, false, false, false],
        ));
    }

    if !manifest.jobs.is_empty() {
        out.push('\n');
        let job_rows: Vec<Vec<String>> = manifest
            .jobs
            .iter()
            .map(|j| {
                let enq = if j.jobs_enqueued.is_empty() {
                    "-".to_string()
                } else {
                    j.jobs_enqueued.join(", ")
                };
                vec![
                    j.name.clone(),
                    format_tables_rw(&j.tables_read, &j.tables_written),
                    enq,
                    if j.has_tests { "yes" } else { "no" }.to_string(),
                    j.file.clone(),
                ]
            })
            .collect();
        out.push_str(&render_table(
            &["JOB", "TABLES (R/W)", "ENQUEUES", "TESTS", "FILE"],
            &job_rows,
            &[false, false, false, false, false],
        ));
    }

    out
}

fn format_manifest_diff(diff: &ManifestDiff) -> String {
    if diff.is_empty() {
        return "No manifest changes detected.\n".to_string();
    }

    let mut out = String::new();
    for s in &diff.added_slabs {
        let _ = writeln!(
            out,
            "+ ADDED   {} {} [{}] ({})",
            s.method, s.path, s.auth, s.file
        );
    }
    for s in &diff.removed_slabs {
        let _ = writeln!(
            out,
            "- REMOVED {} {} [{}] ({})",
            s.method, s.path, s.auth, s.file
        );
    }
    for c in &diff.changed_slabs {
        let mut parts = c.security_warnings.clone();
        parts.extend(c.changes.clone());
        let _ = writeln!(out, "~ CHANGED {}  {}", c.file, parts.join("; "));
    }
    for j in &diff.added_jobs {
        let _ = writeln!(out, "+ ADDED   job {} ({})", j.name, j.file);
    }
    for j in &diff.removed_jobs {
        let _ = writeln!(out, "- REMOVED job {} ({})", j.name, j.file);
    }
    for c in &diff.changed_jobs {
        let _ = writeln!(out, "~ CHANGED {}  {}", c.file, c.changes.join("; "));
    }
    out
}

fn manifest_diff_to_json(diff: &ManifestDiff) -> Value {
    let added_slabs: Vec<Value> = diff
        .added_slabs
        .iter()
        .map(|s| json!({ "file": s.file, "method": s.method, "path": s.path, "auth": s.auth }))
        .collect();
    let removed_slabs: Vec<Value> = diff
        .removed_slabs
        .iter()
        .map(|s| json!({ "file": s.file, "method": s.method, "path": s.path, "auth": s.auth }))
        .collect();
    let changed_slabs: Vec<Value> = diff
        .changed_slabs
        .iter()
        .map(|c| {
            json!({
                "file": c.file,
                "changes": c.changes,
                "security_warnings": c.security_warnings,
            })
        })
        .collect();
    let added_jobs: Vec<Value> = diff
        .added_jobs
        .iter()
        .map(|j| json!({ "file": j.file, "name": j.name }))
        .collect();
    let removed_jobs: Vec<Value> = diff
        .removed_jobs
        .iter()
        .map(|j| json!({ "file": j.file, "name": j.name }))
        .collect();
    let changed_jobs: Vec<Value> = diff
        .changed_jobs
        .iter()
        .map(|c| json!({ "file": c.file, "changes": c.changes }))
        .collect();

    json!({
        "added_slabs": added_slabs,
        "removed_slabs": removed_slabs,
        "changed_slabs": changed_slabs,
        "added_jobs": added_jobs,
        "removed_jobs": removed_jobs,
        "changed_jobs": changed_jobs,
    })
}

fn run_manifest(
    app_dir: &Path,
    json_out: bool,
    write_path: Option<&Path>,
    diff_target: Option<&str>,
    fail_on_auth_downgrade: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if fail_on_auth_downgrade && diff_target.is_none() {
        return Err("`--fail-on-auth-downgrade` requires `--diff <snapshot_or_git_ref>`".into());
    }

    let current = build_manifest(app_dir)?;

    if let Some(target_path) = write_path {
        if let Some(parent) = target_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let serialized = format!("{}\n", serde_json::to_string_pretty(&current.to_json())?);
        fs::write(target_path, serialized)?;
        println!("Wrote manifest snapshot to {}", target_path.display());
        if diff_target.is_none() && !json_out {
            return Ok(());
        }
    }

    if let Some(target) = diff_target {
        let candidate_path = Path::new(target);
        let baseline = if candidate_path.is_file() {
            let raw = fs::read_to_string(candidate_path)?;
            let parsed: Value = serde_json::from_str(&raw)?;
            StaticManifest::from_json(&parsed)?
        } else {
            build_manifest_from_git_ref(app_dir, target)?
        };
        let diff = diff_manifests(&baseline, &current);
        if json_out {
            println!(
                "{}",
                serde_json::to_string_pretty(&manifest_diff_to_json(&diff))?
            );
        } else {
            print!("{}", format_manifest_diff(&diff));
        }
        if fail_on_auth_downgrade {
            let security_warnings: usize = diff
                .changed_slabs
                .iter()
                .map(|c| c.security_warnings.len())
                .sum();
            if security_warnings > 0 {
                return Err(format!(
                    "manifest diff failed: {security_warnings} [SECURITY] auth or CSRF downgrade(s) detected (hint: run `slabs docs read authentication`)"
                )
                .into());
            }
        }
        return Ok(());
    }

    if json_out {
        println!("{}", serde_json::to_string_pretty(&current.to_json())?);
    } else {
        print!("{}", format_manifest_table(&current));
    }

    Ok(())
}

// ============================================================================
// Incident & performance inspection (`slabs incidents`)
// ============================================================================

fn normalize_base_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .ok_or_else(|| {
            format!("invalid base URL `{raw}`: must start with `http://` or `https://`")
        })?;
    if rest.is_empty() || rest.chars().any(char::is_whitespace) {
        return Err(format!("invalid base URL `{raw}`"));
    }
    Ok(trimmed.to_string())
}

fn validate_incident_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 128 {
        return Err(format!(
            "invalid incident ID `{id}`: must be 1 to 128 characters"
        ));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(format!(
            "invalid incident ID `{id}`: only ASCII letters, digits, `_`, and `-` are allowed"
        ));
    }
    Ok(())
}

fn build_http_client() -> Result<reqwest::Client, Box<dyn std::error::Error>> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(concat!("slabs-cli/", env!("CARGO_PKG_VERSION")))
        .build()?;
    Ok(client)
}

fn apply_bearer_auth(req: reqwest::RequestBuilder, token: Option<&str>) -> reqwest::RequestBuilder {
    match token.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => req.bearer_auth(t),
        None => req,
    }
}

async fn parse_json_response(
    resp: reqwest::Response,
    endpoint: &str,
) -> Result<Value, Box<dyn std::error::Error>> {
    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        let hint = if status == reqwest::StatusCode::UNAUTHORIZED
            || status == reqwest::StatusCode::NOT_FOUND
        {
            " (hint: pass `--token` or set `SLABS_METRICS_TOKEN` in staging/production)"
        } else {
            ""
        };
        let snippet = truncate_str(body.trim(), 200);
        if snippet.is_empty() {
            return Err(format!("request to {endpoint} failed with HTTP {status}{hint}").into());
        }
        return Err(
            format!("request to {endpoint} failed with HTTP {status}: {snippet}{hint}").into(),
        );
    }
    if body.trim().is_empty() {
        return Ok(json!({}));
    }
    let parsed: Value = serde_json::from_str(&body)
        .map_err(|e| format!("invalid JSON response from {endpoint}: {e}"))?;
    Ok(parsed)
}

async fn run_incidents_list(
    base_url: &str,
    token: Option<&str>,
    status: IncidentStatusFilter,
    limit: u32,
    json_out: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let base = normalize_base_url(base_url)?;
    let endpoint = format!(
        "{base}/_slabs/incidents?status={}&limit={limit}",
        status.as_str()
    );
    let client = build_http_client()?;
    let req = apply_bearer_auth(
        client
            .get(&endpoint)
            .header(reqwest::header::ACCEPT, "application/json"),
        token,
    );
    let resp = req.send().await?;
    let payload = parse_json_response(resp, &endpoint).await?;

    if json_out {
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        print!("{}", format_incidents_list_table(&payload));
    }
    Ok(())
}

async fn run_incidents_show(
    base_url: &str,
    token: Option<&str>,
    id: &str,
    json_out: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let base = normalize_base_url(base_url)?;
    validate_incident_id(id)?;
    let endpoint = format!("{base}/_slabs/incidents/{id}");
    let client = build_http_client()?;
    let req = apply_bearer_auth(
        client
            .get(&endpoint)
            .header(reqwest::header::ACCEPT, "application/json"),
        token,
    );
    let resp = req.send().await?;
    let payload = parse_json_response(resp, &endpoint).await?;

    if json_out {
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        print!("{}", format_incident_detail(&payload));
    }
    Ok(())
}

async fn run_incidents_resolve(
    base_url: &str,
    token: Option<&str>,
    id: &str,
    sha: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let base = normalize_base_url(base_url)?;
    validate_incident_id(id)?;
    let endpoint = format!("{base}/_slabs/incidents/{id}/resolve");
    let client = build_http_client()?;
    let body = json!({ "resolved_in_sha": sha });
    let req = apply_bearer_auth(
        client
            .post(&endpoint)
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&body),
        token,
    );
    let resp = req.send().await?;
    let _payload = parse_json_response(resp, &endpoint).await?;

    if let Some(commit) = sha {
        println!("Resolved incident `{id}` (resolved_in_sha: {commit})");
    } else {
        println!("Resolved incident `{id}`");
    }
    Ok(())
}

async fn run_incidents_perf(
    base_url: &str,
    token: Option<&str>,
    json_out: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let base = normalize_base_url(base_url)?;
    let endpoint = format!("{base}/_slabs/metrics");
    let client = build_http_client()?;
    let req = apply_bearer_auth(
        client
            .get(&endpoint)
            .header(reqwest::header::ACCEPT, "application/json"),
        token,
    );
    let resp = req.send().await?;
    let payload = parse_json_response(resp, &endpoint).await?;

    if json_out {
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        print!("{}", format_perf_table(&payload));
    }
    Ok(())
}

fn value_str<'a>(obj: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for key in keys {
        if let Some(s) = obj.get(*key).and_then(Value::as_str) {
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

fn value_u64(obj: &Value, keys: &[&str]) -> u64 {
    for key in keys {
        if let Some(v) = obj.get(*key) {
            if let Some(n) = v.as_u64() {
                return n;
            }
            if let Some(n) = v.as_i64().and_then(|i| u64::try_from(i).ok()) {
                return n;
            }
        }
    }
    0
}

fn value_f64(obj: &Value, keys: &[&str]) -> f64 {
    for key in keys {
        if let Some(v) = obj.get(*key) {
            if let Some(n) = v.as_f64() {
                return n;
            }
        }
    }
    0.0
}

fn truncate_str(input: &str, max_chars: usize) -> String {
    let clean: String = input
        .chars()
        .map(|c| {
            if c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            }
        })
        .collect();
    let count = clean.chars().count();
    if count <= max_chars {
        return clean;
    }
    if max_chars <= 3 {
        return clean.chars().take(max_chars).collect();
    }
    let mut out: String = clean.chars().take(max_chars - 3).collect();
    out.push_str("...");
    out
}

fn render_table(headers: &[&str], rows: &[Vec<String>], right_align: &[bool]) -> String {
    let mut widths: Vec<usize> = headers.iter().map(|h| h.len()).collect();
    for row in rows {
        for (idx, cell) in row.iter().enumerate() {
            if let Some(w) = widths.get_mut(idx) {
                *w = (*w).max(cell.chars().count());
            }
        }
    }

    let mut out = String::new();
    for (idx, header) in headers.iter().enumerate() {
        if idx > 0 {
            out.push_str("  ");
        }
        let width = widths[idx];
        let is_last = idx + 1 == headers.len();
        if right_align.get(idx).copied().unwrap_or(false) {
            let _ = write!(out, "{header:>width$}");
        } else if is_last {
            out.push_str(header);
        } else {
            let _ = write!(out, "{header:<width$}");
        }
    }
    out.push('\n');

    for row in rows {
        for (idx, cell) in row.iter().enumerate() {
            if idx > 0 {
                out.push_str("  ");
            }
            let width = widths[idx];
            let is_last = idx + 1 == headers.len();
            if right_align.get(idx).copied().unwrap_or(false) {
                let _ = write!(out, "{cell:>width$}");
            } else if is_last {
                out.push_str(cell);
            } else {
                let _ = write!(out, "{cell:<width$}");
            }
        }
        out.push('\n');
    }

    out
}

fn format_incidents_list_table(payload: &Value) -> String {
    let items = payload
        .get("incidents")
        .and_then(Value::as_array)
        .or_else(|| payload.as_array());

    let Some(list) = items else {
        return "No incidents found.\n".to_string();
    };
    if list.is_empty() {
        return "No incidents found.\n".to_string();
    }

    let rows: Vec<Vec<String>> = list
        .iter()
        .map(|item| {
            let id = value_str(item, &["id"]).unwrap_or("-").to_string();
            let kind = value_str(item, &["kind"]).unwrap_or("-").to_string();
            let occ = value_u64(item, &["occurrences", "count"]).to_string();
            let source_file = value_str(item, &["source_file", "slab_name"])
                .unwrap_or("-")
                .to_string();
            let route = value_str(item, &["route_pattern", "route"])
                .unwrap_or("-")
                .to_string();
            let err_msg = truncate_str(
                value_str(item, &["error_message", "message"]).unwrap_or("-"),
                64,
            );
            vec![id, kind, occ, source_file, route, err_msg]
        })
        .collect();

    render_table(
        &[
            "ID",
            "KIND",
            "OCCURRENCES",
            "SOURCE_FILE",
            "ROUTE",
            "ERROR_MESSAGE",
        ],
        &rows,
        &[false, false, true, false, false, false],
    )
}

fn format_incident_detail(payload: &Value) -> String {
    let item = payload
        .get("incident")
        .filter(|v| v.is_object())
        .unwrap_or(payload);

    let mut out = String::new();
    let _ = writeln!(
        out,
        "ID:            {}",
        value_str(item, &["id"]).unwrap_or("-")
    );
    if let Some(status) = value_str(item, &["status"]) {
        let _ = writeln!(out, "Status:        {status}");
    }
    let _ = writeln!(
        out,
        "Kind:          {}",
        value_str(item, &["kind"]).unwrap_or("-")
    );
    let _ = writeln!(
        out,
        "Occurrences:   {}",
        value_u64(item, &["occurrences", "count"])
    );
    if let Some(fp) = value_str(item, &["fingerprint"]) {
        let _ = writeln!(out, "Fingerprint:   {fp}");
    }
    let _ = writeln!(
        out,
        "Source File:   {}",
        value_str(item, &["source_file", "slab_name"]).unwrap_or("-")
    );
    let _ = writeln!(
        out,
        "Route Pattern: {}",
        value_str(item, &["route_pattern", "route"]).unwrap_or("-")
    );
    if let Some(code) = item.get("status_code").and_then(Value::as_i64) {
        let _ = writeln!(out, "Status Code:   {code}");
    }
    let _ = writeln!(
        out,
        "Git SHA:       {}",
        value_str(item, &["git_sha"]).unwrap_or("-")
    );
    if let Some(first) = value_str(item, &["first_seen_at"]) {
        let _ = writeln!(out, "First Seen:    {first}");
    }
    if let Some(last) = value_str(item, &["last_seen_at"]) {
        let _ = writeln!(out, "Last Seen:     {last}");
    }
    if let Some(resolved_sha) = value_str(item, &["resolved_in_sha"]) {
        let _ = writeln!(out, "Resolved SHA:  {resolved_sha}");
    }
    let _ = writeln!(
        out,
        "Error Message: {}",
        value_str(item, &["error_message", "message"]).unwrap_or("-")
    );

    let context_val = item.get("context_json").or_else(|| item.get("context"));
    if let Some(ctx) = context_val.filter(|v| !v.is_null()) {
        let formatted_ctx = match ctx {
            Value::String(s) => serde_json::from_str::<Value>(s)
                .ok()
                .and_then(|v| serde_json::to_string_pretty(&v).ok())
                .unwrap_or_else(|| s.clone()),
            other => serde_json::to_string_pretty(other).unwrap_or_else(|_| other.to_string()),
        };
        if !formatted_ctx.trim().is_empty() {
            let _ = writeln!(out, "\nContext:\n{formatted_ctx}");
        }
    }

    if let Some(detail) = value_str(item, &["detail"]) {
        let _ = writeln!(out, "\nDetail:\n{detail}");
    }

    let repro = value_str(item, &["repro_hint"]).or_else(|| value_str(payload, &["repro_hint"]));
    if let Some(hint) = repro {
        let _ = writeln!(out, "\nRepro Hint:\n{hint}");
    }

    let repro_test =
        value_str(item, &["repro_test"]).or_else(|| value_str(payload, &["repro_test"]));
    if let Some(skeleton) = repro_test {
        let _ = writeln!(out, "\nRepro Test (paste into source_file):\n{skeleton}");
    }

    out
}

fn format_ms(ms: f64) -> String {
    if (ms - ms.round()).abs() < 0.05 {
        format!("{:.0}ms", ms.round())
    } else {
        format!("{ms:.1}ms")
    }
}

fn format_perf_table(payload: &Value) -> String {
    let mut out = String::new();

    let routes = payload
        .get("routes")
        .and_then(Value::as_array)
        .or_else(|| payload.pointer("/http/routes").and_then(Value::as_array))
        .or_else(|| payload.get("per_route").and_then(Value::as_array));

    if let Some(route_list) = routes.filter(|r| !r.is_empty()) {
        let mut entries: Vec<(&Value, f64, f64, u64)> = route_list
            .iter()
            .map(|r| {
                let p95 = value_f64(r, &["p95_ms", "p95"]);
                let max = value_f64(r, &["max_latency_ms", "max_ms", "max"]);
                let reqs = value_u64(r, &["requests", "requests_total", "count"]);
                (r, p95, max, reqs)
            })
            .collect();

        entries.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| b.2.total_cmp(&a.2))
                .then_with(|| b.3.cmp(&a.3))
        });

        let rows: Vec<Vec<String>> = entries
            .into_iter()
            .map(|(item, p95, max, reqs)| {
                let source_file = value_str(item, &["source_file", "slab", "name"])
                    .unwrap_or("-")
                    .to_string();
                let method = value_str(item, &["method"]).unwrap_or("");
                let route = value_str(item, &["route_pattern", "route", "path"]).unwrap_or("-");
                let method_route = if method.is_empty() {
                    route.to_string()
                } else {
                    format!("{method} {route}")
                };
                let p50 = value_f64(item, &["p50_ms", "p50"]);
                let p99 = value_f64(item, &["p99_ms", "p99"]);
                let slow = value_u64(item, &["slow_count", "slow_requests", "slow"]);
                let err_5xx = value_u64(item, &["errors_5xx", "status_5xx", "5xx"]);

                vec![
                    source_file,
                    method_route,
                    format_ms(p50),
                    format_ms(p95),
                    format_ms(p99),
                    format_ms(max),
                    slow.to_string(),
                    err_5xx.to_string(),
                    reqs.to_string(),
                ]
            })
            .collect();

        out.push_str(&render_table(
            &[
                "SOURCE_FILE",
                "METHOD ROUTE",
                "P50",
                "P95",
                "P99",
                "MAX",
                "SLOW",
                "5XX",
                "REQS",
            ],
            &rows,
            &[false, false, true, true, true, true, true, true, true],
        ));
    } else {
        out.push_str("No per-route latency metrics recorded yet.\n");
    }

    out.push('\n');

    if let Some(http) = payload.get("http").filter(|v| v.is_object()) {
        let reqs = value_u64(http, &["requests_total"]);
        let err_5xx = value_u64(http, &["errors_5xx_total"]);
        let avg = value_f64(http, &["avg_latency_ms"]);
        let _ = writeln!(
            out,
            "HTTP:      requests={reqs}  errors_5xx={err_5xx}  avg_latency={}",
            format_ms(avg)
        );
    }

    if let Some(jobs) = payload.get("jobs").filter(|v| v.is_object()) {
        let pending = value_u64(jobs, &["pending"]);
        let running = value_u64(jobs, &["running"]);
        let dead = value_u64(jobs, &["dead"]);
        let completed = value_u64(jobs, &["completed"]);
        let _ = writeln!(
            out,
            "Jobs:      pending={pending}  running={running}  dead={dead}  completed={completed}"
        );
    }

    let open_incidents = payload
        .get("incidents")
        .filter(|v| v.is_object())
        .map(|inc| value_u64(inc, &["active", "open", "open_count", "count"]))
        .or_else(|| payload.get("open_incidents").and_then(Value::as_u64))
        .unwrap_or(0);
    let _ = writeln!(out, "Incidents: open={open_incidents}");

    if let Some(realtime) = payload.get("realtime").filter(|v| v.is_object()) {
        let topics = value_u64(realtime, &["active_topics"]);
        let _ = writeln!(out, "Realtime:  active_topics={topics}");
    }

    out
}

// ============================================================================
// Offline version-matched documentation (`slabs docs path|list|read`)
// ============================================================================

fn resolve_bundled_docs_dir(app_dir: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let manifest = app_dir.join("Cargo.toml");
    if manifest.is_file() {
        let output = std::process::Command::new("cargo")
            .args(["metadata", "--format-version", "1"])
            .arg("--manifest-path")
            .arg(&manifest)
            .output()?;
        if output.status.success() {
            let meta: Value = serde_json::from_slice(&output.stdout)?;
            if let Some(packages) = meta.get("packages").and_then(Value::as_array) {
                for pkg in packages {
                    if pkg.get("name").and_then(Value::as_str) == Some("slabs-framework") {
                        if let Some(mp) = pkg.get("manifest_path").and_then(Value::as_str) {
                            let crate_dir =
                                Path::new(mp).parent().unwrap_or_else(|| Path::new("."));
                            let docs_dir = crate_dir.join("docs");
                            if docs_dir.is_dir() {
                                return Ok(docs_dir);
                            }
                            let version = pkg
                                .get("version")
                                .and_then(Value::as_str)
                                .unwrap_or("unknown");
                            return Err(format!(
                                "installed `slabs-framework` v{version} at {} does not bundle offline docs (upgrade to >= 0.8.0)",
                                crate_dir.display()
                            )
                            .into());
                        }
                    }
                }
            }
        }
    }

    let workspace_fallback = app_dir.join("crates/slabs/docs");
    if workspace_fallback.is_dir() {
        return Ok(workspace_fallback);
    }

    Err(format!(
        "could not locate `slabs-framework` offline docs from {} (run inside a Slabs app directory with `slabs-framework >= 0.8.0`)",
        app_dir.display()
    )
    .into())
}

fn collect_markdown_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> std::io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect_markdown_files(root, &path, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    Ok(())
}

fn list_bundled_doc_topics(
    docs_dir: &Path,
) -> Result<Vec<(String, String)>, Box<dyn std::error::Error>> {
    let mut rels = Vec::new();
    collect_markdown_files(docs_dir, docs_dir, &mut rels)?;
    rels.sort();
    let mut topics = Vec::with_capacity(rels.len());
    for rel in rels {
        let full = docs_dir.join(&rel);
        let content = fs::read_to_string(&full)?;
        let title = content
            .lines()
            .next()
            .unwrap_or("")
            .trim_start_matches('#')
            .trim()
            .to_string();
        topics.push((rel, title));
    }
    Ok(topics)
}

fn find_bundled_doc_file(
    docs_dir: &Path,
    topic: Option<&str>,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let Some(raw_topic) = topic.map(str::trim).filter(|s| !s.is_empty()) else {
        let index = docs_dir.join("INDEX.md");
        if index.is_file() {
            return Ok(index);
        }
        return Err(format!("missing INDEX.md in {}", docs_dir.display()).into());
    };

    if raw_topic.contains("..") {
        return Err("topic must not contain `..`".into());
    }

    let query = raw_topic.trim_start_matches('/').to_ascii_lowercase();
    let query_no_ext = query.strip_suffix(".md").unwrap_or(&query);

    let topics = list_bundled_doc_topics(docs_dir)?;

    // 1. Exact relative path match (with or without `.md`)
    for (rel, _) in &topics {
        let rel_lower = rel.to_ascii_lowercase();
        let rel_no_ext = rel_lower.strip_suffix(".md").unwrap_or(&rel_lower);
        if rel_lower == query || rel_no_ext == query_no_ext {
            return Ok(docs_dir.join(rel));
        }
    }

    // 2. Exact filename stem match (e.g. `authentication` -> `security/authentication.md`)
    let stem_matches: Vec<&String> = topics
        .iter()
        .filter_map(|(rel, _)| {
            let stem = Path::new(rel)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            (stem == query_no_ext).then_some(rel)
        })
        .collect();
    if stem_matches.len() == 1 {
        return Ok(docs_dir.join(stem_matches[0]));
    }

    // 3. Unique substring match on relative path
    let sub_matches: Vec<&String> = topics
        .iter()
        .filter_map(|(rel, _)| {
            rel.to_ascii_lowercase()
                .contains(query_no_ext)
                .then_some(rel)
        })
        .collect();
    if sub_matches.len() == 1 {
        return Ok(docs_dir.join(sub_matches[0]));
    }

    if sub_matches.len() > 1 {
        let choices = sub_matches
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!("ambiguous docs topic `{raw_topic}`; matches: {choices}").into());
    }

    let available = topics
        .iter()
        .map(|(rel, _)| rel.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!("unknown docs topic `{raw_topic}`; available: {available}").into())
}

// ============================================================================
// Bundled agent skills for `slabs new app`
// ============================================================================

const SKILL_ADD_SLAB: &str = r#"---
name: add-slab
description: End-to-end procedure for creating a new self-contained HTTP Transaction Script in a Slabs application. Use when adding any new endpoint, page, or HTMX fragment handler.
---

# Add a slab

Follow every step in order. Do not create `models/`, `controllers/`, `repositories/`, `services/`, or a central `routes.rs`, and do not edit `src/lib.rs` to wire up routes, jobs, or schedules. Run `slabs docs read principles` for the design rules behind this layout.

## 1. Inspect the schema and version-matched docs

Read domain-only `schema.sql` in the application directory before writing any SQL. Confirm exact table names, column types, foreign keys, and indexes. (Framework `slabs_*` system tables are managed automatically.) If you need exact framework signatures for your `Cargo.lock` version, run `slabs docs read <topic>` (or `slabs docs list`).

## 2. Create the slab file

Place the file at `slabs/<feature>/<action>.rs` (for example `slabs/cards/create_card.rs`), or generate a starter with:

```bash
slabs new slab <feature> <action> --method <get|post|put|patch|delete> --path <route>
# Add --html to scaffold a Maud + HTMX server-rendered slab instead of JSON
slabs new slab <feature> <action> --method get --path /<feature> --html
```

Use Axum 0.8 path syntax: `{id}` for parameters and `{*path}` for wildcards. Never use `:id` or `*path`. Keep `<feature>` and `<action>` lowercase snake_case Rust identifiers.

## 3. Implement the Transaction Script

Structure the file from top to bottom:

1. `pub fn slab() -> SlabDef` with `.name("<feature>.<action>")`, `.summary("...")`, `.public()` if the endpoint intentionally accepts unauthenticated requests (`slabs check` fails with `missing-auth-guard` if a slab neither calls an auth guard nor declares `.public()`), and optional per-slab `.max_body_bytes(...)` to raise or lower the payload limit for upload or webhook endpoints without raising the app-wide cap.
2. Local `Input` and `Output` structs: duplicate small read queries and DTOs freely across slabs instead of creating shared `models/` or `services/` abstractions, but **never** duplicate security invariants or multi-step write state machines across sibling API and HTML slabs (handle content negotiation in one slab or extract feature-local `slabs/<feature>/_helpers.rs`).
3. `async fn handle(...)`:
   - Put authentication and rate-limit guards on line 1 (`ctx.auth.require_session(&jar).await?`, `require_admin`, `require_auth`, `require_write_auth`, and `ctx.rate_limit.check(&key, limit, window_secs)?` on auth or expensive routes). If the route is intentionally public (including routes using `optional_session` or `optional_auth`), call `.public()` on `SlabDef`.
   - Verify resource ownership or tenant/role permissions against `session.user_id` before reading private data or mutating rows (`slabs check` flags unguarded parameterized domain queries with `possible-idor`; annotate intentional public or shared access with `// slabs:allow-unscoped: <reason>`).
   - Validate and trim inputs, returning `SlabError::validation(field, message)`, `SlabError::ValidationErrors`, or `SlabError::bad_request(message)`.
   - Never use `.unwrap()` or `.expect()` in request handler code; propagate errors with `?`. `slabs check` fails on `.unwrap()` and `.expect()` outside `#[cfg(test)]` in `slabs/` and `jobs/`.
   - For read-only `SELECT` queries, execute against `ctx.db.reader()`.
   - For any multi-step write or write with side effects, open `let mut tx = ctx.db.begin().await?;` (`BEGIN IMMEDIATE` on the single writer pool).
   - Use parameterized `sqlx::query` / `sqlx::query_as` only, matching every `?` placeholder 1:1 with `.bind(...)` (`[sql]` verifies schema, syntax, and `?`/`.bind(...)` counts automatically). Never build SQL strings with `format!(` or `+`. Build optional filters and sorts with `QueryBuilder` (`push` for fixed fragments, `push_bind` for values). Wrap SQL in `sqlx::AssertSqlSafe` only when your code assembles it from fixed fragments, with `// slabs:allow-dynamic-sql: <reason>` on the same or preceding line. Escape FTS5 search terms with `slabs::db::fts5_query`.
   - Enqueue background jobs inside the transaction with `ctx.jobs.enqueue_in_tx(&mut tx, ...)` and queue webhooks with `ctx.webhooks.dispatch_in_tx(&mut tx, ...)`. Never rely on `ctx.mail.send(...)` being atomic with `tx`; enqueue a job instead.
   - For recurring background jobs in `jobs/<name>.rs`, export `pub fn schedule() -> ScheduleDef`; `slabs-build` auto-discovers it into `collect_schedules()` without editing `src/lib.rs`.
   - For large uploads and downloads, use streaming blob APIs (`ctx.storage.put_stream(...)` / `put_scoped_stream(...)` and `ctx.storage.get_stream(...)`) paired with `.max_body_bytes(...)` instead of buffering entire files in memory.
   - For shared form edits where stale saves could overwrite concurrent changes, use the opt-in **Optimistic Offline Lock** pattern: add `version INTEGER NOT NULL DEFAULT 1` to the table, run `UPDATE ... SET ..., version = version + 1 WHERE id = ? AND version = ?`, and return `SlabError::conflict("record was modified by another user")` (`409 Conflict`) when `res.rows_affected() == 0`. Skip this pattern for append-only rows, hot counters, or CRDT collaborative documents.
   - Commit with `tx.commit().await?;`.
   - For HTML responses, render with `maud!`, `html::Page::new(title, body)` (or `html::document(...)`), optional app-level chrome in `slabs/_layout.rs` (`crate::discovered_slabs::_layout::...`), and `html::render_markdown(&untrusted_md)` for user-authored Markdown. Avoid `PreEscaped(`; if a trusted static snippet requires it, document why on the same or preceding line with `// slabs:allow-raw-html: <reason>`.

## 4. Add a co-located test

Add `#[cfg(test)] mod tests` at the bottom of the same slab file using `crate::test_app().await` with at least one `#[test]` or `#[tokio::test]`. Use `app.acting_as(user_id, role).await` or `app.acting_as_bearer(...)` plus chainable assertions (`assert_ok()`, `assert_created()`, `assert_unauthorized()`, `assert_contains(...)`, `assert_redirect(...)`) to verify status codes, database state or JSON/HTML output, and at least one unauthorized or invalid-input case. `slabs check --slab` and `slabs check --changed` fail on zero tests when a targeted slab has no co-located test.

## 5. Verify before finishing

Run these commands from the application directory:

```bash
# Only needed if you added new Tailwind CSS classes in slabs/
slabs css

slabs fmt --check || slabs fmt

# Fast targeted verification while iterating on one slab (fails on 0 tests)
slabs check --slab <feature>/<action> --explain

# Or check only git-modified slabs (falls back to full suite if shared files changed)
slabs check --changed --explain

# Full verification before opening a pull request
slabs check --no-docs --explain

# When adding or modifying HTML pages, public routes, HTMX/SSE flows, or `assets/behaviors/*.js`,
# update `tests/bombadil/*.ts` with any new UI or security invariants and run:
slabs verify ui
```
"#;

const SKILL_ADD_MIGRATION: &str = r"---
name: add-migration
description: Procedure for adding SQLite database schema migrations in a Slabs application and keeping domain-only schema.sql and offline SQLx metadata in sync.
---

# Add a database migration

Follow every step in order so `migrations/`, `schema.sql`, and any `.sqlx/` cache stay consistent and rollbacks remain safe. Run `slabs docs read principles` for why raw SQL and `schema.sql` are the source of truth.

## 1. Check existing migrations

List `migrations/` and read `schema.sql` to see the current domain schema. For exact migration, FTS5, and WAL conventions matching your `Cargo.lock` version, run `slabs docs read sql-and-migrations`. Never modify an already-applied migration file; generate a new UTC-timestamped file with `slabs new migration <name>`.

## 2. Design for expand-and-contract rollbacks

Production deployments may need to roll back to the previous container image in seconds. Avoid breaking the previous binary on the first deploy:

- **Expand first:** add nullable columns, columns with `DEFAULT` values, new tables, and new indexes. Ship code that reads and writes both shapes if renaming or replacing a column.
- **Contract later:** drop obsolete columns, tables, or tight constraints in a follow-up migration after the new binary is stable in production.

## 3. Generate and write the migration SQL

Run:

```bash
slabs new migration <name>
```

This creates `migrations/<YYYYMMDDHHMMSS>_<slug>.sql` using a UTC timestamp so parallel agents never collide on migration numbers.

- Use explicit `NOT NULL`, `PRIMARY KEY`, `FOREIGN KEY (...) REFERENCES ... ON DELETE CASCADE`, and indexes for common `WHERE` and `ORDER BY` columns.
- Never `ALTER TABLE ... ADD COLUMN` with both `REFERENCES` and a non-NULL `DEFAULT`. SQLite 3.46 rejects that on a non-empty table (`Cannot add a REFERENCES column with non-NULL default value`) even though an empty test database accepts it. `slabs check` reports `sqlite-add-column-fk`. Add `NOT NULL DEFAULT` without `REFERENCES`, or add a nullable column and backfill.
- Avoid colliding with the 12 framework system tables (`slabs_sessions`, `slabs_magic_links`, `slabs_access_tokens`, `slabs_jobs`, `slabs_mail_outbox`, `slabs_blobs`, `slabs_cache`, `slabs_webhooks`, `slabs_webhook_deliveries`, `slabs_idempotency_keys`, `slabs_audit_log`, `slabs_incidents`).
- For full-text search tables, use SQLite `CREATE VIRTUAL TABLE ... USING fts5(...)` and update the index inside the same `BEGIN IMMEDIATE` transaction.

## 4. Apply migrations and keep `schema.sql` in sync

`slabs db migrate` applies pending SQLite migrations and automatically refreshes domain-only `schema.sql` (excluding framework `slabs_*` system tables) in local development. Pass `--no-dump` (or set `SLABS_ENV=staging|production`) to skip writing `schema.sql`.

```bash
slabs db migrate --database-url sqlite://dev.db?mode=rwc
```

You can also regenerate domain-only `schema.sql` deterministically offline from `migrations/` without a live database:

```bash
slabs db dump-schema
```

## 5. Refresh compile-time SQLx cache (if used)

If the app uses `sqlx::query!` or `sqlx::query_as!` macros, regenerate `.sqlx/`:

```bash
slabs db prepare
```

## 6. Run the verification suite

Every test boots a fresh in-memory SQLite database from `migrations/`, and `slabs check` automatically catches any `schema.sql` drift (`[SCHEMA]`) and validates static SQL queries against the schema:

```bash
slabs check --no-docs
```
";

const SKILL_REVIEW_SLAB: &str = r#"---
name: review-slab
description: Audit a Slabs application or pull request for common agent and Rust pitfalls specific to the Slabs architecture. Use before merging or handing off a feature.
---

# Review a slab

Inspect every added or modified file in `slabs/` and `jobs/` against this checklist. Run `slabs docs read principles` for the architectural rules, and `slabs docs read authentication` or `slabs docs read sqlite-wal` when checking version-matched security or indexing rules. Report concrete `file:line` references for every defect found.

## Architecture and discovery

- No `models/`, `controllers/`, `repositories/`, `services/`, or central `routes.rs` directories were added.
- `src/lib.rs` was not edited to register routes, jobs, or recurring schedules (`pub fn schedule() -> ScheduleDef` in `jobs/*.rs` is auto-discovered), and `test_app()` is gated behind `#[cfg(test)]`.
- Helper files inside `slabs/<feature>/` or `jobs/` start with `_` (so `slabs-build` does not require `slab()` or `job()` and excludes them from route/job registration; feature-local `slabs/<feature>/_helpers.rs` is declared as `pub mod _helpers;` for sibling slabs).
- **Duplication boundary:** duplicate small read queries and DTOs freely across slabs, but **never** duplicate security invariants or multi-step write state machines across sibling API and HTML slabs (handle content negotiation in one slab or extract feature-local `slabs/<feature>/_helpers.rs`).
- Every route path uses Axum 0.8 `{param}` and `{*wildcard}` syntax, never `:param` or `*wildcard`.

## Database and transactions

- Read-only `SELECT` queries use `ctx.db.reader()`.
- Multi-step writes and domain writes paired with jobs or webhooks use `let mut tx = ctx.db.begin().await?;` (`BEGIN IMMEDIATE`), never `ctx.db.pool()` across multiple statements.
- All SQL uses parameterized binds (`.bind(...)`) with 1:1 `?` placeholder counts and zero `format!(` or `+` concatenation inside `sqlx::query(`, `sqlx::query_as(`, or `sqlx::raw_sql(` (`[sql]` verifies schema, syntax, and `?`/`.bind(...)` counts).
- Every `sqlx::AssertSqlSafe(` outside `#[cfg(test)]` wraps SQL that the code assembles from fixed fragments, never request data, and carries a `// slabs:allow-dynamic-sql: <reason>` comment on the same or preceding line (`slabs check` reports a missing one as `assert-sql-safe`).
- FTS5 search queries sanitize user input through `slabs::db::fts5_query`.
- `ctx.mail.send(...)` is not called inside a `tx` block with the expectation of rollback; atomic mail delivery enqueues a job via `ctx.jobs.enqueue_in_tx(&mut tx, ...)`.
- Static read queries avoid unindexed full-table scans (`slabs check --explain` or `--strict-explain`), and any intentional table scan carries `// slabs:allow-scan: <reason>` on the same or preceding line.
- Domain-only `schema.sql` matches the latest SQL in `migrations/` (zero `[SCHEMA]` drift errors).

## Security, payloads, and HTML

- Every slab either calls `ctx.auth.require_session`, `require_admin`, `require_auth`, or `require_write_auth` on line 1 of `handle` or explicitly declares `.public()` on `SlabDef` (enforced as a hard `missing-auth-guard` error by `slabs check`). Protected slabs verify resource ownership or tenant scoping against `session.user_id`; review every `possible-idor` warning from `[security]` and add `// slabs:allow-unscoped: <reason>` only for genuinely public or shared resources.
- Auth, magic-link, and expensive endpoints call `ctx.rate_limit.check(...)`.
- Upload and webhook slabs set explicit `.max_body_bytes(...)` limits and stream large blobs via `ctx.storage.put_stream(...)` / `get_stream(...)` instead of buffering entire payloads in RAM.
- State-changing endpoints rely on the Slabs Fetch Metadata and `Origin` CSRF checks. Only endpoints that authenticate a non-browser caller another way, such as signed inbound webhooks, declare `.skip_csrf()`.
- Slabs that delete data or change permissions verify an action token. Examples are account or organization deletion, member removal, role changes, and ownership transfer. The confirming form renders `html::action_token(&ctx.auth, &session.id, &Method::POST, path)` in a hidden `csrf_token` field. The handler calls `html::verify_action_token(&ctx.auth, &session.id, &Method::POST, uri.path(), &input.csrf_token)?` right after the session guard. In `slabs manifest`, each of these slabs shows `(csrf_token)` next to its auth guard.
- User-authored Markdown is rendered with `html::render_markdown(&text)` rather than `PreEscaped(`. Any legitimate `PreEscaped(` outside `#[cfg(test)]` has a justifying `// slabs:allow-raw-html: <reason>` comment on the same or preceding line.
- Blob download slabs set safe `Content-Disposition` headers for untrusted uploads and do not serve user HTML or SVG inline under the app origin.
- No hardcoded secrets (Stripe live keys, Resend API keys, PEM private keys, or production placeholder secrets) exist anywhere in source or config files.
- `Cargo.toml` enforces `unsafe_code = "forbid"`, and no `unsafe {`, `unsafe fn`, or `#![allow(unsafe_code)]` appears in the codebase.
- Shared form edits that risk overwriting concurrent updates use an opt-in Optimistic Offline Lock (`version INTEGER NOT NULL DEFAULT 1`, `WHERE id = ? AND version = ?`, returning `SlabError::conflict(...)` `409 Conflict` when `rows_affected() == 0`) or a `fingerprint` check. Skip optimistic locks on append-only rows, hot counters, and CRDT collaborative documents.

## Reliability, formatting, and tests

- No `.unwrap()` or `.expect(` calls appear outside `#[cfg(test)]` in `slabs/` or `jobs/`.
- Every new or changed slab includes a co-located `#[cfg(test)] mod tests` block with at least one `#[test]` or `#[tokio::test]` using `crate::test_app().await` (enforced by fail-on-zero-tests in `slabs check --changed` / `--slab`).
- Run `slabs manifest --diff origin/main --fail-on-auth-downgrade` (or `--diff HEAD --fail-on-auth-downgrade`) to review added, removed, and changed routes, tables, and jobs and fail automatically on any `[SECURITY]` auth guard downgrade, newly enabled `skip_csrf`, or removed `csrf_token` check.
- Run `slabs fmt --check` (instead of `cargo fmt --check` alone, which skips `slabs/` and `jobs/`).
- Run `slabs doctor` and `slabs check --no-docs --strict-explain` (add `--verbose` to expand all collapsed `[security]` warnings; runs `[security]` including `possible-idor`, `[sql]` schema + `?`/`.bind(...)` count + `[SCHEMA]` drift, SQLite `EXPLAIN QUERY PLAN` gate, Clippy `-D warnings`, and parallel tests).
- When HTML pages, public routes, HTMX/SSE interactions, or `assets/behaviors/*.js` files changed, verify `tests/bombadil/*.ts` covers the new UI/security invariants and run `slabs verify ui`.
- Confirm bundled framework skills are current with `slabs skills sync --check` (run `slabs skills sync` after upgrading `slabs-cli`).
"#;

const SKILL_DEPLOY_APP: &str = r#"---
name: deploy-app
description: Production deployment, zero-downtime single-writer SQLite rollout, post-deploy verification, and fast rollback procedure for a Slabs application on Kamal 2, Fly.io, Railway, Render, or a bare Linux VPS with Caddy and systemd.
---

# Deploy a Slabs application

Follow this checklist before every production release and keep the rollback steps ready before running the deploy command. Run `slabs docs read principles` for why Slabs ships as a single static binary backed by SQLite and boring infrastructure.

## 1. Pre-flight verification

Run `slabs docs read deployment` if you need the version-matched deployment and environment reference for your `Cargo.lock`. Run every local gate before building an image:

```bash
slabs doctor
slabs check --no-docs
slabs css
```

Confirm all required production environment variables are set in your target secret store (and remove typos or stale `SLABS_*` variables: unknown `SLABS_*` env vars fail closed in `staging` and `production`):

- `SLABS_ENV=production` (enables fail-closed boot checks)
- `SLABS_SECRET_KEY` (at least 32 random bytes, for example `openssl rand -hex 32`; Slabs refuses to boot in `staging` or `production` with a short or default key)
- `SLABS_PREVIOUS_SECRET_KEYS` (optional comma-separated previous signing keys accepted during verification for zero-downtime key rotation; each key must be at least 32 bytes in `staging` or `production`)
- `SLABS_COOKIE_SECURE=true` (requires HTTPS for session and flash cookies)
- `SLABS_TRUST_PROXY=true` (only when running behind a trusted reverse proxy such as `kamal-proxy`, Fly Proxy, Railway, Render, or Caddy)
- `SLABS_METRICS_TOKEN` (protects `/_slabs/metrics` and `/_slabs/incidents` for post-deploy verification and incident triage)
- `SLABS_CORS_ORIGINS` (comma-separated allowlist only if cross-origin browser requests are required; leave unset to disallow cross-origin CORS)

## 2. Check migrations for expand-and-contract safety

Verify that any new SQL file in `migrations/` keeps the previous container image functional if you need to roll back immediately:

- Add nullable columns, defaults, or new tables first.
- Never drop or rename an actively read column in the same deploy that stops reading it; remove old schema elements in a later deploy.

## 3. Back up SQLite before migrating

Take an explicit pre-deploy backup so point-in-time recovery does not depend on luck:

- **SQLite on volume:**
  ```bash
  sqlite3 /data/<app>.db "VACUUM INTO '/data/backup-pre-deploy.db'"
  ```
- **SQLite with Litestream:** confirm the replica is current before deploying:
  ```bash
  litestream snapshots /data/<app>.db
  ```

## 4. Generate target config and tag images with a git SHA

If you have not generated deployment config yet, run one of:

```bash
slabs deploy init --target kamal
slabs deploy init --target fly
slabs deploy init --target vps
```

On Fly.io, build the image in CI, not on Fly.io's builder. `slabs deploy init --target fly` also writes `.github/workflows/deploy.yml`, which builds the image on a GitHub runner after CI passes on `main`, pushes `registry.fly.io/<app>:<sha>` with `SLABS_GIT_SHA` set, releases it with `flyctl deploy --image`, and checks that Fly.io runs the new commit. A `Cargo.lock` change recompiles every dependency, and Fly.io's builders are too slow for it: on 2026-12-07 one build took 42 minutes on the shared remote builder (8 shared CPUs with a combined baseline of 0.5 CPU, 7.35 of them throttled), and the Depot builder was still compiling after 28 minutes. The same build took about 4 minutes on a GitHub runner, and the full deploy about 5. Save a `fly tokens create deploy --app <app>` token as the `FLY_API_TOKEN` repository secret, and delete any other workflow that runs `flyctl deploy` on push.

Always tag Docker images with the immutable git commit SHA (never `:latest`) and pass `SLABS_GIT_SHA` so incidents and error logs record the exact deployed revision. The Kamal config and the Fly.io workflow that `slabs deploy init` writes already do both. For any other build:

```bash
SHA=$(git rev-parse --short HEAD)
docker build --build-arg SLABS_GIT_SHA="${SHA}" -t "registry.example.com/<app>:${SHA}" .
docker push "registry.example.com/<app>:${SHA}"
```

## 5. Single-writer SQLite rollout and container runtime

Only one writer process may mount `/data/<app>.db` at a time. Never run two active containers against the same SQLite volume. On `SIGTERM`, Slabs drains active requests and runs `PRAGMA wal_checkpoint(TRUNCATE)` before exiting so the replacement container opens a clean WAL:

- **Kamal 2:** keep `boot.limit: 1`, `proxy.buffering` enabled, and `drain_timeout: 20`. `kamal-proxy` holds incoming HTTP requests with zero dropped connections while the old container drains on `SIGTERM` and the replacement passes `GET /health/ready`.
- **Fly.io:** keep `[deploy] strategy = "immediate"` with `kill_signal = "SIGTERM"`, `kill_timeout = "20s"`, `/data` mount, and the `/health/ready` HTTP check.
- **Railway / Render (single-replica PaaS):** attach one persistent volume mounted at `/data`. The scaffolded `docker-entrypoint.sh` honors `PORT` automatically (binding `0.0.0.0:$PORT` when `SLABS_BIND` is unset), fixes `/data` ownership once at boot, and immediately drops privileges to non-root user `10001:10001` via `setpriv --reuid=10001 --regid=10001 --clear-groups`.
- **Bare VPS (Caddy + systemd):** place the new binary at `/opt/<app>/releases/<sha>/<app>`, write `SLABS_GIT_SHA=<sha>` to `/opt/<app>/releases/<sha>/release.env` (the generated unit reads it), flip `/opt/<app>/current` atomically with `ln -sfn`, and run `systemctl restart <app>`. `systemd` sends `SIGTERM` with `TimeoutStopSec=20s` and `ReadWritePaths=/data`, and Caddy checks `health_uri /health/ready`.

## 6. Post-deploy verification

Immediately after traffic shifts to the new revision, run all four checks against production:

```bash
curl -fsS https://<domain>/health/ready
curl -fsS -H "Authorization: Bearer $SLABS_METRICS_TOKEN" https://<domain>/_slabs/metrics
slabs incidents list --url https://<domain>
slabs incidents perf --url https://<domain>
```

Confirm:

- `/health/ready` returns `200 OK` and `/_slabs/metrics` reports healthy status.
- `slabs incidents list --url https://<domain>` reports **0 new `open` incidents** on the deployed `SLABS_GIT_SHA`.
- `slabs incidents perf --url https://<domain>` shows expected latency percentiles with no new regressions.

If any check fails, roll back immediately using Step 7 before investigating further.

## 7. Fast rollback procedure

If `/health/ready` fails, new `open` incidents appear, error rates spike, or latency regresses, roll back immediately to the previous SHA:

- **Kamal 2:**
  ```bash
  kamal rollback <previous-sha>
  ```
- **Fly.io:**
  ```bash
  fly releases list
  fly releases rollback <version>
  ```
- **Railway / Render:** redeploy the previous immutable release from the dashboard or CLI.
- **Bare VPS (systemd):**
  ```bash
  ln -sfn /opt/<app>/releases/<previous-sha> /opt/<app>/current
  systemctl restart <app>
  ```

If a bad write corrupted SQLite data, stop the service first, then restore from Litestream or the pre-deploy backup:

```bash
litestream restore -timestamp <RFC3339-before-deploy> -o /data/<app>.db /data/<app>.db
# Or copy /data/backup-pre-deploy.db back into place before restarting.
```
"#;

const SKILL_FIX_INCIDENT: &str = r"---
name: fix-incident
description: Closed-loop procedure for triaging, reproducing, and fixing production runtime errors and performance bottlenecks reported in slabs_incidents and /_slabs/metrics.
---

# Fix an incident

Follow every step in order to turn a production error or slow route into a verified pull request with a co-located regression test. Do not guess across the whole codebase; use the incident metadata to jump straight to the owning slab or job file. Run `slabs docs read principles` for why each endpoint is a self-contained Transaction Script.

## 1. Pull active incidents and slowest routes

Run `slabs docs read incidents-and-performance` if you need the version-matched incident endpoint and metrics schema for your `Cargo.lock`. Set `SLABS_URL` and `SLABS_METRICS_TOKEN` (or pass `--url` and `--token`), then pull both active incidents (`open` and `reopened`) and live per-route latency percentiles:

```bash
slabs incidents list --json
slabs incidents perf --json
```

`slabs incidents list` defaults to `--status active` (returning `open` and `reopened` incidents). Pass `--status open|reopened|resolved|all` when inspecting specific states. Prioritize active runtime errors (`http_5xx`, `panic`, `job_dead`, `user_bug_report`) by occurrence count, then inspect `slow_request`, `slow_job`, and the slowest `p95` routes in the performance report.

## 2. Inspect the single incident

Fetch the full record for the target incident:

```bash
slabs incidents show <id>
```

Record these fields before opening any source file:

- `source_file`: the exact slab or job file that owns the behavior (for example `slabs/rooms/send_message.rs` or `jobs/send_email.rs`).
- `route_pattern`: the matched Axum route pattern, if applicable.
- `git_sha`: the deployed commit where the incident occurred.
- `fingerprint`: the deduplication key to reference in your commit message and pull request.
- `context_json`, `detail`, `repro_hint`, and `repro_test`: request parameters, status, latency, backtrace excerpt, curl hint, and a ready-to-paste failing test skeleton.

## 3. Read only that single source file and `schema.sql`

Because each Slabs endpoint or background job is a self-contained Transaction Script, read only:

1. The `source_file` reported by the incident.
2. Domain-only `schema.sql` in the application directory.

Avoid scanning unrelated slabs or introducing shared helper abstractions to fix a localized bug.

## 4. Diagnose the root cause

Match the incident kind to its failure class:

- **Runtime errors (`http_5xx`, `panic`, `job_dead`, `user_bug_report`):**
  - Check slice indexing, integer conversions, and `Option`/`Result` handling for panic paths or missing `?` conversions to `SlabError`.
  - Check SQLite constraint violations (`UNIQUE`, `FOREIGN KEY`, `NOT NULL`, `CHECK`) against `schema.sql`.
  - For `job_dead` records, check invalid JSON payloads, payload deserialization, idempotency, and unhandled upstream or SMTP/HTTP errors.
  - For `user_bug_report` records submitted via your app's bug-report slab, inspect the reporter metadata, sanitized `referer_path`, and scoped attachments in `context_json`.
  - Correlate structured `tracing` logs by filtering on `slab_file` and `X-Request-Id`.
- **Performance bottlenecks (`slow_request`, `slow_job`, high `p95` latency):**
  - Run `slabs check --slab <feature>/<action> --explain` or `Db::explain_query_plan` inside a test to spot SQLite `SCAN` full table scans that need a covering or composite index.
  - Check for N+1 queries executed inside loops and replace them with a single parameterized `JOIN` or `WHERE ... IN (...)` query.
  - Check for unbounded `SELECT` queries and switch them to keyset pagination (`CursorPage`).
  - Verify CPU-heavy work (password hashing, image decoding, archive generation) runs inside `tokio::task::spawn_blocking`.

## 5. Add a failing co-located test first

Open the `#[cfg(test)] mod tests` block at the bottom of the same `source_file` and paste the `repro_test` skeleton from `slabs incidents show <id>` (using `crate::test_app().await`):

- For runtime errors, reproduce the failing request, payload, or job input and assert the expected status code and state.
- For performance bottlenecks, run `explain_query_plan` on the slow query and assert it uses an index (`USING INDEX`) rather than scanning the full table (`SCAN`).

Run the targeted slab check and confirm it fails before editing production code:

```bash
slabs check --slab <feature>/<action> --explain
```

## 6. Implement the fix, verify, open a PR, and resolve

1. Apply the minimal fix inside `source_file`. If the fix adds a database index, follow `add-migration`: generate a UTC-timestamped file with `slabs new migration <name>` and apply it with `slabs db migrate` (which automatically refreshes domain-only `schema.sql`, or run `slabs db dump-schema` offline).
2. Run targeted verification first, then the full suite:
   ```bash
   slabs check --slab <feature>/<action> --explain
   slabs check --no-docs --explain
   ```
3. Open a pull request that cites both the incident ID (`inc_...`) and `fingerprint` in the description.
4. After deploying the fix to production, mark the incident resolved with the deployed commit SHA:
   ```bash
   slabs incidents resolve <id> --sha <git_sha>
   ```
";

/// 512x512 PNG of the Slabs mark on the starter background color, for the web app manifest.
const STARTER_ICON_PNG: &[u8] = include_bytes!("../templates/icon-512.png");
const STARTER_BOMBADIL_SPEC: &str = include_str!("../templates/bombadil-app.ts");
const UI_CHECKS: &str = include_str!("../templates/ui-checks.js");

const SKILL_VERIFY_UI: &str = include_str!("../skills/verify-ui/SKILL.md");

const SKILL_VERIFY_MODEL: &str = r#"---
name: verify-model
description: Exhaustive backend state-machine and concurrency model checking with Stateright (`tests/formal_*.rs`). Use when adding or auditing multi-step write state machines, optimistic locking, background job races, transactional idempotency, or fractional list ordering.
---

# Verify Backend State Machines with Stateright

Use [Stateright](https://docs.rs/stateright) to exhaustively check domain state machines and concurrency interleavings in pure Rust (`tests/formal_*.rs`). Models run inside normal `slabs check` / `cargo nextest run` and via `slabs verify model` with zero external runtimes.

## 1. When to write a formal model

Add a `tests/formal_<domain>.rs` model whenever a feature coordinates state across concurrent requests, background jobs, or external retries:

- **Optimistic offline locking**: `WHERE id = ? AND version = ?` or `expected_fingerprint` conflict checks on shared records.
- **`BEGIN IMMEDIATE` TOCTOU boundaries**: any flow that performs work outside a transaction (HTTP probe, Argon2id hash, pre-check query) before mutating inside `ctx.db.begin().await?`.
- **Idempotent transitions & webhooks**: `INSERT OR IGNORE` + `rows_affected() > 0` guards, `claim_idempotency_in_tx`, replay windows, and duplicate-event suppression.
- **Fractional list positioning**: `slabs::prelude::position::between` neighbor validation and concurrent drag-and-drop reorders.
- **Job leasing & SLA timers**: delayed escalations, entropy sweeps, retries, and crash recovery.

## 2. Set up the model test

1. Add Stateright under `[dev-dependencies]` in `Cargo.toml`:

```toml
[dev-dependencies]
stateright = "0.31"
```

2. Create `tests/formal_<domain>.rs` mirroring your real SQL transaction boundaries:
   - Keep every pre-transaction read or I/O step as a **separate action** from the `BEGIN IMMEDIATE` commit action so Stateright explores every interleaving in between.
   - Invoke pure production helpers directly inside the model (for example `slabs::prelude::position::between`) so the proof covers real math and edge cases.
   - Bound the state space cleanly (`max_steps` / finite entities) so exhaustive BFS finishes in milliseconds while exploring hundreds to thousands of unique states.

3. Follow the **dual-test pattern** in every `tests/formal_<domain>.rs`:
   - **Positive exhaustive proof**: run `model.checker().spawn_bfs().join()`, call `checker.assert_properties()` with `Property::always` safety invariants and `Property::sometimes` reachability witnesses, and assert `checker.unique_state_count() >= N` so the model never silently collapses to a trivial graph.
   - **Negative counterexample test**: toggle off the critical guard (for example, check before `BEGIN IMMEDIATE`, omit `rows_affected() > 0`, or skip adjacency validation) and assert `checker.discovery("<invariant_name>").is_some()` to prove your model actually catches the bug.

4. Keep strict Slabs Clippy lints happy in `tests/formal_*.rs`:
   - `Property::always` / `Property::sometimes` expect function pointers (`|model, state| ...`); never capture `self` in the closure.
   - Avoid `.unwrap()`, `.expect()`, and `slice[idx]` inside `impl Model` and helper functions (only `#[test]` functions are exempted by `clippy.toml`).

## 3. Run and triage

```bash
# Run all discovered tests/formal_*.rs models
slabs verify model

# Run a single formal model target
slabs verify model --model formal_incident_lifecycle
```

When Stateright finds a counterexample:

1. Read the minimal action trace returned by `checker.discovery(...)` to see the exact interleaving that broke the invariant.
2. Reproduce the failure in a co-located SQLite test inside the owning `slabs/<feature>/<action>.rs` or `jobs/<name>.rs`.
3. Fix the root cause (typically moving a check inside `BEGIN IMMEDIATE`, adding a `version`/`fingerprint` or `rows_affected() > 0` guard, or validating neighbor adjacency).
4. Re-run `slabs verify model` and `slabs check --no-docs`. Never weaken an invariant to silence a real concurrency bug.
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_dir(prefix: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("slabs_cli_{prefix}_{}", slabs_core::id::new("tst")));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn flags_add_column_references_with_non_null_default() {
        let bad = "ALTER TABLE monitors ADD COLUMN organization_id TEXT NOT NULL DEFAULT 'org_beacon'\n    REFERENCES organizations(id);\n";
        assert_eq!(sqlite_add_column_fk_lines(bad), vec![2]);

        let fixed =
            "ALTER TABLE monitors ADD COLUMN organization_id TEXT NOT NULL DEFAULT 'org_beacon';\n";
        assert_eq!(sqlite_add_column_fk_lines(fixed), Vec::<usize>::new());

        let nullable = "ALTER TABLE monitors ADD COLUMN organization_id TEXT DEFAULT NULL REFERENCES organizations(id);\n";
        assert_eq!(sqlite_add_column_fk_lines(nullable), Vec::<usize>::new());

        let created = "CREATE TABLE monitors (\n    organization_id TEXT NOT NULL DEFAULT 'org_beacon' REFERENCES organizations(id)\n);\n";
        assert_eq!(sqlite_add_column_fk_lines(created), Vec::<usize>::new());

        let commented = "-- REFERENCES organizations(id) DEFAULT 'x'\nALTER TABLE monitors ADD COLUMN organization_id TEXT NOT NULL DEFAULT 'org_beacon';\n";
        assert_eq!(sqlite_add_column_fk_lines(commented), Vec::<usize>::new());

        let quoted = "ALTER TABLE monitors ADD COLUMN note TEXT NOT NULL DEFAULT 'REFERENCES organizations DEFAULT';\n";
        assert_eq!(sqlite_add_column_fk_lines(quoted), Vec::<usize>::new());
    }

    #[test]
    fn security_scan_reports_sqlite_add_column_fk() {
        let tmp = temp_test_dir("add_col_fk");
        fs::create_dir_all(tmp.join("migrations")).unwrap();
        fs::write(
            tmp.join("migrations/20261205090818_organizations.sql"),
            "ALTER TABLE monitors ADD COLUMN organization_id TEXT NOT NULL DEFAULT 'org_beacon'\n    REFERENCES organizations(id);\n",
        )
        .unwrap();

        let report = scan_security(&tmp, false).unwrap();
        let finding = report
            .findings
            .iter()
            .find(|finding| finding.rule == "sqlite-add-column-fk")
            .expect("sqlite-add-column-fk finding");
        assert_eq!(finding.severity, Severity::Error);
        assert_eq!(finding.line, 2);
        assert!(finding.file.ends_with("20261205090818_organizations.sql"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn validates_rust_identifiers() {
        assert!(validate_rust_ident("rooms").is_ok());
        assert!(validate_rust_ident("rename_room_2").is_ok());
        assert!(validate_rust_ident("").is_err());
        assert!(validate_rust_ident("2rooms").is_err());
        assert!(validate_rust_ident("RoomName").is_err());
        assert!(validate_rust_ident("rename-room").is_err());
        assert!(validate_rust_ident("../etc").is_err());
        assert!(validate_rust_ident("match").is_err());
        assert!(validate_rust_ident("async").is_err());
        assert!(validate_rust_ident("unsafe").is_err());
        assert!(validate_rust_ident("gen").is_err());
    }

    #[test]
    fn validates_app_names() {
        assert!(validate_app_name("my_app").is_ok());
        assert!(validate_app_name("my-app-2").is_ok());
        assert!(validate_app_name("").is_err());
        assert!(validate_app_name("MyApp").is_err());
        assert!(validate_app_name("1app").is_err());
        assert!(validate_app_name("../escape").is_err());
        assert!(validate_app_name("app;rm -rf /").is_err());
        assert!(validate_app_name(&"a".repeat(64)).is_ok());
        assert!(validate_app_name(&"a".repeat(65)).is_err());
    }

    #[test]
    fn validates_route_paths() {
        assert!(validate_route_path("/api/rooms/{room_id}").is_ok());
        assert!(validate_route_path("/assets/{*path}").is_ok());
        assert!(validate_route_path("api/rooms").is_err());
        assert!(validate_route_path("/api/rooms with space").is_err());
        assert!(validate_route_path("/api/\"quote").is_err());
        assert!(validate_route_path("/api/\\slash").is_err());
        assert!(validate_route_path("/api/line\nbreak").is_err());
    }

    #[test]
    fn infers_package_name_strictly_from_package_section() {
        let tmp = temp_test_dir("infer_pkg");
        fs::write(
            tmp.join("Cargo.toml"),
            r#"
[[bin]]
name = "wrong_bin"
path = "src/main.rs"

[package]
version = "0.1.0"
name = "campfire" # inline comment

[dependencies]
name = "wrong_dep"
"#,
        )
        .unwrap();

        assert_eq!(infer_package_name(&tmp).unwrap(), "campfire");

        fs::write(
            tmp.join("Cargo.toml"),
            "[package]\nname = \"Invalid Name!\"\n",
        )
        .unwrap();
        assert!(infer_package_name(&tmp).is_err());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn security_scanner_catches_all_six_rules() {
        let tmp = temp_test_dir("sec_scan");
        fs::create_dir_all(tmp.join("slabs/items")).unwrap();
        fs::create_dir_all(tmp.join("jobs")).unwrap();
        fs::create_dir_all(tmp.join("src")).unwrap();

        // Missing unsafe_code = "forbid"
        fs::write(
            tmp.join("Cargo.toml"),
            "[package]\nname = \"vuln_app\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();

        let bad_slab = format!(
            r#"
async fn bad() {{
    let q = sqlx::query(&format!("SELECT * FROM t WHERE id = {{}}", 1));
    let q2 = sqlx::query_as("SELECT * FROM " + "items");
    let ok_sql = sqlx::query("UPDATE counters SET n = n + 1 WHERE id = ?");
    let ok_multiline = sqlx::query_as(
        "UPDATE slabs_jobs
         SET attempts = attempts + 1
         WHERE id = ?"
    );
    let h = {pre}("<b>x</b>");
    // slabs:allow-raw-html: static icon
    let ok_h = {pre}("<svg/>");
    let s1 = "{stripe}1234567890";
    let s2 = "{resend}1234567890abcdef1234";
    let s3 = "{pem}PRIVATE KEY-----";
    let s4 = "{dev}";
    let _ = Some(1).unwrap();
    {unsafe_kw} {{ }}
}}
"#,
            pre = concat!("Pre", "Escaped"),
            stripe = concat!("sk_", "live_"),
            resend = concat!("re", "_"),
            pem = concat!("-----", "BEGIN "),
            dev = concat!("dev-only-change-me-", "in-production"),
            unsafe_kw = concat!("un", "safe"),
        );
        fs::write(tmp.join("slabs/items/create_item.rs"), bad_slab).unwrap();

        let bad_job = "async fn run() { let _ = Some(1).expect(\"boom\"); }\n";
        fs::write(tmp.join("jobs/notify.rs"), bad_job).unwrap();

        let report = scan_security(&tmp, false).unwrap();

        let rules: Vec<&str> = report.findings.iter().map(|f| f.rule).collect();
        assert_eq!(
            rules.iter().filter(|&&r| r == "sql-injection").count(),
            2,
            "expected exactly 2 sql-injection findings (and not the SQL + 1 literal): {:?}",
            report.findings
        );
        assert_eq!(
            rules.iter().filter(|&&r| r == "raw-html").count(),
            1,
            "expected 1 unannotated raw-html finding: {:?}",
            report.findings
        );
        assert_eq!(
            rules.iter().filter(|&&r| r == "unsafe-code").count(),
            2,
            "expected Cargo.toml + unsafe block findings: {:?}",
            report.findings
        );
        assert_eq!(
            rules.iter().filter(|&&r| r == "hardcoded-secret").count(),
            4,
            "expected 4 hardcoded secret findings: {:?}",
            report.findings
        );
        assert_eq!(
            rules.iter().filter(|&&r| r == "panic-hazard").count(),
            2,
            "expected 2 panic-hazard findings across slabs/ and jobs/: {:?}",
            report.findings
        );
        assert_eq!(
            report
                .findings
                .iter()
                .filter(|f| f.rule == "missing-test" && f.severity == Severity::Warning)
                .count(),
            1,
            "expected 1 missing-test warning: {:?}",
            report.findings
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn security_scanner_catches_new_upstream_rules_and_allows_safe_patterns() {
        let tmp = temp_test_dir("sec_scan_new_rules");
        fs::create_dir_all(tmp.join("slabs/webhooks")).unwrap();
        fs::create_dir_all(tmp.join("slabs/realtime")).unwrap();
        fs::create_dir_all(tmp.join("slabs/uploads")).unwrap();
        fs::create_dir_all(tmp.join("slabs/pages")).unwrap();
        fs::create_dir_all(tmp.join("slabs/pwa")).unwrap();
        fs::create_dir_all(tmp.join("slabs/auth")).unwrap();
        fs::create_dir_all(tmp.join("slabs/web")).unwrap();

        fs::write(
            tmp.join("Cargo.toml"),
            "[package]\nname = \"audit_app\"\nversion = \"0.1.0\"\n\n[lints.rust]\nunsafe_code = \"forbid\"\n",
        )
        .unwrap();

        // 1. master-key-reuse (both HMAC helpers flagged; dedicated secret passes)
        fs::write(
            tmp.join("slabs/webhooks/inbound.rs"),
            r#"
async fn bad_hooks(ctx: AppCtx, body: &[u8]) {
    let _ = Webhooks::verify_incoming_hmac_sha256(&ctx.config.secret_key, body, "sha256=00", "sha256=");
    let _ = Webhooks::verify_signed_timestamped_webhook(
        &ctx.config.secret_key,
        123,
        300,
        body,
        "v1=00",
        "v1=",
    );
    let _ = Webhooks::verify_incoming_hmac_sha256("whsec_dedicated", body, "sha256=00", "sha256=");
}
#[cfg(test)]
mod tests {}
"#,
        )
        .unwrap();

        // 2. ws-missing-origin-check (bad vs safe)
        fs::write(
            tmp.join("slabs/realtime/bad_ws.rs"),
            r"
async fn handle(ws: WebSocketUpgrade) { let _ = ws; }
#[cfg(test)]
mod tests {}
",
        )
        .unwrap();
        fs::write(
            tmp.join("slabs/realtime/good_ws.rs"),
            r"
async fn handle(ws: WebSocketUpgrade, headers: HeaderMap) {
    let _ = validate_ws_origin(&headers);
    let _ = ws;
}
#[cfg(test)]
mod tests {}
",
        )
        .unwrap();

        // 3. unsafe-blob-response (bad vs safe)
        fs::write(
            tmp.join("slabs/uploads/bad_download.rs"),
            r#"
async fn handle(ctx: AppCtx) {
    let (_meta, _bytes) = ctx.storage.get("blb_1").await;
    let _hdr = header::CONTENT_DISPOSITION;
}
#[cfg(test)]
mod tests {}
"#,
        )
        .unwrap();
        fs::write(
            tmp.join("slabs/uploads/good_download.rs"),
            r#"
async fn handle(ctx: AppCtx) {
    let (meta, bytes) = ctx.storage.get_scoped("blb_1", None).await;
    let _ = meta.into_safe_response(bytes, true);
}
#[cfg(test)]
mod tests {}
"#,
        )
        .unwrap();

        // 4. template-attr-injection
        fs::write(
            tmp.join("slabs/pages/card.rs"),
            r#"
fn render(color: &str, id: &str) {
    let _ = maud! {
        div style=(format!("color: {color}")) hx-vals=(format!("{{\"id\":\"{id}\"}}")) {}
    };
}
#[cfg(test)]
mod tests {}
"#,
        )
        .unwrap();

        // 5. service-worker-origin (missing self.location.origin)
        fs::write(
            tmp.join("slabs/pwa/service_worker.rs"),
            r##"
const SW_JS: &str = r#"
self.addEventListener("fetch", (event) => {
  event.respondWith(fetch(event.request));
});
"#;
#[cfg(test)]
mod tests {}
"##,
        )
        .unwrap();

        // 6 & 7. password-timing-enum & session-fixation in slabs/auth/ and slabs/web/
        fs::write(
            tmp.join("slabs/auth/login.rs"),
            r#"
async fn handle(ctx: AppCtx) {
    let _ = ctx.auth.verify_password("pw", "hash").await;
    let _ = ctx.auth.create_session("usr_1", "member", 30).await;
}
#[cfg(test)]
mod tests {}
"#,
        )
        .unwrap();
        fs::write(
            tmp.join("slabs/web/signin.rs"),
            r#"
async fn handle(ctx: AppCtx) {
    let _ = ctx.auth.verify_password_constant_time("pw", Some("hash")).await;
    let _ = ctx.auth.rotate_session("old", "usr_1", "member", 30).await;
}
#[cfg(test)]
mod tests {}
"#,
        )
        .unwrap();

        let report = scan_security(&tmp, false).unwrap();

        assert_eq!(
            report
                .findings
                .iter()
                .filter(|f| f.rule == "master-key-reuse" && f.severity == Severity::Error)
                .count(),
            2,
            "expected 2 master-key-reuse errors: {:?}",
            report.findings
        );
        assert_eq!(
            report
                .findings
                .iter()
                .filter(|f| f.rule == "ws-missing-origin-check" && f.severity == Severity::Error)
                .count(),
            1,
            "expected 1 ws-missing-origin-check error: {:?}",
            report.findings
        );
        assert_eq!(
            report
                .findings
                .iter()
                .filter(|f| f.rule == "unsafe-blob-response" && f.severity == Severity::Warning)
                .count(),
            1,
            "expected 1 unsafe-blob-response warning: {:?}",
            report.findings
        );
        assert_eq!(
            report
                .findings
                .iter()
                .filter(|f| f.rule == "template-attr-injection" && f.severity == Severity::Warning)
                .count(),
            1,
            "expected 1 template-attr-injection warning: {:?}",
            report.findings
        );
        assert_eq!(
            report
                .findings
                .iter()
                .filter(|f| f.rule == "service-worker-origin" && f.severity == Severity::Error)
                .count(),
            1,
            "expected 1 service-worker-origin error: {:?}",
            report.findings
        );
        assert_eq!(
            report
                .findings
                .iter()
                .filter(|f| f.rule == "password-timing-enum" && f.severity == Severity::Warning)
                .count(),
            1,
            "expected 1 password-timing-enum warning: {:?}",
            report.findings
        );
        assert_eq!(
            report
                .findings
                .iter()
                .filter(|f| f.rule == "session-fixation" && f.severity == Severity::Warning)
                .count(),
            1,
            "expected 1 session-fixation warning: {:?}",
            report.findings
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn dockerfile_hardening_check_detects_missing_directives() {
        let hardened = r"
FROM debian:bookworm-slim
RUN cargo build --release --locked
USER slabs
ENV SLABS_ENV=production
ENV SLABS_COOKIE_SECURE=true
HEALTHCHECK CMD curl -fsS http://127.0.0.1:3000/health/ready || exit 1
";
        assert_eq!(
            missing_dockerfile_hardening_tokens(hardened, None),
            Vec::<&str>::new()
        );

        let priv_drop_dockerfile = r#"
FROM debian:bookworm-slim
RUN cargo build --release --locked
ENV SLABS_ENV=production
ENV SLABS_COOKIE_SECURE=true
HEALTHCHECK CMD curl -fsS "http://127.0.0.1:${PORT:-3000}/health/ready" || exit 1
ENTRYPOINT ["/usr/local/bin/docker-entrypoint.sh"]
"#;
        let priv_drop_entrypoint = r#"#!/bin/sh
if [ "$(id -u)" = "0" ]; then
  chown -R 10001:10001 /data
  exec setpriv --reuid=10001 --regid=10001 --clear-groups "$0" "$@"
fi
exec /usr/local/bin/app
"#;
        assert_eq!(
            missing_dockerfile_hardening_tokens(priv_drop_dockerfile, Some(priv_drop_entrypoint)),
            Vec::<&str>::new()
        );

        let root_user_dockerfile = r"
FROM debian:bookworm-slim
RUN cargo build --release --locked
USER root
ENV SLABS_ENV=production
ENV SLABS_COOKIE_SECURE=true
HEALTHCHECK CMD curl -fsS http://127.0.0.1:3000/health/ready || exit 1
";
        assert_eq!(
            missing_dockerfile_hardening_tokens(root_user_dockerfile, None),
            vec!["non-root USER (or setpriv/gosu/su-exec privilege drop in docker-entrypoint.sh)"]
        );

        let weak = r"
FROM debian:bookworm-slim
# USER slabs
RUN cargo build --release
ENV SLABS_ENV=development
";
        let missing = missing_dockerfile_hardening_tokens(weak, None);
        assert_eq!(
            missing,
            vec![
                "SLABS_ENV=production",
                "SLABS_COOKIE_SECURE=true",
                "--locked",
                "/health/ready",
                "non-root USER (or setpriv/gosu/su-exec privilege drop in docker-entrypoint.sh)",
            ]
        );
    }

    #[test]
    fn deploy_init_generates_kamal_fly_and_vps_templates() {
        let tmp = temp_test_dir("deploy_init");

        // Kamal (SQLite + Litestream)
        let kamal_files = scaffold_deploy(&tmp, "my-app", DeployTarget::Kamal, false).unwrap();
        assert_eq!(kamal_files.len(), 1);
        let kamal = fs::read_to_string(tmp.join("config/deploy.yml")).unwrap();
        assert!(kamal.contains("path: /health/ready"));
        assert!(kamal.contains("drain_timeout: 20"));
        assert!(kamal.contains("buffering:"));
        assert!(kamal.contains("PRAGMA wal_checkpoint(TRUNCATE)"));
        assert!(kamal.contains("SLABS_ENV: production"));
        assert!(kamal.contains("SLABS_COOKIE_SECURE: \"true\""));
        assert!(kamal.contains("SLABS_TRUST_PROXY: \"true\""));
        assert!(kamal.contains("kamal rollback"));
        assert!(kamal.contains("limit: 1"));
        assert!(kamal.contains("/var/lib/my-app/data:/data"));
        assert!(kamal.contains("LITESTREAM_BUCKET"));
        // Kamal 2 refuses a config without registry credentials unless the registry is local.
        assert!(kamal.contains("\nimage: my-app\n"));
        assert!(kamal.contains("\nregistry:\n  server: localhost:5555\n"));
        assert!(!kamal.contains("your-registry"));
        assert!(kamal.contains("builder:\n  arch: amd64\n"));
        assert!(kamal.contains("    SLABS_GIT_SHA: \"<%= `git rev-parse HEAD`.strip %>\"\n"));
        // Refuses overwrite without --force, allows with --force
        assert!(scaffold_deploy(&tmp, "my-app", DeployTarget::Kamal, false).is_err());
        assert!(scaffold_deploy(&tmp, "my-app", DeployTarget::Kamal, true).is_ok());

        // Fly (SQLite + GitHub Actions deploy workflow)
        let fly_files = scaffold_deploy(&tmp, "my-app", DeployTarget::Fly, false).unwrap();
        assert_eq!(
            fly_files,
            vec![
                tmp.join("fly.toml"),
                tmp.join(".github/workflows/deploy.yml")
            ]
        );
        let fly = fs::read_to_string(tmp.join("fly.toml")).unwrap();
        assert!(fly.contains("path = \"/health/ready\""));
        assert!(fly.contains("kill_signal = \"SIGTERM\""));
        assert!(fly.contains("kill_timeout = \"20s\""));
        assert!(fly.contains("strategy = \"immediate\""));
        assert!(fly.contains("destination = \"/data\""));
        assert!(fly.contains("SLABS_ENV = \"production\""));
        assert!(fly.contains("SLABS_TRUSTED_PROXY_HEADER = \"fly-client-ip\""));
        assert!(scaffold_deploy(&tmp, "my-app", DeployTarget::Fly, false).is_err());
        assert!(scaffold_deploy(&tmp, "my-app", DeployTarget::Fly, true).is_ok());

        // VPS (SQLite + Caddy + systemd)
        let vps_files = scaffold_deploy(&tmp, "my-app", DeployTarget::Vps, false).unwrap();
        assert_eq!(vps_files.len(), 2);
        let caddy = fs::read_to_string(tmp.join("deploy/Caddyfile")).unwrap();
        assert!(caddy.contains("reverse_proxy 127.0.0.1:3000"));
        assert!(caddy.contains("health_uri /health/ready"));
        let unit = fs::read_to_string(tmp.join("deploy/my-app.service")).unwrap();
        assert!(unit.contains("KillSignal=SIGTERM"));
        assert!(unit.contains("TimeoutStopSec=20s"));
        assert!(unit.contains("NoNewPrivileges=true"));
        assert!(unit.contains("ProtectSystem=strict"));
        assert!(unit.contains("ReadWritePaths=/data"));
        // The per-release file comes after the shared one, so its SLABS_GIT_SHA wins.
        assert!(unit.contains(
            "EnvironmentFile=/etc/my-app/env\nEnvironmentFile=-/opt/my-app/current/release.env\n"
        ));
        assert!(unit
            .contains("echo SLABS_GIT_SHA=<git-sha> > /opt/my-app/releases/<git-sha>/release.env"));
        assert!(scaffold_deploy(&tmp, "my-app", DeployTarget::Vps, false).is_err());
        assert!(scaffold_deploy(&tmp, "my-app", DeployTarget::Vps, true).is_ok());

        // When a Cargo.toml package name differs from the custom `--app` name (e.g. crate `beacon`
        // deployed to Fly app `slabs-beacon`), DATABASE_URL and binary paths must match the crate
        // name used by Dockerfile and litestream.yml.
        let custom = temp_test_dir("deploy_init_custom_app");
        fs::write(
            custom.join("Cargo.toml"),
            "[package]\nname = \"beacon\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        scaffold_deploy(&custom, "slabs-beacon", DeployTarget::Fly, false).unwrap();
        let custom_fly = fs::read_to_string(custom.join("fly.toml")).unwrap();
        assert!(custom_fly.contains("app = \"slabs-beacon\""));
        assert!(custom_fly.contains("DATABASE_URL = \"sqlite:///data/beacon.db?mode=rwc\""));
        scaffold_deploy(&custom, "slabs-beacon", DeployTarget::Kamal, false).unwrap();
        let custom_kamal = fs::read_to_string(custom.join("config/deploy.yml")).unwrap();
        assert!(custom_kamal.contains("service: slabs-beacon"));
        assert!(custom_kamal.contains("DATABASE_URL: sqlite:///data/beacon.db?mode=rwc"));
        let _ = fs::remove_dir_all(&custom);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn deploy_init_picks_names_that_fly_accepts() {
        let tmp = temp_test_dir("deploy_init_fly_names");
        fs::write(
            tmp.join("Cargo.toml"),
            "[package]\nname = \"demo_app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();

        // Fly.io app names cannot contain underscores; the other targets keep the package name.
        assert_eq!(
            deploy_app_name(&tmp, DeployTarget::Fly, None).unwrap(),
            "demo-app"
        );
        assert_eq!(
            deploy_app_name(&tmp, DeployTarget::Kamal, None).unwrap(),
            "demo_app"
        );
        assert_eq!(
            deploy_app_name(&tmp, DeployTarget::Vps, None).unwrap(),
            "demo_app"
        );
        assert_eq!(
            deploy_app_name(&tmp, DeployTarget::Fly, Some("other-app".to_string())).unwrap(),
            "other-app"
        );

        // An explicit Fly.io name with an underscore fails before any file is written.
        let err = scaffold_deploy(&tmp, "demo_app", DeployTarget::Fly, false).unwrap_err();
        assert!(err.to_string().contains("pass `--app demo-app`"), "{err}");
        assert!(!tmp.join("fly.toml").exists());
        assert!(!tmp.join(".github/workflows/deploy.yml").exists());
        assert!(scaffold_deploy(&tmp, "demo_app", DeployTarget::Kamal, false).is_ok());

        // The volume and the database keep the names that worked before.
        scaffold_deploy(&tmp, "demo-app", DeployTarget::Fly, false).unwrap();
        let fly = fs::read_to_string(tmp.join("fly.toml")).unwrap();
        assert!(fly.contains("app = \"demo-app\""));
        assert!(fly.contains("source = \"demo_app_data\""));
        assert!(fly.contains("DATABASE_URL = \"sqlite:///data/demo_app.db?mode=rwc\""));

        // Fly.io volume names allow lowercase letters, digits, and underscores, up to 30 characters.
        let fits = "a".repeat(25);
        assert_eq!(fly_volume_name(&fits), format!("{fits}_data"));
        assert_eq!(
            fly_volume_name("a-very-long-application-name-for-fly"),
            "a_very_long_application_n_data"
        );
        // A cut that ends on a separator drops it instead of doubling the underscore.
        assert_eq!(
            fly_volume_name("abcdefghijklmnopqrstuvwx-yz"),
            "abcdefghijklmnopqrstuvwx_data"
        );
        let longest = fly_volume_name(&"a-".repeat(32));
        assert!(longest.len() <= 30, "{longest}");
        assert!(longest
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn fly_deploy_workflow_builds_on_the_runner_after_ci_passes() {
        let tmp = temp_test_dir("fly_deploy_workflow");
        let app_dir = tmp.join("demo_app");
        scaffold_app("demo_app", &app_dir).unwrap();
        scaffold_deploy(&app_dir, "demo-app", DeployTarget::Fly, false).unwrap();
        let workflow = fs::read_to_string(app_dir.join(".github/workflows/deploy.yml")).unwrap();

        // `workflow_run` matches workflows by name, so it must name the generated CI workflow.
        let ci = fs::read_to_string(app_dir.join(".github/workflows/ci.yml")).unwrap();
        let ci_name = ci
            .lines()
            .find_map(|line| line.strip_prefix("name: "))
            .unwrap();
        assert!(workflow.contains(&format!("workflows: [{ci_name}]")));
        assert!(workflow.contains("types: [completed]"));
        assert!(workflow.contains("branches: [main]"));
        assert!(workflow.contains("workflow_dispatch:"));
        assert!(workflow.contains("github.event.workflow_run.conclusion == 'success'"));
        assert!(workflow.contains("github.event.workflow_run.event == 'push'"));
        assert!(workflow.contains("github.event.workflow_run.head_sha == github.sha"));

        assert_workflow_actions_pinned(
            &workflow,
            &[
                CI_USES_CHECKOUT,
                CI_USES_SETUP_FLYCTL,
                CI_USES_SETUP_BUILDX,
                CI_USES_BUILD_PUSH,
            ],
        );
        assert!(workflow.contains("cache-from: type=gha\n"));
        assert!(workflow.contains("cache-to: type=gha,mode=max\n"));
        assert!(workflow.contains("provenance: false"));
        assert!(workflow.contains("sbom: false"));
        assert!(workflow.contains("run: flyctl auth docker"));
        assert!(workflow.contains(
            "IMAGE: registry.fly.io/demo-app:${{ github.event.workflow_run.head_sha || github.sha }}"
        ));
        assert!(workflow.contains("labels: GH_SHA=${{ env.SHA }}"));
        assert!(workflow.contains("build-args: SLABS_GIT_SHA=${{ env.SHA }}"));
        assert!(workflow.contains("timeout-minutes: 30\n        uses: docker/build-push-action@"));
        assert!(workflow.contains(
            "timeout-minutes: 10\n        env:\n          FLY_API_TOKEN: ${{ secrets.FLY_API_TOKEN }}\n        run: flyctl deploy --app \"$FLY_APP\" --image \"$IMAGE\" --strategy immediate"
        ));
        assert!(workflow.contains("flyctl image show --app \"$FLY_APP\" --json"));
        assert!(workflow.contains("--retry-all-errors \"https://$FLY_APP.fly.dev/health/ready\""));
        assert!(workflow.contains("group: fly-deploy-demo-app\n      cancel-in-progress: false"));
        assert!(!workflow.contains("{app}"));
        assert!(!workflow.contains("{CI_USES_"));
        assert!(!workflow.contains('\t'));

        // The deploy token belongs to the three flyctl steps, never to the job.
        let token_lines: Vec<&str> = workflow
            .lines()
            .filter(|line| line.contains("FLY_API_TOKEN: "))
            .collect();
        assert_eq!(token_lines.len(), 3);
        assert!(token_lines
            .iter()
            .all(|line| *line == "          FLY_API_TOKEN: ${{ secrets.FLY_API_TOKEN }}"));

        // An existing workflow blocks the whole target without `--force`, and nothing is written.
        let fresh = temp_test_dir("fly_deploy_workflow_force");
        fs::create_dir_all(fresh.join(".github/workflows")).unwrap();
        fs::write(fresh.join(".github/workflows/deploy.yml"), "custom\n").unwrap();
        let err = scaffold_deploy(&fresh, "demo-app", DeployTarget::Fly, false).unwrap_err();
        assert!(err.to_string().contains(".github/workflows/deploy.yml"));
        assert!(!fresh.join("fly.toml").exists());
        assert_eq!(
            fs::read_to_string(fresh.join(".github/workflows/deploy.yml")).unwrap(),
            "custom\n"
        );
        scaffold_deploy(&fresh, "demo-app", DeployTarget::Fly, true).unwrap();
        assert!(fresh.join("fly.toml").is_file());
        assert!(
            fs::read_to_string(fresh.join(".github/workflows/deploy.yml"))
                .unwrap()
                .contains("name: Deploy")
        );

        let _ = fs::remove_dir_all(&fresh);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn scaffolded_app_slab_and_job_pass_rustfmt_and_security_scan() {
        let tmp = temp_test_dir("scaffold_v04");
        let app_dir = tmp.join("demo_app");
        scaffold_app("demo_app", &app_dir).unwrap();
        fs::write(
            app_dir.join("slabs/pages/create_item.rs"),
            render_slab_template("pages", "create_item", HttpMethod::Post, "/api/items"),
        )
        .unwrap();
        fs::write(
            app_dir.join("slabs/pages/list_items.rs"),
            render_slab_template("pages", "list_items", HttpMethod::Get, "/api/items"),
        )
        .unwrap();
        fs::write(
            app_dir.join("slabs/pages/show_items.rs"),
            render_html_slab_template("pages", "show_items", HttpMethod::Get, "/items"),
        )
        .unwrap();
        let show_items = fs::read_to_string(app_dir.join("slabs/pages/show_items.rs")).unwrap();
        assert!(show_items.contains(".stylesheets(ctx.assets.stylesheet_urls_slice())"));
        fs::write(
            app_dir.join("slabs/pages/create_item_form.rs"),
            render_html_slab_template("pages", "create_item_form", HttpMethod::Post, "/items"),
        )
        .unwrap();
        fs::write(
            app_dir.join("slabs/pages/delete_item_form.rs"),
            render_html_slab_template(
                "pages",
                "delete_item_form",
                HttpMethod::Delete,
                "/items/{id}",
            ),
        )
        .unwrap();
        fs::create_dir_all(app_dir.join("slabs/support")).unwrap();
        fs::write(
            app_dir.join("slabs/support/report_bug.rs"),
            render_bug_report_template("support", "report_bug"),
        )
        .unwrap();
        fs::write(
            app_dir.join("jobs/send_digest.rs"),
            render_job_template("send_digest"),
        )
        .unwrap();

        let mut rs_files = vec![
            app_dir.join("build.rs"),
            app_dir.join("src/lib.rs"),
            app_dir.join("src/main.rs"),
        ];
        rs_files.extend(collect_discovered_rs_files(&app_dir).unwrap());

        let output = std::process::Command::new("rustfmt")
            .args(["--edition", "2021", "--check"])
            .args(&rs_files)
            .output()
            .expect("rustfmt must be available");
        assert!(
            output.status.success(),
            "scaffolded templates failed rustfmt:\n{}",
            String::from_utf8_lossy(&output.stdout)
        );

        let report = scan_security(&app_dir, false).unwrap();
        assert_eq!(
            report.error_count(),
            0,
            "scaffolded app must have 0 security errors: {:?}",
            report.findings
        );
        assert_eq!(
            report.warning_count(),
            0,
            "scaffolded app must have 0 security warnings: {:?}",
            report.findings
        );

        let cargo_toml = fs::read_to_string(app_dir.join("Cargo.toml")).unwrap();
        let expected_ver = env!("CARGO_PKG_VERSION");
        assert!(cargo_toml.contains("unsafe_code = \"forbid\""));
        assert!(cargo_toml.contains("[profile.dev.package.\"*\"]\ndebug = false"));
        assert!(cargo_toml.contains(&format!("slabs-framework = \"{expected_ver}\"")));
        assert!(cargo_toml.contains(&format!("slabs-build = \"{expected_ver}\"")));
        assert!(!cargo_toml.contains("git = "));
        assert!(cargo_toml.contains("\"migrate\", \"time\", \"json\""));
        assert!(!cargo_toml.contains("chrono"));

        let bug_slab = fs::read_to_string(app_dir.join("slabs/support/report_bug.rs")).unwrap();
        assert!(bug_slab.contains("SlabDef::post(\"/support/report_bug\", handle)"));
        assert!(bug_slab.contains(".max_body_bytes(11 * 1024 * 1024)"));
        assert!(bug_slab.contains("const MAX_ATTACHMENT_BYTES: usize = 5 * 1024 * 1024;"));
        assert!(bug_slab.contains("const MAX_TOTAL_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;"));
        assert!(bug_slab.contains("const RATE_LIMIT_MAX_REPORTS: u32 = 5;"));
        assert!(bug_slab.contains("const RATE_LIMIT_WINDOW_SECS: u64 = 900;"));
        assert!(bug_slab.contains("fn verify_attachment_magic_bytes("));
        assert!(bug_slab.contains("bytes.get(8..12) == Some(b\"WEBP\")"));
        let bug_slab_prod = bug_slab.split("#[cfg(test)]").next().unwrap_or("");
        assert!(!bug_slab_prod.contains("video/mp4"));
        assert!(!bug_slab_prod.contains("video/webm"));
        assert!(bug_slab
            .contains("accept=\"image/png,image/jpeg,image/webp,image/gif,text/plain,.txt,.log\""));
        assert!(bug_slab.contains("max 5 MiB each, 10 MiB total"));
        assert!(bug_slab.contains("ctx.auth.require_session(&jar).await?"));
        assert!(bug_slab.contains("ctx.rate_limit.check_pair("));
        assert!(bug_slab.contains(".storage"));
        assert!(bug_slab.contains("\"bug_report\""));
        assert!(bug_slab.contains(".put_scoped("));
        assert!(bug_slab.contains("user_bug_report"));
        assert!(bug_slab.contains("pub fn bug_report_form(source_file: &str) -> Markup"));
        assert!(bug_slab.contains("fn verifies_attachment_magic_bytes()"));
        assert!(bug_slab.contains("async fn rejects_spoofed_magic_bytes_and_video_attachments()"));
        assert!(bug_slab.contains("async fn enforces_attachment_size_caps()"));
        assert!(bug_slab.contains("async fn enforces_rate_limit()"));
        assert!(bug_slab.contains("#[cfg(test)]"));

        let sw_slab = fs::read_to_string(app_dir.join("slabs/pwa/service_worker.rs")).unwrap();
        assert!(sw_slab.contains("SlabDef::get(\"/sw.js\", handle)"));
        assert!(sw_slab.contains("app.get(\"/sw.js\").await"));

        let lib_rs = fs::read_to_string(app_dir.join("src/lib.rs")).unwrap();
        assert!(lib_rs.contains("#[cfg(test)]\npub async fn test_app()"));
        assert!(lib_rs.contains(".with_schedules(collect_schedules())"));

        let gitignore = fs::read_to_string(app_dir.join(".gitignore")).unwrap();
        assert!(gitignore.contains("assets/styles/app.css"));

        let dockerfile = fs::read_to_string(app_dir.join("Dockerfile")).unwrap();
        assert!(dockerfile.contains(&format!("\nFROM {CARGO_CHEF_IMAGE} AS chef\n")));
        assert!(!dockerfile.contains("cargo-chef:latest"));
        assert!(dockerfile.contains("cargo build --release --locked"));
        assert!(dockerfile.contains(&format!("ARG LITESTREAM_VERSION={LITESTREAM_VERSION}\n")));
        assert!(dockerfile.contains(&format!(
            "ARG LITESTREAM_SHA256_AMD64={LITESTREAM_SHA256_LINUX_AMD64}\n"
        )));
        assert!(dockerfile.contains(&format!(
            "ARG LITESTREAM_SHA256_ARM64={LITESTREAM_SHA256_LINUX_ARM64}\n"
        )));
        assert!(dockerfile.contains(&format!("ARG TAILWIND_VERSION={TAILWIND_VERSION}\n")));
        assert!(dockerfile.contains(&format!(
            "ARG TAILWIND_SHA256_X64={TAILWIND_SHA256_LINUX_X64}\n"
        )));
        assert!(dockerfile.contains(&format!(
            "ARG TAILWIND_SHA256_ARM64={TAILWIND_SHA256_LINUX_ARM64}\n"
        )));
        assert!(dockerfile.contains("tailwindcss-linux-${TW_ARCH}"));
        assert_downloads_checked_before_use(&dockerfile, "/tmp/litestream.tar.gz", "tar -xzf");
        assert_downloads_checked_before_use(
            &dockerfile,
            "/usr/local/bin/tailwindcss",
            "chmod +x /usr/local/bin/tailwindcss",
        );
        assert!(dockerfile.contains(
            "/usr/local/bin/tailwindcss -i /app/assets/input.css -o /app/assets/styles/app.css --minify"
        ));
        assert!(dockerfile.contains("ENV SLABS_ENV=production"));
        assert!(
            dockerfile.contains("COPY --from=builder --chown=root:root /app/public /app/public")
        );
        assert!(dockerfile.contains("chmod -R a-w /app/assets /app/public"));
        assert!(dockerfile.contains("ENV SLABS_PUBLIC_DIR=/app/public"));
        assert!(dockerfile.contains("ENV SLABS_COOKIE_SECURE=true"));
        assert!(dockerfile.contains("ENV SLABS_TRUST_PROXY=true"));
        assert!(dockerfile.contains("/health/ready"));

        let entrypoint = fs::read_to_string(app_dir.join("docker-entrypoint.sh")).unwrap();
        assert!(entrypoint.contains("setpriv --reuid=10001 --regid=10001 --clear-groups"));
        assert!(entrypoint.contains("SLABS_BIND"));
        assert!(entrypoint.contains("litestream restore"));
        assert!(entrypoint.contains("litestream replicate"));
        assert_eq!(
            missing_dockerfile_hardening_tokens(&dockerfile, Some(&entrypoint)),
            Vec::<&str>::new()
        );

        let dockerignore = fs::read_to_string(app_dir.join(".dockerignore")).unwrap();
        assert!(dockerignore.contains(".git"));
        assert!(dockerignore.contains("target"));
        assert!(dockerignore.contains(".env.*"));
        assert!(dockerignore.contains("*.db-wal"));

        let sw = fs::read_to_string(app_dir.join("slabs/pwa/service_worker.rs")).unwrap();
        assert!(sw.contains("url.origin !== self.location.origin"));
        assert!(sw.contains("try {"));
        assert!(sw.contains("resolved.origin === self.location.origin"));

        let png_icon = fs::read(app_dir.join("assets/icon-512.png")).unwrap();
        assert!(png_icon.starts_with(b"\x89PNG\r\n\x1a\n"));
        let home = fs::read_to_string(app_dir.join("slabs/pages/show_home.rs")).unwrap();
        assert!(home.contains(r#".icon(ctx.assets.url("icon.svg"))"#));
        assert!(home.contains(r#".apple_touch_icon(ctx.assets.url("icon-512.png"))"#));
        let icon = fs::read_to_string(app_dir.join("assets/icon.svg")).unwrap();
        assert!(icon.contains("slabs-mark-cuts"));
        assert!(icon.contains("slabs-mark-s"));
        assert!(icon.contains("#D34516"));
        assert!(icon.contains("#A6330E"));
        assert!(icon.contains("#8C2A0B"));

        let ci = fs::read_to_string(app_dir.join(".github/workflows/ci.yml")).unwrap();
        assert!(ci.contains("permissions:\n  contents: read"));
        assert!(app_dir.join(".github/dependabot.yml").is_file());

        let agents_md = fs::read_to_string(app_dir.join("AGENTS.md")).unwrap();
        assert!(agents_md.contains(".agents/skills/"));
        assert!(agents_md.contains(".claude/skills"));
        assert!(agents_md.contains("public/404.html"));

        let not_found_page = fs::read_to_string(app_dir.join("public/404.html")).unwrap();
        assert!(not_found_page.contains("Page not found"));
        assert!(not_found_page.contains("public/404.html"));
        let unprocessable_page = fs::read_to_string(app_dir.join("public/422.html")).unwrap();
        assert!(unprocessable_page.contains("This couldn't be processed"));
        let server_page = fs::read_to_string(app_dir.join("public/500.html")).unwrap();
        assert!(server_page.contains("Something went wrong on our side"));

        #[cfg(unix)]
        {
            let claude_skills_link = fs::read_link(app_dir.join(".claude/skills")).unwrap();
            assert_eq!(claude_skills_link, Path::new("../.agents/skills"));
        }

        let skill_names = [
            "add-slab",
            "add-migration",
            "review-slab",
            "deploy-app",
            "fix-incident",
            "verify-ui",
            "verify-model",
        ];
        for skill in skill_names {
            let agents_path = app_dir.join(".agents/skills").join(skill).join("SKILL.md");
            let claude_path = app_dir.join(".claude/skills").join(skill).join("SKILL.md");
            assert!(
                agents_path.exists(),
                "expected canonical skill at {}",
                agents_path.display()
            );
            assert!(
                claude_path.exists(),
                "expected Claude skill at {}",
                claude_path.display()
            );
            assert_eq!(
                fs::read_to_string(&agents_path).unwrap(),
                fs::read_to_string(&claude_path).unwrap(),
                "skill `{skill}` must match between .agents/skills and .claude/skills"
            );
        }

        let add_slab_skill =
            fs::read_to_string(app_dir.join(".agents/skills/add-slab/SKILL.md")).unwrap();
        assert!(add_slab_skill.contains("slabs/<feature>/_helpers.rs"));
        assert!(add_slab_skill.contains("security invariants"));
        let review_slab_skill =
            fs::read_to_string(app_dir.join(".agents/skills/review-slab/SKILL.md")).unwrap();
        assert!(review_slab_skill.contains("slabs/<feature>/_helpers.rs"));
        assert!(review_slab_skill.contains("security invariants"));

        let create_slab = fs::read_to_string(app_dir.join("slabs/pages/create_item.rs")).unwrap();
        assert!(create_slab.contains("let session = ctx.auth.require_session(&jar).await?;"));
        assert!(create_slab.contains("#[cfg(test)]"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bundled_skills_match_repo_skill_files_byte_for_byte() {
        let skills_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills");
        if !skills_dir.is_dir() {
            // Packaged outside the workspace (for example `cargo publish --verify`).
            return;
        }
        let bundled = BUNDLED_SKILLS;
        for (name, constant) in bundled {
            let path = skills_dir.join(name).join("SKILL.md");
            let on_disk = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
            assert_eq!(
                *constant,
                on_disk,
                "bundled SKILL constant for `{name}` drifted from {}",
                path.display()
            );
        }
    }

    #[test]
    fn bundled_ui_resources_match_repository_and_survive_sync() {
        let skills_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills");
        if skills_dir.is_dir() {
            for (name, relative, contents) in BUNDLED_SKILL_RESOURCES {
                assert_eq!(
                    fs::read_to_string(skills_dir.join(name).join(relative)).unwrap(),
                    *contents
                );
            }
        }
        let tmp = temp_test_dir("skill_resources");
        write_bundled_skills(&tmp).unwrap();
        let references = tmp.join(".agents/skills/build-ui/references");
        fs::write(references.join("dialogs.md"), "outdated").unwrap();
        fs::remove_file(references.join("forms.md")).unwrap();
        fs::write(references.join("app-owned.md"), "keep me").unwrap();
        let spec = tmp.join("tests/bombadil/app.ts");
        fs::create_dir_all(spec.parent().unwrap()).unwrap();
        fs::write(&spec, "custom browser properties").unwrap();
        let audit = audit_bundled_skills(&tmp);
        assert!(audit.stale.contains(&"build-ui"));
        assert!(audit.missing.contains(&"build-ui"));
        run_skills_sync(&tmp, false).unwrap();
        assert!(audit_bundled_skills(&tmp).is_clean());
        assert_eq!(
            fs::read_to_string(references.join("app-owned.md")).unwrap(),
            "keep me"
        );
        assert_eq!(
            fs::read_to_string(spec).unwrap(),
            "custom browser properties"
        );
        let _ = fs::remove_dir_all(tmp);
    }

    #[cfg(unix)]
    #[test]
    fn skills_sync_audits_resources_in_concrete_claude_directory() {
        let tmp = temp_test_dir("skill_resource_copy");
        fs::create_dir_all(tmp.join(".claude/skills")).unwrap();
        write_bundled_skills(&tmp).unwrap();
        let reference = tmp.join(".claude/skills/build-ui/references/dialogs.md");
        fs::write(&reference, "outdated").unwrap();
        assert!(audit_bundled_skills(&tmp).claude_link_missing);
        run_skills_sync(&tmp, false).unwrap();
        assert!(audit_bundled_skills(&tmp).is_clean());
        assert_eq!(
            fs::read_to_string(reference).unwrap(),
            fs::read_to_string(tmp.join(".agents/skills/build-ui/references/dialogs.md")).unwrap()
        );
        let _ = fs::remove_dir_all(tmp);
    }

    #[test]
    fn scaffold_app_creates_bombadil_spec_and_ci_steps() {
        let tmp = temp_test_dir("scaffold_bombadil");
        let app_dir = tmp.join("demo_app");
        scaffold_app("demo_app", &app_dir).unwrap();

        let spec = fs::read_to_string(app_dir.join("tests/bombadil/app.ts")).unwrap();
        assert!(spec.contains("export const noServerErrorPages"));
        assert!(spec.contains("export const validThemeState"));
        assert!(spec.contains("export const reloadAfterWait"));
        assert!(spec.contains("ViewTransition opt-in disabled"));
        assert!(spec.contains("App-specific invariants"));

        let resolved_manifest = resolve_cargo_manifest_path(&app_dir).unwrap();
        assert!(resolved_manifest.is_absolute());
        assert!(resolved_manifest.ends_with("Cargo.toml"));

        let ci = fs::read_to_string(app_dir.join(".github/workflows/ci.yml")).unwrap();
        assert!(ci.contains("Build Tailwind CSS v4"));
        assert!(ci.contains(&format!(
            "echo \"{TAILWIND_SHA256_LINUX_X64}  $HOME/.local/bin/tailwindcss\" | sha256sum -c -\n"
        )));
        assert_downloads_checked_before_use(&ci, "$HOME/.local/bin/tailwindcss", "chmod +x");
        assert!(ci.contains("slabs verify ui"));
        assert_ci_checks_bombadil_and_installs_matching_cli(&ci);
        assert_ci_actions_pinned(&ci);
        assert_dependabot_watches_actions(&app_dir);

        let plain_dir = tmp.join("plain_app");
        scaffold_app_with_css("plain_app", &plain_dir, CssMode::Plain).unwrap();
        let plain_ci = fs::read_to_string(plain_dir.join(".github/workflows/ci.yml")).unwrap();
        assert!(!plain_ci.contains("Build Tailwind CSS v4"));
        assert!(plain_ci.contains("slabs verify ui"));
        assert_ci_checks_bombadil_and_installs_matching_cli(&plain_ci);
        assert_ci_actions_pinned(&plain_ci);
        assert_dependabot_watches_actions(&plain_dir);

        let _ = fs::remove_dir_all(&tmp);
    }

    /// Asserts that every action in a generated workflow runs from a full
    /// commit hash, with its version in a trailing comment.
    fn assert_ci_actions_pinned(ci: &str) {
        assert_workflow_actions_pinned(
            ci,
            &[
                CI_USES_CHECKOUT,
                CI_USES_RUST_TOOLCHAIN,
                CI_USES_INSTALL_ACTION,
                CI_USES_UPLOAD_ARTIFACT,
            ],
        );
        assert!(ci.contains("          tool: nextest\n"));
    }

    /// Asserts that a workflow uses exactly `expected`, in order, each from a full
    /// commit hash with its version in a trailing comment.
    fn assert_workflow_actions_pinned(workflow: &str, expected: &[&str]) {
        let uses: Vec<&str> = workflow
            .lines()
            .filter_map(|line| {
                let line = line.trim_start();
                line.strip_prefix("- uses: ")
                    .or_else(|| line.strip_prefix("uses: "))
            })
            .collect();
        assert_eq!(uses, expected);
        for action in uses {
            let (_, pin) = action.split_once('@').unwrap();
            let (sha, version) = pin.split_once(" # ").unwrap();
            assert_eq!(sha.len(), 40, "{action}");
            assert!(sha.bytes().all(|b| b.is_ascii_hexdigit()), "{action}");
            assert!(!version.is_empty(), "{action}");
        }
    }

    /// Asserts that a generated CI workflow checks the Bombadil download and
    /// installs the slabs CLI release that matches the app's Cargo.lock.
    fn assert_ci_checks_bombadil_and_installs_matching_cli(ci: &str) {
        assert!(ci.contains(&format!(
            "/releases/download/{BOMBADIL_VERSION}/bombadil-x86_64-linux\n"
        )));
        assert!(ci.contains(&format!(
            "echo \"{BOMBADIL_SHA256_X86_64_LINUX}  $HOME/.local/bin/bombadil\" | sha256sum -c -\n"
        )));
        assert_downloads_checked_before_use(ci, "$HOME/.local/bin/bombadil", "chmod +x");
        assert!(ci.contains(r#"select(.name == "slabs-framework") | .version"#));
        assert!(ci.contains("cargo install --locked slabs-cli --version \"$slabs_version\"\n"));
        assert!(
            !ci.contains("|| true"),
            "a failed install must fail the job"
        );
    }

    /// Asserts that `text` downloads `path` and checks its SHA-256 before the
    /// first `next` that follows the download.
    fn assert_downloads_checked_before_use(text: &str, path: &str, next: &str) {
        let download = text
            .find(&format!("-o {path}"))
            .or_else(|| text.find(&format!("-o \"{path}\"")))
            .unwrap_or_else(|| panic!("no download to {path}"));
        let rest = &text[download..];
        let check = rest
            .find(&format!("  {path}\" | sha256sum -c -"))
            .unwrap_or_else(|| panic!("no SHA-256 check for {path}"));
        let used = rest
            .find(next)
            .unwrap_or_else(|| panic!("{path} is never used"));
        assert!(check < used, "{path} is used before its SHA-256 check");
    }

    fn assert_dependabot_watches_actions(app_dir: &Path) {
        let dependabot = fs::read_to_string(app_dir.join(".github/dependabot.yml")).unwrap();
        assert_eq!(dependabot, APP_DEPENDABOT_YML);
        assert!(dependabot.contains("package-ecosystem: github-actions"));
        assert!(dependabot.contains("interval: weekly"));
        assert!(dependabot.contains("default-days: 7"));
        assert!(dependabot.contains("update-types: [minor, patch]"));
    }

    #[test]
    fn cargo_chef_image_is_an_exact_tag_that_meets_the_rust_version() {
        // `<cargo-chef>-rust-<rust>-slim-bookworm`, each version with three parts.
        let tag = CARGO_CHEF_IMAGE
            .strip_prefix("lukemathwalker/cargo-chef:")
            .unwrap();
        let (chef, after_chef) = tag.split_once("-rust-").unwrap();
        let rust = after_chef.strip_suffix("-slim-bookworm").unwrap();
        for version in [chef, rust] {
            let parts: Vec<&str> = version.split('.').collect();
            assert_eq!(parts.len(), 3, "{tag}");
            assert!(
                parts
                    .iter()
                    .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())),
                "{tag}"
            );
        }

        let parse = |v: &str| -> Vec<u32> { v.split('.').map(|p| p.parse().unwrap()).collect() };
        let image_rust = parse(rust);
        let minimum = parse(env!("CARGO_PKG_RUST_VERSION"));
        assert!(
            image_rust[..2] >= minimum[..2],
            "{CARGO_CHEF_IMAGE} is older than rust-version {}",
            env!("CARGO_PKG_RUST_VERSION")
        );
    }

    #[test]
    fn deployment_guide_names_the_pinned_cargo_chef_image() {
        let guide = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/src/getting-started/deployment.md");
        if !guide.is_file() {
            // Packaged outside the workspace (for example `cargo publish --verify`).
            return;
        }
        let guide = fs::read_to_string(guide).unwrap();
        assert!(
            guide.contains(&format!("`{CARGO_CHEF_IMAGE}`")),
            "update the builder image in docs/src/getting-started/deployment.md"
        );
    }

    /// New apps follow the checkout major this repository runs. Only the major
    /// is compared, so a Dependabot bump within it here does not fail the test.
    #[test]
    fn generated_checkout_follows_this_repositorys_major_version() {
        let workflow = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/ci.yml");
        if !workflow.is_file() {
            // Packaged outside the workspace (for example `cargo publish --verify`).
            return;
        }
        let workflow = fs::read_to_string(workflow).unwrap();
        let ours = workflow
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("- uses: "))
            .find(|uses| uses.starts_with("actions/checkout@"))
            .unwrap();
        let major = |uses: &str| {
            let (_, version) = uses.split_once(" # ").unwrap();
            version.split('.').next().unwrap().to_owned()
        };
        assert_eq!(
            major(CI_USES_CHECKOUT),
            major(ours),
            "move CI_USES_CHECKOUT to the actions/checkout major in .github/workflows/ci.yml"
        );
    }

    #[test]
    fn development_guide_shows_the_generated_ci_workflow() {
        let guide = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/src/getting-started/development.md");
        if !guide.is_file() {
            // Packaged outside the workspace (for example `cargo publish --verify`).
            return;
        }
        let guide = fs::read_to_string(guide).unwrap();
        let (_, section) = guide
            .split_once("## GitHub Actions workflow template")
            .unwrap();
        let (_, block) = section.split_once("```yaml\n").unwrap();
        let (example, _) = block.split_once("```").unwrap();

        let tmp = temp_test_dir("ci_docs");
        let app_dir = tmp.join("demo_app");
        scaffold_app("demo_app", &app_dir).unwrap();
        let ci = fs::read_to_string(app_dir.join(".github/workflows/ci.yml")).unwrap();
        assert_eq!(
            example, ci,
            "update the workflow in docs/src/getting-started/development.md"
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn discovers_and_filters_formal_model_targets() {
        let tmp = temp_test_dir("formal_models");
        assert_eq!(list_formal_models(&tmp), Vec::<String>::new());
        assert!(resolve_formal_model_targets(&tmp, None).is_err());

        fs::create_dir_all(tmp.join("tests")).unwrap();
        fs::write(tmp.join("tests/end_to_end.rs"), "").unwrap();
        fs::write(tmp.join("tests/formal_incident_lifecycle.rs"), "").unwrap();
        fs::write(tmp.join("tests/formal_card_lifecycle.rs"), "").unwrap();

        let all = resolve_formal_model_targets(&tmp, None).unwrap();
        assert_eq!(
            all,
            vec!["formal_card_lifecycle", "formal_incident_lifecycle"]
        );

        assert_eq!(
            resolve_formal_model_targets(&tmp, Some("formal_incident_lifecycle")).unwrap(),
            vec!["formal_incident_lifecycle"]
        );
        assert_eq!(
            resolve_formal_model_targets(&tmp, Some("card_lifecycle")).unwrap(),
            vec!["formal_card_lifecycle"]
        );
        assert_eq!(
            resolve_formal_model_targets(&tmp, Some("tests/formal_card_lifecycle.rs")).unwrap(),
            vec!["formal_card_lifecycle"]
        );
        assert!(resolve_formal_model_targets(&tmp, Some("missing")).is_err());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn skills_sync_refreshes_bundled_skills_without_touching_custom_skills() {
        let tmp = temp_test_dir("skills_sync");
        let app_dir = tmp.join("sync_app");
        scaffold_app("sync_app", &app_dir).unwrap();

        // Clean right after scaffold.
        run_skills_sync(&app_dir, true).unwrap();

        // Add a custom app-owned skill and a custom Bombadil spec.
        let custom_skill = app_dir.join(".agents/skills/my-custom/SKILL.md");
        fs::create_dir_all(custom_skill.parent().unwrap()).unwrap();
        fs::write(&custom_skill, "# Custom app skill\n").unwrap();

        // Drift one bundled skill and remove another.
        fs::write(
            app_dir.join(".agents/skills/add-slab/SKILL.md"),
            "# stale copy\n",
        )
        .unwrap();
        fs::remove_dir_all(app_dir.join(".agents/skills/verify-ui")).unwrap();

        let err = run_skills_sync(&app_dir, true).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("missing: verify-ui"), "got: {msg}");
        assert!(msg.contains("out of date: add-slab"), "got: {msg}");

        // Sync fixes bundled skills and preserves custom skills and specs.
        run_skills_sync(&app_dir, false).unwrap();
        run_skills_sync(&app_dir, true).unwrap();
        assert_eq!(
            fs::read_to_string(&custom_skill).unwrap(),
            "# Custom app skill\n"
        );
        assert!(app_dir.join("tests/bombadil/app.ts").is_file());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parses_verify_ui_env_pairs() {
        let parsed =
            parse_env_pairs(&["DEMO_MODE=true".to_string(), "FOO=bar=baz".to_string()]).unwrap();
        assert_eq!(
            parsed,
            vec![
                ("DEMO_MODE".to_string(), "true".to_string()),
                ("FOO".to_string(), "bar=baz".to_string()),
            ]
        );
        assert!(parse_env_pairs(&["MISSING_EQUALS".to_string()]).is_err());
        assert!(parse_env_pairs(&["=value".to_string()]).is_err());
        assert!(parse_env_pairs(&["BAD KEY=value".to_string()]).is_err());
    }

    #[test]
    fn validates_incident_ids_and_base_urls() {
        assert!(validate_incident_id("inc_01JABC123").is_ok());
        assert!(validate_incident_id("inc-42").is_ok());
        assert!(validate_incident_id("").is_err());
        assert!(validate_incident_id("../etc/passwd").is_err());
        assert!(validate_incident_id("inc/123").is_err());
        assert!(validate_incident_id("inc 123").is_err());

        assert_eq!(
            normalize_base_url("https://app.example.com///").unwrap(),
            "https://app.example.com"
        );
        assert_eq!(
            normalize_base_url("http://127.0.0.1:3000/").unwrap(),
            "http://127.0.0.1:3000"
        );
        assert!(normalize_base_url("ftp://example.com").is_err());
        assert!(normalize_base_url("http://").is_err());
    }

    #[test]
    fn formats_incidents_list_detail_and_perf_tables() {
        let list_payload = json!({
            "incidents": [
                {
                    "id": "inc_01TEST",
                    "kind": "http_5xx",
                    "occurrences": 7,
                    "source_file": "slabs/rooms/send_message.rs",
                    "route_pattern": "POST /api/rooms/{room_id}/messages",
                    "error_message": "UNIQUE constraint failed: messages.id"
                }
            ]
        });
        let list_table = format_incidents_list_table(&list_payload);
        assert!(list_table.contains("ID"));
        assert!(list_table.contains("OCCURRENCES"));
        assert!(list_table.contains("SOURCE_FILE"));
        assert!(list_table.contains("inc_01TEST"));
        assert!(list_table.contains("slabs/rooms/send_message.rs"));
        assert!(list_table.contains("UNIQUE constraint failed"));

        let show_payload = json!({
            "id": "inc_01TEST",
            "status": "open",
            "kind": "slow_request",
            "occurrences": 3,
            "fingerprint": "fp_abc123",
            "source_file": "slabs/cards/list_cards.rs",
            "route_pattern": "GET /api/boards/{board_id}/cards",
            "git_sha": "deadbeef",
            "error_message": "request exceeded 500ms threshold",
            "context_json": "{\"latency_ms\": 812}",
            "detail": "SCAN cards",
            "repro_hint": "curl -s http://127.0.0.1:3000/api/boards/brd_1/cards",
            "repro_test": "#[tokio::test]\nasync fn reproduces_inc_01test() {\n    let app = crate::test_app().await;\n}"
        });
        let detail = format_incident_detail(&show_payload);
        assert!(detail.contains("Source File:   slabs/cards/list_cards.rs"));
        assert!(detail.contains("Route Pattern: GET /api/boards/{board_id}/cards"));
        assert!(detail.contains("Git SHA:       deadbeef"));
        assert!(detail.contains("\"latency_ms\": 812"));
        assert!(detail.contains("SCAN cards"));
        assert!(detail.contains("Repro Hint:"));
        assert!(detail.contains("Repro Test (paste into source_file):"));
        assert!(detail.contains("reproduces_inc_01test"));

        let perf_payload = json!({
            "http": {
                "requests_total": 120,
                "errors_5xx_total": 2,
                "avg_latency_ms": 42.5
            },
            "jobs": {
                "pending": 4,
                "running": 1,
                "dead": 2,
                "completed": 99
            },
            "incidents": {
                "open": 3
            },
            "realtime": {
                "active_topics": 5
            },
            "routes": [
                {
                    "source_file": "slabs/pages/show_home.rs",
                    "method": "GET",
                    "route_pattern": "/",
                    "p50_ms": 4.0,
                    "p95_ms": 12.0,
                    "p99_ms": 18.0,
                    "max_ms": 22.0,
                    "slow_count": 0,
                    "errors_5xx": 0,
                    "requests": 100
                },
                {
                    "source_file": "slabs/cards/list_cards.rs",
                    "method": "GET",
                    "route_pattern": "/api/boards/{board_id}/cards",
                    "p50_ms": 90.0,
                    "p95_ms": 620.0,
                    "p99_ms": 840.0,
                    "max_ms": 910.0,
                    "slow_count": 5,
                    "errors_5xx": 2,
                    "requests": 20
                }
            ]
        });
        let perf = format_perf_table(&perf_payload);
        assert!(perf.contains("SOURCE_FILE"));
        assert!(perf.contains("METHOD ROUTE"));
        assert!(perf.contains("P95"));
        let slow_idx = perf.find("slabs/cards/list_cards.rs").unwrap();
        let fast_idx = perf.find("slabs/pages/show_home.rs").unwrap();
        assert!(
            slow_idx < fast_idx,
            "routes must be ranked slowest first:\n{perf}"
        );
        assert!(perf.contains("Jobs:      pending=4  running=1  dead=2  completed=99"));
        assert!(perf.contains("Incidents: open=3"));
    }

    #[test]
    fn parses_incidents_cli_subcommands() {
        let default_list = Cli::try_parse_from(["slabs", "incidents", "list"]).unwrap();
        assert!(matches!(
            default_list.command,
            Commands::Incidents {
                action: IncidentsAction::List {
                    status: IncidentStatusFilter::Active,
                    limit: 50,
                    json: false,
                    ..
                }
            }
        ));

        for (raw, expected) in [
            ("active", IncidentStatusFilter::Active),
            ("open", IncidentStatusFilter::Open),
            ("reopened", IncidentStatusFilter::Reopened),
            ("resolved", IncidentStatusFilter::Resolved),
            ("all", IncidentStatusFilter::All),
        ] {
            let parsed =
                Cli::try_parse_from(["slabs", "incidents", "list", "--status", raw]).unwrap();
            assert!(matches!(
                parsed.command,
                Commands::Incidents {
                    action: IncidentsAction::List { status, .. }
                } if status == expected && status.as_str() == raw
            ));
        }

        let cli = Cli::try_parse_from([
            "slabs",
            "incidents",
            "list",
            "--url",
            "https://demo.example.com",
            "--token",
            "tok_123",
            "--status",
            "reopened",
            "--limit",
            "25",
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Commands::Incidents {
                action: IncidentsAction::List {
                    status: IncidentStatusFilter::Reopened,
                    limit: 25,
                    json: true,
                    ..
                }
            }
        ));

        let show =
            Cli::try_parse_from(["slabs", "incidents", "show", "inc_01ABC", "--json"]).unwrap();
        assert!(matches!(
            show.command,
            Commands::Incidents {
                action: IncidentsAction::Show { json: true, .. }
            }
        ));

        let resolve = Cli::try_parse_from([
            "slabs",
            "incidents",
            "resolve",
            "inc_01ABC",
            "--sha",
            "abcdef1",
        ])
        .unwrap();
        assert!(matches!(
            resolve.command,
            Commands::Incidents {
                action: IncidentsAction::Resolve { sha: Some(_), .. }
            }
        ));

        let perf = Cli::try_parse_from(["slabs", "incidents", "perf", "--json"]).unwrap();
        assert!(matches!(
            perf.command,
            Commands::Incidents {
                action: IncidentsAction::Perf { json: true, .. }
            }
        ));

        // Removed v0.3 commands and statuses must fail parsing
        assert!(Cli::try_parse_from(["slabs", "incidents", "claim", "inc_01ABC"]).is_err());
        assert!(Cli::try_parse_from(["slabs", "incidents", "link", "inc_01ABC"]).is_err());
        assert!(Cli::try_parse_from(["slabs", "incidents", "ignore", "inc_01ABC"]).is_err());
        assert!(Cli::try_parse_from(["slabs", "mcp"]).is_err());
        assert!(
            Cli::try_parse_from(["slabs", "incidents", "list", "--status", "in_progress"]).is_err()
        );
        assert!(
            Cli::try_parse_from(["slabs", "incidents", "list", "--status", "ignored"]).is_err()
        );

        // New bug-report generator and SQLite-only deploy init
        let bug_default = Cli::try_parse_from(["slabs", "new", "bug-report"]).unwrap();
        assert!(matches!(
            bug_default.command,
            Commands::New {
                kind: NewKind::BugReport { ref feature, ref name }
            } if feature == "support" && name == "report_bug"
        ));

        let bug_custom = Cli::try_parse_from([
            "slabs",
            "new",
            "bug-report",
            "--feature",
            "feedback",
            "--name",
            "submit_issue",
        ])
        .unwrap();
        assert!(matches!(
            bug_custom.command,
            Commands::New {
                kind: NewKind::BugReport { ref feature, ref name }
            } if feature == "feedback" && name == "submit_issue"
        ));

        let deploy_default =
            Cli::try_parse_from(["slabs", "deploy", "init", "--target", "kamal"]).unwrap();
        assert!(matches!(
            deploy_default.command,
            Commands::Deploy {
                action: DeployAction::Init {
                    target: DeployTarget::Kamal,
                    force: false,
                    ..
                }
            }
        ));

        let deploy_force =
            Cli::try_parse_from(["slabs", "deploy", "init", "--target", "fly", "--force"]).unwrap();
        assert!(matches!(
            deploy_force.command,
            Commands::Deploy {
                action: DeployAction::Init {
                    target: DeployTarget::Fly,
                    force: true,
                    ..
                }
            }
        ));

        // Removed --db flag must fail parsing in v0.6
        assert!(Cli::try_parse_from([
            "slabs", "deploy", "init", "--target", "fly", "--db", "postgres",
        ])
        .is_err());
    }

    #[test]
    fn parses_v05_harness_cli_flags_and_builds_nextest_filters() {
        let check_changed =
            Cli::try_parse_from(["slabs", "check", "--changed", "--base", "origin/main"]).unwrap();
        assert!(matches!(
            check_changed.command,
            Commands::Check {
                changed: true,
                base: Some(ref b),
                slab: None,
                explain: false,
                strict_explain: false,
                ..
            } if b == "origin/main"
        ));

        let check_slab = Cli::try_parse_from([
            "slabs",
            "check",
            "--slab",
            "rooms/send_message",
            "--strict-explain",
        ])
        .unwrap();
        assert!(matches!(
            check_slab.command,
            Commands::Check {
                changed: false,
                slab: Some(ref s),
                strict_explain: true,
                ..
            } if s == "rooms/send_message"
        ));

        let manifest_cmd = Cli::try_parse_from([
            "slabs",
            "manifest",
            "--json",
            "--write",
            "manifest.json",
            "--diff",
            "HEAD",
            "--fail-on-auth-downgrade",
        ])
        .unwrap();
        assert!(matches!(
            manifest_cmd.command,
            Commands::Manifest {
                json: true,
                write: Some(_),
                diff: Some(ref d),
                fail_on_auth_downgrade: true,
            } if d == "HEAD"
        ));

        let dev_eph =
            Cli::try_parse_from(["slabs", "dev", "--ephemeral", "--bind", "127.0.0.1:4123"])
                .unwrap();
        assert!(matches!(
            dev_eph.command,
            Commands::Dev {
                ephemeral: true,
                bind: Some(ref b),
                ..
            } if b == "127.0.0.1:4123"
        ));

        assert_eq!(
            parse_slab_selector("rooms/send_message").unwrap(),
            ("rooms".to_string(), "send_message".to_string())
        );
        assert!(parse_slab_selector("rooms").is_err());
        assert!(parse_slab_selector("rooms/send-message").is_err());
        assert!(parse_slab_selector("rooms/a/b").is_err());

        assert_eq!(
            build_nextest_slab_filter(&[("rooms".into(), "send_message".into())]),
            "test(discovered_slabs::rooms::send_message)"
        );
        assert_eq!(
            build_nextest_slab_filter(&[
                ("rooms".into(), "send_message".into()),
                ("cards".into(), "create_card".into()),
                ("rooms".into(), "send_message".into()),
            ]),
            "test(discovered_slabs::cards::create_card) | test(discovered_slabs::rooms::send_message)"
        );

        // Classify changed paths: slabs-only vs shared files
        let tmp = temp_test_dir("changed_classify");
        fs::create_dir_all(tmp.join("slabs/rooms")).unwrap();
        fs::create_dir_all(tmp.join("src")).unwrap();
        fs::write(tmp.join("slabs/rooms/send_message.rs"), "// ok\n").unwrap();
        fs::write(tmp.join("slabs/rooms/_helper.rs"), "// helper\n").unwrap();
        fs::write(tmp.join("src/lib.rs"), "// shared\n").unwrap();

        assert_eq!(
            classify_changed_paths(&tmp, &[]),
            ChangedSelection::NoChanges
        );

        let only_slabs =
            classify_changed_paths(&tmp, &[PathBuf::from("slabs/rooms/send_message.rs")]);
        assert!(matches!(only_slabs, ChangedSelection::OnlySlabs(ref list) if list.len() == 1));

        let helper_changed = classify_changed_paths(
            &tmp,
            &[
                PathBuf::from("slabs/rooms/send_message.rs"),
                PathBuf::from("slabs/rooms/_helper.rs"),
            ],
        );
        assert!(matches!(
            helper_changed,
            ChangedSelection::SharedFilesChanged(_)
        ));

        let src_changed = classify_changed_paths(&tmp, &[PathBuf::from("src/lib.rs")]);
        assert!(matches!(
            src_changed,
            ChangedSelection::SharedFilesChanged(_)
        ));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn explain_check_catches_unindexed_scan_passes_indexed_and_honors_allow_annotation() {
        let tmp = temp_test_dir("explain_gate");
        fs::create_dir_all(tmp.join("migrations")).unwrap();
        fs::create_dir_all(tmp.join("slabs/messages")).unwrap();

        fs::write(
            tmp.join("Cargo.toml"),
            "[package]\nname = \"explain_demo\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(
            tmp.join("migrations/0001_init.sql"),
            r"
CREATE TABLE messages (
    id TEXT PRIMARY KEY NOT NULL,
    room_id TEXT NOT NULL,
    body TEXT NOT NULL
);
CREATE INDEX idx_messages_room_id ON messages(room_id);
",
        )
        .unwrap();

        let bad_file = tmp.join("slabs/messages/search_unindexed.rs");
        fs::write(
            &bad_file,
            r##"
async fn handle(ctx: AppCtx, q: &str) {
    let _ = sqlx::query_as::<_, (String,)>(
        "SELECT id FROM messages WHERE body = ?"
    );
    // slabs:allow-scan: intentional small-table scan
    let _ = sqlx::query(
        r#"SELECT id FROM messages WHERE body LIKE ?"#
    );
}

#[cfg(test)]
mod tests {
    async fn test_query() {
        let _ = sqlx::query("SELECT id FROM messages WHERE body = ?");
    }
}
"##,
        )
        .unwrap();

        let good_file = tmp.join("slabs/messages/list_indexed.rs");
        fs::write(
            &good_file,
            r#"
async fn handle(ctx: AppCtx) {
    let _ = sqlx::query("SELECT id, body FROM messages WHERE room_id = ?");
}
"#,
        )
        .unwrap();

        let report = evaluate_explain_check(&tmp, &[bad_file.clone(), good_file.clone()])
            .await
            .unwrap();
        assert_eq!(report.files_checked, 2);
        // 1 unindexed + 1 indexed; allow-scan query and #[cfg(test)] query skipped
        assert_eq!(report.queries_checked, 2);
        assert_eq!(
            report.findings.len(),
            1,
            "expected exactly 1 unindexed SCAN finding: {:?}",
            report.findings
        );
        assert!(report.findings[0].plan_detail.contains("SCAN messages"));
        assert!(
            report.findings[0]
                .index_hint
                .contains("CREATE INDEX idx_messages_body ON messages(body);"),
            "unexpected hint: {}",
            report.findings[0].index_hint
        );

        // Non-strict mode succeeds; strict mode fails on the unindexed SCAN
        assert!(
            run_explain_check(&tmp, std::slice::from_ref(&bad_file), false)
                .await
                .is_ok()
        );
        assert!(run_explain_check(&tmp, &[bad_file], true).await.is_err());

        // Indexed file passes strict mode cleanly
        assert!(run_explain_check(&tmp, &[good_file], true).await.is_ok());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn explain_check_ignores_materialized_union_and_cte_aliases_but_catches_inner_scans() {
        let tmp = temp_test_dir("explain_derived");
        fs::create_dir_all(tmp.join("migrations")).unwrap();
        fs::create_dir_all(tmp.join("slabs/account")).unwrap();

        fs::write(
            tmp.join("Cargo.toml"),
            "[package]\nname = \"explain_derived\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(
            tmp.join("migrations/0001_init.sql"),
            r"
CREATE TABLE organizations (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL
);
CREATE TABLE organization_members (
    organization_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    PRIMARY KEY (organization_id, user_id)
);
CREATE INDEX idx_org_members_user ON organization_members (user_id);
CREATE TABLE subscribers (
    id TEXT PRIMARY KEY NOT NULL,
    organization_id TEXT NOT NULL,
    email TEXT NOT NULL,
    notes TEXT
);
CREATE INDEX idx_subscribers_email ON subscribers (email);
",
        )
        .unwrap();

        let union_indexed = tmp.join("slabs/account/list_indexed_union.rs");
        fs::write(
            &union_indexed,
            r#"
async fn handle(ctx: AppCtx) {
    let _ = sqlx::query(
        "SELECT o.id, o.name
         FROM (
             SELECT organization_id FROM organization_members WHERE user_id = ?
             UNION
             SELECT organization_id FROM subscribers WHERE email = ?
         ) rel
         JOIN organizations o ON o.id = rel.organization_id"
    );
}
"#,
        )
        .unwrap();

        let union_unindexed_branch = tmp.join("slabs/account/list_unindexed_union.rs");
        fs::write(
            &union_unindexed_branch,
            r#"
async fn handle(ctx: AppCtx) {
    let _ = sqlx::query(
        "SELECT o.id, o.name
         FROM (
             SELECT organization_id FROM organization_members WHERE user_id = ?
             UNION
             SELECT organization_id FROM subscribers WHERE notes = ?
         ) rel
         JOIN organizations o ON o.id = rel.organization_id"
    );
}
"#,
        )
        .unwrap();

        let good_report = evaluate_explain_check(&tmp, &[union_indexed])
            .await
            .unwrap();
        assert_eq!(good_report.queries_checked, 1);
        assert!(
            good_report.findings.is_empty(),
            "indexed UNION derived subquery should not trigger SCAN findings: {:?}",
            good_report.findings
        );

        let bad_report = evaluate_explain_check(&tmp, &[union_unindexed_branch])
            .await
            .unwrap();
        assert_eq!(bad_report.queries_checked, 1);
        assert_eq!(
            bad_report.findings.len(),
            1,
            "inner unindexed branch should still report a SCAN finding: {:?}",
            bad_report.findings
        );
        assert!(
            bad_report.findings[0]
                .plan_detail
                .contains("SCAN subscribers"),
            "expected SCAN subscribers, got: {}",
            bad_report.findings[0].plan_detail
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn sql_schema_check_validates_dml_catches_bad_sql_and_honors_allow_annotation() {
        let tmp = temp_test_dir("sql_schema_check");
        fs::create_dir_all(tmp.join("migrations")).unwrap();
        fs::create_dir_all(tmp.join("slabs/items")).unwrap();

        fs::write(
            tmp.join("Cargo.toml"),
            "[package]\nname = \"sql_schema_demo\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(
            tmp.join("migrations/0001_init.sql"),
            r"
CREATE TABLE items (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    done INTEGER NOT NULL DEFAULT 0
);
",
        )
        .unwrap();

        let valid_file = tmp.join("slabs/items/crud.rs");
        fs::write(
            &valid_file,
            r#"
async fn handle(ctx: AppCtx) {
    let _ = sqlx::query_as::<_, (String, String)>("SELECT id, title FROM items WHERE done = ?");
    let _ = sqlx::query_scalar::<_, i64>(
        "WITH pending AS (SELECT id FROM items WHERE done = 0) SELECT COUNT(*) FROM pending",
    );
    let _ = sqlx::query("INSERT INTO items (id, title, done) VALUES (?, ?, ?)");
    let _ = sqlx::query("UPDATE items SET title = ?, done = ? WHERE id = ?");
    let _ = sqlx::query("DELETE FROM items WHERE id = ?");
    let _ = sqlx::query("REPLACE INTO items (id, title, done) VALUES (?, ?, ?)");
    // Non-DML statements (PRAGMA, empty strings) are skipped cleanly
    let _ = sqlx::query("PRAGMA foreign_keys = ON");
    let _ = sqlx::query("   ");
    // Explicit opt-out suppresses validation
    // slabs:allow-sql: dynamic virtual table created at runtime
    let _ = sqlx::query("SELECT id FROM runtime_only_table WHERE id = ?");
}

#[cfg(test)]
mod tests {
    async fn test_only_invalid_sql_is_ignored() {
        let _ = sqlx::query("UPDATE nonexistent_test_table SET bogus = ? WHERE id = ?");
    }
}
"#,
        )
        .unwrap();

        let valid_report = evaluate_sql_schema_check(&tmp, std::slice::from_ref(&valid_file))
            .await
            .unwrap();
        assert_eq!(valid_report.files_checked, 1);
        assert_eq!(valid_report.queries_checked, 6);
        assert!(
            valid_report.findings.is_empty(),
            "valid DML queries should have 0 errors: {:?}",
            valid_report.findings
        );
        assert!(
            run_sql_schema_check(&tmp, std::slice::from_ref(&valid_file))
                .await
                .is_ok()
        );

        let bad_file = tmp.join("slabs/items/broken.rs");
        fs::write(
            &bad_file,
            r#"
async fn handle(ctx: AppCtx) {
    let _ = sqlx::query("UPDATE items SET titel = ? WHERE id = ?");
    let _ = sqlx::query("INSERT INTO itms (id, title) VALUES (?, ?)");
    let _ = sqlx::query("INSERT INTO items (id, title) VALUES (?)");
    let _ = sqlx::query("SELECT id FROM items WHERE id = ?"); // slabs:allow-sql: opted out on same line
    // slabs:allow-sql: intentional opt-out for typo check
    let _ = sqlx::query("DELETE FROM missing_table WHERE id = ?");
}
"#,
        )
        .unwrap();

        let bad_report = evaluate_sql_schema_check(&tmp, std::slice::from_ref(&bad_file))
            .await
            .unwrap();
        assert_eq!(bad_report.files_checked, 1);
        assert_eq!(bad_report.queries_checked, 3);
        assert_eq!(
            bad_report.findings.len(),
            3,
            "expected 3 hard SQL errors: {:?}",
            bad_report.findings
        );
        assert!(
            bad_report.findings[0]
                .error
                .contains("no such column: titel"),
            "unexpected error: {}",
            bad_report.findings[0].error
        );
        assert!(
            bad_report.findings[1].error.contains("no such table: itms"),
            "unexpected error: {}",
            bad_report.findings[1].error
        );
        assert!(
            bad_report.findings[2]
                .error
                .contains("1 values for 2 columns"),
            "unexpected error: {}",
            bad_report.findings[2].error
        );
        assert!(run_sql_schema_check(&tmp, &[bad_file]).await.is_err());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn sql_schema_check_supports_schema_sql_fallback_with_system_tables() {
        let tmp = temp_test_dir("sql_schema_fallback");
        fs::create_dir_all(tmp.join("slabs/jobs_ui")).unwrap();

        fs::write(
            tmp.join("Cargo.toml"),
            "[package]\nname = \"schema_fallback_demo\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(
            tmp.join("schema.sql"),
            "CREATE TABLE widgets (id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL);\n",
        )
        .unwrap();

        let slab_file = tmp.join("slabs/jobs_ui/list.rs");
        fs::write(
            &slab_file,
            r#"
async fn handle(ctx: AppCtx) {
    let _ = sqlx::query("SELECT id, name FROM widgets WHERE id = ?");
    let _ = sqlx::query("SELECT id, status FROM slabs_jobs WHERE status = ?");
}
"#,
        )
        .unwrap();

        assert!(has_sql_schema(&tmp, std::slice::from_ref(&slab_file)));
        let report = evaluate_sql_schema_check(&tmp, std::slice::from_ref(&slab_file))
            .await
            .unwrap();
        assert_eq!(report.files_checked, 1);
        assert_eq!(report.queries_checked, 2);
        assert!(report.findings.is_empty(), "{:?}", report.findings);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn manifest_builds_roundtrips_and_diffs_with_security_downgrade_detection() {
        let tmp = temp_test_dir("manifest_diff");
        fs::create_dir_all(tmp.join("slabs/rooms")).unwrap();
        fs::create_dir_all(tmp.join("slabs/admin")).unwrap();
        fs::create_dir_all(tmp.join("jobs")).unwrap();

        fs::write(
            tmp.join("slabs/rooms/send_message.rs"),
            r#"
pub fn slab() -> SlabDef {
    SlabDef::post("/api/rooms/{room_id}/messages", handle)
        .name("rooms.send_message")
}
async fn handle(ctx: AppCtx, jar: CookieJar) {
    let _s = ctx.auth.require_session(&jar).await;
    let _ = sqlx::query("SELECT id FROM rooms WHERE id = ?");
    let _ = sqlx::query("INSERT INTO messages (id, room_id) VALUES (?, ?)");
    let _ = ctx.jobs.enqueue_in_tx(&mut tx, "notify_room", json!({})).await;
}
#[cfg(test)]
mod tests {}
"#,
        )
        .unwrap();

        fs::write(
            tmp.join("slabs/admin/purge.rs"),
            r#"
pub fn slab() -> SlabDef {
    SlabDef::delete("/api/admin/purge", handle)
        .name("admin.purge")
}
async fn handle(ctx: AppCtx, jar: CookieJar) {
    let _s = ctx.auth.require_admin(&jar).await;
    let _ = sqlx::query("DELETE FROM messages WHERE id = ?");
}
"#,
        )
        .unwrap();

        fs::write(
            tmp.join("jobs/notify_room.rs"),
            r#"
pub fn job() -> JobDef {
    JobDef::new("notify_room", run)
}
async fn run(ctx: AppCtx) {
    let _ = sqlx::query("SELECT id FROM rooms WHERE id = ?");
}
"#,
        )
        .unwrap();

        let baseline = build_manifest(&tmp).unwrap();
        assert_eq!(baseline.slabs.len(), 2);
        assert_eq!(baseline.jobs.len(), 1);

        let send = baseline
            .slabs
            .iter()
            .find(|s| s.file == "slabs/rooms/send_message.rs")
            .unwrap();
        assert_eq!(send.method, "POST");
        assert_eq!(send.path, "/api/rooms/{room_id}/messages");
        assert_eq!(send.auth, "require_session");
        assert!(!send.skip_csrf);
        assert_eq!(send.tables_read, vec!["rooms"]);
        assert_eq!(send.tables_written, vec!["messages"]);
        assert_eq!(send.jobs_enqueued, vec!["notify_room"]);
        assert!(send.has_tests);

        // JSON snapshot round-trip
        let roundtripped = StaticManifest::from_json(&baseline.to_json()).unwrap();
        assert_eq!(roundtripped, baseline);

        // Table output renders expected headers and values
        let table = format_manifest_table(&baseline);
        assert!(table.contains("METHOD"));
        assert!(table.contains("TABLES (R/W)"));
        assert!(table.contains("R: rooms | W: messages"));
        assert!(table.contains("notify_room"));

        // Mutate app: add a slab, remove admin/purge, weaken auth on send_message + enable skip_csrf
        fs::remove_file(tmp.join("slabs/admin/purge.rs")).unwrap();
        fs::write(
            tmp.join("slabs/rooms/list_rooms.rs"),
            r#"
pub fn slab() -> SlabDef {
    SlabDef::get("/api/rooms", handle).name("rooms.list_rooms")
}
async fn handle(ctx: AppCtx) {
    let _ = sqlx::query("SELECT id FROM rooms");
}
#[cfg(test)]
mod tests {}
"#,
        )
        .unwrap();
        fs::write(
            tmp.join("slabs/rooms/send_message.rs"),
            r#"
pub fn slab() -> SlabDef {
    SlabDef::post("/api/rooms/{room_id}/messages", handle)
        .name("rooms.send_message")
        .skip_csrf()
}
async fn handle(ctx: AppCtx) {
    let _ = sqlx::query("INSERT INTO messages (id, room_id) VALUES (?, ?)");
}
#[cfg(test)]
mod tests {}
"#,
        )
        .unwrap();

        let current = build_manifest(&tmp).unwrap();
        let diff = diff_manifests(&baseline, &current);
        assert_eq!(diff.added_slabs.len(), 1);
        assert_eq!(diff.removed_slabs.len(), 1);
        assert_eq!(diff.changed_slabs.len(), 1);

        let rendered = format_manifest_diff(&diff);
        assert!(rendered.contains("+ ADDED"));
        assert!(rendered.contains("slabs/rooms/list_rooms.rs"));
        assert!(rendered.contains("- REMOVED"));
        assert!(rendered.contains("slabs/admin/purge.rs"));
        assert!(rendered.contains("~ CHANGED"));
        assert!(rendered.contains("[SECURITY] auth weakened: require_session -> public"));
        assert!(rendered.contains("[SECURITY] skip_csrf enabled: false -> true"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn manifest_reports_csrf_token_checks_and_flags_their_removal() {
        let tmp = temp_test_dir("manifest_csrf_token");
        fs::create_dir_all(tmp.join("slabs/settings")).unwrap();
        fs::create_dir_all(tmp.join("jobs")).unwrap();

        let with_check = r#"
pub fn slab() -> SlabDef {
    SlabDef::post("/settings/account/delete", handle).name("settings.delete_account")
}
async fn handle(ctx: AppCtx, jar: CookieJar, uri: Uri, SlabForm(input): SlabForm<Form>) {
    let session = ctx.auth.require_session(&jar).await?;
    html::verify_action_token(&ctx.auth, &session.id, &Method::POST, uri.path(), &input.csrf_token)?;
    let _ = sqlx::query("DELETE FROM users WHERE id = ?");
}
#[cfg(test)]
mod tests {}
"#;
        let legacy_check = r#"
pub fn slab() -> SlabDef {
    SlabDef::post("/settings/sessions/revoke", handle).name("settings.revoke_sessions")
}
async fn handle(ctx: AppCtx, jar: CookieJar, SlabForm(input): SlabForm<Form>) {
    let session = ctx.auth.require_session(&jar).await?;
    html::verify_csrf(&ctx.auth, &session.id, &input.csrf_token)?;
}
#[cfg(test)]
mod tests {}
"#;
        // A token check that only appears inside tests does not count.
        let test_only_check = r#"
pub fn slab() -> SlabDef {
    SlabDef::post("/settings/profile", handle).name("settings.update_profile")
}
async fn handle(ctx: AppCtx, jar: CookieJar) {
    let _session = ctx.auth.require_session(&jar).await?;
}
#[cfg(test)]
mod tests {
    fn helper() { let _ = html::verify_action_token(&auth, "ses", &Method::POST, "/", "t"); }
}
"#;
        fs::write(tmp.join("slabs/settings/delete_account.rs"), with_check).unwrap();
        fs::write(tmp.join("slabs/settings/revoke_sessions.rs"), legacy_check).unwrap();
        fs::write(
            tmp.join("slabs/settings/update_profile.rs"),
            test_only_check,
        )
        .unwrap();

        let baseline = build_manifest(&tmp).unwrap();
        let token_check = |manifest: &StaticManifest, file: &str| {
            manifest
                .slabs
                .iter()
                .find(|s| s.file == file)
                .unwrap()
                .csrf_token
        };
        assert!(token_check(&baseline, "slabs/settings/delete_account.rs"));
        assert!(token_check(&baseline, "slabs/settings/revoke_sessions.rs"));
        assert!(!token_check(&baseline, "slabs/settings/update_profile.rs"));
        assert_eq!(
            StaticManifest::from_json(&baseline.to_json()).unwrap(),
            baseline
        );
        assert!(format_manifest_table(&baseline).contains("require_session (csrf_token)"));

        // Dropping the check is a [SECURITY] downgrade; adding one is an ordinary change.
        fs::write(
            tmp.join("slabs/settings/delete_account.rs"),
            with_check.replace(
                "    html::verify_action_token(&ctx.auth, &session.id, &Method::POST, uri.path(), &input.csrf_token)?;\n",
                "",
            ),
        )
        .unwrap();
        fs::write(
            tmp.join("slabs/settings/update_profile.rs"),
            with_check.replace("/settings/account/delete", "/settings/profile"),
        )
        .unwrap();
        let current = build_manifest(&tmp).unwrap();
        let diff = diff_manifests(&baseline, &current);
        let rendered = format_manifest_diff(&diff);
        assert!(rendered.contains("[SECURITY] csrf_token check removed: true -> false"));
        assert!(rendered.contains("csrf_token: false -> true"));
        let warnings: usize = diff
            .changed_slabs
            .iter()
            .map(|c| c.security_warnings.len())
            .sum();
        assert_eq!(warnings, 1);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn manifest_diff_from_git_ref_works_for_subdirectory_apps() {
        let repo = temp_test_dir("manifest_subdir_git");
        let app_dir = repo.join("apps/demo");
        fs::create_dir_all(app_dir.join("slabs/account")).unwrap();
        fs::create_dir_all(app_dir.join("jobs")).unwrap();

        fs::write(
            app_dir.join("slabs/account/show_account.rs"),
            r#"
pub fn slab() -> SlabDef {
    SlabDef::get("/account", handle).name("account.show")
}
async fn handle(ctx: AppCtx, jar: CookieJar) {
    let _s = ctx.auth.require_session(&jar).await;
}
#[cfg(test)]
mod tests {}
"#,
        )
        .unwrap();
        fs::write(
            app_dir.join("slabs/account/update_profile.rs"),
            r#"
pub fn slab() -> SlabDef {
    SlabDef::post("/account/profile", handle).name("account.update_profile")
}
async fn handle(ctx: AppCtx, jar: CookieJar) {
    let _s = ctx.auth.require_session(&jar).await;
}
#[cfg(test)]
mod tests {}
"#,
        )
        .unwrap();
        fs::write(
            app_dir.join("jobs/cleanup.rs"),
            r#"
pub fn job() -> JobDef {
    JobDef::new("cleanup", run)
}
async fn run(_ctx: AppCtx) {}
"#,
        )
        .unwrap();

        let run_git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run_git(&["init", "-q"]);
        run_git(&["config", "user.email", "test@example.com"]);
        run_git(&["config", "user.name", "Test User"]);
        run_git(&["add", "."]);
        run_git(&["commit", "-q", "-m", "baseline"]);

        // Clean state: diff against HEAD must be empty (not reporting every route as + ADDED).
        let baseline = build_manifest_from_git_ref(&app_dir, "HEAD").unwrap();
        assert_eq!(baseline.slabs.len(), 2);
        assert_eq!(baseline.jobs.len(), 1);
        let initial_current = build_manifest(&app_dir).unwrap();
        assert!(diff_manifests(&baseline, &initial_current).is_empty());

        // Mutate one slab (weaken auth) and add another slab.
        fs::write(
            app_dir.join("slabs/account/update_profile.rs"),
            r#"
pub fn slab() -> SlabDef {
    SlabDef::post("/account/profile", handle)
        .name("account.update_profile")
        .public()
}
async fn handle(_ctx: AppCtx) {}
#[cfg(test)]
mod tests {}
"#,
        )
        .unwrap();
        fs::write(
            app_dir.join("slabs/account/delete_account.rs"),
            r#"
pub fn slab() -> SlabDef {
    SlabDef::post("/account/delete", handle).name("account.delete")
}
async fn handle(ctx: AppCtx, jar: CookieJar) {
    let _s = ctx.auth.require_session(&jar).await;
}
#[cfg(test)]
mod tests {}
"#,
        )
        .unwrap();

        let current = build_manifest(&app_dir).unwrap();
        let diff = diff_manifests(&baseline, &current);
        assert_eq!(diff.added_slabs.len(), 1);
        assert_eq!(diff.added_slabs[0].file, "slabs/account/delete_account.rs");
        assert_eq!(diff.removed_slabs.len(), 0);
        assert_eq!(diff.changed_slabs.len(), 1);
        assert_eq!(
            diff.changed_slabs[0].file,
            "slabs/account/update_profile.rs"
        );
        assert_eq!(diff.changed_slabs[0].security_warnings.len(), 1);
        assert!(format_manifest_diff(&diff)
            .contains("[SECURITY] auth weakened: require_session -> public"));
        assert_eq!(diff.added_jobs.len(), 0);

        let _ = fs::remove_dir_all(&repo);
    }

    #[tokio::test]
    async fn ephemeral_sandbox_migrates_seeds_checkpoints_and_cleans_up() {
        let app_dir = temp_test_dir("ephemeral_app");
        fs::create_dir_all(app_dir.join("migrations")).unwrap();
        fs::write(
            app_dir.join("migrations/0001_init.sql"),
            "CREATE TABLE items (id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL);\n",
        )
        .unwrap();
        fs::write(
            app_dir.join("seeds.sql"),
            "INSERT INTO items (id, name) VALUES ('itm_1', 'Seeded Widget');\n",
        )
        .unwrap();

        let sandbox_dir = temp_test_dir("ephemeral_sandbox");
        {
            let _guard = SandboxDirGuard(sandbox_dir.clone());
            let sandbox = prepare_ephemeral_sandbox(&app_dir, &sandbox_dir, true)
                .await
                .unwrap();
            assert!(sandbox.seeded);
            assert!(sandbox.db_path.is_file());
            assert!(sandbox.storage_dir.is_dir());

            // Verify the migrated schema & seeded row persisted cleanly after checkpoint_and_close
            let verify_db = Db::connect(&format!("sqlite://{}", sandbox.db_path.display()))
                .await
                .unwrap();
            let schema_dump = verify_db.dump_schema_sql().await.unwrap();
            assert!(schema_dump.contains("CREATE TABLE items"));
            // Re-running the non-idempotent INSERT must fail with UNIQUE/PRIMARY KEY conflict,
            // proving `seeds.sql` was applied and committed before checkpoint_and_close.
            assert!(verify_db
                .execute_sql_file(&app_dir.join("seeds.sql"))
                .await
                .is_err());
            verify_db.checkpoint_and_close().await;
        }
        // Guard drop deletes the ephemeral sandbox directory
        assert!(!sandbox_dir.exists());

        // With seed = false (`--no-seed`), seeds.sql is skipped even when present
        let sandbox_dir_no_seed = temp_test_dir("ephemeral_sandbox_no_seed");
        let sandbox_no_seed = prepare_ephemeral_sandbox(&app_dir, &sandbox_dir_no_seed, false)
            .await
            .unwrap();
        assert!(!sandbox_no_seed.seeded);
        let _ = fs::remove_dir_all(&sandbox_dir_no_seed);

        // Without seeds.sql, seeded == false
        fs::remove_file(app_dir.join("seeds.sql")).unwrap();
        let sandbox_dir_2 = temp_test_dir("ephemeral_sandbox_unseeded");
        let sandbox_2 = prepare_ephemeral_sandbox(&app_dir, &sandbox_dir_2, true)
            .await
            .unwrap();
        assert!(!sandbox_2.seeded);

        let key = ephemeral_secret_key();
        assert_eq!(key.len(), 64);
        assert_ne!(key, ephemeral_secret_key());

        let bind_addr = pick_ephemeral_bind_addr(None).unwrap();
        assert!(bind_addr.starts_with("127.0.0.1:"));

        let _ = fs::remove_dir_all(&sandbox_dir_2);
        let _ = fs::remove_dir_all(&app_dir);
    }

    #[test]
    fn scaffolds_timestamped_migrations_with_unique_utc_prefixes() {
        assert_eq!(format_utc_timestamp_secs(0), "19700101000000");
        assert_eq!(format_utc_timestamp_secs(1_709_251_199), "20240229235959");
        assert_eq!(format_utc_timestamp_secs(1_709_251_200), "20240301000000");

        let parsed = Cli::try_parse_from(["slabs", "new", "migration", "add-card-labels"]).unwrap();
        assert!(matches!(
            parsed.command,
            Commands::New {
                kind: NewKind::Migration { ref name }
            } if name == "add-card-labels"
        ));

        let tmp = temp_test_dir("timestamped_migrations");
        let first = scaffold_migration(&tmp, "Add Card Labels").unwrap();
        let second = scaffold_migration(&tmp, "add_card_labels").unwrap();
        let third = scaffold_migration(&tmp, "add-board-tags").unwrap();

        assert_ne!(first, second);
        assert_ne!(second, third);

        let name1 = first.file_name().unwrap().to_str().unwrap();
        let name2 = second.file_name().unwrap().to_str().unwrap();
        let name3 = third.file_name().unwrap().to_str().unwrap();

        for (fname, expected_suffix) in [
            (name1, "_add_card_labels.sql"),
            (name2, "_add_card_labels.sql"),
            (name3, "_add_board_tags.sql"),
        ] {
            assert!(
                fname.ends_with(expected_suffix),
                "unexpected migration filename: {fname}"
            );
            let prefix = &fname[..fname.len() - expected_suffix.len()];
            assert_eq!(prefix.len(), 14, "expected 14-digit UTC prefix: {fname}");
            assert!(
                prefix.bytes().all(|b| b.is_ascii_digit()),
                "prefix must be all digits: {fname}"
            );
        }

        // Rapid back-to-back calls must produce strictly increasing 14-digit timestamps
        assert!(name1[..14] < name2[..14]);
        assert!(name2[..14] < name3[..14]);

        // Deterministic +1s bump check against an existing prefix
        let migrations_dir = tmp.join("migrations");
        let existing_ts = format_utc_timestamp_secs(1_709_251_199);
        fs::write(migrations_dir.join(format!("{existing_ts}_seed.sql")), "").unwrap();
        let next_ts = next_unique_migration_timestamp(&migrations_dir, 1_709_251_199).unwrap();
        assert_eq!(next_ts, "20240301000000");

        assert!(scaffold_migration(&tmp, "../evil").is_err());
        assert!(scaffold_migration(&tmp, "   ").is_err());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn find_untested_selected_slabs_catches_untested_and_passes_tested_slabs() {
        let tmp = temp_test_dir("untested_slabs");
        fs::create_dir_all(tmp.join("slabs/cards")).unwrap();

        let no_cfg = tmp.join("slabs/cards/no_tests.rs");
        fs::write(
            &no_cfg,
            r#"
pub fn slab() -> SlabDef { SlabDef::get("/api/cards", handle) }
async fn handle() {}
"#,
        )
        .unwrap();

        let empty_cfg = tmp.join("slabs/cards/empty_mod.rs");
        fs::write(
            &empty_cfg,
            r#"
pub fn slab() -> SlabDef { SlabDef::get("/api/cards/empty", handle) }
async fn handle() {}
#[cfg(test)]
mod tests {
    // #[tokio::test]
    // async fn commented_out() {}
}
"#,
        )
        .unwrap();

        let tokio_tested = tmp.join("slabs/cards/tokio_tested.rs");
        fs::write(
            &tokio_tested,
            r#"
pub fn slab() -> SlabDef { SlabDef::get("/api/cards/ok", handle) }
async fn handle() {}
#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn works() {}
}
"#,
        )
        .unwrap();

        let sync_tested = tmp.join("slabs/cards/sync_tested.rs");
        fs::write(
            &sync_tested,
            r#"
pub fn slab() -> SlabDef { SlabDef::get("/api/cards/sync", handle) }
async fn handle() {}
#[cfg(test)]
mod tests {
    #[test]
    fn works_sync() {}
}
"#,
        )
        .unwrap();

        let make_selected = |action: &str, file: PathBuf| SelectedSlab {
            feature: "cards".to_string(),
            action: action.to_string(),
            file,
            crate_dir: tmp.clone(),
        };

        let untested = find_untested_selected_slabs(&[
            make_selected("no_tests", no_cfg.clone()),
            make_selected("empty_mod", empty_cfg.clone()),
            make_selected("tokio_tested", tokio_tested),
            make_selected("sync_tested", sync_tested),
        ])
        .unwrap();

        assert_eq!(untested, vec![no_cfg, empty_cfg]);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn formats_compact_and_verbose_security_reports_and_parses_verbose_flag() {
        let short_v = Cli::try_parse_from(["slabs", "check", "-v"]).unwrap();
        assert!(matches!(
            short_v.command,
            Commands::Check { verbose: true, .. }
        ));
        let long_v = Cli::try_parse_from(["slabs", "check", "--verbose"]).unwrap();
        assert!(matches!(
            long_v.command,
            Commands::Check { verbose: true, .. }
        ));

        let mut report = SecurityReport {
            files_scanned: 7,
            findings: vec![
                SecurityFinding {
                    severity: Severity::Error,
                    rule: "panic-hazard",
                    file: PathBuf::from("slabs/a/err1.rs"),
                    line: 10,
                    message: "avoid unwrap".to_string(),
                },
                SecurityFinding {
                    severity: Severity::Warning,
                    rule: "missing-test",
                    file: PathBuf::from("slabs/a/w1.rs"),
                    line: 1,
                    message: "missing test".to_string(),
                },
                SecurityFinding {
                    severity: Severity::Warning,
                    rule: "missing-test",
                    file: PathBuf::from("slabs/a/w2.rs"),
                    line: 1,
                    message: "missing test".to_string(),
                },
            ],
        };
        for idx in 1..=5 {
            report.findings.push(SecurityFinding {
                severity: Severity::Warning,
                rule: "possible-idor",
                file: PathBuf::from(format!("slabs/cards/c{idx}.rs")),
                line: idx * 10,
                message: "possible idor".to_string(),
            });
        }

        let compact = format_security_report(&report, false);
        // Errors are always printed in full
        assert!(compact.contains("  [ERR  ] (panic-hazard) slabs/a/err1.rs:10: avoid unwrap"));
        // <= 3 warnings per rule are printed individually
        assert!(compact.contains("  [WARN ] (missing-test) slabs/a/w1.rs:1: missing test"));
        assert!(compact.contains("  [WARN ] (missing-test) slabs/a/w2.rs:1: missing test"));
        // > 3 warnings per rule are grouped into ONE compact line
        assert!(compact.contains(
            "  [WARN ] (possible-idor) 5 finding(s) (e.g. slabs/cards/c1.rs:10, slabs/cards/c2.rs:20, slabs/cards/c3.rs:30; pass --verbose to list all)"
        ));
        assert!(!compact.contains("slabs/cards/c4.rs:40"));
        assert!(!compact.contains("slabs/cards/c5.rs:50"));

        let verbose = format_security_report(&report, true);
        assert!(verbose.contains("  [ERR  ] (panic-hazard) slabs/a/err1.rs:10: avoid unwrap"));
        assert!(verbose.contains("  [WARN ] (possible-idor) slabs/cards/c4.rs:40: possible idor"));
        assert!(verbose.contains("  [WARN ] (possible-idor) slabs/cards/c5.rs:50: possible idor"));
        assert!(!verbose.contains("pass --verbose to list all"));
    }

    #[tokio::test]
    async fn sql_placeholder_vs_bind_check_catches_mismatches_and_avoids_false_positives() {
        assert_eq!(
            count_sql_placeholders("SELECT * FROM items WHERE id = ? AND title = '?'"),
            Some(1)
        );
        assert_eq!(
            count_sql_placeholders(
                "SELECT 'it''s ?' AS label, \"col?\" FROM items WHERE id = ? -- ?\n/* ? */"
            ),
            Some(1)
        );
        assert_eq!(
            count_sql_placeholders(
                "SELECT * FROM items WHERE id = ?1 OR parent_id = ?1 OR title = ?2"
            ),
            Some(2)
        );
        assert_eq!(
            count_sql_placeholders("SELECT * FROM items WHERE id = ?1 AND title = ?"),
            None
        );
        assert_eq!(
            count_sql_placeholders("SELECT * FROM items WHERE id = :id"),
            None
        );
        assert_eq!(
            count_sql_placeholders("SELECT * FROM items WHERE id = @id"),
            None
        );
        assert_eq!(
            count_sql_placeholders("SELECT * FROM items WHERE id = $1"),
            None
        );

        let tmp = temp_test_dir("sql_bind_mismatch");
        fs::create_dir_all(tmp.join("migrations")).unwrap();
        fs::create_dir_all(tmp.join("slabs/items")).unwrap();

        fs::write(
            tmp.join("Cargo.toml"),
            "[package]\nname = \"bind_demo\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(
            tmp.join("migrations/0001_init.sql"),
            "CREATE TABLE items (id TEXT PRIMARY KEY NOT NULL, title TEXT NOT NULL, done INTEGER NOT NULL DEFAULT 0);\n",
        )
        .unwrap();

        let ok_file = tmp.join("slabs/items/ok.rs");
        fs::write(
            &ok_file,
            r#"
async fn handle(ctx: AppCtx, id: String, title: String, filter: bool) {
    let _ = sqlx::query("SELECT id FROM items WHERE id = ? AND title = '?'")
        .bind(&id)
        .fetch_optional(ctx.db.reader())
        .await;

    let _ = sqlx::query_as::<_, (String,)>("SELECT id FROM items WHERE id = ? AND title = ?")
        .bind(&id)
        .bind(&title)
        .fetch_one(ctx.db.reader())
        .await;

    // Variable-held query with conditional .bind() must be skipped (0 false positives)
    let mut q = sqlx::query("SELECT id FROM items WHERE id = ? AND title = ?").bind(&id);
    if filter {
        q = q.bind(&title);
    }
    let _ = q.fetch_all(ctx.db.reader()).await;

    // Explicit opt-out suppresses bind mismatch
    // slabs:allow-sql: custom bind wrapper
    let _ = sqlx::query("SELECT id FROM items WHERE id = ? AND title = ?")
        .bind(&id)
        .fetch_optional(ctx.db.reader())
        .await;
}
"#,
        )
        .unwrap();

        let ok_report = evaluate_sql_schema_check(&tmp, std::slice::from_ref(&ok_file))
            .await
            .unwrap();
        assert!(
            ok_report.findings.is_empty(),
            "valid / variable-held / opted-out queries must pass: {:?}",
            ok_report.findings
        );

        let bad_file = tmp.join("slabs/items/bad.rs");
        fs::write(
            &bad_file,
            r#"
async fn handle(ctx: AppCtx, id: String, title: String) {
    let _ = sqlx::query("SELECT id FROM items WHERE id = ? AND title = ?")
        .bind(&id)
        .fetch_optional(ctx.db.reader())
        .await;

    let _ = sqlx::query("DELETE FROM items WHERE id = ?")
        .bind(&id)
        .bind(&title)
        .execute(ctx.db.writer())
        .await;
}
"#,
        )
        .unwrap();

        let bad_report = evaluate_sql_schema_check(&tmp, std::slice::from_ref(&bad_file))
            .await
            .unwrap();
        assert_eq!(
            bad_report.findings.len(),
            2,
            "expected 2 bind-count mismatch errors: {:?}",
            bad_report.findings
        );
        assert!(
            bad_report.findings[0].error.contains(
                "SQL query has 2 placeholder(s) (`?`) but 1 chained `.bind(...)` call(s)"
            ),
            "unexpected error 0: {}",
            bad_report.findings[0].error
        );
        assert!(
            bad_report.findings[1].error.contains(
                "SQL query has 1 placeholder(s) (`?`) but 2 chained `.bind(...)` call(s)"
            ),
            "unexpected error 1: {}",
            bad_report.findings[1].error
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn assert_sql_safe_requires_a_justification_outside_tests() {
        let tmp = temp_test_dir("assert_sql_safe");
        fs::create_dir_all(tmp.join("slabs/reports")).unwrap();

        let slab = tmp.join("slabs/reports/export_report.rs");
        fs::write(
            &slab,
            r#"
async fn handle(ctx: AppCtx, sort: String) {
    let sql = format!("SELECT id FROM reports ORDER BY {sort}");
    let _ = sqlx::query(sqlx::AssertSqlSafe(sql)).fetch_all(ctx.db.reader()).await;
    let _ = sqlx::query(
        AssertSqlSafe(sql),
    );
    // slabs:allow-dynamic-sql: column comes from a fixed allowlist
    let _ = sqlx::query(AssertSqlSafe(allowed)).fetch_all(ctx.db.reader()).await;
    let _ = sqlx::query(AssertSqlSafe(allowed)); // slabs:allow-dynamic-sql: fixed allowlist
    // AssertSqlSafe(in_a_comment) is not code
    let _ = "AssertSqlSafe(in a string) is not code";
}
#[cfg(test)]
mod tests {
    #[test]
    fn builds_fixture() {
        let _ = sqlx::raw_sql(AssertSqlSafe(fixture));
    }
}
"#,
        )
        .unwrap();

        let mut report = SecurityReport::default();
        scan_rust_file(&slab, FileArea::Slabs, None, &mut report).unwrap();
        let lines: Vec<usize> = report
            .findings
            .iter()
            .filter(|f| f.rule == "assert-sql-safe")
            .inspect(|f| assert_eq!(f.severity, Severity::Error))
            .map(|f| f.line)
            .collect();
        assert_eq!(lines, vec![4, 6], "{:?}", report.findings);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn possible_idor_heuristic_flags_unscoped_and_ignores_scoped_admin_or_annotated() {
        let tmp = temp_test_dir("idor_heuristic");
        fs::create_dir_all(tmp.join("slabs/cards")).unwrap();

        let unscoped = tmp.join("slabs/cards/show_card.rs");
        fs::write(
            &unscoped,
            r#"
pub fn slab() -> SlabDef {
    SlabDef::get("/api/cards/{id}", handle)
}
async fn handle(ctx: AppCtx, jar: CookieJar, id: String) {
    let _session = ctx.auth.require_session(&jar).await;
    let _ = sqlx::query("SELECT * FROM cards WHERE id = ?")
        .bind(&id)
        .fetch_optional(ctx.db.reader())
        .await;
}
#[cfg(test)]
mod tests {
    #[test]
    fn ok() {}
}
"#,
        )
        .unwrap();

        let mut report = SecurityReport::default();
        scan_rust_file(&unscoped, FileArea::Slabs, None, &mut report).unwrap();
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.severity == Severity::Warning && f.rule == "possible-idor"),
            "expected possible-idor warning: {:?}",
            report.findings
        );

        // Scoped by account_id
        let scoped = tmp.join("slabs/cards/show_scoped.rs");
        fs::write(
            &scoped,
            r#"
pub fn slab() -> SlabDef {
    SlabDef::get("/api/cards/{id}", handle)
}
async fn handle(ctx: AppCtx, jar: CookieJar, id: String) {
    let session = ctx.auth.require_session(&jar).await;
    let _ = sqlx::query("SELECT * FROM cards WHERE id = ? AND account_id = ?")
        .bind(&id)
        .bind(&session.user_id)
        .fetch_optional(ctx.db.reader())
        .await;
}
#[cfg(test)]
mod tests {
    #[test]
    fn ok() {}
}
"#,
        )
        .unwrap();
        let mut scoped_report = SecurityReport::default();
        scan_rust_file(&scoped, FileArea::Slabs, None, &mut scoped_report).unwrap();
        assert!(
            !scoped_report
                .findings
                .iter()
                .any(|f| f.rule == "possible-idor"),
            "scoped query must not trigger possible-idor: {:?}",
            scoped_report.findings
        );

        // Admin route
        let admin = tmp.join("slabs/cards/admin_show.rs");
        fs::write(
            &admin,
            r#"
pub fn slab() -> SlabDef {
    SlabDef::get("/api/cards/{id}", handle)
}
async fn handle(ctx: AppCtx, jar: CookieJar, id: String) {
    let _admin = ctx.auth.require_admin(&jar).await;
    let _ = sqlx::query("SELECT * FROM cards WHERE id = ?")
        .bind(&id)
        .fetch_optional(ctx.db.reader())
        .await;
}
#[cfg(test)]
mod tests {
    #[test]
    fn ok() {}
}
"#,
        )
        .unwrap();
        let mut admin_report = SecurityReport::default();
        scan_rust_file(&admin, FileArea::Slabs, None, &mut admin_report).unwrap();
        assert!(
            !admin_report
                .findings
                .iter()
                .any(|f| f.rule == "possible-idor"),
            "require_admin route must not trigger possible-idor: {:?}",
            admin_report.findings
        );

        // Suppressed with // slabs:allow-unscoped:
        let annotated = tmp.join("slabs/cards/public_show.rs");
        fs::write(
            &annotated,
            r#"
pub fn slab() -> SlabDef {
    SlabDef::get("/api/cards/{id}", handle)
}
async fn handle(ctx: AppCtx, jar: CookieJar, id: String) {
    let _session = ctx.auth.require_session(&jar).await;
    // slabs:allow-unscoped: public card lookup
    let _ = sqlx::query("SELECT * FROM cards WHERE id = ?")
        .bind(&id)
        .fetch_optional(ctx.db.reader())
        .await;
}
#[cfg(test)]
mod tests {
    #[test]
    fn ok() {}
}
"#,
        )
        .unwrap();
        let mut annotated_report = SecurityReport::default();
        scan_rust_file(&annotated, FileArea::Slabs, None, &mut annotated_report).unwrap();
        assert!(
            !annotated_report
                .findings
                .iter()
                .any(|f| f.rule == "possible-idor"),
            "annotated slab must not trigger possible-idor: {:?}",
            annotated_report.findings
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn dump_schema_from_migrations_is_deterministic_without_live_db() {
        let tmp = temp_test_dir("dump_schema_deterministic");
        fs::create_dir_all(tmp.join("migrations")).unwrap();
        fs::write(
            tmp.join("migrations/0001_init.sql"),
            "CREATE TABLE projects (\n    id TEXT PRIMARY KEY NOT NULL,\n    name TEXT NOT NULL\n);\n",
        )
        .unwrap();
        fs::write(
            tmp.join("migrations/0002_add_idx.sql"),
            "CREATE INDEX idx_projects_name ON projects(name);\n",
        )
        .unwrap();

        let first = dump_schema_from_migrations(&tmp).await.unwrap();
        let second = dump_schema_from_migrations(&tmp).await.unwrap();

        assert_eq!(
            first, second,
            "schema dump from migrations must be deterministic"
        );
        assert!(first.contains("CREATE TABLE projects"));
        assert!(first.contains("CREATE INDEX idx_projects_name ON projects(name);"));
        assert!(!first.contains("CREATE TABLE slabs_jobs"));
        assert!(!first.contains("_sqlx_migrations"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn sql_schema_check_detects_drifted_schema_sql_and_passes_when_synced() {
        let tmp = temp_test_dir("sql_schema_drift");
        fs::create_dir_all(tmp.join("migrations")).unwrap();
        fs::create_dir_all(tmp.join("slabs/items")).unwrap();

        fs::write(
            tmp.join("Cargo.toml"),
            "[package]\nname = \"schema_drift_demo\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(
            tmp.join("migrations/0001_init.sql"),
            "CREATE TABLE items (id TEXT PRIMARY KEY NOT NULL, title TEXT NOT NULL);\n",
        )
        .unwrap();
        fs::write(
            tmp.join("schema.sql"),
            "-- stale snapshot\nCREATE TABLE items (id TEXT PRIMARY KEY NOT NULL);\n",
        )
        .unwrap();

        let slab_file = tmp.join("slabs/items/list.rs");
        fs::write(
            &slab_file,
            r#"
async fn handle(ctx: AppCtx) {
    let _ = sqlx::query("SELECT id, title FROM items WHERE id = ?");
}
"#,
        )
        .unwrap();

        let drifted_report = evaluate_sql_schema_check(&tmp, std::slice::from_ref(&slab_file))
            .await
            .unwrap();
        assert!(
            drifted_report.findings.is_empty(),
            "valid SQL should have no findings: {:?}",
            drifted_report.findings
        );
        assert_eq!(drifted_report.schema_drift, vec![tmp.join("schema.sql")]);
        assert!(
            run_sql_schema_check(&tmp, std::slice::from_ref(&slab_file))
                .await
                .is_err(),
            "stale schema.sql must fail run_sql_schema_check"
        );

        // Sync schema.sql deterministically from migrations/ (CRLF line endings should also match)
        let synced = dump_schema_from_migrations(&tmp).await.unwrap();
        fs::write(tmp.join("schema.sql"), synced.replace('\n', "\r\n")).unwrap();

        let synced_report = evaluate_sql_schema_check(&tmp, std::slice::from_ref(&slab_file))
            .await
            .unwrap();
        assert!(
            synced_report.findings.is_empty(),
            "valid SQL should have no findings: {:?}",
            synced_report.findings
        );
        assert!(
            synced_report.schema_drift.is_empty(),
            "synced schema.sql must have no drift: {:?}",
            synced_report.schema_drift
        );
        assert!(
            run_sql_schema_check(&tmp, std::slice::from_ref(&slab_file))
                .await
                .is_ok(),
            "synced schema.sql must pass run_sql_schema_check"
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn db_migrate_and_dump_schema_cli_flags_parse() {
        let migrate_default = Cli::try_parse_from([
            "slabs",
            "db",
            "migrate",
            "--database-url",
            "sqlite://dev.db",
        ])
        .unwrap();
        assert!(matches!(
            migrate_default.command,
            Commands::Db {
                action: DbAction::Migrate {
                    ref database_url,
                    no_dump: false,
                }
            } if database_url == "sqlite://dev.db"
        ));

        let migrate_no_dump = Cli::try_parse_from([
            "slabs",
            "db",
            "migrate",
            "--database-url",
            "sqlite://dev.db",
            "--no-dump",
        ])
        .unwrap();
        assert!(matches!(
            migrate_no_dump.command,
            Commands::Db {
                action: DbAction::Migrate {
                    ref database_url,
                    no_dump: true,
                }
            } if database_url == "sqlite://dev.db"
        ));

        let dump_default = Cli::try_parse_from(["slabs", "db", "dump-schema"]).unwrap();
        assert!(matches!(
            dump_default.command,
            Commands::Db {
                action: DbAction::DumpSchema { database_url: None }
            }
        ));

        let dump_explicit = Cli::try_parse_from([
            "slabs",
            "db",
            "dump-schema",
            "--database-url",
            "sqlite://live.db",
        ])
        .unwrap();
        assert!(matches!(
            dump_explicit.command,
            Commands::Db {
                action: DbAction::DumpSchema {
                    database_url: Some(ref url),
                }
            } if url == "sqlite://live.db"
        ));
    }

    #[test]
    fn docs_cli_flags_and_bundled_docs_resolution_work() {
        let path_cmd = Cli::try_parse_from(["slabs", "docs", "path"]).unwrap();
        assert!(matches!(
            path_cmd.command,
            Commands::Docs {
                action: DocsAction::Path
            }
        ));

        let list_cmd = Cli::try_parse_from(["slabs", "docs", "list"]).unwrap();
        assert!(matches!(
            list_cmd.command,
            Commands::Docs {
                action: DocsAction::List
            }
        ));

        let read_cmd = Cli::try_parse_from(["slabs", "docs", "read", "authentication"]).unwrap();
        assert!(matches!(
            read_cmd.command,
            Commands::Docs {
                action: DocsAction::Read {
                    topic: Some(ref t)
                }
            } if t == "authentication"
        ));

        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace root");
        let docs_dir = resolve_bundled_docs_dir(repo_root).expect("bundled docs dir");
        assert!(docs_dir.join("INDEX.md").is_file());

        let topics = list_bundled_doc_topics(&docs_dir).expect("list topics");
        assert!(topics.len() >= 18);

        assert_eq!(
            find_bundled_doc_file(&docs_dir, None).unwrap(),
            docs_dir.join("INDEX.md")
        );
        assert_eq!(
            find_bundled_doc_file(&docs_dir, Some("authentication")).unwrap(),
            docs_dir.join("security/authentication.md")
        );
        assert_eq!(
            find_bundled_doc_file(&docs_dir, Some("database/sqlite-wal")).unwrap(),
            docs_dir.join("database/sqlite-wal.md")
        );
        assert!(find_bundled_doc_file(&docs_dir, Some("../Cargo.toml")).is_err());
    }

    #[test]
    fn missing_auth_guard_rule_enforces_guard_or_explicit_public() {
        let tmp = temp_test_dir("missing_auth_guard");
        fs::create_dir_all(tmp.join("slabs/items")).unwrap();

        // Missing both guard and .public() -> hard error
        let missing = tmp.join("slabs/items/missing.rs");
        fs::write(
            &missing,
            r#"
pub fn slab() -> SlabDef {
    SlabDef::get("/api/items", handle).name("items.missing")
}
async fn handle(ctx: AppCtx) {}
#[cfg(test)]
mod tests {
    #[test]
    fn ok() {}
}
"#,
        )
        .unwrap();
        let mut missing_report = SecurityReport::default();
        scan_rust_file(&missing, FileArea::Slabs, None, &mut missing_report).unwrap();
        assert!(
            missing_report
                .findings
                .iter()
                .any(|f| f.severity == Severity::Error && f.rule == "missing-auth-guard"),
            "expected missing-auth-guard error: {:?}",
            missing_report.findings
        );

        // Explicit .public() -> passes
        let explicit_public = tmp.join("slabs/items/public_list.rs");
        fs::write(
            &explicit_public,
            r#"
pub fn slab() -> SlabDef {
    SlabDef::get("/items", handle)
        .name("items.public_list")
        .public()
}
async fn handle(ctx: AppCtx) {}
#[cfg(test)]
mod tests {
    #[test]
    fn ok() {}
}
"#,
        )
        .unwrap();
        let mut public_report = SecurityReport::default();
        scan_rust_file(&explicit_public, FileArea::Slabs, None, &mut public_report).unwrap();
        assert!(
            !public_report
                .findings
                .iter()
                .any(|f| f.rule == "missing-auth-guard"),
            ".public() slab must pass: {:?}",
            public_report.findings
        );

        // Explicit auth guard -> passes
        let guarded = tmp.join("slabs/items/guarded.rs");
        fs::write(
            &guarded,
            r#"
pub fn slab() -> SlabDef {
    SlabDef::get("/api/items/mine", handle).name("items.guarded")
}
async fn handle(ctx: AppCtx, jar: CookieJar) {
    let _session = ctx.auth.require_session(&jar).await;
}
#[cfg(test)]
mod tests {
    #[test]
    fn ok() {}
}
"#,
        )
        .unwrap();
        let mut guarded_report = SecurityReport::default();
        scan_rust_file(&guarded, FileArea::Slabs, None, &mut guarded_report).unwrap();
        assert!(
            !guarded_report
                .findings
                .iter()
                .any(|f| f.rule == "missing-auth-guard"),
            "guarded slab must pass: {:?}",
            guarded_report.findings
        );

        // Escape-hatch comment -> passes
        let annotated = tmp.join("slabs/items/annotated.rs");
        fs::write(
            &annotated,
            r#"
// slabs:allow-public: legacy webhook callback
pub fn slab() -> SlabDef {
    SlabDef::post("/hooks/legacy", handle).name("items.annotated")
}
async fn handle(ctx: AppCtx) {}
#[cfg(test)]
mod tests {
    #[test]
    fn ok() {}
}
"#,
        )
        .unwrap();
        let mut annotated_report = SecurityReport::default();
        scan_rust_file(&annotated, FileArea::Slabs, None, &mut annotated_report).unwrap();
        assert!(
            !annotated_report
                .findings
                .iter()
                .any(|f| f.rule == "missing-auth-guard"),
            "annotated slab must pass: {:?}",
            annotated_report.findings
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn run_manifest_fail_on_auth_downgrade_exits_err_when_auth_weakens() {
        let tmp = temp_test_dir("manifest_fail_downgrade");
        fs::create_dir_all(tmp.join("slabs/items")).unwrap();

        let slab_path = tmp.join("slabs/items/delete_item.rs");
        fs::write(
            &slab_path,
            r#"
pub fn slab() -> SlabDef {
    SlabDef::delete("/api/items/{id}", handle).name("items.delete")
}
async fn handle(ctx: AppCtx, jar: CookieJar) {
    let _admin = ctx.auth.require_admin(&jar).await;
}
"#,
        )
        .unwrap();

        let snapshot_path = tmp.join("baseline.json");
        run_manifest(&tmp, false, Some(&snapshot_path), None, false).unwrap();

        // Identical manifest passes with --fail-on-auth-downgrade
        run_manifest(
            &tmp,
            false,
            None,
            Some(snapshot_path.to_str().unwrap()),
            true,
        )
        .unwrap();

        // Weakening require_admin -> public fails with --fail-on-auth-downgrade
        fs::write(
            &slab_path,
            r#"
pub fn slab() -> SlabDef {
    SlabDef::delete("/api/items/{id}", handle)
        .name("items.delete")
        .public()
}
async fn handle(ctx: AppCtx) {}
"#,
        )
        .unwrap();

        let err = run_manifest(
            &tmp,
            false,
            None,
            Some(snapshot_path.to_str().unwrap()),
            true,
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("[SECURITY]"),
            "unexpected error: {err}"
        );

        // Passing --fail-on-auth-downgrade without --diff fails cleanly
        assert!(run_manifest(&tmp, false, None, None, true).is_err());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn scaffold_app_generates_clippy_guardrails_and_strict_lints() {
        let tmp = temp_test_dir("scaffold_clippy_guardrails");
        scaffold_app("guardrail_demo", &tmp).unwrap();

        let cargo_toml = fs::read_to_string(tmp.join("Cargo.toml")).unwrap();
        for expected in [
            "unsafe_code = \"forbid\"",
            "unwrap_used = \"deny\"",
            "expect_used = \"deny\"",
            "panic = \"deny\"",
            "indexing_slicing = \"deny\"",
            "print_stdout = \"deny\"",
            "allow_attributes_without_reason = \"deny\"",
            "let_underscore_must_use = \"deny\"",
            "unused_result_ok = \"deny\"",
            "disallowed_methods = \"deny\"",
            "disallowed_types = \"deny\"",
            "[profile.release]",
            "lto = \"thin\"",
            "codegen-units = 1",
            "strip = \"symbols\"",
        ] {
            assert!(
                cargo_toml.contains(expected),
                "Cargo.toml missing guardrail `{expected}`"
            );
        }

        let clippy_toml = fs::read_to_string(tmp.join("clippy.toml")).unwrap();
        for expected in [
            "allow-unwrap-in-tests = true",
            "allow-expect-in-tests = true",
            "allow-indexing-slicing-in-tests = true",
            "std::thread::sleep",
            "std::fs::read_to_string",
            "tokio::task::spawn",
            "sqlx::Pool::connect",
            "sqlx::Pool::begin",
            "slabs_db::Db::pool",
            "core::result::Result::unwrap_or_default",
            "sqlx::sqlite::SqlitePoolOptions",
            "Run: slabs docs read sqlite-wal",
            "Run: slabs docs read transactions-and-jobs",
            "Run: slabs docs read principles",
        ] {
            assert!(
                clippy_toml.contains(expected),
                "clippy.toml missing `{expected}`"
            );
        }

        let report = scan_security(&tmp, false).unwrap();
        assert_eq!(
            report.error_count(),
            0,
            "fresh scaffold had security errors: {:?}",
            report.findings
        );
        assert_eq!(
            report.warning_count(),
            0,
            "fresh scaffold had security warnings: {:?}",
            report.findings
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn dune_guardrails_reject_cross_slab_imports_but_allow_underscore_helpers() {
        let tmp = temp_test_dir("dune_cross_slab_imports");
        fs::create_dir_all(tmp.join("slabs/cards")).unwrap();

        // Allowed: top-level `_layout` and feature-local `_helpers`
        let clean = tmp.join("slabs/cards/create_card.rs");
        fs::write(
            &clean,
            r#"
use crate::discovered_slabs::_layout;
use super::_helpers;
use super::super::_layout as root_layout;

pub fn slab() -> SlabDef {
    SlabDef::post("/api/cards", handle).name("cards.create_card").public()
}
async fn handle() {}
#[cfg(test)]
mod tests {
    #[test]
    fn ok() {}
}
"#,
        )
        .unwrap();
        let mut clean_report = SecurityReport::default();
        scan_rust_file(&clean, FileArea::Slabs, None, &mut clean_report).unwrap();
        assert!(
            !clean_report
                .findings
                .iter()
                .any(|f| f.rule == "cross-slab-import"),
            "underscore helpers should be allowed: {:?}",
            clean_report.findings
        );

        // Forbidden: cross-feature import, sibling action import, and braced sibling import
        let bad = tmp.join("slabs/cards/bad_import.rs");
        fs::write(
            &bad,
            r#"
use crate::discovered_slabs::boards::list_boards;
use super::create_card;
use super::{_helpers, list_cards};

pub fn slab() -> SlabDef {
    SlabDef::get("/api/cards/bad", handle).name("cards.bad").public()
}
async fn handle() {}
#[cfg(test)]
mod tests {
    #[test]
    fn ok() {}
}
"#,
        )
        .unwrap();
        let mut bad_report = SecurityReport::default();
        scan_rust_file(&bad, FileArea::Slabs, None, &mut bad_report).unwrap();
        let cross_hits: Vec<_> = bad_report
            .findings
            .iter()
            .filter(|f| f.rule == "cross-slab-import" && f.severity == Severity::Error)
            .collect();
        assert_eq!(
            cross_hits.len(),
            3,
            "expected 3 cross-slab-import errors: {:?}",
            bad_report.findings
        );
        let rendered = format_security_report(&bad_report, true);
        assert!(rendered.contains("Run: slabs docs read directory-structure"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn dune_guardrails_reject_forbidden_mvc_directories_and_routes_file() {
        let tmp = temp_test_dir("dune_forbidden_mvc");
        scaffold_app("mvc_check", &tmp).unwrap();
        fs::create_dir_all(tmp.join("src/services")).unwrap();
        fs::create_dir_all(tmp.join("models")).unwrap();
        fs::write(tmp.join("src/routes.rs"), "// central routes\n").unwrap();

        let report = scan_security(&tmp, false).unwrap();
        let mvc_hits: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.rule == "forbidden-mvc-layout" && f.severity == Severity::Error)
            .collect();
        assert_eq!(
            mvc_hits.len(),
            3,
            "expected 3 forbidden-mvc-layout errors: {:?}",
            report.findings
        );
        let rendered = format_security_report(&report, true);
        assert!(rendered.contains("Run: slabs docs read directory-structure"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn dune_guardrails_reject_bare_allow_and_multi_route_slabs() {
        let tmp = temp_test_dir("dune_allow_and_multi_route");
        fs::create_dir_all(tmp.join("slabs/items")).unwrap();

        let bad = tmp.join("slabs/items/multi.rs");
        fs::write(
            &bad,
            r#"
#[allow(dead_code)]
fn helper() {}

pub fn slab() -> SlabDef {
    let _other = SlabDef::get("/a", handle).public();
    SlabDef::post("/b", handle).public()
}
async fn handle() {}
#[cfg(test)]
mod tests {
    #[allow(dead_code)]
    fn test_helper() {}
}
"#,
        )
        .unwrap();

        let mut report = SecurityReport::default();
        scan_rust_file(&bad, FileArea::Slabs, None, &mut report).unwrap();
        assert_eq!(
            report
                .findings
                .iter()
                .filter(|f| f.rule == "bare-allow-in-slab")
                .count(),
            1,
            "expected exactly 1 non-test bare-allow-in-slab error: {:?}",
            report.findings
        );
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.rule == "multi-route-slab" && f.severity == Severity::Error),
            "expected multi-route-slab error: {:?}",
            report.findings
        );
        let rendered = format_security_report(&report, true);
        assert!(rendered.contains("Run: slabs docs read principles"));
        assert!(rendered.contains("Run: slabs docs read routing-and-slabs"));

        // `#[expect(..., reason = "...")]` is permitted
        let expected_ok = tmp.join("slabs/items/single.rs");
        fs::write(
            &expected_ok,
            r#"
#[expect(dead_code, reason = "explicitly documented expectation")]
fn helper() {}

pub fn slab() -> SlabDef {
    SlabDef::get("/a", handle).public()
}
async fn handle() {}
#[cfg(test)]
mod tests {
    #[test]
    fn ok() {}
}
"#,
        )
        .unwrap();
        let mut ok_report = SecurityReport::default();
        scan_rust_file(&expected_ok, FileArea::Slabs, None, &mut ok_report).unwrap();
        assert_eq!(ok_report.error_count(), 0, "{:?}", ok_report.findings);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn dune_guardrails_enforce_sqlite_wal_pools_and_transactions() {
        let tmp = temp_test_dir("dune_sqlite_wal_tx");
        fs::create_dir_all(tmp.join("slabs/cards")).unwrap();

        // 1. Write on reader pool + read on writer pool
        let wrong_pools = tmp.join("slabs/cards/wrong_pools.rs");
        fs::write(
            &wrong_pools,
            r#"
pub fn slab() -> SlabDef {
    SlabDef::post("/api/cards/wrong", handle).public()
}
async fn handle(ctx: AppCtx) {
    let _ = sqlx::query("INSERT INTO cards (id) VALUES (?)")
        .bind("crd_1")
        .execute(ctx.db.reader())
        .await;
    let _ = sqlx::query("SELECT id FROM cards")
        .fetch_all(ctx.db.writer())
        .await;
}
#[cfg(test)]
mod tests { #[test] fn ok() {} }
"#,
        )
        .unwrap();
        let mut r1 = SecurityReport::default();
        scan_rust_file(&wrong_pools, FileArea::Slabs, None, &mut r1).unwrap();
        assert!(
            r1.findings
                .iter()
                .any(|f| f.rule == "write-on-reader-pool" && f.severity == Severity::Error),
            "expected write-on-reader-pool error: {:?}",
            r1.findings
        );
        assert!(
            r1.findings
                .iter()
                .any(|f| f.rule == "select-on-writer-pool" && f.severity == Severity::Warning),
            "expected select-on-writer-pool warning: {:?}",
            r1.findings
        );

        // 2. Multi-write without ctx.db.begin()
        let multi_write = tmp.join("slabs/cards/multi_write.rs");
        fs::write(
            &multi_write,
            r#"
pub fn slab() -> SlabDef {
    SlabDef::post("/api/cards/multi", handle).public()
}
async fn handle(ctx: AppCtx) {
    let _ = sqlx::query("INSERT INTO cards (id) VALUES (?)")
        .bind("crd_1")
        .execute(ctx.db.writer())
        .await;
    let _ = sqlx::query("UPDATE boards SET card_count = card_count + 1 WHERE id = ?")
        .bind("brd_1")
        .execute(ctx.db.writer())
        .await;
}
#[cfg(test)]
mod tests { #[test] fn ok() {} }
"#,
        )
        .unwrap();
        let mut r2 = SecurityReport::default();
        scan_rust_file(&multi_write, FileArea::Slabs, None, &mut r2).unwrap();
        assert!(
            r2.findings
                .iter()
                .any(|f| f.rule == "untransacted-multi-write" && f.severity == Severity::Error),
            "expected untransacted-multi-write error: {:?}",
            r2.findings
        );

        // 3. Write + non-transactional ctx.jobs.enqueue() without ctx.db.begin()
        let write_plus_job = tmp.join("slabs/cards/write_plus_job.rs");
        fs::write(
            &write_plus_job,
            r#"
pub fn slab() -> SlabDef {
    SlabDef::post("/api/cards/job", handle).public()
}
async fn handle(ctx: AppCtx) {
    let _ = sqlx::query("INSERT INTO cards (id) VALUES (?)")
        .bind("crd_1")
        .execute(ctx.db.writer())
        .await;
    let _ = ctx.jobs.enqueue("notify", serde_json::json!({})).await;
}
#[cfg(test)]
mod tests { #[test] fn ok() {} }
"#,
        )
        .unwrap();
        let mut r3 = SecurityReport::default();
        scan_rust_file(&write_plus_job, FileArea::Slabs, None, &mut r3).unwrap();
        assert!(
            r3.findings
                .iter()
                .any(|f| f.rule == "untransacted-multi-write" && f.severity == Severity::Error),
            "expected untransacted-multi-write error for write + enqueue: {:?}",
            r3.findings
        );

        // 4. Proper BEGIN IMMEDIATE transaction with enqueue_in_tx passes cleanly
        let clean_tx = tmp.join("slabs/cards/clean_tx.rs");
        fs::write(
            &clean_tx,
            r#"
pub fn slab() -> SlabDef {
    SlabDef::post("/api/cards/clean", handle).public()
}
async fn handle(ctx: AppCtx) {
    let mut tx = ctx.db.begin().await.unwrap_or_else(|_| unreachable!());
    let _ = sqlx::query("INSERT INTO cards (id) VALUES (?)")
        .bind("crd_1")
        .execute(&mut *tx)
        .await;
    let _ = ctx.jobs.enqueue_in_tx(&mut tx, "notify", serde_json::json!({})).await;
    let _ = tx.commit().await;
}
#[cfg(test)]
mod tests { #[test] fn ok() {} }
"#,
        )
        .unwrap();
        let mut r4 = SecurityReport::default();
        scan_rust_file(&clean_tx, FileArea::Slabs, None, &mut r4).unwrap();
        assert_eq!(r4.error_count(), 0, "{:?}", r4.findings);
        assert_eq!(r4.warning_count(), 0, "{:?}", r4.findings);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn all_rule_guidance_doc_topics_resolve_in_bundled_docs() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let docs_dir = workspace_root.join("crates/slabs/docs");

        let rules = [
            "sql-injection",
            "raw-html",
            "assert-sql-safe",
            "unsafe-code",
            "hardcoded-secret",
            "panic-hazard",
            "missing-test",
            "master-key-reuse",
            "ws-missing-origin-check",
            "unsafe-blob-response",
            "template-attr-injection",
            "service-worker-origin",
            "password-timing-enum",
            "session-fixation",
            "possible-idor",
            "missing-auth-guard",
            "forbidden-mvc-layout",
            "cross-slab-import",
            "multi-route-slab",
            "bare-allow-in-slab",
            "write-on-reader-pool",
            "select-on-writer-pool",
            "untransacted-multi-write",
            "junk-drawer-module",
            "oversized-slab",
            "test-sleep",
            "duplicate-route",
            "broken-htmx-target",
        ];

        for rule in rules {
            let (fix, topic) = rule_guidance(rule);
            assert!(!fix.is_empty(), "empty fix for rule `{rule}`");
            let resolved = find_bundled_doc_file(&docs_dir, Some(topic));
            assert!(
                resolved.is_ok(),
                "rule `{rule}` references unknown bundled doc topic `{topic}`: {resolved:?}"
            );
        }
    }

    #[test]
    fn guardrails_flag_junk_drawer_oversized_slab_and_test_sleep() {
        let tmp = temp_test_dir("guardrails_junk_oversized_sleep");
        scaffold_app("lint_extra", &tmp).unwrap();

        // 1. Junk-drawer modules under src/ and slabs/ are rejected; _helpers.rs is allowed
        fs::write(tmp.join("src/utils.rs"), "pub fn x() {}\n").unwrap();
        fs::create_dir_all(tmp.join("slabs/common")).unwrap();
        fs::create_dir_all(tmp.join("slabs/items")).unwrap();
        fs::write(tmp.join("slabs/items/misc.rs"), "pub fn y() {}\n").unwrap();
        fs::write(tmp.join("slabs/items/_helpers.rs"), "pub fn ok() {}\n").unwrap();

        let report = scan_security(&tmp, false).unwrap();
        let junk_hits: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.rule == "junk-drawer-module" && f.severity == Severity::Error)
            .collect();
        assert_eq!(
            junk_hits.len(),
            3,
            "expected 3 junk-drawer-module errors: {:?}",
            report.findings
        );

        // 2. Oversized slab (>600 non-test lines) triggers warning, while huge #[cfg(test)] block does not
        let mut big_runtime = String::from(
            "pub fn slab() -> SlabDef { SlabDef::get(\"/big\", handle).public() }\nasync fn handle() {}\n",
        );
        for i in 0..605 {
            let _ = writeln!(big_runtime, "fn helper_{i}() -> usize {{ {i} }}");
        }
        big_runtime.push_str("#[cfg(test)]\nmod tests { #[test] fn ok() {} }\n");
        let big_slab = tmp.join("slabs/items/big_runtime.rs");
        fs::write(&big_slab, big_runtime).unwrap();

        let mut big_report = SecurityReport::default();
        scan_rust_file(&big_slab, FileArea::Slabs, None, &mut big_report).unwrap();
        assert!(
            big_report
                .findings
                .iter()
                .any(|f| f.rule == "oversized-slab" && f.severity == Severity::Warning),
            "expected oversized-slab warning: {:?}",
            big_report.findings
        );

        let mut big_tests = String::from(
            "pub fn slab() -> SlabDef { SlabDef::get(\"/small\", handle).public() }\nasync fn handle() {}\n#[cfg(test)]\nmod tests {\n",
        );
        for i in 0..650 {
            let _ = writeln!(
                big_tests,
                "    #[test] fn t_{i}() {{ assert_eq!({i}, {i}); }}"
            );
        }
        big_tests.push_str("}\n");
        let big_test_slab = tmp.join("slabs/items/big_tests.rs");
        fs::write(&big_test_slab, big_tests).unwrap();
        let mut big_test_report = SecurityReport::default();
        scan_rust_file(&big_test_slab, FileArea::Slabs, None, &mut big_test_report).unwrap();
        assert!(
            !big_test_report
                .findings
                .iter()
                .any(|f| f.rule == "oversized-slab"),
            "large #[cfg(test)] module must not trigger oversized-slab: {:?}",
            big_test_report.findings
        );

        // 3. Fixed test sleeps trigger test-sleep warning unless annotated
        let sleep_slab = tmp.join("slabs/items/sleepy.rs");
        fs::write(
            &sleep_slab,
            r#"
pub fn slab() -> SlabDef { SlabDef::get("/sleepy", handle).public() }
async fn handle() {}
#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn bad_sleep() {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    #[tokio::test]
    async fn allowed_sleep() {
        // slabs:allow-test-sleep: explicitly verifying wall-clock backoff
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}
"#,
        )
        .unwrap();
        let mut sleep_report = SecurityReport::default();
        scan_rust_file(&sleep_slab, FileArea::Slabs, None, &mut sleep_report).unwrap();
        let sleep_hits: Vec<_> = sleep_report
            .findings
            .iter()
            .filter(|f| f.rule == "test-sleep" && f.severity == Severity::Warning)
            .collect();
        assert_eq!(
            sleep_hits.len(),
            1,
            "expected exactly 1 unannotated test-sleep warning: {:?}",
            sleep_report.findings
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn route_contracts_catch_duplicate_routes_and_broken_htmx_targets() {
        let tmp = temp_test_dir("route_contracts");
        scaffold_app("contracts_demo", &tmp).unwrap();
        fs::create_dir_all(tmp.join("slabs/cards")).unwrap();

        fs::write(
            tmp.join("slabs/cards/show_card.rs"),
            r##"
pub fn slab() -> SlabDef { SlabDef::get("/cards/{id}", handle).public() }
async fn handle() {
    let _html = r#"<div hx-post="/cards/42/archive" hx-delete="/cards/missing/nope"></div>"#;
}
#[cfg(test)]
mod tests { #[test] fn ok() {} }
"##,
        )
        .unwrap();

        // Collides with /cards/{id} even with a different param name
        fs::write(
            tmp.join("slabs/cards/show_card_dup.rs"),
            r#"
pub fn slab() -> SlabDef { SlabDef::get("/cards/{card_id}", handle).public() }
async fn handle() {}
#[cfg(test)]
mod tests { #[test] fn ok() {} }
"#,
        )
        .unwrap();

        // Matches hx-post="/cards/42/archive"
        fs::write(
            tmp.join("slabs/cards/archive_card.rs"),
            r#"
pub fn slab() -> SlabDef { SlabDef::post("/cards/{card_id}/archive", handle).public() }
async fn handle() {}
#[cfg(test)]
mod tests { #[test] fn ok() {} }
"#,
        )
        .unwrap();

        let report = scan_security(&tmp, false).unwrap();
        let dup_hits: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.rule == "duplicate-route" && f.severity == Severity::Error)
            .collect();
        assert_eq!(
            dup_hits.len(),
            1,
            "expected 1 duplicate-route error: {:?}",
            report.findings
        );

        let htmx_hits: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.rule == "broken-htmx-target" && f.severity == Severity::Warning)
            .collect();
        assert_eq!(
            htmx_hits.len(),
            1,
            "expected 1 broken-htmx-target warning (only hx-delete missing): {:?}",
            report.findings
        );
        assert!(htmx_hits[0].message.contains("/cards/missing/nope"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn cli_job_discovery_and_run_validation_work() {
        let tmp = temp_test_dir("cli_job_run");
        fs::create_dir_all(tmp.join("jobs")).unwrap();
        fs::write(
            tmp.join("jobs/cleanup_sessions.rs"),
            r#"
pub fn job() -> JobDef {
    JobDef::new("sessions.cleanup", run)
}
pub fn schedule() -> ScheduleDef {
    ScheduleDef::every(std::time::Duration::from_secs(60), "sessions.cleanup", serde_json::json!({}))
}
async fn run(_ctx: AppCtx, _payload: serde_json::Value) -> SlabResult<()> { Ok(()) }
"#,
        )
        .unwrap();

        let jobs = discover_cli_jobs(&tmp).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].name, "sessions.cleanup");
        assert!(jobs[0].scheduled, "expected schedule() to be detected");

        let ok_payload =
            validate_job_run_request(&tmp, "sessions.cleanup", r#"{"dry_run":true}"#).unwrap();
        assert_eq!(ok_payload, r#"{"dry_run":true}"#);

        assert!(validate_job_run_request(&tmp, "sessions.cleanup", "{bad json").is_err());
        let unknown_err = validate_job_run_request(&tmp, "missing_job", "{}")
            .unwrap_err()
            .to_string();
        assert!(unknown_err.contains("sessions.cleanup"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn scaffold_app_plain_css_mode_omits_tailwind_and_uses_page_bare() {
        let tmp = temp_test_dir("plain_css_app");
        scaffold_app_with_css("plain_demo", &tmp, CssMode::Plain).unwrap();

        assert!(
            !tmp.join("assets/input.css").exists(),
            "plain CSS mode must not create assets/input.css"
        );
        let css = fs::read_to_string(tmp.join("assets/styles/app.css")).unwrap();
        assert!(css.contains("prefers-color-scheme: dark"));

        let home = fs::read_to_string(tmp.join("slabs/pages/show_home.rs")).unwrap();
        assert!(home.contains("html::Page::bare("));
        assert!(home.contains(r#".icon(ctx.assets.url("icon.svg"))"#));
        assert!(home.contains(".with_htmx(true)"));

        let dockerfile = fs::read_to_string(tmp.join("Dockerfile")).unwrap();
        assert!(
            !dockerfile.contains("tailwindcss"),
            "plain CSS Dockerfile must not download or run tailwindcss"
        );
        assert!(dockerfile.contains("SLABS_ENV=production"));
        assert!(dockerfile.contains("--locked"));
        assert!(dockerfile.contains(&format!(
            "ARG LITESTREAM_SHA256_AMD64={LITESTREAM_SHA256_LINUX_AMD64}\n"
        )));
        assert_downloads_checked_before_use(&dockerfile, "/tmp/litestream.tar.gz", "tar -xzf");

        let gitignore = fs::read_to_string(tmp.join(".gitignore")).unwrap();
        assert!(
            !gitignore.contains("assets/styles/app.css"),
            "plain CSS mode must not gitignore authored assets/styles/app.css"
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn verify_init_and_spec_resolution_work_for_app_and_custom_specs() {
        let tmp = temp_test_dir("verify_bombadil");

        // Missing spec produces actionable guidance pointing to `slabs verify init`.
        let missing_err = resolve_bombadil_spec(&tmp, None).unwrap_err().to_string();
        assert!(missing_err.contains("slabs verify init"));

        // Custom spec under tests/bombadil/beacon.ts is auto-discovered when app.ts is absent.
        fs::create_dir_all(tmp.join("tests/bombadil")).unwrap();
        let beacon_spec = tmp.join("tests/bombadil/beacon.ts");
        fs::write(&beacon_spec, "// custom spec\n").unwrap();
        assert_eq!(resolve_bombadil_spec(&tmp, None).unwrap(), beacon_spec);

        // `slabs verify init` creates tests/bombadil/app.ts + .agents/skills/verify-ui/SKILL.md.
        let created = scaffold_bombadil_spec(&tmp, false).unwrap();
        assert_eq!(created, tmp.join("tests/bombadil/app.ts"));
        let contents = fs::read_to_string(&created).unwrap();
        assert!(contents.contains("@antithesishq/bombadil"));
        assert!(contents.contains("noServerErrorPages"));
        assert!(tmp.join(".agents/skills/verify-ui/SKILL.md").is_file());

        let helpers = tmp.join("tests/bombadil/ui-checks.js");
        assert_eq!(fs::read_to_string(&helpers).unwrap(), UI_CHECKS);
        fs::write(&helpers, "// application-specific browser helpers\n").unwrap();
        // Force replaces the spec but preserves app-owned helpers.
        assert!(scaffold_bombadil_spec(&tmp, false).is_err());
        assert!(scaffold_bombadil_spec(&tmp, true).is_ok());
        assert_eq!(
            fs::read_to_string(helpers).unwrap(),
            "// application-specific browser helpers\n"
        );

        // Prefers app.ts by default, and respects explicit --spec override.
        assert_eq!(resolve_bombadil_spec(&tmp, None).unwrap(), created);
        assert_eq!(
            resolve_bombadil_spec(&tmp, Some(Path::new("tests/bombadil/beacon.ts"))).unwrap(),
            beacon_spec
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn opt_in_tenancy_guardrail_flags_unscoped_queries_only_when_configured() {
        let tmp = temp_test_dir("tenancy_guardrail");
        fs::create_dir_all(tmp.join("slabs/monitors")).unwrap();

        fs::write(
            tmp.join("schema.sql"),
            r"
CREATE TABLE organizations (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL
);
CREATE TABLE monitors (
    id TEXT PRIMARY KEY NOT NULL,
    organization_id TEXT NOT NULL,
    name TEXT NOT NULL
);
CREATE TABLE organization_members (
    organization_id TEXT NOT NULL,
    user_id TEXT NOT NULL
);
",
        )
        .unwrap();

        let bad_slab = tmp.join("slabs/monitors/list_monitors.rs");
        fs::write(
            &bad_slab,
            r#"
pub fn slab() -> SlabDef { SlabDef::get("/monitors", handle) }
async fn handle(State(ctx): State<AppCtx>, jar: CookieJar) -> SlabResult<()> {
    let _session = ctx.auth.require_session(&jar).await?;
    let _rows: Vec<(String,)> = sqlx::query_as("SELECT id FROM monitors ORDER BY id")
        .fetch_all(ctx.db.reader())
        .await?;
    Ok(())
}
"#,
        )
        .unwrap();

        let good_slab = tmp.join("slabs/monitors/show_monitor.rs");
        fs::write(
            &good_slab,
            r#"
pub fn slab() -> SlabDef { SlabDef::get("/monitors/{id}", handle) }
async fn handle(State(ctx): State<AppCtx>, jar: CookieJar) -> SlabResult<()> {
    let _session = ctx.auth.require_session(&jar).await?;
    let _row: Option<(String,)> =
        sqlx::query_as("SELECT id FROM monitors WHERE id = ? AND organization_id = ?")
            .bind("mon_1")
            .bind("org_1")
            .fetch_optional(ctx.db.reader())
            .await?;
    Ok(())
}
"#,
        )
        .unwrap();

        let annotated_slab = tmp.join("slabs/monitors/admin_audit.rs");
        fs::write(
            &annotated_slab,
            r#"
pub fn slab() -> SlabDef { SlabDef::get("/admin/monitors", handle) }
async fn handle(State(ctx): State<AppCtx>, jar: CookieJar) -> SlabResult<()> {
    let _session = ctx.auth.require_admin(&jar).await?;
    // slabs:allow-unscoped: superadmin cross-tenant audit view
    let _rows: Vec<(String,)> = sqlx::query_as("SELECT id FROM monitors")
        .fetch_all(ctx.db.reader())
        .await?;
    Ok(())
}
"#,
        )
        .unwrap();

        let public_slab = tmp.join("slabs/monitors/public_status.rs");
        fs::write(
            &public_slab,
            r#"
pub fn slab() -> SlabDef { SlabDef::get("/", handle).public() }
async fn handle(State(ctx): State<AppCtx>) -> SlabResult<()> {
    let _rows: Vec<(String,)> = sqlx::query_as("SELECT id FROM monitors")
        .fetch_all(ctx.db.reader())
        .await?;
    Ok(())
}
"#,
        )
        .unwrap();

        // Without [package.metadata.slabs.tenancy], single-tenant apps get zero tenancy errors.
        fs::write(
            tmp.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n[lints.rust]\nunsafe_code = \"forbid\"\n",
        )
        .unwrap();
        assert!(TenancyConfig::load(&tmp).is_none());

        // With opt-in [package.metadata.slabs.tenancy], monitors is auto-discovered from schema.sql
        // while exempt_tables removes organization_members.
        fs::write(
            tmp.join("Cargo.toml"),
            r#"
[package]
name = "demo"
version = "0.1.0"

[package.metadata.slabs.tenancy]
column = "organization_id"
extra_tables = ["slabs_webhooks"]
exempt_tables = ["organization_members"]

[lints.rust]
unsafe_code = "forbid"
"#,
        )
        .unwrap();

        let tenancy = TenancyConfig::load(&tmp).expect("tenancy config loaded");
        assert_eq!(tenancy.column, "organization_id");
        assert!(tenancy.tenant_tables.contains("monitors"));
        assert!(tenancy.tenant_tables.contains("slabs_webhooks"));
        assert!(!tenancy.tenant_tables.contains("organization_members"));
        assert!(!tenancy.tenant_tables.contains("organizations"));

        let mut bad_report = SecurityReport::default();
        scan_rust_file_with_tenancy(
            &bad_slab,
            FileArea::Slabs,
            None,
            Some(&tenancy),
            &mut bad_report,
        )
        .unwrap();
        assert_eq!(
            bad_report
                .findings
                .iter()
                .filter(|f| f.rule == "unscoped-tenant-query" && f.severity == Severity::Error)
                .count(),
            1,
            "expected unscoped-tenant-query error: {:?}",
            bad_report.findings
        );

        for ok_file in [&good_slab, &annotated_slab, &public_slab] {
            let mut ok_report = SecurityReport::default();
            scan_rust_file_with_tenancy(
                ok_file,
                FileArea::Slabs,
                None,
                Some(&tenancy),
                &mut ok_report,
            )
            .unwrap();
            assert_eq!(
                ok_report
                    .findings
                    .iter()
                    .filter(|f| f.rule == "unscoped-tenant-query")
                    .count(),
                0,
                "expected no tenancy errors for {}: {:?}",
                ok_file.display(),
                ok_report.findings
            );
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn seo_scan_reads_robots_meta_canonical_and_followable_links() {
        let html = r##"<!DOCTYPE html><html><head>
            <meta name="robots" content="noindex, follow">
            <link rel="canonical" href="https://example.com/login">
            <!-- <a href="/commented-out">x</a> -->
            <script>const t = '<a href="/inside-script">';</script>
            </head><body>
            <a href="/search?q=a&amp;page=2">Search</a>
            <a href='/single'>Single</a>
            <a href=/unquoted>Unquoted</a>
            <a rel="nofollow noopener" href="/go/mon_1">Visit</a>
            <a href="mailto:hi@example.com">Mail</a>
            <a href="#main">Skip</a>
            <a href="/report.csv" download>Download</a>
            <A HREF="/upper">Upper</A>
            </body></html>"##;
        let signals = scan_html_seo_signals(html);
        assert!(signals.noindex);
        assert_eq!(signals.canonicals, vec!["https://example.com/login"]);
        assert_eq!(
            signals.links,
            vec!["/search?q=a&page=2", "/single", "/unquoted", "/upper"]
        );

        let indexable = scan_html_seo_signals(
            r#"<meta name="robots" content="index, follow, max-image-preview:large">"#,
        );
        assert!(!indexable.noindex);
        assert!(robots_directives_include_noindex("googlebot: noindex"));
        assert!(robots_directives_include_noindex("none"));
        assert!(!robots_directives_include_noindex("noarchive, nosnippet"));
    }

    #[test]
    fn seo_robots_txt_matching_follows_rfc_9309_precedence() {
        let (groups, sitemaps) = parse_robots_txt(
            "\u{feff}# policy\nUser-agent: *\nAllow: /\nDisallow: /monitors\nDisallow: /go/\nAllow: /go/public\nDisallow: /*.json$\n\nUser-agent: GPTBot\nUser-agent: CCBot\nDisallow: /\n\nSitemap: https://example.com/sitemap.xml\n",
        );
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[1].user_agents, vec!["GPTBot", "CCBot"]);
        assert_eq!(sitemaps, vec!["https://example.com/sitemap.xml"]);

        let star_only = &groups[..1];
        assert_eq!(robots_txt_blocking_agents(star_only, "/login"), None);
        assert_eq!(
            robots_txt_blocking_agents(star_only, "/monitors/mon_1").as_deref(),
            Some("`User-agent: *`")
        );
        assert_eq!(robots_txt_blocking_agents(star_only, "/go/public"), None);
        assert!(robots_txt_blocking_agents(star_only, "/go/mon_1").is_some());
        assert!(robots_txt_blocking_agents(star_only, "/status.json").is_some());
        assert_eq!(
            robots_txt_blocking_agents(star_only, "/status.json?x=1"),
            None
        );
        assert_eq!(
            robots_txt_blocking_agents(&groups, "/login").as_deref(),
            Some("`User-agent: GPTBot`, `User-agent: CCBot`")
        );
        assert_eq!(
            robots_txt_blocking_agents(&groups, "/monitors").as_deref(),
            Some("`User-agent: *` and 1 other group(s)")
        );

        assert!(robots_pattern_matches("/", "/anything"));
        assert!(robots_pattern_matches("/a*c$", "/abc"));
        assert!(!robots_pattern_matches("/a*c$", "/abcd"));
        assert!(robots_pattern_matches("*", "/x"));
        assert!(!robots_pattern_matches("/admin", "/adm"));
    }

    #[test]
    fn seo_sitemap_locs_decode_entities() {
        let xml = "<urlset><url><loc> https://example.com/a?x=1&amp;y=2 </loc></url><url><loc>https://example.com/b</loc></url></urlset>";
        assert_eq!(
            sitemap_locs(xml),
            vec!["https://example.com/a?x=1&y=2", "https://example.com/b"]
        );
        assert_eq!(
            decode_html_entities("a&#39;b&#x27;c&unknown;d&"),
            "a'b'c&unknown;d&"
        );
    }

    #[tokio::test]
    async fn seo_check_reports_conflicting_crawler_signals() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        fn page(head: &str, body: &str) -> String {
            format!("<!DOCTYPE html><html><head><title>t</title>{head}</head><body>{body}</body></html>")
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                let noindex = r#"<meta name="robots" content="noindex, nofollow">"#;
                let (status, extra, content_type, body) = match path.as_str() {
                    "/" => ("200 OK", "", "text/html", page(
                        r#"<link rel="canonical" href="https://example.com/">"#,
                        r#"<a href="/login">Log in</a><a href="/about">About</a><a href="/private">Private</a><a rel="nofollow" href="/go/x">Go</a>"#,
                    )),
                    // `/dupe` serves the same page as `/about`, so its canonical link names `/about`.
                    "/about" | "/dupe" => ("200 OK", "", "text/html", page(
                        r#"<link rel="canonical" href="https://example.com/about">"#,
                        "",
                    )),
                    "/login" => ("200 OK", "", "text/html", page(
                        &format!(r#"{noindex}<link rel="canonical" href="https://example.com/login">"#),
                        "",
                    )),
                    "/private" => ("200 OK", "X-Robots-Tag: noindex\r\n", "text/html", page("", "")),
                    "/moved" => ("308 Permanent Redirect", "Location: /about\r\n", "text/plain", String::new()),
                    "/robots.txt" => ("200 OK", "", "text/plain",
                        "User-agent: *\nAllow: /\nDisallow: /private\n\nSitemap: https://example.com/sitemap.xml\n".to_string()),
                    "/sitemap.xml" => ("200 OK", "", "application/xml", [
                        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><urlset>",
                        "<url><loc>https://example.com/</loc></url>",
                        "<url><loc>https://example.com/about</loc></url>",
                        "<url><loc>https://example.com/login</loc></url>",
                        "<url><loc>https://example.com/moved</loc></url>",
                        "<url><loc>https://example.com/dupe</loc></url>",
                        "<url><loc>https://example.com/missing</loc></url>",
                        "</urlset>",
                    ].concat()),
                    _ => ("404 Not Found", "", "text/html", page(noindex, "Not found")),
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });

        let report = run_seo_consistency_check(&origin).await.unwrap();
        assert_eq!(report.sitemap_urls_total, 6);
        assert_eq!(report.sitemap_urls_checked, 6);
        assert!(report.stopped_early.is_none());
        assert!(
            !report.problems.iter().any(|p| p.contains("/go/x")),
            "nofollow links are not crawled: {:#?}",
            report.problems
        );
        let expected = [
            "/login has a canonical link and a noindex directive",
            "robots.txt blocks /private for `User-agent: *`",
            "The sitemap lists /login, which has a noindex directive",
            "The sitemap lists /moved, which redirects to /about",
            "The sitemap lists /dupe, but its canonical link points to https://example.com/about",
            "The sitemap lists /missing, which returns HTTP 404",
        ];
        for needle in expected {
            assert!(
                report.problems.iter().any(|p| p.contains(needle)),
                "missing {needle:?} in {:#?}",
                report.problems
            );
        }
        assert_eq!(
            report.problems.len(),
            expected.len(),
            "{:#?}",
            report.problems
        );
    }
}
