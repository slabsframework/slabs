# Anatomy of a Slabs application

Running `slabs new app my_app` generates a standalone Cargo crate that compiles into one binary with no Node.js toolchain. This guide walks through the generated files, compile-time discovery, and the layout of slabs, jobs, migrations, and assets. To build a complete multi-feature app step by step, start with [Create a store](../tutorials/create-a-store.md).

## Project tree

Generate a new project and verify the local toolchain:

```bash
cargo install slabs-cli
slabs new app my_app
cd my_app
slabs doctor
```

`slabs new app` creates the following tree:

```text
my_app/
├── Cargo.toml
├── build.rs
├── src/
│   ├── lib.rs
│   └── main.rs
├── slabs/
│   ├── pages/
│   │   └── show_home.rs
│   └── pwa/
│       ├── manifest.rs
│       └── service_worker.rs
├── jobs/
├── migrations/
│   └── 0001_init.sql
├── schema.sql
├── seeds.sql
├── assets/
│   ├── icon-512.png
│   ├── icon.svg
│   └── input.css
├── public/
│   ├── 404.html
│   ├── 422.html
│   └── 500.html
├── .agents/
│   └── skills/
├── .claude/
│   └── skills -> ../.agents/skills
├── AGENTS.md
├── CLAUDE.md
├── Dockerfile
├── docker-entrypoint.sh
├── litestream.yml
├── .gitignore
├── .dockerignore
└── .github/
    ├── dependabot.yml
    └── workflows/
        └── ci.yml
```

| Path | Role |
| --- | --- |
| `Cargo.toml` | Declares `slabs-framework` (imported in Rust as `slabs`), `slabs-build`, `axum`, `maud`, `sqlx`, and strict lints including `unsafe_code = "forbid"`. |
| `build.rs` | Calls `slabs_build::discover()` so Cargo registers every `.rs` file in `slabs/<feature>/` and `jobs/` at compile time. |
| `src/lib.rs` | Invokes `slabs::discover_slabs!()`, embeds `migrations/` into `MIGRATOR`, and exports `boot` plus a `#[cfg(test)]` `test_app` helper. |
| `src/main.rs` | Initializes tracing, loads `AppConfig::from_env("my_app")`, boots `SlabsApp`, and binds the HTTP server. |
| `slabs/<feature>/<action>.rs` | Holds one HTTP endpoint per file, including its route, guards, SQL, response markup, and co-located tests. Starter slabs live in `slabs/pages/show_home.rs`, `slabs/pwa/manifest.rs`, and `slabs/pwa/service_worker.rs`. |
| `jobs/<name>.rs` | Holds one durable SQLite background job per file, with an optional fixed-interval schedule. |
| `migrations/`, `schema.sql`, and `seeds.sql` | Store SQL migrations (starting with `migrations/0001_init.sql`), the domain-only schema snapshot verified by `slabs check`, and idempotent development seed data for `slabs db seed`. |
| `assets/input.css`, `assets/icon.svg`, and `assets/icon-512.png` | Hold the Tailwind CSS v4 entry point scanning `../slabs` and the monochrome app icon as SVG and as a 512x512 PNG. Compiled `assets/styles/app.css` stays gitignored. |
| `public/` | Holds customizable static browser error pages (`404.html`, `422.html`, `500.html`, or any `{status}.html`). Missing files fall back to the built-in pages in `slabs-http`. |
| `.agents/skills/`, `.claude/skills`, `AGENTS.md`, and `CLAUDE.md` | Provide eight bundled agent skills and root agent instructions for authoring slabs, migrations, reviews, deploys, incident fixes, UI recipes, Bombadil UI verification, and Stateright model checking. |
| `.github/workflows/ci.yml` and `.github/dependabot.yml` | Run formatting, Clippy, tests, and Bombadil UI checks on every push and pull request. Each action is pinned to a commit hash, and Dependabot proposes new hashes weekly. |
| `Dockerfile`, `docker-entrypoint.sh`, `litestream.yml`, `.gitignore`, and `.dockerignore` | Configure a multi-stage `cargo-chef` container build with standalone Tailwind CSS v4, non-root privilege drop, Litestream SQLite replication, and clean local and container ignores. |

There is no `routes.rs`, `models/`, `controllers/`, or `services/` directory anywhere in the tree.

## Boot and compile-time discovery

Three short files wire the application together and rarely change after project creation.

`build.rs` runs before `rustc` compiles the crate:

```rust
fn main() {
    slabs_build::discover();
}
```

`slabs_build::discover()` scans `slabs/<feature>/*.rs` and `jobs/*.rs`, skips any file whose name starts with `_`, and writes `$OUT_DIR/discovered_slabs.rs`. That generated module defines `collect_slabs()`, `collect_jobs()`, and `collect_schedules()`.

`src/lib.rs` includes the generated module, embeds SQL migrations, and exposes both production boot and isolated test boot:

```rust
use slabs::SlabsApp;
use sqlx::migrate::Migrator;

slabs::discover_slabs!();

pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

pub async fn boot(config: slabs::AppConfig) -> slabs::SlabResult<SlabsApp> {
    let app = SlabsApp::boot(config, &MIGRATOR, collect_slabs(), collect_jobs()).await?;
    Ok(app.with_schedules(collect_schedules()))
}

#[cfg(test)]
pub async fn test_app() -> slabs::test::TestApp {
    slabs::test::TestApp::boot("my_app", &MIGRATOR, collect_slabs(), collect_jobs()).await
}
```

`src/main.rs` stays thin so integration tests and production share the same `boot` path:

```rust
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    slabs::init_tracing();
    let config = slabs::AppConfig::from_env("my_app");
    let app = my_app::boot(config).await?;
    app.serve().await?;
    Ok(())
}
```

When you add a new endpoint or job file, you do not edit `build.rs`, `src/lib.rs`, or `src/main.rs`. Cargo picks up the new file on the next build.

## Inside a slab file

Every HTTP endpoint lives in its own file under `slabs/<feature>/<action>.rs`. Here is the starter slab generated at `slabs/pages/show_home.rs`:

```rust
use axum::extract::State;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::get("/", handle)
        .name("pages.show_home")
        .summary("Render the my_app home page")
        .public()
}

async fn handle(State(ctx): State<AppCtx>) -> Markup {
    html::Page::new(
        "my_app",
        maud! {
            main class="mx-auto w-full max-w-2xl px-4 sm:px-6 py-10 sm:py-16 space-y-4" {
                h1 class="text-2xl sm:text-3xl font-bold tracking-tight" { "my_app" }
                p class="text-muted-foreground" {
                    "Built with Slabs Transaction Scripts, raw SQL, Tailwind v4, Basecoat, HTMX, and Alpine."
                }
            }
        },
    )
    .theme(ctx.config.default_theme)
    .stylesheets(&ctx.assets.stylesheet_urls())
    .scripts(&ctx.assets.behavior_urls())
    .render()
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    #[tokio::test]
    async fn home_page_renders() {
        let app = crate::test_app().await;
        let res = app.get("/").await;
        assert_eq!(res.status, StatusCode::OK);
        assert!(res.text().contains("my_app"));
    }
}
```

A typical production slab holds five parts in that same file:

1. A `pub fn slab() -> SlabDef` declaration naming the HTTP method, path, route name, summary, optional body limit (`.max_body_bytes(...)`), and `.public()` if the route does not require sign-in.
2. Local input and query structs (`serde::Deserialize` for forms or JSON, `sqlx::FromRow` for SQL rows).
3. Explicit guards on the first lines of `handle`, such as `ctx.auth.require_session(&jar).await?`, `ctx.auth.require_admin(&jar).await?`, and rate limits via `ctx.rate_limit.check(...)` or `ctx.rate_limit.check_pair(...)`. `slabs check` rejects any non-public slab that omits an auth guard.
4. Raw parameterized SQL via `ctx.db.reader()` for reads or `let mut tx = ctx.db.begin().await?;` for `BEGIN IMMEDIATE` writes, followed by a Maud HTML, JSON, or Markdown response.
5. A co-located `#[cfg(test)] mod tests` module using `crate::test_app().await`, which boots an isolated in-memory SQLite database and temporary storage directory per test.

## Background jobs and schedules

Each background job lives in `jobs/<name>.rs` and exports `pub fn job() -> JobDef`. To run a job on a fixed-interval schedule (`ScheduleDef::every`), add `pub fn schedule() -> ScheduleDef` to the same file. `slabs-build` registers both functions automatically.

Slabs enqueue jobs inside the same database transaction as the domain write by calling `ctx.jobs.enqueue_in_tx(&mut tx, "job_name", payload).await?`. If the transaction rolls back, the job is never queued.

## Schema, migrations, and assets

Generate SQL migrations with UTC timestamps so parallel contributors never collide on sequence numbers:

```bash
slabs new migration add_products
```

Running `slabs db migrate` applies pending files from `migrations/` and writes the domain-only schema snapshot to `schema.sql`, stripping SQLite FTS5 internal shadow tables and summarizing the twelve `slabs_*` system tables in a two-line footer. `slabs check` verifies that `schema.sql` matches `migrations/` and validates static SQL queries offline against the schema.

Frontend styles live in `assets/input.css`. Running `slabs dev` or `slabs css` invokes standalone Tailwind CSS v4 to compile `assets/styles/app.css` without Node.js. `slabs-http` serves embedded Basecoat UI, HTMX 2, Idiomorph, and Alpine.js 3 directly from the binary under `/_slabs/vendor/*`, while `ctx.assets` serves user static files under `/assets/{hash}/{*path}`.

## Build a complete application

If you want to see these pieces work together in a full app before reading the rest of the guides, work through the four Store tutorials in order:

- [Create a store](../tutorials/create-a-store.md) sets up the project, migrations, and product CRUD slabs.
- [Sign up and settings](../tutorials/sign-up-and-settings.md) adds Argon2id passwords, cookie sessions, and account settings.
- [User wishlists](../tutorials/user-wishlists.md) adds per-user saved products with live HTMX toggles.
- [Product reviews](../tutorials/product-reviews.md) adds atomic transactions, background jobs, and moderation rules.

To read the architectural rationale behind this layout, see [Directory structure](../architecture/directory-structure.md) and [Request lifecycle](../architecture/request-lifecycle.md).
