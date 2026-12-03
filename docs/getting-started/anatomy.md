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
│   └── pages/
│       └── show_home.rs
├── jobs/
├── migrations/
├── schema.sql
├── assets/
│   └── input.css
├── .agents/
│   └── skills/
├── .claude/
│   └── skills -> ../.agents/skills
├── Dockerfile
├── litestream.yml
└── .github/
    └── workflows/
        └── ci.yml
```

| Path | Role |
| --- | --- |
| `Cargo.toml` | Declares `slabs-framework` (imported in Rust as `slabs`), `slabs-build`, `axum`, `maud`, `sqlx`, and strict lints including `unsafe_code = "forbid"`. |
| `build.rs` | Calls `slabs_build::discover()` so Cargo registers every `.rs` file in `slabs/<feature>/` and `jobs/` at compile time. |
| `src/lib.rs` | Invokes `slabs::discover_slabs!()`, embeds `migrations/` into `MIGRATOR`, and exports `boot` plus a `#[cfg(test)]` `test_app` helper. |
| `src/main.rs` | Initializes tracing, loads `AppConfig::from_env("my_app")`, boots `SlabsApp`, and binds the HTTP server. |
| `slabs/<feature>/<action>.rs` | Holds one HTTP endpoint per file, including its route, guards, SQL, response markup, and co-located tests. |
| `jobs/<name>.rs` | Holds one durable SQLite background job per file, with an optional recurring schedule. |
| `migrations/` and `schema.sql` | Store UTC-timestamped SQL migrations and the domain-only schema snapshot verified by `slabs check`. |
| `assets/input.css` | Imports Tailwind CSS v4 and scans `../slabs` for utility classes. Compiled `assets/styles/app.css` stays gitignored. |
| `.agents/skills/` | Contains five bundled agent skills for authoring slabs, migrations, reviews, deploys, and incident fixes. |
| `Dockerfile` and `litestream.yml` | Configure a multi-stage `cargo-chef` container build with standalone Tailwind CSS v4 and Litestream SQLite replication. |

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
    html::document(
        "my_app",
        &ctx.assets.stylesheet_urls(),
        &ctx.assets.behavior_urls(),
        maud! {
            main class="mx-auto max-w-2xl px-6 py-16 space-y-4" {
                h1 class="text-3xl font-bold tracking-tight" { "my_app" }
                p class="text-muted-foreground" {
                    "Built with Slabs Transaction Scripts, raw SQL, Tailwind v4, Basecoat, HTMX, and Alpine."
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    #[tokio::test]
    async fn home_page_renders() {
        let app = crate::test_app().await;
        let res = app.get("/").await;
        assert_eq!(res.status, StatusCode::OK);
    }
}
```

A typical production slab holds five parts in that same file:

1. A `pub fn slab() -> SlabDef` declaration naming the HTTP method, path, route name, summary, optional rate limit or body limit, and `.public()` if the route does not require sign-in.
2. Local input and query structs (`serde::Deserialize` for forms or JSON, `sqlx::FromRow` for SQL rows).
3. Explicit guards on the first lines of `handle`, such as `ctx.auth.require_session(&jar).await?` or `ctx.auth.require_admin(&jar).await?`. `slabs check` rejects any non-public slab that omits an auth guard.
4. Raw parameterized SQL via `ctx.db.reader()` for reads or `let mut tx = ctx.db.begin().await?;` for `BEGIN IMMEDIATE` writes, followed by a Maud HTML, JSON, or Markdown response.
5. A co-located `#[cfg(test)] mod tests` module using `crate::test_app().await`, which boots an isolated in-memory SQLite database and temporary storage directory per test.

## Background jobs and schedules

Each background job lives in `jobs/<name>.rs` and exports `pub fn job() -> JobDef`. To run a job on a recurring cron schedule, add `pub fn schedule() -> ScheduleDef` to the same file. `slabs-build` registers both functions automatically.

Slabs enqueue jobs inside the same database transaction as the domain write by calling `ctx.jobs.enqueue_in_tx(&mut tx, "job_name", &payload).await?`. If the transaction rolls back, the job is never queued.

## Schema, migrations, and assets

Generate SQL migrations with UTC timestamps so parallel contributors never collide on sequence numbers:

```bash
slabs new migration add_products
```

Running `slabs db migrate` applies pending files from `migrations/` and writes the domain-only schema snapshot to `schema.sql`, stripping SQLite FTS5 internal shadow tables and summarizing the twelve `slabs_*` system tables in a two-line footer. `slabs check` verifies that `schema.sql` matches `migrations/` and validates static SQL queries offline against the schema.

Frontend styles live in `assets/input.css`. Running `slabs dev` or `slabs css` invokes standalone Tailwind CSS v4 to compile `assets/styles/app.css` without Node.js, and `ctx.assets` serves Basecoat UI, HTMX 2, Idiomorph, and Alpine.js 3 directly from the binary under `/_slabs/vendor/`.

## Next steps

- Follow [Create a store](../tutorials/create-a-store.md) to build a working storefront across four progressive tutorials.
- Read [Configuration](configuration.md) to configure `AppConfig` and environment variables.
- Read [Directory structure](../architecture/directory-structure.md) and [Request lifecycle](../architecture/request-lifecycle.md) for the engineering rationale behind this layout.
