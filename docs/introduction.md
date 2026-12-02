<div class="slabs-hero">
  <div class="slabs-hero-header">
    <img src="assets/slabs-logo.svg" alt="Slabs logo" width="56" height="56" class="slabs-hero-logo" />
    <div>
      <div class="slabs-badges">
        <span class="slabs-badge slabs-badge-accent">slabs-framework</span>
        <span class="slabs-badge">MIT License</span>
        <span class="slabs-badge">Rust 1.85+</span>
        <span class="slabs-badge">Zero Node / npm</span>
        <span class="slabs-badge">Agent-First</span>
      </div>
      <h1>Slabs Documentation</h1>
    </div>
  </div>
  <p>A batteries-included Rust web framework built around self-contained Transaction Scripts, raw SQL, split SQLite WAL pools, and compile-time file discovery.</p>
  <div class="slabs-actions">
    <a class="slabs-btn slabs-btn-primary" href="tutorials/first-slabs-app.html">Start the 10-minute tutorial</a>
    <a class="slabs-btn" href="https://github.com/sogamoso/slabs">Framework on GitHub</a>
    <a class="slabs-btn" href="https://github.com/sogamoso/slabs-examples">Example apps</a>
  </div>
</div>

## Explore by Diataxis quadrant

<div class="slabs-grid">
  <a class="slabs-card" href="tutorials/first-slabs-app.html">
    <div class="slabs-card-kicker">Tutorials</div>
    <div class="slabs-card-title">Learn by building</div>
    <div class="slabs-card-desc">Build your first Slabs app in 10 minutes, then add live SSE updates with HTMX and Idiomorph.</div>
  </a>
  <a class="slabs-card" href="how-to/atomic-transactions-and-jobs.html">
    <div class="slabs-card-kicker">How-to guides</div>
    <div class="slabs-card-title">Solve specific tasks</div>
    <div class="slabs-card-desc">Atomic transactions with jobs, sessions and Bearer auth, compile-time SQL, PostgreSQL, agent skills, and CI.</div>
  </a>
  <a class="slabs-card" href="reference/crates-and-appctx.html">
    <div class="slabs-card-kicker">Reference</div>
    <div class="slabs-card-title">Look up exact APIs</div>
    <div class="slabs-card-desc">All 16 workspace crates, AppCtx fields, CLI subcommands, environment variables, system tables, and error codes.</div>
  </a>
  <a class="slabs-card" href="explanation/transaction-scripts-for-agents.html">
    <div class="slabs-card-kicker">Explanation</div>
    <div class="slabs-card-title">Understand the design</div>
    <div class="slabs-card-desc">Why Transaction Scripts fit parallel AI agents, SQLite WAL split pools, zero-Node HTML, glossary, and ADRs.</div>
  </a>
</div>

## Install

```bash
cargo add slabs-framework
cargo install slabs-cli
slabs new app my_app
```

In Rust code, `slabs-framework` exposes the `slabs` library name (`use slabs::prelude::*;`).

## For AI coding agents

<div class="slabs-agent-bar">
  <span>Point your coding agent directly at the static plain-text handbook or structured index.</span>
  <div class="slabs-actions">
    <a class="slabs-btn" href="llms.txt">llms.txt</a>
    <a class="slabs-btn" href="llms-full.txt">llms-full.txt</a>
  </div>
</div>
