# Sign up and settings

Extend the `store` app from [Create a store](create-a-store.md) with user registration, Argon2id password authentication, session cookies, profile settings with signed flash banners, and admin-only product management.

## 1. Add the `users` migration

Generate a new UTC-timestamped migration:

```bash
slabs new migration create_users
```

Add the `users` table with a unique lowercase email index and a `role` column (`member` or `admin`):

```sql
CREATE TABLE IF NOT EXISTS users (
    id TEXT PRIMARY KEY NOT NULL,
    email TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT 'member' CHECK (role IN ('member', 'admin')),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_users_email ON users (email);
```

Apply the migration and refresh `schema.sql`:

```bash
DATABASE_URL="sqlite://store.db?mode=rwc" slabs db migrate
```

## 2. Register users and issue a session atomically

Create `slabs/auth/sign_up.rs`. Hash the password asynchronously with `ctx.auth.hash_password` (Argon2id offloaded to `spawn_blocking`), rate-limit the endpoint, and create the user and session inside a single `BEGIN IMMEDIATE` transaction:

```rust
use axum::{extract::State, http::StatusCode, Form};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use slabs::prelude::*;
use sqlx::types::chrono::Utc;

pub fn slab() -> SlabDef {
    SlabDef::post("/sign-up", handle)
        .name("auth.sign_up")
        .summary("Register a user account and start a session")
        .public()
}

#[derive(Debug, Deserialize)]
pub struct Input {
    pub email: String,
    pub display_name: String,
    pub password: String,
}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    Form(input): Form<Input>,
) -> SlabResult<(StatusCode, CookieJar)> {
    let email = input.email.trim().to_lowercase();
    let display_name = input.display_name.trim().to_string();

    ctx.rate_limit
        .check(&format!("auth:signup:{email}"), 5, 300)?;

    let mut v = Validate::new();
    v.email("email", &email);
    v.required("display_name", &display_name);
    v.min_len("password", &input.password, 10);
    v.finish()?;

    let user_id = id::new("usr");
    let password_hash = ctx.auth.hash_password(&input.password).await?;
    let now = Utc::now().to_rfc3339();

    let mut tx = ctx.db.begin().await?;
    let existing_count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users")
        .fetch_one(&mut *tx)
        .await?;
    let role = if existing_count.0 == 0 {
        "admin"
    } else {
        "member"
    };

    sqlx::query(
        "INSERT INTO users (id, email, display_name, password_hash, role, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&user_id)
    .bind(&email)
    .bind(&display_name)
    .bind(&password_hash)
    .bind(role)
    .bind(&now)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    let (_session, cookie) = ctx
        .auth
        .create_session_in_tx(&mut tx, &user_id, role, 30)
        .await?;
    tx.commit().await?;

    Ok((StatusCode::CREATED, jar.add(cookie)))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn promotes_first_user_to_admin_and_sets_session_cookie() {
        let app = crate::test_app().await;
        let res = app
            .post_form_with_cookie(
                "/sign-up",
                "",
                "email=owner%40example.com&display_name=Store+Owner&password=correct-horse-battery",
            )
            .await;
        res.assert_created();
        assert!(res.session_cookie().is_some());
    }
}
```

Add `slabs/auth/sign_in.rs` (marked `.public()`) using `ctx.auth.verify_password_constant_time(&input.password, stored_hash.as_deref()).await?` so callers cannot enumerate registered emails by timing responses, and `slabs/auth/sign_out.rs` calling `ctx.auth.require_session(&jar).await?` followed by `ctx.auth.destroy_session(&jar).await?`.

## 3. Lock down product writes to admins

In `slabs/products/create_product.rs`, `update_product.rs`, and `delete_product.rs`, import `use axum_extra::extract::CookieJar;`, remove `.public()`, and add an explicit line-1 admin guard:

```rust
use axum_extra::extract::CookieJar;

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    Form(input): Form<Input>,
) -> SlabResult<(StatusCode, Markup)> {
    let _admin = ctx.auth.require_admin(&jar).await?;
    // ... existing validation and transaction ...
}
```

Update the co-located test in `slabs/products/create_product.rs` (and pass an admin cookie in your `update_product.rs` and `delete_product.rs` tests) to verify that anonymous callers receive `401 Unauthorized`, regular members receive `403 Forbidden`, and admins succeed:

```rust
let app = crate::test_app().await;
app.post_form_with_cookie("/products", "", "name=Mug&price_cents=1200")
    .await
    .assert_unauthorized();

let member = app.acting_as("usr_member", "member").await;
app.post_form_with_cookie("/products", &member, "name=Mug&price_cents=1200")
    .await
    .assert_forbidden();

let admin = app.acting_as("usr_admin", "admin").await;
app.post_form_with_cookie("/products", &admin, "name=Mug&price_cents=1200")
    .await
    .assert_created();
```

## 4. Build profile settings with signed flash banners

Create `slabs/settings/show_settings.rs` and `slabs/settings/update_profile.rs`. Both slabs call `ctx.auth.require_session(&jar).await?` on line 1 and scope updates strictly to `WHERE id = ?` bound to `session.user_id`:

```rust
// slabs/settings/update_profile.rs
use axum::{extract::State, response::Response, Form};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use slabs::prelude::*;
use sqlx::types::chrono::Utc;

pub fn slab() -> SlabDef {
    SlabDef::post("/settings/profile", handle)
        .name("settings.update_profile")
        .summary("Update the signed-in user's display name")
}

#[derive(Debug, Deserialize)]
pub struct Input {
    pub display_name: String,
}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    Form(input): Form<Input>,
) -> SlabResult<Response> {
    let session = ctx.auth.require_session(&jar).await?;
    let display_name = input.display_name.trim().to_string();
    if display_name.is_empty() || display_name.len() > 80 {
        return Err(SlabError::validation(
            "display_name",
            "Display name must be 1 to 80 characters",
        ));
    }

    let now = Utc::now().to_rfc3339();
    let mut tx = ctx.db.begin().await?;
    sqlx::query("UPDATE users SET display_name = ?, updated_at = ? WHERE id = ?")
        .bind(&display_name)
        .bind(&now)
        .bind(&session.user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    Ok(htmx::flash_redirect(
        &ctx.auth,
        jar,
        "/settings",
        &Flash::success("Profile updated."),
    ))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn requires_session_to_update_profile() {
        let app = crate::test_app().await;
        app.post_form_with_cookie("/settings/profile", "", "display_name=Ada")
            .await
            .assert_unauthorized();
    }
}
```

In `slabs/settings/show_settings.rs`, call `let (jar, flash) = htmx::take_flash(&ctx.auth, jar);`, return `(jar, page)` so Axum clears the one-shot flash cookie, and render `(html::flash_banner(flash.as_ref()))` above the form.

## 5. Audit auth contracts with `slabs manifest`

Run `slabs fmt` and `slabs check` first. If your project is tracked in Git with a commit from Tutorial 1, run the manifest diff gate to confirm every route has an explicit auth contract and zero unintended auth downgrades (otherwise run `slabs manifest` without `--diff` to inspect all routes):

```bash
slabs fmt
slabs check --no-docs --strict-explain
slabs manifest --diff HEAD --fail-on-auth-downgrade
```

Next, continue to [User wishlists](user-wishlists.md) to add user-owned wishlists and shareable public links.
