<div class="slabs-hero">
  <img src="assets/slabs-logo.svg" alt="Slabs" height="54" class="slabs-hero-wordmark" />
  <div class="slabs-badges">
    <span class="slabs-badge slabs-badge-accent">v0.7.2</span>
    <span class="slabs-badge slabs-badge-blue">slabs-framework</span>
    <span class="slabs-badge">MIT License</span>
    <span class="slabs-badge">Rust 1.85+</span>
    <span class="slabs-badge">Zero Node</span>
  </div>
  <p class="slabs-hero-lead">Everything you need to build and ship web apps in Rust.</p>
  <p>Slabs is a full-stack Rust web framework where every route lives in one self-contained file, from auth guards and raw SQL transactions to server-rendered HTML, JSON APIs, or Markdown. With compile-time discovery, run as many parallel contributors or AI agents as you want and merge dozens of endpoints at once with zero merge conflicts.</p>
  <div class="slabs-actions">
    <a class="slabs-btn slabs-btn-primary" href="tutorials/first-slabs-app.html">Build your first app</a>
    <a class="slabs-btn" href="explanation/principles.html">Read the principles</a>
    <a class="slabs-btn" href="https://github.com/sogamoso/slabs">Source on GitHub</a>
  </div>
</div>

## Get started

Install the CLI, generate a standalone application, and run the health check before writing your first endpoint:

```bash
cargo install slabs-cli
slabs new app my_app
cd my_app
slabs doctor
slabs dev
```

`slabs new app` creates a working project with `slabs-framework`, compile-time slab, job, and schedule discovery, gitignored Tailwind CSS v4 compiled in dev and in the `cargo-chef` and Litestream `Dockerfile`, bundled `.agents/skills/` (with a `.claude/skills` symlink for cross-harness discovery), and a GitHub Actions CI workflow. In Rust code, `slabs-framework` exposes the `slabs` crate name (`use slabs::prelude::*;`).

## Follow a tutorial

Start here if you want to build something real and see every piece run together.

<div class="slabs-grid">
  <a class="slabs-card" href="tutorials/first-slabs-app.html">
    <div class="slabs-card-kicker">Tutorial 1</div>
    <div class="slabs-card-title">Build your first Slabs app in 10 minutes</div>
    <div class="slabs-card-desc">Generate a project, write a SQLite migration, add two endpoints with co-located tests, and run the dev server.</div>
  </a>
  <a class="slabs-card" href="tutorials/realtime-htmx-sse.html">
    <div class="slabs-card-kicker">Tutorial 2</div>
    <div class="slabs-card-title">Add live updates with SSE, HTMX, and Idiomorph</div>
    <div class="slabs-card-desc">Stream server-rendered HTML fragments to connected tabs, morph the DOM in place, and track online presence.</div>
  </a>
</div>

## Read the guides

Jump straight to a task when you know what you need to build, lock down, or deploy.

<div class="slabs-grid">
  <a class="slabs-card" href="how-to/atomic-transactions-and-jobs.html">
    <div class="slabs-card-kicker">How-to</div>
    <div class="slabs-card-title">Atomic transactions, jobs, and streaming blobs</div>
    <div class="slabs-card-desc">Commit domain writes, queued jobs, audit entries, and signed webhooks inside BEGIN IMMEDIATE, export auto-discovered job schedules, guard shared edits with Optimistic Offline Lock, and stream large uploads with SlabDef::max_body_bytes.</div>
  </a>
  <a class="slabs-card" href="how-to/authentication-and-rate-limits.html">
    <div class="slabs-card-kicker">How-to</div>
    <div class="slabs-card-title">Auth, CSRF, and rate limits</div>
    <div class="slabs-card-desc">Use async Argon2id, __Host-slabs_session cookies, magic links, Bearer tokens, Fetch Metadata CSRF, and client IP limits.</div>
  </a>
  <a class="slabs-card" href="how-to/compile-time-sql-and-postgres.html">
    <div class="slabs-card-kicker">How-to</div>
    <div class="slabs-card-title">Offline and compile-time SQL verification</div>
    <div class="slabs-card-desc">Validate every static query and ?/.bind count offline in slabs check, keep schema.sql domain-only, generate .sqlx metadata with slabs db prepare, escape FTS5 queries, and use the SQLite DbAdapter boundary.</div>
  </a>
  <a class="slabs-card" href="how-to/pwa-and-production-deploy.html">
    <div class="slabs-card-kicker">How-to</div>
    <div class="slabs-card-title">Deploy to production and roll back fast</div>
    <div class="slabs-card-desc">Configure SLABS_ENV, run slabs doctor, generate single-writer SQLite configs for Kamal, Fly.io, or VPS, replicate with Litestream, and rely on automatic hourly housekeeping.</div>
  </a>
  <a class="slabs-card" href="how-to/formatting-linting-ci.html">
    <div class="slabs-card-kicker">How-to</div>
    <div class="slabs-card-title">Format, scan, lint, and test in CI</div>
    <div class="slabs-card-desc">Run slabs check with automatic offline [sql] and possible-idor checks, compact warnings (--verbose), strict --changed/--slab test gates, and --explain audits, diff PR contracts with slabs manifest --diff, and test in slabs dev --ephemeral.</div>
  </a>
  <a class="slabs-card" href="how-to/agent-skills.html">
    <div class="slabs-card-kicker">How-to</div>
    <div class="slabs-card-title">Use Slabs agent skills</div>
    <div class="slabs-card-desc">Pair AGENTS.md with five focused skills covering slabs, migrations, code review, deploys, and incident fixes.</div>
  </a>
  <a class="slabs-card" href="how-to/incidents-and-performance.html">
    <div class="slabs-card-kicker">How-to</div>
    <div class="slabs-card-title">Track incidents, bug reports, and performance</div>
    <div class="slabs-card-desc">Capture crashes, slow routes, and user bug reports in slabs_incidents, inspect /_slabs/metrics, and fix issues with the CLI and signed webhooks.</div>
  </a>
</div>

## Study reference apps

Real applications teach faster than isolated snippets. Three full-stack apps rebuilt from Ruby on Rails live in [`sogamoso/slabs-examples`](https://github.com/sogamoso/slabs-examples).

<div class="slabs-grid-3">
  <a class="slabs-card" href="https://github.com/sogamoso/slabs-examples/tree/main/campfire">
    <div class="slabs-card-kicker slabs-card-kicker-blue">Group chat</div>
    <div class="slabs-card-title">Campfire</div>
    <div class="slabs-card-desc">27 slabs and 2 jobs. Live SSE rooms, FTS5 message search, emoji boosts, file uploads, and webhook bots.</div>
  </a>
  <a class="slabs-card" href="https://github.com/sogamoso/slabs-examples/tree/main/fizzy">
    <div class="slabs-card-kicker slabs-card-kicker-blue">Kanban tracker</div>
    <div class="slabs-card-title">Fizzy</div>
    <div class="slabs-card-desc">28 slabs and 2 jobs. Passwordless magic links, Bearer API tokens, native dialog modals with Idiomorph, and signed webhooks.</div>
  </a>
  <a class="slabs-card" href="https://github.com/sogamoso/slabs-examples/tree/main/writebook">
    <div class="slabs-card-kicker slabs-card-kicker-blue">Publishing</div>
    <div class="slabs-card-title">Writebook</div>
    <div class="slabs-card-desc">25 slabs and 1 job. Markdown pages, picture uploads, SHA-256 conflict checks, fractional ordering, and porter FTS5 search.</div>
  </a>
</div>

## Read the principles and dive deeper

Understand the engineering choices behind Slabs, why it rejects MVC layers, hidden callbacks, and Node build chains, or look up exact APIs and system tables.

<div class="slabs-grid">
  <a class="slabs-card" href="explanation/principles.html">
    <div class="slabs-card-kicker">Principles</div>
    <div class="slabs-card-title">The Slabs principles</div>
    <div class="slabs-card-desc">Eight engineering choices that keep endpoints local, transactions explicit, builds fast, and rollbacks predictable.</div>
  </a>
  <a class="slabs-card" href="reference/crates-and-appctx.html">
    <div class="slabs-card-kicker slabs-card-kicker-blue">Reference</div>
    <div class="slabs-card-title">Crates, AppCtx, CLI, and system tables</div>
    <div class="slabs-card-desc">Exact signatures for all 16 crates, the SQLite DbAdapter boundary, automatic housekeeping, streaming blobs, per-slab body limits, CLI tools, environment variables, and built-in routes.</div>
  </a>
</div>

## For AI agents

Point your coding agent directly at the plain-text index, the single-file Markdown handbook, or any page's raw Markdown source under `raw/`.

<div class="slabs-agent-bar">
  <span>Static Markdown exports are generated on every build for direct context loading.</span>
  <div class="slabs-actions">
    <a class="slabs-btn" href="llms.txt">llms.txt</a>
    <a class="slabs-btn" href="llms-full.txt">llms-full.txt</a>
    <a class="slabs-btn" href="https://sogamoso.github.io/slabs-docs/raw/explanation/principles.md">raw/principles.md</a>
  </div>
</div>
