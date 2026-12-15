# Anatomy of a Slabs application

`slabs new app my_app` generates a standalone Cargo crate that compiles to one binary with zero Node.js. This page covers the generated tree, compile-time discovery, and what lives inside a slab file. To build an app step by step, start with [Create a store](../tutorials/create-a-store.md).

## Project tree

```bash
cargo install slabs-cli
slabs new app my_app
cd my_app
slabs doctor
```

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
| `Cargo.toml` | Depends on `slabs-framework` (imported as `slabs`), `slabs-build`, `axum`, `maud`, `sqlx`, and strict lints including `unsafe_code = "forbid"`. |
| `build.rs` | Calls `slabs_build::discover()` to register every `.rs` file in `slabs/<feature>/` and `jobs/` at compile time. |
| `src/lib.rs` | Calls `slabs::discover_slabs!()`, embeds `migrations/` into `MIGRATOR`, and exports `boot` plus `#[cfg(test)] test_app`. |
| `src/main.rs` | Initializes tracing, loads `AppConfig::from_env("my_app")`, boots `SlabsApp`, and serves HTTP. |
| `slabs/<feature>/<action>.rs` | One HTTP endpoint per file: route, guards, SQL, response markup, and co-located tests. |
| `jobs/<name>.rs` | One durable SQLite background job per file, with an optional fixed-interval `schedule()`. |
| `migrations/`, `schema.sql`, `seeds.sql` | SQL migrations, the domain-only schema snapshot checked by `slabs check`, and idempotent dev seed SQL. |
| `assets/` | Tailwind CSS v4 entry point (`input.css`) and app icons (`icon.svg`, `icon-512.png`). Compiled `assets/styles/app.css` stays gitignored. |
| `public/` | Editable static browser error pages (`404.html`, `422.html`, `500.html`, or any `{status}.html`). Missing files use built-in defaults. |
| `.agents/skills/`, `AGENTS.md`, `CLAUDE.md` | Eight bundled agent skills (with `.claude/skills` symlink) and root agent instructions. |
| `.github/` | Hash-pinned CI workflow (formatting, Clippy, tests, Bombadil UI checks) and weekly Dependabot updates. |
| `Dockerfile`, `docker-entrypoint.sh`, `litestream.yml` | Multi-stage `cargo-chef` container build with standalone Tailwind v4, non-root user, and Litestream SQLite replication. |

There is no `routes.rs`, `models/`, `controllers/`, or `services/` directory anywhere in the tree.

## Boot and compile-time discovery

Three short files wire the crate together and rarely change after project creation.

`build.rs`:

```rust
fn main() {
    slabs_build::discover();
}
```

`slabs_build::discover()` scans `slabs/<feature>/*.rs` and `jobs/*.rs`, skips files starting with `_`, and generates `$OUT_DIR/discovered_slabs.rs` containing `collect_slabs()`, `collect_jobs()`, and `collect_schedules()`.

`src/lib.rs`:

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

`src/main.rs` stays thin so tests and production boot the same way:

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

Adding a new endpoint or job touches none of these three files. Cargo picks it up on the next build.

## Inside a slab file

Here is the starter slab generated at `slabs/pages/show_home.rs`:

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

Every production slab puts five pieces in that same file:

1. `pub fn slab() -> SlabDef` with the HTTP method, path, name, summary, optional `.max_body_bytes(...)`, and `.public()` if anonymous callers are allowed.
2. Local input and row structs (`serde::Deserialize`, `sqlx::FromRow`).
3. Line-1 auth guards (`require_session`, `require_admin`, `require_auth`, `require_write_auth`) and rate limits (`ctx.rate_limit.check(...)`).
4. Raw parameterized SQL on `ctx.db.reader()` for reads or `ctx.db.begin().await?` for writes, followed by a Maud HTML, JSON, or redirect response.
5. A co-located `#[cfg(test)] mod tests` module backed by `crate::test_app().await`.

## Jobs, migrations, and assets

- **Background jobs.** Put each job in `jobs/<name>.rs` exporting `pub fn job() -> JobDef` and optional `pub fn schedule() -> ScheduleDef`. Enqueue work inside your domain transaction with `ctx.jobs.enqueue_in_tx(&mut tx, "job_name", payload).await?`.
- **Migrations.** Create UTC-timestamped files with `slabs new migration add_products`. `slabs db migrate` applies them and refreshes domain-only `schema.sql`.
- **Styles and assets.** `slabs dev` and `slabs css` run standalone Tailwind CSS v4 against `assets/input.css` with zero Node.js. Embedded vendor libraries serve from `/_slabs/vendor/*`; user static files serve content-hashed from `/assets/{hash}/{*path}`.

## Next steps

Work through the Store tutorials sequentially to see every piece together:

1. [Create a store](../tutorials/create-a-store.md)
2. [Sign up and settings](../tutorials/sign-up-and-settings.md)
3. [User wishlists](../tutorials/user-wishlists.md)
4. [Product reviews](../tutorials/product-reviews.md)
