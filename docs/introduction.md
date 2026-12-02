# Slabs documentation

Slabs is an MIT-licensed, batteries-included Rust web framework built around self-contained Transaction Scripts, raw SQL, and compile-time file discovery.

- **Framework repository:** [`sogamoso/slabs`](https://github.com/sogamoso/slabs)
- **Full-stack example apps (Campfire, Fizzy, Writebook):** [`sogamoso/slabs-examples`](https://github.com/sogamoso/slabs-examples)
- **Agent-readable index:** [`llms.txt`](llms.txt) and [`llms-full.txt`](llms-full.txt)

## How these docs are organized

This handbook follows the [Diataxis](https://diataxis.fr/) documentation structure:

- **Tutorials** guide you step by step from a blank directory to a running Slabs application.
- **How-to guides** give concrete recipes for transactions, jobs, auth, SQLite and PostgreSQL, agent skills, and CI.
- **Reference** lists every crate, `AppCtx` field, CLI command, environment variable, SQLite system table, and HTTP error code.
- **Explanation** covers why Slabs uses Transaction Scripts, split SQLite WAL pools, and zero-Node HTML over the wire, plus the Glossary and Architecture Decision Records.
