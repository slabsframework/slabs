# Changelog

All notable changes to Slabs are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.22.2] - 2026-12-23

### Added

- **Per-purpose magic link settings (`slabs-auth`):** Added `Auth::issue_magic_link_with` and `slabs::MagicLinkOptions` (`ttl_minutes`, `max_attempts`, `lockout_minutes`) so apps can give each purpose its own expiry, attempt budget, and lockout window. `issue_magic_link` keeps its signature and uses the defaults (15 minutes, 5 attempts, 15 minutes).

### Fixed

- **Magic link lockout survives restarts (`slabs-auth`, `slabs-db`):** Moved the failed-attempt count from process memory onto `slabs_magic_links` rows (`failed_attempts`, `max_attempts`, `lockout_secs`, `failures_reset_at`, added in place on boot). The 5-per-15-minutes lockout now holds across deploys, restarts, and machines that share the database, counts parallel guesses inside one `BEGIN IMMEDIATE` transaction, and carries over when a new code is issued. Wrong codes for an email with no pending code are no longer counted, since there is nothing to guess. Hourly housekeeping and `Auth::revoke_magic_links_in_tx` keep a locked row until its window ends; revoking expires the code instead.

### Changed

- **Pinned build tooling (`slabs-cli`):** Generated CI workflows pin `taiki-e/install-action` v2.91.7, and generated Dockerfiles use the `lukemathwalker/cargo-chef:0.1.79-rust-1.100.1-slim-bookworm` builder image.

## [0.22.1] - 2026-12-17

### Fixed

- **Helper file filtering in `slabs list` and Fly BuildKit mirror (`slabs-cli`):** Skipped `_`-prefixed helper files in `slabs list` to match compile-time discovery, and configured `slabs deploy init --target fly` to mirror BuildKit base pulls cleanly.
- **Security guidance topic pointers (`slabs-cli`):** Pointed the `master-key-reuse` scanner hint and CSRF downgrade manifest diff hint at the new `csrf-and-rate-limits` bundled docs topic.

### Changed

- **Homepage, documentation redesign, and sidebar IA (`site/`, `docs/`, `crates/slabs/docs/`):** Redesigned the homepage and mdBook theme with a unified visual identity, folded `Introduction` into `Getting Started`, split `Security` into `Authentication` and `CSRF, signing, and rate limits` so every collapsible sidebar section groups multiple focused pages, and synced bundled offline docs and `llms.txt` exports.

## [0.22.0] - 2026-12-16

### Added

- **Markdown plain-text helpers and OOB upserts (`slabs-html`):** Added `html::markdown_to_plain_text`, `html::markdown_excerpt`, and `htmx::oob_upsert` so apps can strip Markdown into plain text or word-boundary excerpts (for RSS feeds, meta descriptions, and FTS5 snippets) and emit idempotent HTMX out-of-band upserts across HTTP and SSE responses without duplicating DOM nodes.
- **Streaming passive image magic-byte validation (`slabs-storage`):** Added `sniff_image_content_type`, `verify_image_magic_bytes`, `Storage::put_image_stream`, `Storage::put_scoped_image_stream`, and `ScopedStorage::put_image_stream` to validate PNG, JPEG, WebP, and GIF magic bytes while streaming uploads and reject active or spoofed content types.
- **Unknown `SLABS_*` static scanner rule and Tailwind v4 layer check (`slabs-cli`):** Added `[security]` rule `unknown-slabs-env` to catch references to unregistered `SLABS_*` environment variables at `slabs check` time, and added a `slabs doctor` warning when unlayered component class rules appear alongside `@import "tailwindcss"` in `assets/input.css`.

### Changed

- **Hardened CLI scaffolds and skills (`slabs-cli`, `skills/`):** Updated the `slabs new app` service worker template to await `clients.claim()` inside `waitUntil`, handle offline vendor revalidation without unhandled rejections, render a light/dark offline page, and guard push JSON parsing against arrays. Updated `slabs new bug-report` to delegate image validation to `slabs::storage::verify_image_magic_bytes` and include a referer sanitization regression test. Refreshed bundled `review-slab` and `build-ui/references/forms.md` skills.
- **Documentation and homepage polish (`docs/`, `site/`, `README.md`):** Clarified `slabs_db::fts5_query` handling for empty vs. quote-only search input, tightened README and guide prose, and updated homepage layout and Beacon Probes example counts (`57 slabs, 3 jobs`).

## [0.21.5] - 2026-12-16

### Changed

- `Auth::issue_magic_link` now generates six numeric digits to improve code recognition in Gmail and mobile autofill. Keep codes as strings to preserve leading zeros. The five-attempt limit per 15 minutes is unchanged.

## [0.21.4] - 2026-12-15

### Added

- Exposed `htmx::wants_html(&headers)` in `slabs-html` and reused it in `slabs-http`'s static error-page middleware so browser form slabs can match the exact `Accept` negotiation predicate and return a flash redirect or inline HTML error while keeping JSON `SlabError` responses for API callers.

### Changed

- Documented browser form error handling with `htmx::wants_html` in `basics/html-and-frontend.md`, `skills/build-ui/references/forms.md`, and `skills/review-slab/SKILL.md`.
- Updated the Beacon Probes slab count on the homepage (`78 slabs, 4 jobs`).

## [0.21.3] - 2026-12-15

### Changed

- Trimmed documentation guides in `docs/src/` and the bundled offline docs (`slabs docs read`) by 46 percent, removing repeated framework pitches and rule dumps while preserving every API, flag, and runnable example.
- Moved walkthrough tutorials under `## Optional` in `docs/llms.txt` and excluded them from `docs/llms-full.txt` so agents get core guides and reference facts without 5,500 words of tutorial code.
- Rewrote the homepage (`site/`) with real slab code first, direct prose, >= 4.99:1 WCAG AA contrast across light and dark modes, reduced-motion support, and accessible copy announcements.
- Polished the documentation theme (`docs/theme/custom.css`) with >= 4.99:1 contrast, a 68ch reading measure for prose, restored `:focus-visible` outlines, horizontal mobile table scrolling, and reduced-motion opt-outs.

## [0.21.2] - 2026-12-15

### Changed

- The `verify-workflow` and `review-slab` skills now check for lost properties when replacing a workflow model. Rung 3 workflows keep both production-backed Stateright exploration and SQLite conformance.

### Fixed

- The bundled HTMX SSE extension releases connections when navigating away and restores subscriptions when Back or Forward revives a cached page. The connection element emits `slabs:sse-restored` after reopening so apps can refresh missed updates.
- `slabs verify ui` now reports incomplete browser runs and exits nonzero when Bombadil reaches the time limit while waiting for its driver, even if Bombadil exits successfully. Slabs keeps the trace for diagnosis.

## [0.21.1] - 2026-12-15

### Security

- `slabs-mail` now requires `lettre` 0.11.26 or later to address [RUSTSEC-2026-0669](https://rustsec.org/advisories/RUSTSEC-2026-0669.html). Upgrading Slabs brings the SMTP command injection fix to apps that still lock an earlier version.

### Changed

- The `verify-workflow` skill and offline guide show how to share transition rules across slab folders, test the production rules directly, and decide when a workflow needs a separate liveness check. Run `slabs skills sync` with the updated CLI to refresh existing apps.
- The workspace lockfile replaces the yanked Serde 1.0.229 packages with 1.0.230.
- Generated CI and framework workflows use `taiki-e/install-action` v2.91.2.

## [0.21.0] - 2026-12-11

This release brings Slabs' Stateright + live-SQLite formal verification workflow to application builders without adding a runtime dependency, CLI wrapper, or separate specification language.

### Added

- **App-level workflow verification skill (`skills/verify-workflow/SKILL.md`, `slabs-cli`):**
  - Bundles `verify-workflow` as the eighth framework-owned skill installed by `slabs new app` and kept current by `slabs skills sync` (`.agents/skills/verify-workflow/SKILL.md` and `.claude/skills` symlink).
  - Guides humans and coding agents through a four-rung verification ladder (`types/SQL` -> `proptest` -> `Stateright + SQLite conformance` -> `Kani`), pure `apply(state, cmd)` transition core extraction in the owning slab or feature-local `slabs/<feature>/_state.rs`, bounded Stateright models (`always` / `sometimes` / `eventually`), real-SQLite trace-equivalence conformance tests, and real-bug vs. model-drift triage.
  - Updated `review-slab` to check that multi-step state machines and concurrent write races carry Stateright + SQLite conformance coverage.
- **Worked workflow verification guide and compiled test example (`docs/`, `slabs-framework`):**
  - Added [`digging-deeper/workflow-verification.md`](docs/src/digging-deeper/workflow-verification.md) (available offline via `slabs docs read workflow-verification`) and a runnable order payment/cancellation/refund suite in `crates/slabs/tests/workflow_verification_example.rs`.
- **Optimistic Offline Lock formal model and WAL split-pool conformance (`slabs-db`, `docs/`):**
  - Added exhaustive Stateright model checking and in-memory + WAL split-pool SQLite conformance tests for Principle 3 Optimistic Offline Locking in `crates/slabs-db/tests/formal_optimistic_lock_model.rs`, and clarified versioned `DELETE` guards and same-transaction `&mut *tx` 404-vs-409 existence checks in `transactions-and-jobs.md`.

### Changed

- **Refreshed GitHub Action pins (`slabs-cli`, `.github/workflows/`):** Updated `dtolnay/rust-toolchain` (`stable`) and `taiki-e/install-action` (`v2.91.0`) in generated CI templates and workspace workflows.

## [0.20.0] - 2026-12-08

This release sharpens Slabs around its core principles: upstreaming high-value multi-tenant, security, and operational invariants discovered in production reference apps while removing redundant twin APIs, hidden callbacks, and app-specific convenience helpers.

### Added

- **Scoped & transactional personal access tokens (`slabs-db`, `slabs-auth`, `slabs-http`, `slabs-framework`):**
  - `slabs_access_tokens` gains a nullable `scope TEXT` column (`idx_slabs_access_tokens_scope`), upgraded idempotently in `Db::init_system_tables`.
  - `Principal` and `AccessTokenIssued` now carry `scope: Option<String>` (always `None` for cookie sessions and unscoped tokens).
  - Added `AccessTokenRecord`, `IssueAccessTokenOptions` (`scope`, `ttl_days`, `max_active_for_user`), `Auth::issue_access_token_in_tx` (with atomic per-user active token cap returning `409 Conflict`), `Auth::list_access_tokens`, `Auth::get_access_token`, `Auth::rename_access_token_in_tx`, `Auth::revoke_access_token_in_tx`, `Auth::revoke_access_tokens_for_scope_in_tx`, and `Auth::revoke_user_access_tokens_for_scope_in_tx`.
  - Added `Auth::scoped(scope) -> ScopedAuth` and wired `pub auth: ScopedAuth` onto `ScopedCtx` (`ctx.scoped("org:123").auth`), matching `cache`, `realtime`, `webhooks`, and `storage`.
- **HTMX header-based action tokens (`slabs-html`, `slabs-framework`, `slabs-cli`):** Added `ACTION_TOKEN_HEADER` (`"x-csrf-token"`), `htmx::action_token_headers(&ctx.auth, &session.id, &Method::POST, "/path")` (returns JSON for `hx-headers`), and `html::verify_action_token_header(&ctx.auth, &session.id, &Method::POST, uri.path(), &headers)`. `slabs manifest` recognizes `verify_action_token_header(` alongside `verify_action_token(`.
- **OOM-safe production defaults in generated `Dockerfile` and `fly.toml` (`slabs-cli`):**
  - `slabs new app` now sets `ENV MALLOC_ARENA_MAX=2` and `ENV MALLOC_MMAP_THRESHOLD_=1048576` in the runtime image so glibc returns Argon2id 19 MiB scratch arenas to the OS immediately instead of bloating RSS under concurrency.
  - `slabs deploy init --target fly` now emits `[[vm]] size = "shared-cpu-1x" memory = "512mb"` in `fly.toml` (256 MB VMs OOM under concurrent Argon2id hashes).
- **Anti-rollback guard in generated Fly.io deploy workflow (`slabs-cli`):** `slabs deploy init --target fly` checks out with `fetch-depth: 0` and inspects the currently deployed image SHA (`flyctl image show`) before building; if production already runs the target commit or a descendant (`git merge-base --is-ancestor`), queued runs skip cleanly instead of rolling back.
- **Noindex & canonical hygiene (`slabs-html`, `slabs-http`, `slabs-cli`):**
  - `Page::render` automatically suppresses `<link rel="canonical">` when `robots` is `Robots::NoIndex` or `Robots::NoIndexNoFollow`, preventing contradictory crawler directives by construction.
  - Built-in HTML error pages (`slabs-http`) and starter `public/{404,422,500}.html` templates now emit `<meta name="robots" content="noindex, nofollow">`, and error-page responses and `redirect_external` emit `X-Robots-Tag: noindex, nofollow`.
- **Single-line incident message sanitization (`slabs-db`):** `Incidents::record_with_outcome` strips control characters, collapses newlines and tabs into single spaces, and trims `error_message` before fingerprinting and persistence so multi-line upstream errors never fracture log lines or deduplication fingerprints.
- **Hardened `slabs new bug-report` scaffold (`slabs-cli`):** Generated bug-report slabs now use namespaced `check_in` limits, enforce a 250 MiB total `bug_report` storage budget via `ctx.storage.scope_usage_bytes("bug_report")`, clean up uploaded blobs if a later attachment or `incidents.record` fails, and reject protocol-relative (`//`) or backslash referer paths.
- **Expanded `build-ui` and `review-slab` skill recipes (`skills/`):** Added native `<dialog>` pitfalls (`:not(dialog)` card-trim rules, `overscroll-behavior: contain`, `prefers-reduced-motion: no-preference`, mobile bottom-sheet `<= 640px`) in `build-ui/references/dialogs.md`, an HTMX/Alpine flash toast recipe in `build-ui/references/live-updates.md`, and `check_in` + `verify_action_token_header` guidance in `review-slab/SKILL.md`.

### Changed

- **Breaking: Consolidated `htmx::flash_redirect` (`slabs-html`):** Removed `htmx::flash_redirect_for` and updated `htmx::flash_redirect` to take `&HeaderMap` (`htmx::flash_redirect(&ctx.auth, &headers, jar, location, &flash)`). It now always adapts to the request: `200 OK` + `HX-Redirect` for HTMX requests, `303 See Other` + `Location` for plain requests.
  - *Migration:* Rename `htmx::flash_redirect_for(...)` calls to `htmx::flash_redirect(...)`, and pass `&headers` to existing `htmx::flash_redirect(...)` calls.
- **Breaking: Trimmed `slabs::prelude::*` (`slabs-framework`):** Removed niche items `ReadOnlyMode`, `Sitemap`, `SitemapUrl`, `json_ld`, and `client_ip_with_header` from `slabs::prelude::*`. They remain available at top-level `slabs::*` (`slabs::Sitemap`, `slabs::SitemapUrl`, `slabs::ReadOnlyMode`, `slabs::json_ld`, `slabs::http::client_ip_with_header`).
- **Upstreaming scope gate (`AGENTS.md`):** Documented the three-part scope gate (*Invariant vs. convenience*, *One canonical API*, and *Config/prelude/CLI budget*) for evaluating future upstreamings.

### Removed

- **Breaking: Removed redundant twin APIs, hidden callbacks, and low-value convenience helpers:**
  - `slabs-cache`: Removed the single-process in-memory L1 cache tier (`set_memory`, `get_memory`, `set_memory_json`, `get_memory_json`, `delete_memory`, `with_max_memory_entries`, `DEFAULT_MAX_MEMORY_ENTRIES`). Use the SQLite WAL `Cache` / `ScopedCache` methods (`set`, `get`, `set_json`, `get_json`, `delete`) directly.
  - `slabs-html`: Removed `csrf_token` and `verify_csrf` (use `action_token` + `verify_action_token` or `htmx::action_token_headers` + `verify_action_token_header`). Removed `THEME_COOKIE_NAME`, `read_theme_cookie`, and `set_theme_cookie` (use `ctx.auth.sign_cookie` / `verify_cookie` directly in apps that want a theme switcher). Removed `email_cta`, `email_link`, `safe_email_url`, and `resolve_email_url` (`email_layout` and `safe_return_path` remain).
  - `slabs-http`: Removed `RobotsTxt` and `RobotsGroup` (render plain `text/plain` `robots.txt` directly in a slab; `Sitemap` and `SitemapUrl` remain). Removed `RateLimiter::check_pair` (call two explicit `check_in` lines).
  - `slabs-core` / `slabs-auth`: Removed `SLABS_MAX_PASSWORD_CHARS`, `DEFAULT_MAX_PASSWORD_CHARS`, `AppConfig::max_password_chars`, `AppConfig::with_max_password_chars`, and `Auth::max_password_chars` (`MAX_PASSWORD_BYTES = 1024` remains enforced on hashing and verification, and apps validate their own desired character cap with `Validate::password_len`).
  - `slabs-core` / `slabs-db` / `slabs-http`: Removed `SLABS_INCIDENT_NOTIFY_EMAIL`, `AppConfig::incident_notify_emails` / `with_incident_notify_email*`, and the hidden `Incidents::with_on_transition` callback. Incident webhooks (`SLABS_INCIDENT_WEBHOOK_URL`) remain built in and explicit; apps that want operator emails on user bug reports can enqueue a normal `jobs/` email job inside the bug-report slab.
  - `slabs-cli` / `skills/`: Removed the 760-line SEO crawler (`--skip-seo-check`) from `slabs verify ui` (`Page` now prevents `noindex` + `canonical` conflicts by construction). Removed `slabs verify model` and the `verify-model` skill (standard `cargo nextest run --test formal_*` or `slabs check` runs Stateright tests directly; Slabs now bundles 7 skills).

## [0.19.0] - 2026-12-07

### Added

- **`format_rfc3339` and `slabs::time` (`slabs-core`, `slabs-framework`):** `format_rfc3339(at)` formats any `OffsetDateTime` as the fixed-width UTC text Slabs stores, the way `Clock::now_rfc3339` formats the current time. A cutoff such as `format_rfc3339(ctx.clock.now() - Duration::days(30))` then compares correctly with stored timestamps. It is in the prelude. `slabs::time` re-exports the `time` crate that `Clock` uses, so date arithmetic needs no extra dependency.

### Changed

- **Framework-level maximum password length (`slabs-core`, `slabs-auth`, `slabs-http`):** `SLABS_MAX_PASSWORD_CHARS` (and `AppConfig::with_max_password_chars`, defaulting to `DEFAULT_MAX_PASSWORD_CHARS` = `128`, valid range `1..=MAX_PASSWORD_BYTES`) now caps the number of Unicode scalar characters `Auth::hash_password` will accept when creating or changing a password. Expose the active limit to `Validate::password_len` and HTML `maxlength` attributes with `ctx.auth.max_password_chars()`. `Auth::verify_password` and `Auth::verify_password_constant_time` continue to enforce only the fixed `MAX_PASSWORD_BYTES` (1024-byte) ceiling, so lowering the cap later never locks out existing accounts. Apps that want longer passwords at signup can raise `SLABS_MAX_PASSWORD_CHARS` up to `1024`.
- **Breaking: Slabs uses `time` in place of chrono (all crates):** RustSec lists chrono as unmaintained (RUSTSEC-2026-0543), so chrono is out of the dependency graph and out of the public API, and `deny.toml` no longer ignores the advisory. `Clock::now` returns a `time::OffsetDateTime` in UTC. `Clock::fixed` and `Clock::set` take one and convert any other offset to UTC. `SitemapUrl::lastmod` takes `impl Into<time::OffsetDateTime>`, which also accepts `time::UtcDateTime`. The workspace and the `Cargo.toml` that `slabs new app` writes turn on sqlx's `time` feature in place of `chrono`. Stored data needs no migration. Every timestamp Slabs writes keeps the same `YYYY-MM-DDTHH:MM:SS.ffffffZ` text, byte for byte, so rows written before and after the upgrade compare and sort together, and sqlx decodes the old rows into `OffsetDateTime`. To update an app:
  - In `Cargo.toml`, change `"chrono"` to `"time"` in the `sqlx` features. Import `time` types from `slabs::time`, which re-exports the crate, and drop the `chrono` dependency. If you use the `datetime!` or `format_description!` macros, depend on `time = { version = "0.3", features = ["macros"] }` directly instead, because they expand to `::time` paths.
  - Pass `time` values where Slabs took chrono ones. In tests, write `Clock::fixed(datetime!(2026-12-05 0:00 UTC))`. For a sitemap, decode `updated_at` into `OffsetDateTime` instead of `DateTime<Utc>` and pass it to `lastmod` as before.
  - Where you called `to_rfc3339_opts(SecondsFormat::Micros, true)`, call `format_rfc3339(at)` from the prelude. Use it as well in place of chrono's `to_rfc3339()` for values that SQL compares with Slabs timestamps, since that method wrote `+00:00` and a variable number of digits. Bind the string, not an `OffsetDateTime`. sqlx's `time` encoder writes `Z` with only the fractional digits it needs (its chrono encoder wrote `+00:00`), and values like that do not sort correctly against fixed-width text within one second.
  - Translate chrono calls: `Duration::days`, `hours`, and `seconds` keep their names on `slabs::time::Duration`. `checked_add_signed` and `checked_sub_signed` become `checked_add` and `checked_sub`. `(a - b).num_seconds()` and `a.signed_duration_since(b).num_seconds()` become `(a - b).whole_seconds()`. `timestamp()` becomes `unix_timestamp()`, `Utc::now()` becomes `OffsetDateTime::now_utc()`, `DateTime::from_timestamp(secs, 0)` becomes `OffsetDateTime::from_unix_timestamp(secs)`, and `DateTime::<Utc>::UNIX_EPOCH` becomes `OffsetDateTime::UNIX_EPOCH`. `DateTime::parse_from_rfc3339(s)` followed by `.with_timezone(&Utc)` becomes `OffsetDateTime::parse(s, &Rfc3339)` followed by `.to_offset(UtcOffset::UTC)`. A strftime pattern such as `"%b %-d, %Y"` becomes a format description such as `"[month repr:short] [day padding:none], [year]"`.
  - sqlx's `time` decoder reads text and integer Unix seconds, but not the REAL Julian day numbers its chrono decoder accepted. Select such a column as `datetime(col)` to decode it.

## [0.18.1] - 2026-12-07

### Security

- **Password checks hold their slot until the hash finishes (`slabs-auth`):** `Auth` runs at most one Argon2 hash per CPU, and at least 2, so a burst of logins cannot use unbounded memory. A request gave its slot back as soon as its handler stopped, while the hash kept running on the blocking pool. A client that sent a login and disconnected right away could start more hashes than the limit, and each one holds a 19 MiB buffer. At 30 login attempts per IP every 5 minutes, one address could hold about 570 MiB. The slot now moves into the blocking task and frees only when the hash returns. The API does not change.

- **Generated apps check the binaries they download (`slabs-cli`):** The `Dockerfile` that `slabs new app` writes checks Litestream and Tailwind CSS against pinned SHA-256 hashes before using them, and the generated CI workflow does the same for Tailwind CSS and Bombadil. A release file replaced after the fact now fails the build instead of running in it. The Dockerfile also stops on an architecture other than amd64 and arm64, which have no pinned hash, where it used to download whatever the URL served. The install commands that `slabs verify ui` prints when Bombadil is missing check the hash too. Existing apps keep their files; copy the checks from a new app to adopt them.

### Changed

- **Generated CI installs the matching slabs CLI (`slabs-cli`):** The CI workflow that `slabs new app` writes installs the `slabs-cli` release that matches `slabs-framework` in the app's `Cargo.lock`, where it used to install the newest one, and a failed install now fails the job. It used to be ignored, so `slabs verify ui` then failed on a missing or mismatched CLI.
- **Newer action majors in generated workflows (`slabs-cli`):** New apps' CI uses `actions/checkout` v7, the same major as this repository's workflows, and `actions/upload-artifact` v7, and the Fly.io deploy workflow uses `docker/setup-buildx-action` v4 and `docker/build-push-action` v7. All of them run on Node 24, which self-hosted runners support from Actions Runner 2.327.1.

### Fixed

- **New apps pass `slabs verify ui` (`slabs-cli`):** The starter home page has nothing to click or scroll, so Bombadil ran out of actions after its first wait and stopped with `no actions available`. A new app's CI failed on its first push, so the Fly.io deploy workflow, which runs only after CI passes, never deployed it. Bombadil's default `reload` and `waitOnce` actions both pass after a wait. The spec that `slabs new app` and `slabs verify init` write now exports `reloadAfterWait`, which reloads after a wait so exploration continues until the time limit. Existing apps keep their spec; if your home page has no links, buttons, or form fields, copy `reloadAfterWait` from a new app's `tests/bombadil/app.ts`.

## [0.18.0] - 2026-12-07

### Security

- **serde_json 1.0.157 or later (RUSTSEC-2026-0649, RUSTSEC-2026-0650):** serde_json before 1.0.157 can overflow the stack while parsing untrusted JSON, and can skip validation when it deserializes a `RawValue` from a map. Slabs parses JSON request bodies, so a crafted request could crash an app. Every Slabs crate and the `Cargo.toml` that `slabs new app` writes now require 1.0.157. Existing apps should run `cargo update -p serde_json`.
- **Bundled SQLite 3.54 (RUSTSEC-2026-0459, CVE-2026-119375):** SQLite before 3.54.0 can return leftover process memory when it opens a database file next to a `-wal` file with a different page size. Only someone who can place both files where the app opens them can use it. sqlx 0.9 already accepts the fixed `libsqlite3-sys` 0.39 and later, so the fix needs no Slabs release: run `cargo update -p libsqlite3-sys`. This repository's lockfile now uses 0.40.0.
- **Dependency audit and narrower Pages permissions (`.github`):** A new `deny.yml` workflow runs `cargo deny check` on every push and pull request and once a week, so a new RustSec advisory or a disallowed license shows up even when no code changes. Dependabot now also proposes weekly `Cargo.lock` updates within the ranges in `Cargo.toml`. In the Pages workflow, only the deploy job can write to Pages or request an OIDC token; the build job, which runs third-party actions and scripts, keeps a read-only token.
- **Releases publish with crates.io trusted publishing (`.github/workflows/release.yml`):** The release workflow no longer reads a long-lived crates.io token from the repository's secrets. Its checks run first in a job with no credentials. The publish job then waits for a maintainer to approve the `release` environment, gets a temporary token from crates.io through GitHub's OIDC token, and the token is revoked when the job ends. A third job creates the GitHub Release, so only it can write to the repository.

### Added

- **Dedicated job workers per queue (`slabs-jobs`, `slabs-http`, `slabs-core`):** Set `SLABS_JOB_QUEUE_WORKERS=alerts=1,webhooks=1` (or call `AppConfig::with_job_queue_workers`) to give each named queue its own workers. Those workers run only jobs whose `JobDef` uses that queue, and the rest of `SLABS_JOB_CONCURRENCY` (at least one worker) runs every other job. Before, every job shared one pool, so 200 webhook deliveries to a receiver that times out after 10 seconds could hold all four default workers for about eight minutes while sign-in emails waited. `Jobs::claim_next_matching(&ClaimFilter)` and `Jobs::spawn_worker_pools_with_telemetry(&[WorkerPool])` are the building blocks, and `JobRegistry::worker_pools` shows how Slabs splits the workers.
- **`ScheduleDef::skip_if_running` (`slabs-http`, `slabs-jobs`):** A schedule marked `.skip_if_running()` skips a tick while an earlier run with the same payload is still pending, running, or waiting to retry, so a run that takes longer than the interval no longer piles up copies. `Jobs::enqueue_unless_active` checks and inserts in one SQL statement, so two processes that share a database cannot both enqueue the same tick. Schedules without it behave as before.
- **Outbound webhooks turn off after repeated failures (`slabs-webhooks`, `slabs-db`, `slabs-core`):** `deliver_http` counts failed attempts per webhook in the new `slabs_webhooks.consecutive_failures` column and resets the count on any 2xx response. At `SLABS_WEBHOOK_DISABLE_AFTER_FAILURES` (default `50`, about 10 events in a row with 5 attempts each), it sets the webhook inactive, stamps the new `disabled_at` column, and logs a warning. Before, a receiver that was down for good kept getting 5 attempts for every event, each one holding a job worker for up to 10 seconds. `Webhooks::reactivate` and `ScopedWebhooks::reactivate` turn a webhook back on and clear both columns. `WebhookRecord` gains `consecutive_failures` and `disabled_at`, and both default when a query does not select them. `Db::init_system_tables` adds the columns to existing databases. Set the variable to `0` to keep the old behavior.

### Changed

- **License policy allows 0BSD (`deny.toml`):** `quoted_printable`, which lettre uses for email bodies, is licensed under 0BSD, which asks for less than MIT. `cargo deny check` rejected it only because the allow list did not name it.
- **Schedules use their job's queue and retry limit (`slabs-http`):** Each schedule tick now enqueues the job on the queue and with the `max_attempts` from its `JobDef`. Before, every tick went to the `"default"` queue with 5 attempts, whatever the `JobDef` said. A schedule for a job with no registered handler logs a warning and keeps the old values.
- **Webhook delivery jobs stop retrying deliveries that cannot succeed (`slabs-http`):** When the built-in `slabs.deliver_webhook` job finds an inactive webhook or a URL the SSRF policy refuses, it now finishes without a retry. The delivery row still records the error. Before, the job retried 5 times and then opened a `job_dead` incident.

## [0.17.0] - 2026-12-07

### Security

- **CSRF checks reject cookie mutations without `Sec-Fetch-Site` or `Origin` (`slabs-http`):** `csrf_middleware` now returns HTTP 403 for a cookie-authenticated `POST`, `PUT`, `PATCH`, or `DELETE` that carries neither header. It used to let these requests through. Every browser in the Baseline Widely Available set sends at least one of the two headers, so the requests that now fail come from older browsers or from non-browser clients holding a session cookie. Such clients should send `Authorization: Bearer`, which skips the check. `SLABS_CSRF_ENFORCE=false` still turns off every CSRF check.
- **`rsa` 0.9 leaves the dependency graph (RUSTSEC-2023-0071):** sqlx 0.8 listed `rsa` 0.9, which is open to the Marvin timing attack and has no fixed release, as a dependency of its MySQL driver. Slabs never enabled that driver, so `rsa` was never compiled, but it sat in `Cargo.lock` and set off security scanners. sqlx 0.9 drops it, and new apps generated by `slabs new app` no longer resolve it.
- **Workflow actions pinned to commit hashes (`.github/workflows`):** The CI, Pages, and release workflows used to name actions by a tag or branch that their owners can move, and the release job ran three of them before publishing with the crates.io token. Each action now runs from a full commit hash, and Dependabot proposes new hashes a week after each release. The release job no longer restores a shared build cache.
- **Pinned actions in the generated CI workflow (`slabs-cli`):** The `.github/workflows/ci.yml` that `slabs new app` writes now runs `actions/checkout`, `dtolnay/rust-toolchain`, `taiki-e/install-action`, and `actions/upload-artifact` from full commit hashes instead of tags and branches their owners can move. It also writes `.github/dependabot.yml`, which proposes new hashes weekly, waits seven days after each release, and groups minor and patch updates into one pull request. Dependabot cannot bump `dtolnay/rust-toolchain`, which has no release tags, so update that pin by hand. Existing apps keep their workflow; copy the pinned `uses:` lines and the Dependabot file from a new app to adopt them.

### Added

- **Canonical and robots tags on `Page` (`slabs-html`, `slabs-framework`):** `Page::canonical(url)` renders `<link rel="canonical">` and `Page::robots(Robots)` renders `<meta name="robots">`. `Robots::Index` emits `index, follow, max-image-preview:large, max-snippet:-1, max-video-preview:-1`, `Robots::NoIndex` emits `noindex, follow`, and `Robots::NoIndexNoFollow` emits `noindex, nofollow`. `Robots::as_str` returns the same directives for an `X-Robots-Tag` header. `Robots` is re-exported from `slabs` and `slabs::prelude`.
- **`<head>` markup slot on `Page` (`slabs-html`):** `Page::head(markup)` appends Maud markup inside `<head>`, after `<title>` and the canonical link and before stylesheets and scripts. Apps can now add Open Graph tags, `hreflang` alternates, and preload hints without string-patching the rendered document. Each call appends in order, so a layout and a slab can both add tags.
- **Icon links on `Page` (`slabs-html`):** `Page::icon(url)` renders `<link rel="icon">` with a `type` attribute read from the file extension, and each call adds another format. `Page::apple_touch_icon(url)` renders `<link rel="apple-touch-icon">`, which Safari on iPhone and iPad uses for Home Screen shortcuts. Both work on `Page::new` and `Page::bare`.
- **JSON-LD structured data helper (`slabs-html`, `slabs-framework`):** `json_ld(&value)` renders `<script type="application/ld+json">` with the same `<`, `>`, `&`, U+2028, and U+2029 escaping as `json_script`, so user-supplied titles cannot close the tag. It is re-exported from `slabs` and `slabs::prelude`.
- **Action tokens (`slabs-html`, `slabs-framework`):** Added `html::action_token` and `html::verify_action_token`. They sign the session id, HTTP method, and action path under their own signing domain, so a token minted for one action or resource does not verify on another, and neither helper accepts a `csrf_token`. Use them on slabs that delete data or change permissions, where they also stop forged forms that arrive through injected HTML on your own pages.
- **`csrf_token` column in `slabs manifest` (`slabs-cli`):** Slabs that call `verify_action_token` or `verify_csrf` outside tests show `(csrf_token)` next to their auth guard and carry `"csrf_token": true` in JSON snapshots. `slabs manifest --diff` reports a removed check as `[SECURITY] csrf_token check removed`, and `--fail-on-auth-downgrade` exits non-zero on it.
- **`TestApp::request_raw` (`slabs-test`):** Sends a request exactly as built, for tests that assert how a slab treats clients without `Sec-Fetch-Site` or `Origin`.
- **HTMX-aware flash redirect (`slabs-html`):** `htmx::flash_redirect_for(&auth, &headers, jar, path, &flash)` sets the signed flash cookie and returns `200 OK` with `HX-Redirect` and no `Location` to HTMX requests, and the usual `303 See Other` with `Location` to every other request. `htmx::flash_redirect` is unchanged, but its `303` breaks HTMX forms: the browser follows it inside the request before HTMX reads `HX-Redirect`, so HTMX swaps the whole destination page into the form's target. Switch slabs that HTMX forms submit to. The `build-ui` forms recipe now uses the new helper; run `slabs skills sync` after upgrading.
- **Separate session and token revocation inside a transaction (`slabs-auth`):** `Auth::revoke_sessions_for_user_in_tx(&mut tx, user_id)` and `Auth::revoke_access_tokens_for_user_in_tx(&mut tx, user_id)` delete one kind of credential each and return the number of rows removed, so a password change can sign out every browser, keep or delete tokens as the user chooses, and report both counts without writing SQL against `slabs_sessions` or `slabs_access_tokens`. `Auth::count_active_access_tokens(user_id)` counts the tokens that can still authenticate, using the auth clock and the same expiry rule as `Auth::optional_auth`. `Auth::revoke_all_for_user_in_tx` now calls the two revocation helpers and behaves as before.
- **`assert-sql-safe` scanner rule (`slabs-cli`):** sqlx 0.9 refuses SQL held in a `String` unless it is wrapped in `sqlx::AssertSqlSafe`, which switches off its guard against runtime-built SQL. `slabs check` and `slabs doctor` now report every `AssertSqlSafe(` outside `#[cfg(test)]` as an error unless the same or preceding line carries `// slabs:allow-dynamic-sql: <reason>`. The `add-slab` and `review-slab` skills and the SQL guide now point to `QueryBuilder` for optional filters and sorts; run `slabs skills sync` after upgrading.
- **Password length rule (`slabs-core`, `slabs-auth`):** `Validate::password_len(field, value, min, max)` counts every character without trimming and rejects values over the new `slabs_core::MAX_PASSWORD_BYTES` (1024 bytes) with HTTP 422. `min_len` and `max_len` trim first, so they reject a password such as seven spaces and a letter and accept one with more than `max` characters when some of them are surrounding spaces. `slabs-auth` now reads its hashing cap from the same constant, so a password that passes validation can always be hashed. Switch password fields from `min_len` and `max_len` to `password_len`.
- **Sitemap and robots.txt builders (`slabs-http`, `slabs-framework`):** `Sitemap` and `SitemapUrl` build `sitemap.xml` from app paths, write `<lastmod>` in UTC as a W3C Datetime, escape URLs for XML, and return an error past the 50,000 URL or 50 MiB limit for one file. `RobotsTxt` and `RobotsGroup` build `robots.txt` groups, `Allow` and `Disallow` rules, and `Sitemap` lines, and reject values that contain line breaks. Both resolve paths with `ctx.public_url`, and their `respond` methods set `Content-Type` and `Cache-Control`. All four types are re-exported from `slabs` and `slabs::prelude`.
- **Public URL cache helpers (`slabs-http`):** `AppCtx::has_pinned_public_url()` reports whether a valid `SLABS_PUBLIC_URL` fixes the origin that `ctx.public_url` uses. `AppCtx::cache_control_for_public_urls(max_age)` returns `public, max-age=<secs>` when it does and `no-store` when the host comes from the request, so a CDN cannot store a response that embeds a forged `Host` header for later visitors.
- **SEO check in `slabs verify ui` (`slabs-cli`):** Before the browser run, `slabs verify ui` crawls up to 200 public pages from `/` and the sitemap and fails on a canonical link on a noindex page, a robots.txt rule that blocks a noindex page, and sitemap URLs that redirect, return an error, carry noindex, are blocked by robots.txt, or name another canonical URL. Pass `--skip-seo-check` to turn it off.
- **`SLABS_PUBLIC_URL` warnings (`slabs-cli`, `slabs-framework`):** `slabs doctor` reports `[WARN] SLABS_PUBLIC_URL`, and `SlabsApp::boot` logs a warning, when `SLABS_ENV` is `staging` or `production` and `SLABS_PUBLIC_URL` is unset. Boot still succeeds.
- **Fly.io deploy workflow (`slabs-cli`, `skills/deploy-app`):** `slabs deploy init --target fly` now also writes `.github/workflows/deploy.yml`. After the generated `CI` workflow passes on `main`, it builds the image on the GitHub runner with Docker Buildx and the GitHub Actions cache, pushes `registry.fly.io/<app>:<sha>` with `SLABS_GIT_SHA` set, releases it with `flyctl deploy --image --strategy immediate`, and checks that Fly.io runs the new commit and that `/health/ready` answers. Its actions are pinned to full commit hashes like the generated CI workflow's, so the `.github/dependabot.yml` from `slabs new app` keeps them current. It skips a commit that is no longer the newest on `main`, so a late CI result cannot roll production back. Fly.io's remote builders throttle long Rust compiles: on the reference apps, a build after a `Cargo.lock` change took 42 minutes on the shared builder and about 4 minutes on a GitHub runner. Without `--force`, `slabs deploy init` now checks every file a target writes before writing any, so it no longer stops halfway. To add the workflow to an existing app without touching its `fly.toml`, run `slabs --app-dir <empty dir> deploy init --target fly --app <fly app>` and copy `.github/workflows/deploy.yml` from there. Run `slabs skills sync` after upgrading.

### Changed

- **Test requests send `Sec-Fetch-Site: same-origin` (`slabs-test`):** `TestApp::request`, every `TestApp` helper, and `TestClient` add the header when a request sets neither `Sec-Fetch-Site` nor `Origin`, so existing cookie-authenticated tests keep passing under the stricter CSRF check. Tests that set either header themselves are unchanged.
- **Starter web app manifest (`slabs-cli`):** `slabs new app` now writes a manifest with `id`, `scope`, and a placeholder `description`, and adds a 512x512 PNG icon (`assets/icon-512.png`) next to the SVG icon for platforms that cannot use SVG. Existing apps keep their manifest.
- **Generated pages link the app icon (`slabs-cli`):** The home page from `slabs new app` and the pages from `slabs new slab --html` and `slabs new bug-report` now call `.icon(ctx.assets.url("icon.svg"))` and `.apple_touch_icon(ctx.assets.url("icon-512.png"))`. Before, browsers requested `/favicon.ico` and got a 404. Apps created before this release have no `assets/icon-512.png`: add a 512x512 PNG there, or delete the `.apple_touch_icon` line from slabs you generate.
- **`verify-ui` skill covers the SEO check (`skills/verify-ui`):** The skill lists the new crawl step and how to fix each conflict. Run `slabs skills sync` after upgrading.
- **Review checklist requires action tokens on destructive slabs (`skills/review-slab`, `skills/build-ui`):** The `review-slab` skill now asks for `verify_action_token` on slabs that delete accounts or organizations, remove members, change roles, or transfer ownership. The `build-ui` dialog recipe renders the token in its confirmation forms. Run `slabs skills sync` after upgrading.
- **Pinned `cargo-chef` builder image (`slabs-cli`):** The `Dockerfile` that `slabs new app` writes now builds from `lukemathwalker/cargo-chef:0.1.78-rust-1.100.1-slim-bookworm` instead of `latest-rust-1-slim-bookworm`. The floating tag moved with every Rust or cargo-chef release, and a new toolchain invalidates every cached layer, so a deploy could recompile every dependency without any change to the app. The generated `Dockerfile` and the deployment guide explain how to move to a newer tag. Existing apps keep their `Dockerfile`; change its first `FROM` line to adopt the pin.

### Fixed

- **`slabs new slab --html` GET slabs compile (`slabs-cli`):** The generated handler stored a `Page` that borrowed the temporary stylesheet and script URL lists, so the new file failed to compile with `E0716`. It now passes `ctx.assets.stylesheet_urls_slice()` and `ctx.assets.behavior_urls_slice()`, which borrow from `ctx`. Make the same change in GET slabs generated by earlier releases.
- **Commit SHA in deploy examples (`docs`, `slabs-cli`, `skills/deploy-app`):** The deployment guide's image tagging example now passes `--build-arg SLABS_GIT_SHA`, so an image built from it records its commit in incidents and error logs. The `config/deploy.yml` from `slabs deploy init --target kamal` gains the `builder.arch` that Kamal 2 refuses to run without, and passes the commit Kamal builds as `SLABS_GIT_SHA`. The systemd unit from `--target vps` also reads `/opt/<app>/current/release.env`; write `SLABS_GIT_SHA=<sha>` there with each release, and the running commit stays correct after a rollback. The `deploy-app` skill no longer says `/_slabs/metrics` reports the commit, since only incidents and error logs carry it. Existing apps keep their files; copy the changes from a fresh `slabs deploy init`. Run `slabs skills sync` after upgrading.
- **Kamal config passes validation (`slabs-cli`):** The `config/deploy.yml` that `slabs deploy init --target kamal` writes had no `registry` section, so Kamal 2 stopped every command with `registry/username: is required`. It now sets `registry.server` to `localhost:5555`, which makes Kamal 2.8 and later run a registry on the server and push the image to it over SSH, and names the image `<app>` instead of `your-registry/<app>`. No registry account is needed. To use a hosted registry instead, follow the link in the generated comment. In existing apps, add the same `registry` section or credentials for your registry.
- **Fly.io app and volume names that Fly.io accepts (`slabs-cli`):** Without `--app`, `slabs deploy init --target fly` used the Cargo package name as the Fly.io app name, so an app created as `demo_app` got `app = "demo_app"`, which Fly.io rejects because app names allow only lowercase letters, digits, and dashes. Underscores in the inferred name now become dashes, as `fly launch` does, and an `--app` value with an underscore fails with the dashed name to pass instead. The generated volume name, `<app>_data`, also broke the first deploy of any app name longer than 25 characters, because Fly.io caps volume names at 30. Longer names are now cut to fit, and names that already fit are unchanged, so regenerating `fly.toml` still mounts the existing volume.

## [0.16.1] - 2026-12-07

### Security

- **Unpinned proxy trust no longer reads `Fly-Client-IP` (`slabs-core`, `slabs-http`, `slabs-cli`):** With `SLABS_TRUST_PROXY=true` and no `SLABS_TRUSTED_PROXY_HEADER`, `client_ip` now uses only the rightmost valid `X-Forwarded-For` entry. Behind a proxy that does not set `Fly-Client-IP`, such as Caddy or `kamal-proxy`, a client could send its own value and choose its rate-limit key. On Fly.io, `AppConfig::from_env` now pins `fly-client-ip` when `FLY_APP_NAME` is set, because the rightmost `X-Forwarded-For` entry there is the app's own address. The `fly.toml` written by `slabs deploy init --target fly` also sets `SLABS_TRUSTED_PROXY_HEADER = "fly-client-ip"`. Apps behind another edge, such as Cloudflare in front of Fly.io, should pin that edge's header.

### Fixed

- **Rate limiter docs (`docs`):** The authentication guide now says that new keys get HTTP 429 when at most one key in a full namespace is still under its limit, which matches the eviction rule shipped in 0.16.0.

## [0.16.0] - 2026-12-07

### Added

- **Pinned proxy IP header configuration (`slabs-core`, `slabs-http`, `slabs-framework`):** Added `AppConfig::trusted_proxy_header` (`SLABS_TRUSTED_PROXY_HEADER`, `AppConfig::with_trusted_proxy_header`) and `client_ip_with_header`. `ClientIp` now honors only the pinned edge header when configured. When no header is pinned and `SLABS_TRUST_PROXY=true`, `client_ip` checks `Fly-Client-IP` and the rightmost valid `X-Forwarded-For` entry while ignoring `CF-Connecting-IP` unless explicitly configured.
- **Namespaced, weighted, clock-aware rate limiting (`slabs-http`):** Upgraded `RateLimiter` with `RateLimiter::with_clock` (wired to `AppCtx.clock`), `check_in`, `check_cost`, and `check_cost_in`. Each namespace keeps its own map of up to 16,384 keys (up to 64 namespaces). A full namespace drops expired keys, then evicts keys still under their limit, starting with the smallest share used and, among equals, the newest. Throttled keys are never evicted and older keys outlast newer ones with the same usage, so flooding fresh IPs or emails cannot reset a throttle. When every key in a full namespace is throttled, only new keys in that namespace get HTTP 429. Windows are clamped to 31 days.
- **Bounded SSE and WebSocket connection slots and inbound WS throttling (`slabs-realtime`, `slabs-framework`):** Added `ConnectionGuard` (re-exported in `slabs::prelude::*`), `Realtime::acquire_sse_slot`, `Realtime::acquire_ws_slot`, `Realtime::active_sse_connections`, `Realtime::active_ws_connections`, `Realtime::sse_stream_guarded`, `ScopedRealtime::sse_stream_guarded`, `WsStream::with_guard`, and `WsStream::max_messages_per_window`. Guards release per-key and global slots automatically on disconnect.
- **Outbound email spend caps and retention (`slabs-core`, `slabs-mail`, `slabs-http`):** Added `SLABS_MAIL_MAX_PER_HOUR`, `SLABS_MAIL_MAX_PER_DAY`, and `SLABS_MAIL_MAX_PER_SCOPE_DAY` (`AppConfig::with_mail_max_per_hour`, `with_mail_max_per_day`, `with_mail_max_per_scope_day`), `Mailer::with_quotas`, `Mailer::check_quota`, `Mailer::send_with_quota`, and `Mailer::purge_older_than`. Auth emails can bypass per-scope caps while respecting global hourly and daily ceilings. Per-scope counts are stored in a new nullable `slabs_mail_outbox.scope` column (added in place by `Db::init_system_tables`), so they survive restarts.
- **Atomic webhook registration quotas, action allowlists, and single-webhook deletion (`slabs-webhooks`, `slabs-framework`):** Added `RegisterWebhookOptions` (re-exported in `slabs::prelude::*`), `Webhooks::register_with_options`, `Webhooks::delete`, `Webhooks::delete_in_tx`, `Webhooks::purge_deliveries_older_than`, and matching methods on `ScopedWebhooks`, plus `idx_slabs_webhook_deliveries_created_at` in `slabs-db`.
- **Automatic system-table retention and scoped blob quotas (`slabs-core`, `slabs-db`, `slabs-storage`, `slabs-http`):** Added `SLABS_AUDIT_RETENTION_DAYS` (default `90`), `SLABS_MAIL_OUTBOX_RETENTION_DAYS` (default `30`), and `SLABS_WEBHOOK_DELIVERY_RETENTION_DAYS` (default `14`), `AuditLog::purge_older_than`, `Storage::scope_usage_bytes`, `Storage::purge_scoped_older_than`, `ScopedStorage::usage_bytes`, `ScopedStorage::purge_older_than`, and automatic housekeeping sweeps for `slabs_audit_log`, `slabs_mail_outbox`, and `slabs_webhook_deliveries` in `AppCtx::run_housekeeping_once` (`HousekeepingReport`).
- **Bounded in-memory L1 cache tier (`slabs-cache`):** Added `Cache::with_max_memory_entries` (default `256`), `set_memory`, `get_memory`, `set_memory_json`, `get_memory_json`, and `delete_memory` (mirrored on `ScopedCache`). `Cache::delete`, `ScopedCache::clear_scope`, and `Cache::purge_expired` invalidate both SQLite and in-memory entries together.

### Changed

- **Safer default proxy header trust (`slabs-http`):** `client_ip` no longer trusts `CF-Connecting-IP` unless `SLABS_TRUSTED_PROXY_HEADER=cf-connecting-ip` is configured.
- **Default retention for system tables (`slabs-http`):** Hourly housekeeping now deletes `slabs_audit_log` rows older than 90 days, `slabs_mail_outbox` rows older than 30 days, and `slabs_webhook_deliveries` rows older than 14 days. Set `SLABS_AUDIT_RETENTION_DAYS`, `SLABS_MAIL_OUTBOX_RETENTION_DAYS`, or `SLABS_WEBHOOK_DELIVERY_RETENTION_DAYS` to `0` before upgrading to keep those rows.
- **Stricter webhook registration (`slabs-webhooks`):** `Webhooks::register` now trims and deduplicates subscribed actions and rejects names longer than 80 characters with HTTP 422.

## [0.15.6] - 2026-12-07

### Added

- **Built-in incident email notifications (`slabs-core`, `slabs-db`, `slabs-http`):** Added optional `SLABS_INCIDENT_NOTIFY_EMAIL` (accepting one address or a comma-/semicolon-separated list, normalized, deduplicated, validated with warning-and-skip on invalid entries) along with `AppConfig::with_incident_notify_email`, `AppConfig::with_incident_notify_emails`, and `Incidents::with_on_transition`. Automatically dispatches non-blocking responsive HTML (`email_layout`) and plaintext alerts via `ctx.mail` on `incident.opened` and `incident.reopened` across HTTP errors, panics, slow routes/jobs, dead-letter jobs, and app-recorded `user_bug_report` incidents without spamming on repeat occurrences.
- **Automatic cleanup of stale and orphaned `bug_report` blobs (`slabs-db`, `slabs-storage`, `slabs-http`):** Extended `AppCtx::run_housekeeping_once` and `HousekeepingReport` (`purged_bug_report_blobs`) with `idx_slabs_blobs_scope_created`, `Storage::list_ids_by_scope`, and `Incidents::partition_attachment_blobs` to delete `bug_report`-scoped blobs belonging to stale `resolved` incidents past `SLABS_INCIDENT_STALE_DAYS` (disabled when `0`) plus unreferenced `bug_report` blobs older than a 1-hour upload grace window, while preserving active (`open`/`reopened`), recently resolved, shared, in-flight, and non-`bug_report` blobs.
- **Transactional magic-link revocation (`slabs-auth`):** Added `Auth::revoke_magic_links_in_tx(&mut tx, email, purpose)` to invalidate outstanding magic-link codes atomically inside domain transactions.

### Changed

- **Hardened `slabs new bug-report` scaffold (`slabs-cli`):** Dropped `video/mp4` and `video/webm` from default accepted formats (keeping `PNG`, `JPEG`, `WebP`, `GIF`, `TXT`, and `LOG`), added zero-dependency server-side magic-byte verification (PNG, JPEG, GIF87a/GIF89a, RIFF/WEBP, and NUL-free valid UTF-8 text), tightened defaults to 5 MiB per file, 10 MiB total across up to 3 files, 11 MiB route `max_body_bytes`, and 5 reports per 15 minutes per IP and per user, updated form `accept`/hint accessibility copy, and added co-located template tests.

### Fixed

- **Strict invalid Bearer handling in `Auth::optional_auth` (`slabs-auth`):** Return `401 Unauthorized` when an explicit `Authorization: Bearer` header is present but invalid or expired, rather than silently treating the caller as anonymous.
- **Subdirectory app diffs and CTE scan checks (`slabs-cli`):** Fixed `slabs manifest --diff` for subdirectory apps and git job discovery, and updated `slabs check --explain` to ignore materialized and co-routine subquery aliases while continuing to flag real unindexed inner table scans.

## [0.15.5] - 2026-12-07

### Added

- **Mechanism-agnostic scoping primitives (`slabs-cache`, `slabs-realtime`, `slabs-webhooks`, `slabs-storage`, `slabs-http`, `slabs-framework`):** Added `AppCtx::scoped(scope)` -> `ScopedCtx` (re-exported in `slabs::prelude::*`) along with `.scoped(scope)` on `Cache` (`ScopedCache` with collision-free length-prefixed keys and `clear_scope`), `Realtime` (`ScopedRealtime`), `Webhooks` (`ScopedWebhooks`, `list_for_scope`, `delete_for_scope_in_tx`), and `Storage` (`ScopedStorage`, `delete_scoped`, and `put_resized_image_scoped` behind `features = ["images"]`). Works with any tenancy architecture (shared-DB row column, URL prefix, subdomain, or database-per-tenant) while leaving unscoped APIs untouched for single-tenant apps.
- **Signed cookie removal helper (`slabs-auth`):** Added `Auth::clear_cookie(name)` matching `Auth::sign_cookie` attributes (`Path=/`, `HttpOnly`, `SameSite=Lax`, `Secure`, `Max-Age=0`).
- **Stateful test client and multi-cookie helpers (`slabs-test`):** Added `TestApp::client()` -> `TestClient` (persisting `Set-Cookie` headers, applying removals, and attaching default headers such as `Host`) plus `TestResponse::cookie(name)`, `TestResponse::cookie_value(name)`, and `TestResponse::cookies()`.
- **Opt-in row-level tenancy guardrail (`slabs-cli`, `docs`):** Added optional `[package.metadata.slabs.tenancy]` (`column`, optional `tables`, `extra_tables`, `exempt_tables`) in `slabs check` to flag unscoped `SELECT`/`WITH`/`UPDATE`/`DELETE` queries on tenant-scoped tables in non-`.public()` slabs (`unscoped-tenant-query`, with per-query `// slabs:allow-unscoped: <reason>` opt-out), added `organization_id`/`workspace_id`/`tenant_id`/`organization_members` to `possible-idor` scoping identifiers, and added the pattern-neutral `digging-deeper/multi-tenancy.md` guide (`slabs docs read multi-tenancy`).

## [0.15.4] - 2026-12-07

### Added

- **Canonical public URL configuration and builders (`slabs-core`, `slabs-http`):** Added `AppConfig::public_url` (`SLABS_PUBLIC_URL`) and `AppConfig::with_public_url(...)` with strict `http://`/`https://` boot validation, plus `AppCtx::public_base_url(Option<&HeaderMap>)` and `AppCtx::public_url(Option<&HeaderMap>, path_or_url)` to build clickable absolute URLs for emails, invites, and links across both HTTP handlers and background jobs (falling back through `X-Forwarded-Host` when `SLABS_TRUST_PROXY=true`, `Host`, and loopback-normalized `bind_addr`).
- **Absolute signed URLs and `http::Uri` verification (`slabs-auth`):** Added `Auth::sign_absolute_url(base_url, path_and_query, ttl)` and `Auth::verify_signed_uri(&http::Uri)`, and updated `Auth::verify_signed_url` to accept both origin-form paths and full `http(s)://` URLs.
- **Email link and safe return-path helpers (`slabs-html`, `slabs-framework`):** Added `safe_return_path(raw, fallback)`, `safe_email_url(url)`, `resolve_email_url(base_url, url)`, `email_cta(label, url)`, and `email_link(label, url)` (re-exported in `slabs::prelude::*`) to guarantee safe same-origin redirect targets and full clickable URLs in transactional emails.
- **`TestApp` config override and latest-email helpers (`slabs-test`):** Added `TestApp::boot_with_config(..., configure)` for testing `AppConfig` fields like `public_url` and `trust_proxy`, added `TestApp::last_sent_email()`, and documented newest-first ordering on `TestApp::sent_emails()`.
- **Header account and workspace menu recipe (`skills/build-ui`, `slabs-cli`):** Added `skills/build-ui/references/menus.md` covering zero-JS `<details>`/`<summary>` disclosure menus, keyboard/focus behavior, and active-workspace highlighting, bundled into `slabs new app` and `slabs skills sync`.

## [0.15.3] - 2026-12-06

### Added

- **Static browser error pages (`slabs-http`, `slabs-framework`, `slabs-cli`):** Browser requests that prefer `text/html` now receive a self-contained HTML page for 4xx and 5xx responses, including unmatched routes, `ReadOnlyMode` rejections, and panics (`HEAD` returns headers with an empty body). JSON clients, non-boosted HTMX fragment requests, and slabs that already return `text/html` keep their original body. Replace any page by adding `public/{status}.html` (`SLABS_PUBLIC_DIR`); `public/500.html` also covers other 5xx responses, and edits reload live on error in `development`. `slabs new app` writes `public/404.html`, `public/422.html`, and `public/500.html` and copies `/app/public` read-only into the generated `Dockerfile`.
- **Browser-aware UI guidance and behavioral evaluations (`slabs-cli`, `skills/`, `evals/ui/`):** Added the eighth framework-owned skill (`skills/build-ui/SKILL.md` with offline `references/` recipes for browser support, dialogs, forms, live updates, navigation, and tables), upgraded `verify-ui` and the starter Bombadil spec (`crates/slabs-cli/templates/bombadil-app.ts`) with observable dialog naming, error-reference, and built-in 500 checks, and added a zero-Node UI evaluation harness under `evals/ui/`.
- **`slabs check` rejects `ADD COLUMN` foreign keys with a non-NULL default (`slabs-cli`):** SQLite 3.46 aborts `ALTER TABLE ... ADD COLUMN ... REFERENCES ... DEFAULT` when the table already has rows and foreign keys are on. An empty test database accepts it, so the failure shows up as a deploy crash loop. The `sqlite-add-column-fk` error tells you to add the column with `NOT NULL DEFAULT` and no `REFERENCES`, or to add a nullable column and backfill it.

### Changed

- **GitHub organization transfer (`slabsframework`):** Updated repository, documentation, and homepage links to `slabsframework/slabs` and `slabsframework/reference-apps`.

### Fixed

- **Magic-link codes always contain a digit (`slabs-auth`):** `Auth::issue_magic_link` redraws an all-letter code, then splices in one digit if every redraw is still all letters. Mail clients that skip an all-letter token can extract the code. `Auth::generate_short_code` is unchanged.

## [0.15.2] - 2026-12-05

### Added

- **Stateright formal model runner, `verify-model` skill, and doctor discovery (`slabs-cli`, `skills/`):**
  - Added `slabs verify model [--model <name>] [--package <name>]` to discover and run pure-Rust Stateright formal model integration tests (`tests/formal_*.rs`) via `cargo nextest run` (or `cargo test`).
  - Added the seventh framework-owned agent skill (`skills/verify-model/SKILL.md`), bundled in `slabs new app` and refreshed automatically by `slabs skills sync [--check]`, documenting Slabs `BEGIN IMMEDIATE` TOCTOU boundaries, optimistic locks, idempotent transitions, fractional positioning checks, and the dual positive + negative counterexample test pattern.
  - Extended `slabs doctor` to report discovered `tests/formal_*.rs` formal models alongside Bombadil UI specs and all seven bundled skills.

### Fixed

- **Relative `--app-dir` manifest resolution (`slabs-cli`):** Canonicalize `Cargo.toml` before passing `--manifest-path` alongside `.current_dir(app_dir)` in `slabs verify ui`, `slabs verify model`, and `slabs dev --ephemeral` so invoking `slabs --app-dir <relative> ...` from a parent directory no longer doubles the relative path.
- **Headless Linux Chrome `ViewTransition` guard in starter Bombadil spec (`slabs-cli`):** Updated `STARTER_BOMBADIL_SPEC` (`slabs new app` / `slabs verify init`) to ignore Chromium's stackless `:0:0` engine-internal `@view-transition` abort (`ViewTransition opt-in disabled`) while still failing on every real unhandled promise rejection from application or library code.

## [0.15.1] - 2026-12-05

### Added

- **Bundled skills synchronization, Bombadil onboarding, and doctor enforcement (`slabs-cli`, `skills/`):**
  - Added `slabs skills sync [--check]` to install or refresh all six framework-owned skills in `.agents/skills/` and keep `.claude/skills` synced without overwriting app-owned specs (`tests/bombadil/*.ts`) or custom skills.
  - Updated `slabs new app` to scaffold `tests/bombadil/app.ts` automatically (including `validThemeState` and a dedicated app-specific invariants section) and include Tailwind CSS v4 (in `tailwind` mode) plus Bombadil UI verification with failure trace artifact uploads in `.github/workflows/ci.yml`.
  - Extended `slabs doctor` to verify `.agents/skills/` freshness (`slabs skills sync`), `tests/bombadil/*.ts` presence (`slabs verify init`), and `bombadil` binary availability.
  - Added repeatable `--env KEY=VALUE` and `--no-seed` flags to `slabs verify ui` (plus `--no-seed` on `slabs dev --ephemeral`) and automatic Tailwind rebuild whenever `assets/input.css` is newer than `assets/styles/app.css`.
  - Updated `add-slab`, `review-slab`, and `verify-ui` skills to direct agents to maintain `tests/bombadil/*.ts`, run `slabs verify ui` after UI/behavior changes, and verify `slabs skills sync --check`.
- **Generic read-only HTTP mode (`slabs-http`, `slabs-framework`):**
  - Added `ReadOnlyMode`, `read_only_middleware`, and `SlabsApp::with_read_only_mode(mode)` to allow safe HTTP methods (`GET`, `HEAD`, `OPTIONS`) plus explicitly allowlisted mutation routes while returning `403 Forbidden` (`{"error":"read_only",...}`) for all other writes — useful for public read-only demos and SQLite maintenance windows.
- **Opt-in signed `Theme` cookie helpers (`slabs-html`, `slabs-framework`):**
  - Added `THEME_COOKIE_NAME` (`"slabs_theme"`), `read_theme_cookie(&ctx.auth, &jar, default)`, and `set_theme_cookie(&ctx.auth, jar, theme)` re-exported in `slabs::prelude::*` for apps that opt into a Light/Dark/System preference switcher.

## [0.15.0] - 2026-12-04

### Added

- **Zero-vendor HTML shell, granular vendor toggles, and plain CSS app mode (`slabs-html`, `slabs-cli`):**
  - Added `html::Page::bare(title, body)` emitting zero vendored CSS/JS links and an unclassed `<body>` so apps can bring their own native CSS design system with zero bloat.
  - Added granular vendor toggles on `html::Page` (`.with_basecoat(bool)`, `.with_htmx(bool)`, `.with_sse(bool)`, `.with_idiomorph(bool)`, `.with_alpine(bool)`, `.with_service_worker(bool)`, and `.with_manifest(bool)`).
  - Added `slabs new app <name> --css plain` (writing authored CSS directly to `assets/styles/app.css`, using `Page::bare`, and omitting Tailwind from `Dockerfile`) and automatic plain-CSS detection in `slabs dev` whenever `assets/input.css` is absent.
- **Autonomous browser UI property testing (`slabs-cli`, `skills/verify-ui`):**
  - Added `slabs verify init [--force]` to scaffold a Bombadil LTL specification (`tests/bombadil/app.ts`) and `.agents/skills/verify-ui/SKILL.md`.
  - Added `slabs verify ui [--spec] [--time-limit] [--url] [--trace] [--package] [--headed]` to boot an isolated ephemeral sandbox (unless `--url` is passed), wait for `/health/ready`, run standalone `bombadil` (zero Node.js), report explored browser states, preserve violation traces, and clean up automatically on exit.
  - Bundled `verify-ui` into `slabs new app` alongside `add-slab`, `add-migration`, `review-slab`, `deploy-app`, and `fix-incident`.
- **Exhaustive Stateright formal model for `slabs-jobs` (`crates/slabs-jobs/tests/formal_job_model.rs`, `.agents/skills/verify-jobs/SKILL.md`):**
  - Added exhaustive BFS safety (86,167 unique states), weak-fairness liveness, and live SQLite conformance checks covering transactional outbox visibility, dual-lease exclusion, terminal monotonicity, attempt bounds, delayed `run_at`, stale lease reclamation, and attempt-fenced worker transitions.

### Fixed

- **Attempt-fenced worker job completion and dead-lettering (`slabs-jobs`, `slabs-http`):**
  - Caught by the Stateright formal model: added `Jobs::mark_done_attempt(&self, job: &JobRecord) -> SlabResult<bool>` and `Jobs::mark_dead_attempt(&self, job: &JobRecord, error: &str) -> SlabResult<bool>` enforcing `WHERE id = ? AND status = 'running' AND attempts = ?` (matching `mark_failed`) so a stalled worker whose lease expired cannot overwrite a newer worker's active attempt. Updated `spawn_workers_with_telemetry`, `JobRegistry::dispatch`, and `JobRegistry::run_next` to use attempt-fenced transitions while keeping `mark_done` and `mark_dead` backwards-compatible.

## [0.14.1] - 2026-12-04

### Fixed

- **Realtime graceful shutdown flag persistence (`slabs-realtime`):** `Realtime::shutdown()` now uses `watch::Sender::send_replace(true)` instead of `send(true)` so the stored shutdown state flips to `true` even when zero SSE/WebSocket subscribers are currently connected, preventing late-arriving streams from hanging during shutdown or in unit tests.
- **Deployment template database path alignment (`slabs-cli`):** `slabs deploy init` (`fly`, `kamal`, and `vps`) now resolves the Cargo package name from `Cargo.toml` for `DATABASE_URL` (`/data/<crate>.db`) and systemd `ExecStart`, keeping generated deployment configs aligned with `Dockerfile` and `litestream.yml` even when `--app <custom-name>` differs from the crate name.
- **Pinned Debian Bookworm builder image (`slabs-cli`):** `slabs new app` now pins the `cargo-chef` builder stage in `Dockerfile` to `lukemathwalker/cargo-chef:latest-rust-1-slim-bookworm` so builder glibc always matches the `debian:bookworm-slim` runtime image.
- **Bundled docs parity (`slabs-framework`):** Aligned code snippets across `architecture/anatomy-of-a-slab.md`, `basics/database-and-sql.md`, and `tutorials/sign-up-and-settings.md` with `v0.14` APIs.

## [0.14.0] - 2026-12-04

### Added

- **Responsive layouts and automatic system light/dark themes (`slabs-core`, `slabs-html`, `slabs-http`, `slabs-cli`):** `Theme` moved to `slabs-core` and now defaults to `Theme::System` (`SLABS_THEME=system|light|dark`, `AppConfig::with_theme(Theme)`). Vendored `/_slabs/vendor/basecoat.min.css` now includes a pure-CSS `@media (prefers-color-scheme: dark)` mirror scoped to `html[data-theme="system"]` and `:root[data-theme="system"]` so pages follow OS light/dark settings with zero JavaScript, zero FOUC, and no forced UI toggle. Setting a single app-level theme (`SLABS_THEME=light` or `config.with_theme(Theme::Light)`) omits all dark theme classes and `data-theme` attributes from generated HTML. `html::Page` also emits `<meta name="color-scheme">`, adaptive `<meta name="theme-color">`, and `<meta name="htmx-config">` enabling automatic HTMX 2 `422` form swaps. All scaffolded pages and forms (`slabs new app`, `slabs new slab --html`, `slabs new bug-report`) are mobile-first responsive and bind `.theme(ctx.config.default_theme)`.
- **Signed URLs, signed cookies, and purpose-bound AES-256-GCM encryption (`slabs-auth`):** Added `Auth::sign_url` / `verify_signed_url`, `Auth::sign_cookie` / `verify_cookie`, and `Auth::encrypt_str` / `decrypt_str` (AES-256-GCM via `ring` with SHA-256 purpose-bound key derivation and random 12-byte nonces). All three rotate cleanly across `SLABS_PREVIOUS_SECRET_KEYS`.
- **Shared SSRF-hardened HTTP client and HTML email layout (`slabs-webhooks`, `slabs-http`, `slabs-html`, `slabs-framework`):** Added `ctx.http_client()` (lazily backed by `slabs_webhooks::build_ssrf_safe_http_client()`) for outbound API calls and `email_layout(title, body)` for responsive inline-styled transactional HTML emails.
- **Plain-form test helper (`slabs-test`):** Added `TestApp::post_plain_form` and `TestApp::post_plain_form_with_cookie` (without `HX-Request: true`) for testing progressive enhancement when JavaScript is disabled.
- **Automated GitHub Releases (`.github/workflows/release.yml`):** Tag pushes matching `v*.*.*` now publish the matching `CHANGELOG.md` release notes to GitHub Releases automatically after crates.io publishing succeeds.

### Fixed

- **Security and fail-closed hardening (`slabs-core`, `slabs-auth`, `slabs-mail`, `slabs-webhooks`, `slabs-http`, `slabs-html`, `slabs-realtime`, `slabs-cli`):**
  - Unrecognized `SLABS_ENV` values fail closed as `Production` and reject boot in `AppConfig::validate()`.
  - `SLABS_SECRET_KEY` trims surrounding whitespace so mounted secret files with trailing newlines rotate cleanly.
  - `slabs::redact::redact_text` now scrubs `whsec_` secrets, URL `user:pass@` credentials, and prefixed secrets inside URL query parameters; `Webhooks::mark_failed` and `Jobs::mark_dead` scrub persisted errors.
  - `Auth::dummy_password_hash()` and malformed/non-Argon2id fallback verification run exclusively inside `spawn_blocking`; `Auth::verify_with_domain` rejects empty keys; `Auth::consume_magic_link` supports `SLABS_PREVIOUS_SECRET_KEYS` and uses `ctx.clock` with bounded eviction; `optional_auth` and `is_metrics_authorized` accept case-insensitive `Bearer` schemes.
  - `Mailer` rejects `tls=opportunistic` and `#fragment` bypasses in production SMTP URLs and caches the `AsyncSmtpTransport` pool.
  - `Webhooks` blocks 6to4, Teredo, ORCHID, and IPv4-translated IPv6 ranges in SSRF checks, skips inactive/already-delivered rows in `deliver_http`, and evicts expired keys inline inside `claim_idempotency_in_tx`.
  - `csrf_middleware` and `validate_ws_origin` evaluate explicit `cors_origins` / `allowed_origins` before rejecting `Sec-Fetch-Site: cross-site` and reject `Origin` headers containing paths or queries.
  - `render_markdown` blocks `\\` and `\/` URLs and `redirect_external` parses URLs via `url::Url::parse`.
  - `slabs check` now catches `sqlx::query_scalar` and turbofish `sqlx::query_as::<...>` SQL interpolation, fixes `re_` false positives on snake_case strings, and supports `// slabs:allow-secret: <reason>`.
- **Lifecycle, shutdown, and concurrency fixes (`slabs-db`, `slabs-jobs`, `slabs-storage`, `slabs-realtime`, `slabs-http`, `slabs-framework`):**
  - `SlabsApp::serve` now binds the TCP listener before spawning background tasks, shuts down active SSE and WebSocket streams via `Realtime::shutdown()`, fits HTTP + worker drain inside `SLABS_SHUTDOWN_TIMEOUT_SECS` (default lowered from `30s` to `15s`), aborts timed-out workers before `checkpoint_and_close()`, and closes reader/checkpoint SQLite pools before running the final `PRAGMA wal_checkpoint(TRUNCATE)`.
  - Fixed `run_ws_loop` potential send deadlock by splitting the WebSocket sink/stream in a structured `tokio::join!`.
  - Fixed `JobRegistry::spawn_workers` / `spawn_schedules` dropping their shutdown watch sender immediately, and fixed `spawn_housekeeping_with_shutdown` busy-looping when a watch sender drops.
  - Raised `JOB_LEASE_SECONDS` from `300` to `330` (> 300s job timeout) and added optimistic lease `WHERE` guards on `mark_done`, `mark_failed`, and `mark_dead`.
  - Added RAII temp-file cleanup on cancelled `Storage::put_stream` uploads, switched S3 client timeouts to `connect_timeout(10s)` + `read_timeout(60s)`, and added RFC 5987 `filename*=UTF-8''` support for non-ASCII filenames.
  - Isolated `AppCtx::connect` in `AppEnv::Test` from ambient shell S3/Resend/SMTP env vars, wired `Clock` into `Storage`, `Mailer`, `Webhooks`, `AuditLog`, and `Incidents`, and fixed `Incidents::resolve` / `close_stale` overwriting `last_seen_at`.
- **Performance, correctness, and ergonomics (`slabs-db`, `slabs-cache`, `slabs-assets`, `slabs-http`, `slabs-build`, `slabs-test`, `slabs-cli`):**
  - Lowered SQLite reader pool `cache_size` from 64 MiB to 8 MiB per connection (~192 MiB ceiling instead of 1.09 GiB), added 6 missing system-table indexes, switched `Cache::get` to `db.reader()`, and made `Db::execute_sql_file` async.
  - Lazily initialized `reqwest::Client` in `Storage`, `Mailer`, and `Webhooks`; precomputed `Assets::stylesheet_urls` / `behavior_urls`; removed per-request `Mutex` lock from `HttpMetrics::route_sources`; avoided key allocation on `RateLimiter::check` hits.
  - Preserved `413 Payload Too Large` and `415 Unsupported Media Type` in `SlabJson` / `SlabForm`, added RFC 9110 `q=` parsing to `wants_json`, added `Vary: Accept, HX-Request` to `HtmlOrJson`, and logged `http_request` spans at `info` level.
  - Fixed `slabs-build` `{out}` route parameter shadowing, `clippy::single_char_add_str` on single-char literal segments, unnecessary `discovered_slabs.rs` rewrites, and nonexistent `jobs/` rerun-if-changed churn.
  - Fixed `TestResponse::session_cookie()` on rotated sessions, stopped `TestApp::post_form` from sending empty `Cookie:` headers, fixed `slabs incidents perf` reading `max_latency_ms`, allowed `slabs.deliver_webhook` in `slabs job run`, and fixed `--app-dir` working directory in `slabs dev` and `slabs db prepare`.

## [0.13.0] - 2026-12-04

### Added

- **Compile-time typed reverse route URLs (`slabs-build`):** `slabs::discover_slabs!()` now generates `pub mod routes` (`crate::routes::<feature>::<action>(...)`) from static `SlabDef::<method>("<path>", ...)` declarations with automatic RFC 3986 path-segment percent-encoding, zero proc macros, and zero central registry files.
- **Static route-contract checks (`slabs-cli`):** `slabs check` and `slabs doctor` now detect duplicate `(HTTP method, path)` registrations before router startup (`duplicate-route` error) and flag static `hx-get`/`hx-post`/`hx-put`/`hx-patch`/`hx-delete` attributes targeting non-existent routes (`broken-htmx-target` warning).
- **Structured HTTP extractors and content negotiation (`slabs-http`, `slabs-framework`):** Added `SlabJson<T>`, `SlabForm<T>`, and `SlabQuery<T>` converting Axum deserialization/syntax rejections into Slabs' structured `SlabError` JSON envelope (`422` / `400`), plus `wants_json(&headers)` and `HtmlOrJson::negotiate(&headers, html_fn, json_fn)`.
- **One-off CLI job runner (`slabs-cli`, `slabs-framework`):** Added `slabs job list`, `slabs job run <name> [--payload <json>]`, `SlabsApp::run_job_now`, and `SLABS_RUN_JOB` / `SLABS_RUN_JOB_PAYLOAD` handling inside `SlabsApp::serve` so any discovered `jobs/*.rs` file can run once with full `AppCtx` and exit cleanly without modifying `src/main.rs`.
- **Graceful shutdown drain cap & progressive form helpers (`slabs-core`, `slabs-html`, `slabs-framework`):** Added `SLABS_SHUTDOWN_TIMEOUT_SECS` (`AppConfig::with_shutdown_timeout_secs`, default `30s`) to bound HTTP/worker drain before SQLite `TRUNCATE` checkpointing, plus `field_error`, `error_summary`, `htmx::form_error_response`, and `htmx::form_error_retarget`.
- **All-env secret redaction & test dynamic scrubber (`slabs-core`, `slabs-http`, `slabs-db`, `slabs-jobs`, `slabs-test`):** Added segment-aware `slabs::redact::{is_sensitive_key, redact_uri_str, redact_json, redact_text}` (zero-alloc fast path on clean URIs, never over-redacting `status_code`, `author_id`, `cache_key`, or `token_count`), wired automatically into `TraceLayer` request spans, `Incidents::record` (before fingerprinting), and `Jobs::mark_failed`. Added test-only `slabs_test::redact_dynamic` to normalize prefixed ULIDs, RFC 3339 timestamps, and `/assets/<hash>/` paths in deterministic assertions.

## [0.12.0] - 2026-12-04

### Added

- **Dedicated off-path SQLite WAL checkpointer (`slabs-db`, `slabs-framework`):** File-backed writer pools now set `PRAGMA wal_autocheckpoint = 0` so HTTP writes never stall on inline checkpoints. Added `WalCheckpointStats`, `Db::checkpoint_passive`, `Db::checkpoint_restart`, and `Db::spawn_wal_checkpointer_with_shutdown` (running `PASSIVE` at 4 MiB and `RESTART` at 40 MiB on a dedicated 1-connection pool), automatically spawned by `SlabsApp::serve` and verified under 32-writer / 20-reader contention.
- **Injectable `Clock` across `AppCtx` (`slabs-core`, `slabs-auth`, `slabs-cache`, `slabs-jobs`, `slabs-http`, `slabs-framework`):** Added `Clock` (`system`, `fixed`, `now`, `now_rfc3339`, `advance`, `set`, `reset`) exposed on `ctx.clock`, `slabs::Clock`, and `slabs::prelude::Clock`, and wired into session expiry, cache TTLs, and delayed job scheduling.
- **Time-travel & side-effect test helpers (`slabs-test`):** Added `TestApp::advance_time(Duration)`, `TestApp::enqueued_jobs()`, `TestApp::audit_entries(limit)`, and `slabs_test::eventually(timeout, condition)` for deterministic tests without fixed sleeps.
- **Stricter Clippy & `slabs check` guardrails (`slabs-cli`):** `slabs new app` now denies `let_underscore_must_use`, `unused_result_ok`, and `core::result::Result::unwrap_or_default` (via `clippy.toml` with a prescriptive `reason`), configures `[profile.release]` (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`), and `slabs check` adds `junk-drawer-module` (Error), `oversized-slab` (Warning, >600 non-test lines), and `test-sleep` (Warning).
- **Workspace MSRV & API-compat Clippy config (`clippy.toml`, `Cargo.toml`):** Added root `clippy.toml` (`msrv = "1.85"`, `avoid-breaking-exported-api = true`), `unexpected_cfgs` (`cfg(docsrs)`), and `flate2` `zlib-rs` + `runtime_detection` for SIMD-accelerated HTTP gzip compression.

### Fixed

- **Clean starter `schema.sql` (`slabs-cli`):** `slabs new app` now writes the canonical empty domain schema snapshot matching `Db::dump_schema_sql()`, so newly generated apps pass `slabs check --no-docs` immediately with zero `[SCHEMA]` drift.

## [0.11.0] - 2026-12-04

### Added

- **Managed zero-spawn WebSocket streams (`slabs-realtime`, `slabs-framework`):** Added `Realtime::ws_stream(ws, topic)`, `WsStream`, `WsPeer`, and `format_ws_envelope`. Drives bidirectional WebSocket upgrades in a single `tokio::select!` loop with automatic `MAX_WS_MESSAGE_BYTES` / `MAX_WS_FRAME_BYTES` limits, 25-second ping keep-alives, lag resilience, optional `PresenceGuard` lifecycle tracking (`.presence(...)`), and direct client replies (`peer.send_text`, `peer.send_json`, `peer.close`) with zero manual `tokio::spawn` tasks.
- **Mechanical Dune-style guardrails in `slabs new app` (`slabs-cli`):** Generated applications now ship strict `[lints.clippy]` rules (`unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `indexing_slicing`, `dbg_macro`, `print_stdout`, `print_stderr`, `allow_attributes_without_reason`, `await_holding_lock`, `await_holding_refcell_ref`, `disallowed_methods`, `disallowed_types`) and a root `clippy.toml` exempting `#[cfg(test)]` modules while banning `std::thread::sleep`, blocking `std::fs::*`, detached `tokio::task::spawn`, raw `sqlx::Pool::{connect, connect_with, begin}`, `sqlx::sqlite::SqlitePoolOptions`, and legacy `slabs_db::Db::pool` with agent-prescriptive `reason` prompts pointing to `AppCtx` APIs and `slabs docs read <topic>`.
- **Architectural & SQLite WAL checks in `slabs check` (`slabs-cli`):** Added seven deterministic checks (`forbidden-mvc-layout`, `cross-slab-import`, `multi-route-slab`, `bare-allow-in-slab`, `write-on-reader-pool`, `select-on-writer-pool`, and `untransacted-multi-write`) plus a `clippy guardrails` check in `slabs doctor`.
- **Uniform agent-prescriptive diagnostics (`slabs-cli`):** Every `[security]`, `[sql]`, and `[explain]` finding now prints an actionable `fix:` line and a verified `doc: Run: slabs docs read <topic>` command.

### Changed

- **Workspace lint hardening (`Cargo.toml`, `slabs-build`):** Enabled `allow_attributes_without_reason`, `dbg_macro`, `todo`, `unimplemented`, `await_holding_lock = "deny"`, and `await_holding_refcell_ref = "deny"` across all 16 workspace crates, and updated `slabs-build` to emit an explicit `reason` on `collect_schedules()`.
- **Long app name formatting (`slabs-cli`):** `slabs new app` now wraps `TestApp::boot(...)` across lines when the app name pushes the line past 100 characters so newly generated apps pass `cargo fmt --check` immediately.

## [0.10.0] - 2026-12-04

### Added

- **Typed `html::Page` builder and `html::Theme` (`slabs-html`, `slabs-framework`):** Added `Page::new(title, body)` with `.lang(...)`, `.theme(Theme::Dark | Theme::Light | Theme::System)`, `.theme_color(...)`, `.description(...)`, `.body_class(...)`, `.stylesheets(...)`, `.scripts(...)`, `.render()`, `From<Page> for Markup`, and `IntoResponse`. `html::document(...)` delegates to `Page::new` for full backwards compatibility.
- **Auto-discovered `_`-prefixed helper modules (`slabs-build`):** `slabs_build::discover()` now declares top-level `_`-prefixed files in `slabs/` (such as `slabs/_layout.rs`, accessible via `crate::discovered_slabs::_layout::...`) and feature-local `_`-prefixed files in `slabs/<feature>/` (such as `slabs/<feature>/_helpers.rs`, accessible via `super::_helpers::...`) without registering them as routes in `collect_slabs()`.
- **Server-rendered HTML slab scaffolding (`slabs new slab --html`):** Added `--html` to `slabs new slab` to generate Maud + `html::Page` + `htmx::is_htmx` pages for `GET` and Maud + `Form` HTMX fragment handlers for mutations (defaulting route paths to `/<feature>/<name>`).
- **`TestApp::post_form` convenience helper (`slabs-test`):** Added `TestApp::post_form(uri, form_body)` for unauthenticated URL-encoded HTMX form requests.

### Fixed

- **PWA service worker path parity (`slabs-cli`):** Aligned `slabs new app`'s `slabs/pwa/service_worker.rs` route to `/sw.js` to match `slabs_html::SW_REGISTER_JS`.
- **Per-slab body limit on generated bug reports (`slabs-cli`):** `slabs new bug-report` now attaches `.max_body_bytes(21 * 1024 * 1024)` directly to `SlabDef`.
- **Bundled offline docs and skills (`slabs-framework`, `slabs-cli`):** Synced all 25 reorganized guides (including the four end-to-end verified Store tutorials and `getting-started/anatomy.md`) into `crates/slabs/docs/`, fixed `put_scoped_stream` in `skills/add-slab/SKILL.md`, and updated skills to reference `slabs docs read principles`.

## [0.9.0] - 2026-12-03

### Added

- **Explicit public route enforcement (`SlabDef::public()` and `missing-auth-guard`):** Added `SlabDef::public()` and `RouteMeta::public` in `slabs-http` and `slabs-core`. `slabs check` now fails with `missing-auth-guard` on any slab that neither calls an auth guard (`require_session`, `require_admin`, `require_auth`, `require_write_auth`) nor declares `.public()`.
- **CI auth-downgrade gate (`slabs manifest --fail-on-auth-downgrade`):** Exits non-zero when `slabs manifest --diff` detects a weakened auth guard or newly enabled `skip_csrf`.
- **Typed `AppConfig` builder methods (`slabs-core`):** Added fluent `with_*` setters (`with_bind_addr`, `with_cookie_secure`, `with_csrf_enforce`, `with_trust_proxy`, `with_cors_origins`, `with_max_body_bytes`, `with_max_blob_bytes`, `with_job_concurrency`, `with_job_poll_interval_ms`, `with_job_retention_days`, `with_slow_request_ms`, `with_slow_job_ms`, `with_incident_stale_days`, `with_webhooks_live`, `with_webhooks_allow_local`).
- **Fail-closed unknown `SLABS_*` environment variable detection (`slabs-core`):** Added `AppConfig::unknown_slabs_env_vars` and `unknown_slabs_env_vars_from`. `AppConfig::validate` rejects unrecognized `SLABS_*` variables in `staging` and `production` and warns in development.
- **Offline docs discovery in `slabs-framework`:** Documented `slabs docs path`, `slabs docs list`, and `slabs docs read <topic>` in crate rustdocs and bundled skills.

## [0.8.0] - 2026-12-03

### Added

- **Offline version-matched documentation (`slabs docs`):** Bundled framework Markdown guides inside `slabs-framework` (`docs/INDEX.md` and topic guides) and added `slabs docs path`, `slabs docs list`, and `slabs docs read [topic]` to read guides matching `Cargo.lock` offline.
- **Zero-downtime signing key rotation (`SLABS_PREVIOUS_SECRET_KEYS`):** Added `previous_secret_keys` to `AppConfig` and `Auth` so existing session cookies and signed tokens verify against prior keys while new values sign with `SLABS_SECRET_KEY`.
- **`slabs-test` auth and assertion helpers:** Added `TestApp::acting_as`, `TestApp::acting_as_bearer`, and chainable `TestResponse` assertions (`assert_status`, `assert_ok`, `assert_created`, `assert_no_content`, `assert_unauthorized`, `assert_forbidden`, `assert_not_found`, `assert_unprocessable`, `assert_redirect`, `assert_contains`, `assert_header`).
- **Lean dev profile in `slabs new app`:** Generated `Cargo.toml` sets `[profile.dev.package."*"] debug = false` to cut debug build disk usage and link times.

## [0.7.2] - 2026-12-03

### Changed

- **Cross-harness agent skills:** `slabs new app` writes canonical skills to `.agents/skills/` and symlinks `.claude/skills` so Claude Code, Codex, Cursor, and GitHub Copilot share one set of skills, with a byte-for-byte parity test against `skills/*/SKILL.md`.
- **Renamed `DOCTRINE.md` to `PRINCIPLES.md`** and aligned skill references and rustdoc comments.

## [0.7.1] - 2026-12-03

### Added

- **Automatic `schema.sql` sync and drift check:** `slabs db migrate` refreshes domain-only `schema.sql` automatically in local development (skip with `--no-dump` or `SLABS_ENV=staging|production`), `slabs db dump-schema` generates `schema.sql` deterministically offline from `migrations/`, and `slabs check` catches `schema.sql` drift (`[SCHEMA]`).

## [0.7.0] - 2026-12-03

### Added

- **UTC-timestamped migrations (`slabs new migration <name>`):** Generates `migrations/<YYYYMMDDHHMMSS>_<slug>.sql` so parallel agents do not collide on migration numbers.
- **Compile-time schedule discovery (`collect_schedules()`):** `slabs-build` scans `jobs/*.rs` for top-level `pub fn schedule() -> ScheduleDef` outside comments, strings, and `#[cfg(test)]` blocks and generates `collect_schedules()`.
- **Domain-only `schema.sql`:** `Db::dump_schema_sql` excludes framework `slabs_*` system tables so `schema.sql` reflects application tables only.
- **Static SQL bind checks and IDOR heuristics (`slabs-cli`):** `[sql]` verifies `?` placeholder counts match `.bind(...)` calls 1:1, `[security]` warns on unguarded parameterized domain queries (`possible-idor`, suppressible with `// slabs:allow-unscoped: <reason>`), and `slabs check --changed` / `--slab` fail when a targeted slab has zero tests (`--no-tests=fail`).

## [0.6.0] - 2026-12-03

### Added

- **Explicit `DbAdapter` / `SqliteAdapter` boundary (`slabs-db`):** Separated the SQLite WAL adapter behind `DbAdapter` and failed closed on `postgres://` URLs with `SlabError::BadRequest` instead of opening a stray SQLite file.
- **Automatic background housekeeping (`slabs-jobs`, `slabs-http`):** Added `SLABS_JOB_RETENTION_DAYS` (default `7`, `0` disables) and background housekeeping that prunes expired sessions, magic links, cache rows, completed jobs, and stale incidents.
- **Streaming blob storage (`slabs-storage`):** Added `Storage::put_stream`, `Storage::put_scoped_stream`, `Storage::get_stream`, `Storage::get_scoped_stream`, and `BlobMeta::into_safe_stream_response`, enforcing `SLABS_MAX_BLOB_BYTES` while streaming.
- **Per-slab body size limits (`slabs-http`):** Added `SlabDef::max_body_bytes(usize)` so individual upload or webhook slabs can override `SLABS_MAX_BODY_BYTES`.
- **Full offline SQL validation (`slabs check`):** Added `Db::validate_sql_statement` and automatic `[sql]` syntax, table, and column verification for `SELECT`, `INSERT`, `UPDATE`, `DELETE`, and `WITH` literals in `slabs/` and `jobs/`.

## [0.5.1] - 2026-12-03

### Added

- **PaaS ergonomics (`slabs-core`, `slabs-http`, `slabs-cli`):** Honored `PORT` when `SLABS_BIND` is unset, added `SLABS_MAIL_FROM` support, detected PaaS git SHA environment variables (`RAILWAY_GIT_COMMIT_SHA`, `RENDER_GIT_COMMIT`, `FLY_IMAGE_REF`), and updated the generated `Dockerfile` entrypoint to drop privileges via `setpriv`.

## [0.5.0] - 2026-12-03

### Added

- **Sub-second selective verification (`slabs check --slab <feature>/<action>` and `slabs check --changed [--base <ref>]`):** Runs `rustfmt --edition 2021 --check`, `[security]` static analysis, optional query-plan checks, and targeted `cargo nextest run -E 'test(discovered_slabs::<feature>::<action>)'` (with automatic `cargo test` fallback) when only slab files change, and falls back cleanly to the full verification suite whenever shared files (`src/`, `migrations/`, `Cargo.toml`, `crates/`) change.
- **CI-time SQL query-plan gate (`slabs check --explain` and `--strict-explain`):** Boots an ephemeral in-memory SQLite database migrated from `migrations/` (or `schema.sql`), extracts static `SELECT`/`WITH` literals from `sqlx::query*` calls in non-test `slabs/` and `jobs/` code, runs `Db::explain_query_plan`, reports unindexed full-table `SCAN`s with suggested `CREATE INDEX` hints (honoring `// slabs:allow-scan: <reason>`), and fails CI when `--strict-explain` is set.
- **Comprehension-first route and contract diff (`slabs manifest [--json] [--write <path>] [--diff <snapshot_or_git_ref>]`):** Deterministically parses discovered slabs and jobs without compiling to print or snapshot routes, auth guards, `skip_csrf`, tables read and written, enqueued jobs, and test coverage, and diffs against a JSON snapshot or git ref with `[SECURITY]` alerts on auth guard weakening or newly enabled `skip_csrf`.
- **Ephemeral seeded preview sandbox (`slabs dev --ephemeral`):** Creates an isolated `0700` temp directory (`/tmp/slabs-ephemeral-<ulid>`), migrates and seeds an ephemeral SQLite database (`seeds.sql`), checkpoints WAL cleanly, binds an available localhost port with a fresh random 32-byte hex `SLABS_SECRET_KEY`, emits machine-readable `SLABS_EPHEMERAL_URL`, `SLABS_EPHEMERAL_DB`, and `SLABS_EPHEMERAL_SEEDED` lines, and cleans up the sandbox on exit.
- **Optimistic Offline Lock documentation:** Documented the opt-in `version INTEGER NOT NULL DEFAULT 1` + `WHERE id = ? AND version = ?` + `rows_affected() == 0` -> `SlabError::conflict(...)` (`409 Conflict`) pattern for shared form edits (and when to skip it) across `DOCTRINE.md`, `AGENTS.md`, `skills/add-slab/SKILL.md`, `skills/review-slab/SKILL.md`, and bundled starter skills.
- Updated `slabs new app` starter dependency versions to `slabs-framework = "0.5"` and `slabs-build = "0.5"`.

## [0.4.0] - 2026-12-03

### Added

- Slimmed 3-state (`open`, `resolved`, `reopened`) Active Failures Inbox in `slabs_incidents` and `slabs incidents list` (defaulting to `--status active`, with `--status open|reopened|resolved|all`), configurable automatic stale-incident closing via `SLABS_INCIDENT_STALE_DAYS` (default `30`, `0` disables), and ready-to-paste `repro_test` skeletons returned by `GET /_slabs/incidents/{id}` and displayed by `slabs incidents show <id>`.
- Guaranteed `job_dead` incident capture when background job workers encounter invalid JSON payloads, paired with `slab_file`-tagged structured `tracing` logs on HTTP requests for fast log correlation.
- `slabs new bug-report [--feature support] [--name report_bug]` generator scaffolding a zero-JS, user-owned multipart bug-report slab with Basecoat form helper (`bug_report_form`), session guard, dual IP + user rate limiting, up to 3 image/video/text attachments stored under the `"bug_report"` blob scope, server-side metadata capture (`referer_path` with query string stripped, `user_agent`, `git_sha`, `app_env`), and co-located tests.
- Clean SQLite `PRAGMA wal_checkpoint(TRUNCATE)` execution during `SIGTERM` / `SIGINT` graceful drain in `SlabsApp::serve`, plus database-aware `slabs deploy init --target <kamal|fly|vps> --db <sqlite|postgres>` templates (single-writer `boot.limit: 1` + `proxy.buffering` / `strategy = "immediate"` for SQLite vs multi-host rolling deploys with `boot.limit: 50%` / `strategy = "rolling"` and no `/data` volume for PostgreSQL).
- Updated `slabs new app` starter dependency versions to `slabs-framework = "0.4"` and `slabs-build = "0.4"`.

### Removed

- Built-in HTML incidents dashboard, ticket-tracker workflow states, stdio MCP subcommand, browser error beacon, and framework-managed bug-report JavaScript widget in favor of the lean 3-state JSON/CLI Active Failures Inbox and editable user-owned `slabs new bug-report` slabs.

## [0.3.0] - 2026-12-02

### Added

- `DOCTRINE.md` defining the eight architectural pillars of Slabs, `skills/deploy-app/SKILL.md` for production deployment and fast rollback workflows, and `skills/fix-incident/SKILL.md` for closed-loop incident and performance triage.
- Built-in incident tracking via the `slabs_incidents` system table, `GET /_slabs/incidents`, `GET /_slabs/incidents/{id}`, and `POST /_slabs/incidents/{id}/resolve` for runtime errors (`http_5xx`, `panic`, `job_dead`) and slow operations (`slow_request`, `slow_job`).
- Per-route latency histograms (`p50`/`p95`/`p99`/`max`, slow request counts, and 5xx counts) in `GET /_slabs/metrics` and `Db::explain_query_plan` in `slabs-db` for asserting indexed SQLite query plans in co-located tests.
- `slabs incidents` CLI subcommand (`list`, `show`, `resolve`, `perf`) with `--json` output and `SLABS_URL`/`SLABS_METRICS_TOKEN` support in `slabs-cli`.
- Fail-closed `AppEnv` (`Development`, `Staging`, `Production`) configuration validation in `slabs-core` (`SLABS_ENV`, mandatory 32-byte random `SLABS_SECRET_KEY` in staging and production, opt-in `SLABS_CORS_ORIGINS`, and gated `SLABS_TRUST_PROXY`).
- Realtime `Presence` tracking in `slabs-realtime` for online room and document participants.
- Readiness and observability endpoints `GET /health/ready` and `GET /_slabs/metrics` in `slabs-http`.
- Static `[security]` analyzer inside `slabs check` with `cargo metadata` multi-level workspace discovery, checking SQL interpolation, unannotated `PreEscaped(`, `unsafe` code and `unsafe_code = "forbid"`, hardcoded secrets, `.unwrap()`/`.expect(` in `slabs/` and `jobs/`, missing co-located tests, `config.secret_key` reuse in webhook HMAC checks, WebSocket upgrades missing `validate_ws_origin`, manual `CONTENT_DISPOSITION` on blob downloads, `style=(format!` / `hx-vals=(format!` attribute injection, service-worker `fetch` listeners missing `self.location.origin`, and auth timing/session-fixation warnings.
- `slabs doctor` subcommand checking the Rust toolchain, `unsafe_code = "forbid"`, `schema.sql`, `.dockerignore`, `Dockerfile` hardening (`SLABS_ENV=production`, `SLABS_COOKIE_SECURE=true`, `--locked`, non-root `USER`, `/health/ready`), `SLABS_ENV`/`SLABS_SECRET_KEY`, and security scan status.
- `ClientIp` request-parts extractor and `RateLimiter::check_pair` dual IP + account rate limiter in `slabs-http` (re-exported in `slabs::http` and `slabs::prelude`).
- `Auth::rotate_session_in_tx` and `Auth::revoke_all_for_user_in_tx` in `slabs-auth` for transactional session rotation and full session + access-token revocation.
- `Webhooks::list_deliveries_for_scope` and `Webhooks::verify_signed_timestamped_webhook` in `slabs-webhooks` for tenant-scoped delivery listing and timestamp-bound inbound HMAC verification.
- `slabs deploy init --target <kamal|fly|vps>` generating production deployment templates for Kamal 2 (`config/deploy.yml`), Fly.io (`fly.toml`), and bare VPS hosts (`deploy/Caddyfile` and hardened `systemd` unit).
- Upgraded `slabs new app` output with versioned `slabs-framework = "0.3"` and `slabs-build = "0.3"` dependencies, `#[cfg(test)]` gating on `test_app()`, multi-stage `cargo-chef` `Dockerfile` with pinned Litestream `v0.3.13`, `docker-entrypoint.sh`, `.dockerignore`, finalized monochrome Rust Orange carved `S` monolith `assets/icon.svg`, and all five bundled `.claude/skills/` playbooks (including `fix-incident`).

### Security

- DNS-resolving SSRF guard on outbound webhooks in `slabs-webhooks` blocking private, loopback, link-local, and metadata IP addresses at connect time.
- Fetch Metadata CSRF protection (`Sec-Fetch-Site`) on state-changing browser requests in `slabs-http`, with explicit per-route `.skip_csrf()` opt-out on `SlabDef` instead of blanket `/webhooks/*` path exemptions so cookie-authenticated webhook management routes stay protected.
- Blob scope isolation via nullable `slabs_blobs.scope` (`Storage::put_scoped` and `Storage::get_scoped`) in `slabs-db`, `slabs-storage`, and `slabs-http`, tagging bug-report attachments with `"bug_report"` so general `/uploads/{blob_id}` handlers calling `get_scoped(id, None)` cannot leak incident screenshots.
- Offloaded Argon2id password hashing and verification onto `tokio::task::spawn_blocking` in `slabs-auth`.
- Safe blob serving defaults (`X-Content-Type-Options: nosniff` and safe `Content-Disposition` handling) in `slabs-storage` and `slabs-http`.
- Strict identifier, app name, route path, `HttpMethod` enum, and `[package]` TOML validation in `slabs-cli`.
- Hardened generated PWA service worker (`slabs/pwa/service_worker.rs`) with same-origin checks before caching or `clients.openWindow`, stale-while-revalidate for `/_slabs/vendor/`, and `try/catch` around `event.data.json()`.
- Least-privilege `permissions: { contents: read }` in generated `.github/workflows/ci.yml`.

## [0.2.0] - 2026-12-02

### Added

- Multi-field procedural validation (`Validate` and `SlabError::ValidationErrors`) in `slabs-core`.
- Purpose-bound signed expiring tokens (`Auth::sign_token` and `Auth::verify_token`) in `slabs-auth`.
- Cursor/keyset pagination (`Pagination`, `CursorPage`), transactional audit log (`AuditLog`, `AuditEntry`, `ctx.audit`), `slabs_idempotency_keys` and `slabs_audit_log` system tables, and `execute_sql_file` in `slabs-db`.
- Signed one-shot flash cookies (`Flash`, `FlashKind`, `htmx::set_flash`, `htmx::take_flash`, `htmx::flash_redirect`, `html::flash_banner`) and PWA `<head>` tags plus service-worker registration in `slabs-html`.
- Inbound HMAC-SHA256 webhook verification (`verify_incoming_hmac_sha256`), replay timestamp checks (`verify_timestamp_window`), and transactional idempotency claims (`claim_idempotency_in_tx`) in `slabs-webhooks`.
- Opt-in image resizing (`features = ["images"]`, `Storage::put_resized_image`) in `slabs-storage` and `slabs-framework`.
- Automatic OpenAPI 3.1 export at `GET /_slabs/openapi.json` with optional `SlabDef::input_schema` and `SlabDef::output_schema` in `slabs-core` and `slabs-http`.
- `slabs check` full 5-step CI command, `slabs db seed`, and Progressive Web App (`slabs/pwa/manifest.rs`, `slabs/pwa/service_worker.rs`, `assets/icon.svg`), `Dockerfile`, `litestream.yml`, and `seeds.sql` generation in `slabs new app`.

## [0.1.0] - 2026-12-02

### Added

- Compile-time file discovery (`slabs-build`) for `slabs/<feature>/*.rs` and `jobs/*.rs`.
- Core utilities (`slabs-core`): prefixed ULIDs (`id::new`), URL slugs (`slug::slugify`), fractional list positioning (`position::between`), SHA-256 content fingerprints (`fingerprint`), `SlabError` HTTP mapping, `AppConfig`, and `AppManifest`.
- Split SQLite WAL read/write pools with `BEGIN IMMEDIATE` transactions and `PgDb` PostgreSQL support (`slabs-db`), plus `QueryBuilder`, `fts5_query`, and `dump_schema_sql`.
- Authentication (`slabs-auth`): Argon2id password hashing, cookie sessions, single-use 6-character magic links, and SHA-256 hashed Bearer tokens.
- HTTP router and runtime (`slabs-http`, `slabs`): Axum 0.8 `MethodRouter` merging, gzip and brotli compression, ULID `X-Request-Id`, explicit fixed-window `RateLimiter`, `SLABS_LOG_FORMAT=json`, and graceful `SIGINT`/`SIGTERM` shutdown.
- Hypermedia HTML UI (`slabs-html`, `slabs-assets`): Maud markup, safe `render_markdown` (`pulldown-cmark` with raw HTML and unsafe URL schemes stripped), vendored MIT Basecoat UI, HTMX 2, SSE, Idiomorph, Alpine.js 3, and content-hashed static assets.
- Durable SQLite job queue (`slabs-jobs`), Resend and SMTP outbox mailer (`slabs-mail`), local and S3 SigV4 blob storage (`slabs-storage`), SQLite TTL cache (`slabs-cache`), in-process SSE/WebSocket pub-sub (`slabs-realtime`), HMAC-SHA256 webhooks with loopback SSRF guard (`slabs-webhooks`), isolated parallel test helper (`slabs-test`), and CLI (`slabs-cli`).
- Three focused agent skills under `skills/`: `add-slab`, `add-migration`, and `review-slab`.
