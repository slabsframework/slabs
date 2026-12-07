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

## 2. Register, sign in, and sign out

Create `slabs/auth/sign_up.rs`. Parse the form body with `SlabForm`, hash the password asynchronously with `ctx.auth.hash_password` (Argon2id offloaded to `spawn_blocking`), rate-limit the endpoint, check the password length with `Validate::password_len` (which keeps leading and trailing spaces), reject duplicate emails with `409 Conflict`, stamp timestamps with `ctx.clock.now_rfc3339()`, and create the user and session inside a single `BEGIN IMMEDIATE` transaction:

```rust
use axum::{extract::State, http::StatusCode};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use slabs::prelude::*;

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
    SlabForm(input): SlabForm<Input>,
) -> SlabResult<(StatusCode, CookieJar)> {
    let email = input.email.trim().to_lowercase();
    let display_name = input.display_name.trim().to_string();

    ctx.rate_limit
        .check(&format!("auth:signup:{email}"), 5, 300)?;

    let mut v = Validate::new();
    v.email("email", &email);
    v.required("display_name", &display_name);
    v.password_len("password", &input.password, 10, ctx.auth.max_password_chars());
    v.finish()?;

    let user_id = id::new("usr");
    let password_hash = ctx.auth.hash_password(&input.password).await?;
    let now = ctx.clock.now_rfc3339();

    let mut tx = ctx.db.begin().await?;
    let duplicate: Option<(String,)> = sqlx::query_as("SELECT id FROM users WHERE email = ?")
        .bind(&email)
        .fetch_optional(&mut *tx)
        .await?;
    if duplicate.is_some() {
        return Err(SlabError::conflict(
            "an account with that email already exists",
        ));
    }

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
    use axum::http::StatusCode;

    #[tokio::test]
    async fn promotes_first_user_to_admin_and_rejects_duplicate_email() {
        let app = crate::test_app().await;

        let first = app
            .post_form(
                "/sign-up",
                "email=owner%40example.com&display_name=Store+Owner&password=correct-horse-battery",
            )
            .await;
        first.assert_created();
        assert!(first.session_cookie().is_some());

        let dup = app
            .post_form(
                "/sign-up",
                "email=owner%40example.com&display_name=Duplicate&password=correct-horse-battery",
            )
            .await;
        dup.assert_status(StatusCode::CONFLICT);

        let second = app
            .post_form(
                "/sign-up",
                "email=member%40example.com&display_name=Shopper&password=another-strong-password",
            )
            .await;
        second.assert_created();

        let roles: Vec<(String, String)> =
            sqlx::query_as("SELECT email, role FROM users ORDER BY created_at ASC")
                .fetch_all(app.ctx.db.reader())
                .await
                .expect("read user roles");
        assert_eq!(
            roles,
            vec![
                ("owner@example.com".to_string(), "admin".to_string()),
                ("member@example.com".to_string(), "member".to_string()),
            ]
        );
    }
}
```

Next, create `slabs/auth/sign_in.rs`. Parse credentials with `SlabForm` and use `ctx.auth.verify_password_constant_time` so callers cannot enumerate registered emails by timing responses:

```rust
use axum::{extract::State, http::StatusCode};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::post("/sign-in", handle)
        .name("auth.sign_in")
        .summary("Authenticate with email and password")
        .public()
}

#[derive(Debug, Deserialize)]
pub struct Input {
    pub email: String,
    pub password: String,
}

#[derive(sqlx::FromRow)]
struct UserAuthRow {
    id: String,
    role: String,
    password_hash: String,
}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    SlabForm(input): SlabForm<Input>,
) -> SlabResult<(StatusCode, CookieJar)> {
    let email = input.email.trim().to_lowercase();
    ctx.rate_limit
        .check(&format!("auth:signin:{email}"), 10, 300)?;

    let user: Option<UserAuthRow> =
        sqlx::query_as("SELECT id, role, password_hash FROM users WHERE email = ?")
            .bind(&email)
            .fetch_optional(ctx.db.reader())
            .await?;

    let valid = ctx
        .auth
        .verify_password_constant_time(
            &input.password,
            user.as_ref().map(|u| u.password_hash.as_str()),
        )
        .await?;

    let Some(user) = user.filter(|_| valid) else {
        return Err(SlabError::unauthorized("invalid email or password"));
    };

    let mut tx = ctx.db.begin().await?;
    let (_session, cookie) = ctx
        .auth
        .create_session_in_tx(&mut tx, &user.id, &user.role, 30)
        .await?;
    tx.commit().await?;

    Ok((StatusCode::OK, jar.add(cookie)))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn signs_in_with_valid_password_and_rejects_wrong_password() {
        let app = crate::test_app().await;

        app.post_form(
            "/sign-up",
            "email=ada%40example.com&display_name=Ada&password=correct-horse-battery",
        )
        .await
        .assert_created();

        app.post_form(
            "/sign-in",
            "email=ada%40example.com&password=wrong-password",
        )
        .await
        .assert_unauthorized();

        let ok = app
            .post_form(
                "/sign-in",
                "email=ada%40example.com&password=correct-horse-battery",
            )
            .await;
        ok.assert_ok();
        assert!(ok.session_cookie().is_some());
    }
}
```

Create `slabs/auth/sign_out.rs` to revoke the session row and clear the browser cookie:

```rust
use axum::{extract::State, http::StatusCode};
use axum_extra::extract::CookieJar;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::post("/sign-out", handle)
        .name("auth.sign_out")
        .summary("Sign out and revoke the active session")
}

async fn handle(State(ctx): State<AppCtx>, jar: CookieJar) -> SlabResult<(StatusCode, CookieJar)> {
    let _session = ctx.auth.require_session(&jar).await?;
    let removal = ctx.auth.destroy_session(&jar).await?;
    Ok((StatusCode::NO_CONTENT, jar.add(removal)))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn revokes_session_on_sign_out() {
        let app = crate::test_app().await;

        app.post_empty_with_cookie("/sign-out", "")
            .await
            .assert_unauthorized();

        let cookie = app.acting_as("usr_ada", "member").await;
        app.post_empty_with_cookie("/sign-out", &cookie)
            .await
            .assert_no_content();

        app.post_empty_with_cookie("/sign-out", &cookie)
            .await
            .assert_unauthorized();
    }
}
```

## 3. Lock down product writes to admins

In `slabs/products/create_product.rs`, `slabs/products/update_product.rs`, and `slabs/products/delete_product.rs`, import `use axum_extra::extract::CookieJar;`, remove `.public()`, and add `let _admin = ctx.auth.require_admin(&jar).await?;` on line 1 of `handle`:

```rust
// slabs/products/create_product.rs
use axum::{extract::State, http::StatusCode};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::post("/products", handle)
        .name("products.create_product")
        .summary("Create a product and return its catalog card")
}

#[derive(Debug, Deserialize)]
pub struct Input {
    pub name: String,
    pub price_cents: i64,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub inventory_count: i64,
}

async fn handle(
    State(ctx): State<AppCtx>,
    jar: CookieJar,
    SlabForm(input): SlabForm<Input>,
) -> SlabResult<(StatusCode, Markup)> {
    let _admin = ctx.auth.require_admin(&jar).await?;

    let name = input.name.trim().to_string();
    let description = input.description.trim().to_string();

    let mut v = Validate::new();
    v.required("name", &name);
    v.max_len("name", &name, 140);
    v.check(
        "price_cents",
        input.price_cents >= 0,
        "Price must be non-negative",
    );
    v.check(
        "inventory_count",
        input.inventory_count >= 0,
        "Inventory must be non-negative",
    );
    v.finish()?;

    let product_id = id::new("prd");
    let now = ctx.clock.now_rfc3339();

    let mut tx = ctx.db.begin().await?;
    sqlx::query(
        "INSERT INTO products (id, name, description, price_cents, inventory_count, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&product_id)
    .bind(&name)
    .bind(&description)
    .bind(input.price_cents)
    .bind(input.inventory_count)
    .bind(&now)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let card = maud! {
        article id=(format!("product-{product_id}")) class="card p-4 flex flex-wrap items-center justify-between gap-2" {
            a href=(crate::routes::products::show_product(&product_id)) class="font-semibold hover:underline" { (name) }
            span class="text-sm text-muted-foreground" {
                (format!("${:.2} ({} in stock)", input.price_cents as f64 / 100.0, input.inventory_count))
            }
        }
    };

    Ok((StatusCode::CREATED, card))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn enforces_admin_guard_and_creates_product() {
        let app = crate::test_app().await;

        app.post_form("/products", "name=Mug&price_cents=1200")
            .await
            .assert_unauthorized();

        let member = app.acting_as("usr_member", "member").await;
        app.post_form_with_cookie("/products", &member, "name=Mug&price_cents=1200")
            .await
            .assert_forbidden();

        let admin = app.acting_as("usr_admin", "admin").await;
        app.post_form_with_cookie("/products", &admin, "name=%20%20%20&price_cents=1200")
            .await
            .assert_unprocessable();

        app.post_form_with_cookie("/products", &admin, "name=Cast+Iron+Mug&price_cents=2400")
            .await
            .assert_created()
            .assert_contains("Cast Iron Mug");
    }
}
```

Apply the same change to `slabs/products/update_product.rs` and `slabs/products/delete_product.rs`: remove `.public()`, add `jar: CookieJar` and `let _admin = ctx.auth.require_admin(&jar).await?;`, and pass `&admin` from `app.acting_as("usr_admin", "admin").await` in their co-located tests (also asserting `assert_unauthorized()` for anonymous callers and `assert_forbidden()` for `member` callers).

## 4. Build profile settings with signed flash banners

Create `slabs/settings/show_settings.rs` to load the signed-in user's profile, consume any one-shot signed flash cookie with `htmx::take_flash`, render with `html::Page` forwarding `ctx.config.default_theme`, and return `(jar, page)` so Axum clears the flash cookie:

```rust
use axum::extract::State;
use axum_extra::extract::CookieJar;
use slabs::prelude::*;

pub fn slab() -> SlabDef {
    SlabDef::get("/settings", handle)
        .name("settings.show_settings")
        .summary("Render the signed-in user's profile settings page")
}

#[derive(sqlx::FromRow)]
struct UserProfile {
    email: String,
    display_name: String,
}

async fn handle(State(ctx): State<AppCtx>, jar: CookieJar) -> SlabResult<(CookieJar, Markup)> {
    let session = ctx.auth.require_session(&jar).await?;
    let (jar, flash) = htmx::take_flash(&ctx.auth, jar);

    let profile: UserProfile = sqlx::query_as("SELECT email, display_name FROM users WHERE id = ?")
        .bind(&session.user_id)
        .fetch_optional(ctx.db.reader())
        .await?
        .ok_or_else(|| SlabError::not_found("user not found"))?;

    let page = html::Page::new(
        "Settings",
        maud! {
            main class="mx-auto w-full max-w-xl px-4 sm:px-6 py-6 sm:py-10 space-y-6" {
                h1 class="text-2xl font-bold" { "Account settings" }
                (html::flash_banner(flash.as_ref()))
                p class="text-sm text-muted-foreground" { (profile.email) }
                form method="post" action="/settings/profile" class="card p-4 space-y-4" {
                    label class="block space-y-1" {
                        span class="text-sm font-medium" { "Display name" }
                        input type="text" name="display_name" value=(profile.display_name) required class="input w-full";
                    }
                    button type="submit" class="btn w-full sm:w-auto" { "Save profile" }
                }
            }
        },
    )
    .theme(ctx.config.default_theme)
    .stylesheets(&ctx.assets.stylesheet_urls())
    .scripts(&ctx.assets.behavior_urls())
    .render();

    Ok((jar, page))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn renders_signed_in_user_profile() {
        let app = crate::test_app().await;
        app.get("/settings").await.assert_unauthorized();

        let sign_up = app
            .post_form(
                "/sign-up",
                "email=grace%40example.com&display_name=Grace+Hopper&password=correct-horse-battery",
            )
            .await;
        sign_up.assert_created();
        let cookie = sign_up.session_cookie().expect("session cookie");

        app.get_with_cookie("/settings", &cookie)
            .await
            .assert_ok()
            .assert_contains("Grace Hopper");
    }
}
```

Next, create `slabs/settings/update_profile.rs`. Parse the form body with `SlabForm`, stamp `updated_at` with `ctx.clock.now_rfc3339()`, scope the `UPDATE` strictly to `WHERE id = ?` bound to `session.user_id`, and redirect to `crate::routes::settings::show_settings()` with a signed flash banner:

```rust
use axum::{extract::State, response::Response};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use slabs::prelude::*;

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
    SlabForm(input): SlabForm<Input>,
) -> SlabResult<Response> {
    let session = ctx.auth.require_session(&jar).await?;
    let display_name = input.display_name.trim().to_string();
    if display_name.is_empty() || display_name.len() > 80 {
        return Err(SlabError::validation(
            "display_name",
            "Display name must be 1 to 80 characters",
        ));
    }

    let now = ctx.clock.now_rfc3339();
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
        crate::routes::settings::show_settings(),
        &Flash::success("Profile updated."),
    ))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn updates_profile_and_redirects_with_flash() {
        let app = crate::test_app().await;

        app.post_form("/settings/profile", "display_name=Ada")
            .await
            .assert_unauthorized();

        let sign_up = app
            .post_form(
                "/sign-up",
                "email=ada%40example.com&display_name=Ada&password=correct-horse-battery",
            )
            .await;
        sign_up.assert_created();
        let cookie = sign_up.session_cookie().expect("session cookie");

        app.post_form_with_cookie("/settings/profile", &cookie, "display_name=Ada+Lovelace")
            .await
            .assert_redirect("/settings");

        app.get_with_cookie("/settings", &cookie)
            .await
            .assert_ok()
            .assert_contains("Ada Lovelace");
    }
}
```

## 5. Audit auth contracts with `slabs manifest`

Run `slabs fmt` and `slabs check` first. If your project is tracked in Git with a commit from Tutorial 1, run the manifest diff gate to confirm every route has an explicit auth contract and zero unintended auth downgrades (otherwise run `slabs manifest` without `--diff` to inspect all routes):

```bash
slabs fmt
slabs check --no-docs --strict-explain
slabs manifest --diff HEAD --fail-on-auth-downgrade
```

Next, continue to [User wishlists](user-wishlists.md) to add user-owned wishlists and shareable public links.
