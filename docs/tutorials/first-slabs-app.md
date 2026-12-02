# Build your first Slabs app in 10 minutes

In this tutorial, you create a working note-taking application with Slabs. You set up a project, add a SQLite migration, write two self-contained HTTP endpoints, add co-located tests, and run the server in your browser.

## Prerequisites

Install [mise](https://mise.jdx.dev/) so you have the pinned versions of `rust`, standalone `tailwindcss` v4, and `cargo-nextest`. If you are working inside the Slabs workspace, install the toolchain once:

```bash
mise install
```

## Create a new application

Generate a standalone project with the `slabs` CLI:

```bash
mise exec -- cargo run -p slabs-cli -- new app quicknotes
cd quicknotes
```

Inspect the generated layout:

- `Cargo.toml`: declares `slabs-framework` (imported in Rust as `slabs`), `slabs-build`, `axum`, `maud`, `sqlx`, and gentle Clippy lints (`unsafe_code = "forbid"`, `dbg_macro`, `todo`, `unimplemented`, `await_holding_lock`, `await_holding_refcell_ref`).
- `build.rs`: calls `slabs_build::discover();` so Cargo discovers every `.rs` file in `slabs/<feature>/` and `jobs/` at compile time.
- `src/lib.rs`: invokes `slabs::discover_slabs!();`, defines `MIGRATOR`, and exports `boot` and `test_app`.
- `src/main.rs`: calls `slabs::init_tracing()`, loads `AppConfig::from_env("quicknotes")`, boots the app, and starts the HTTP server.
- `assets/input.css`: imports Tailwind CSS v4 and scans `../slabs` for utility classes.

Notice there is no `routes.rs`, `models/`, or `controllers/` directory.

## Add a SQL migration

Create `migrations/0001_notes.sql` to define a `notes` table:

```sql
CREATE TABLE IF NOT EXISTS notes (
    id TEXT PRIMARY KEY NOT NULL,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_notes_created_at
    ON notes (created_at DESC);
```

Apply the migration to a local SQLite database and capture the full schema snapshot in `schema.sql`:

```bash
DATABASE_URL="sqlite://quicknotes.db?mode=rwc" slabs db migrate
DATABASE_URL="sqlite://quicknotes.db?mode=rwc" slabs db dump-schema
```

Open `schema.sql`. It lists both your `notes` table and the eleven system tables created by Slabs (`slabs_sessions`, `slabs_jobs`, `slabs_audit_log`, and others). Always read `schema.sql` before writing new SQL queries.

## Write a slab to list notes

Create `slabs/notes/list_notes.rs`. Do not edit `src/lib.rs` or any router file; `slabs-build` registers this file automatically on the next build.

```rust
use axum::extract::State;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::get("/", handle)
        .name("notes.list_notes")
        .summary("Render the notes page and creation form")
}

#[derive(sqlx::FromRow)]
struct NoteRow {
    id: String,
    body: String,
    created_at: String,
}

async fn handle(State(ctx): State<AppCtx>) -> SlabResult<Markup> {
    let notes: Vec<NoteRow> = sqlx::query_as(
        "SELECT id, body, created_at
         FROM notes
         ORDER BY created_at DESC, id DESC
         LIMIT 50",
    )
    .fetch_all(ctx.db.reader())
    .await?;

    let styles = ctx.assets.stylesheet_urls();
    let scripts = ctx.assets.behavior_urls();

    Ok(html::document(
        "Quicknotes",
        &styles,
        &scripts,
        maud! {
            main class="max-w-2xl mx-auto p-6 space-y-6" {
                h1 class="text-2xl font-bold" { "Quicknotes" }

                form hx-post="/notes"
                     hx-target="#notes-list"
                     hx-swap="afterbegin"
                     "hx-on::after-request"="this.reset()"
                     class="flex gap-2" {
                    input type="text"
                          name="body"
                          placeholder="Write a note..."
                          required
                          class="input flex-1";
                    button type="submit" class="btn" { "Save" }
                }

                section id="notes-list" class="space-y-2" {
                    @for note in &notes {
                        article id=(format!("note-{}", note.id)) class="card p-3" {
                            p class="text-sm" { (note.body) }
                            p class="text-xs text-muted-foreground mt-1" { (note.created_at) }
                        }
                    }
                }
            }
        },
    ))
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    #[tokio::test]
    async fn renders_home_page() {
        let app = crate::test_app().await;
        let res = app.get("/").await;
        assert_eq!(res.status, StatusCode::OK);
        assert!(res.text().contains("Quicknotes"));
    }
}
```

Look closely at three details in this file:

1. `ctx.db.reader()` runs the `SELECT` on the 16-connection read-only SQLite WAL pool.
2. `html::document(...)` loads Basecoat UI, HTMX 2, SSE, Idiomorph, Alpine.js 3, and your compiled Tailwind stylesheet from `/_slabs/vendor/` and `/assets/{hash}/...`.
3. `#[cfg(test)] mod tests` boots an isolated in-memory SQLite database via `crate::test_app().await`.

## Write a slab to create a note

Create `slabs/notes/create_note.rs`. It validates form input, generates a prefixed ULID with `id::new("nte")`, inserts the row inside an explicit `BEGIN IMMEDIATE` transaction, and returns an HTML fragment for HTMX to prepend to `#notes-list`.

```rust
use axum::{extract::State, http::StatusCode, Form};
use chrono::Utc;
use serde::Deserialize;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::post("/notes", handle)
        .name("notes.create_note")
        .summary("Insert a note and return an HTML fragment")
}

#[derive(Debug, Deserialize)]
pub struct Input {
    pub body: String,
}

async fn handle(
    State(ctx): State<AppCtx>,
    Form(input): Form<Input>,
) -> SlabResult<(StatusCode, Markup)> {
    let body = input.body.trim().to_string();
    if body.is_empty() {
        return Err(SlabError::validation("body", "note body cannot be blank"));
    }

    let note_id = id::new("nte");
    let now = Utc::now().to_rfc3339();

    let mut tx = ctx.db.begin().await?;
    sqlx::query("INSERT INTO notes (id, body, created_at) VALUES (?, ?, ?)")
        .bind(&note_id)
        .bind(&body)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let fragment = maud! {
        article id=(format!("note-{note_id}")) class="card p-3" {
            p class="text-sm" { (body) }
            p class="text-xs text-muted-foreground mt-1" { (now) }
        }
    };

    Ok((StatusCode::CREATED, fragment))
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    #[tokio::test]
    async fn creates_note_and_rejects_blank_input() {
        let app = crate::test_app().await;

        let bad = app.post_form("/notes", &[("body", "   ")]).await;
        assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

        let created = app.post_form("/notes", &[("body", "Ship Slabs")]).await;
        assert_eq!(created.status, StatusCode::CREATED);
        assert!(created.text().contains("Ship Slabs"));

        let list = app.get("/").await;
        assert!(list.text().contains("Ship Slabs"));
    }
}
```

## Format, test, and run the server

Format both `src/` and the auto-discovered `slabs/` directory, then run the test suite:

```bash
slabs fmt
mise exec -- cargo nextest run
```

Compile Tailwind CSS and start the live development server:

```bash
slabs dev
```

Visit `http://127.0.0.1:3000`. Submit a note, see HTMX prepend it without a full page reload, and inspect `http://127.0.0.1:3000/_slabs/manifest` to view the JSON route manifest for your app.

## What you learned

- `slabs-build` discovers every `.rs` file in `slabs/<feature>/` automatically without a central route registry.
- `ctx.db.reader()` handles concurrent reads, while `ctx.db.begin().await?` opens a `BEGIN IMMEDIATE` write transaction.
- Every slab carries its own input validation, SQL, HTML template, and isolated `#[tokio::test]` tests.

Next, follow [Add live updates with SSE, HTMX, and Idiomorph](/docs/tutorials/realtime-htmx-sse) to push real-time DOM updates to connected browsers.
