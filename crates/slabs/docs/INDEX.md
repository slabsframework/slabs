# Slabs v0.22.1 offline documentation

Bundled Markdown guides matching the exact `slabs-framework` version pinned in `Cargo.lock`.
Read any topic directly with `slabs docs read <topic>` or open the files below.

## Getting Started

- `introduction.md`: Introduction
- `getting-started/anatomy.md`: Anatomy of a Slabs application
- `getting-started/configuration.md`: Configuration
- `getting-started/agent-skills.md`: Use Slabs agent skills in your workflow
- `getting-started/development.md`: Development, checks, and CI
- `getting-started/deployment.md`: Deployment and PWA

## Architectural Principles

- `architecture/principles.md`: Architectural principles
- `architecture/directory-structure.md`: Directory structure and Transaction Scripts
- `architecture/request-lifecycle.md`: Request lifecycle

## The Basics

- `basics/routing-and-slabs.md`: Routing and slabs
- `basics/html-and-frontend.md`: HTML over the wire with Maud, Tailwind v4, Basecoat, HTMX, and Alpine
- `basics/realtime.md`: Add live updates with SSE, HTMX, and Idiomorph

## Database

- `database/sql-and-migrations.md`: Raw SQL, migrations, and schema
- `database/sqlite-wal.md`: SQLite WAL split pools and `BEGIN IMMEDIATE`

## Digging Deeper

- `digging-deeper/transactions-and-jobs.md`: Write an atomic transaction with a background job
- `digging-deeper/workflow-verification.md`: Verify stateful workflows with Stateright
- `digging-deeper/multi-tenancy.md`: Multi-tenancy scoping
- `digging-deeper/incidents-and-performance.md`: Track incidents, bug reports, and performance

## Security

- `security/authentication.md`: Authenticate with sessions, magic links, and Bearer tokens
- `security/csrf-and-rate-limits.md`: CSRF, signing, and rate limits

## Tutorials

- `tutorials/create-a-store.md`: Create a store
- `tutorials/sign-up-and-settings.md`: Sign up and settings
- `tutorials/user-wishlists.md`: User wishlists
- `tutorials/product-reviews.md`: Product reviews

## Reference

- `reference/crates-and-appctx.md`: Workspace crates and `AppCtx` fields
- `reference/cli-and-env.md`: CLI commands and environment variables
- `reference/system-tables-and-routes.md`: System tables, built-in routes, middleware, and error codes
- `reference/glossary.md`: Glossary
