# Releasing Slabs to crates.io

All 16 workspace crates share one version in the root `Cargo.toml` (`[workspace.package].version` and internal `[workspace.dependencies]` versions). The main facade package publishes to `crates.io` as `slabs-framework` and exposes the Rust library name `slabs` (`use slabs::prelude::*;`).

## One-time setup

1. Create an API token on [crates.io/settings/tokens](https://crates.io/settings/tokens) with the `publish-new` and `publish-update` scopes.
2. Add the token as a repository secret named `CARGO_REGISTRY_TOKEN` in `slabsframework/slabs` (Settings -> Secrets and variables -> Actions), or export it locally in your shell.

## Release checklist

1. Update `[workspace.package].version` and every internal `slabs-*` version under `[workspace.dependencies]` in `Cargo.toml`.
2. Update `docs/` (`docs/src/`, `docs/versions.json`, `docs/scripts/build-llms.sh`, `docs/theme/theme-switcher.js`) and `site/index.html` for the new version, run `sh docs/scripts/sync-crate-docs.sh` to sync `docs/src/` into `crates/slabs/docs/`, and regenerate `crates/slabs/docs/INDEX.md`.
   Also bump the version in the SEO and agent discovery metadata: the JSON-LD `softwareVersion` and `version` fields and the footer in `site/index.html`, "Current release" in `site/llms.txt`, `version` in `site/.well-known/ai-catalog.json`, and the opening paragraph and "Slabs at a glance" table in `docs/src/introduction.md`. Run `git grep -n 'OLD_VERSION' -- site docs/src docs/scripts` to catch stragglers; the only expected hit is the archived-release list in `docs/src/introduction.md`.
3. Refresh the actions pinned in the workflows that `slabs new app` and `slabs deploy init --target fly` write. Every app created from this release starts with these hashes, so they should be current when it ships. For each `CI_USES_*` const in `crates/slabs-cli/src/main.rs`, find the newest tag in the same major version (`superfly/flyctl-actions` tags have no `v` prefix) and resolve it to its commit:

   ```bash
   gh api repos/actions/checkout/git/matching-refs/tags/v4. --paginate --jq '.[].ref'
   gh api repos/actions/checkout/commits/v4.4.0 --jq .sha
   ```

   Point `dtolnay/rust-toolchain` at the head of its `stable` branch (`gh api repos/dtolnay/rust-toolchain/commits/stable --jq .sha`). Copy the new hashes into the workflow example in `docs/src/getting-started/development.md` and run `sh docs/scripts/sync-crate-docs.sh`; the `development_guide_shows_the_generated_ci_workflow` test fails until the two match.

   Refresh `CARGO_CHEF_IMAGE` the same way, to the newest `<cargo-chef>-rust-<rust>-slim-bookworm` tag whose Rust version is at least the workspace `rust-version`:

   ```bash
   curl -fsS 'https://hub.docker.com/v2/repositories/lukemathwalker/cargo-chef/tags?name=slim-bookworm&ordering=last_updated&page_size=25' | jq -r '.results[].name'
   ```

   Then update the tag in `docs/src/getting-started/deployment.md`; the `deployment_guide_names_the_pinned_cargo_chef_image` test fails until it matches.
4. Move release notes into a versioned heading in `CHANGELOG.md` and update supported versions in `SECURITY.md` if needed.
5. Run the full verification and dry-run script:

   ```bash
   mise exec -- sh scripts/publish.sh --dry-run
   ```

6. Commit the version bump, tag the release, and push the tag before `main` so GitHub Pages builds the new versioned docs from the tag:

   ```bash
   git commit -am "chore(release): v0.10.0"
   git tag -a v0.10.0 -m "v0.10.0"
   git push origin v0.10.0
   git push origin main
   ```

Pushing a `v*.*.*` tag triggers [`.github/workflows/release.yml`](.github/workflows/release.yml), which verifies formatting, Clippy, Rustdoc, doctests, and `cargo nextest`, then runs `scripts/publish.sh --publish-only`, which publishes each crate in dependency order and skips versions already on crates.io. When crates.io rate limits a crate with HTTP 429, the script retries it up to 10 times, 60 seconds apart (`PUBLISH_MAX_ATTEMPTS`, `PUBLISH_RETRY_DELAY_SECS`). If the job still fails, rerun it, and it picks up where it stopped. Pushing `main` (and publishing the GitHub Release) triggers [`.github/workflows/pages.yml`](.github/workflows/pages.yml) to deploy `site/` and versioned `docs/` to GitHub Pages.

## Post-release companion updates

Once the new version is live on crates.io, update the reference applications repository:

1. **`slabsframework/reference-apps`:** Upgrade `beacon/`, `campfire/`, `fizzy/`, and `writebook/` to the published `slabs-framework` and `slabs-build` version, adopt new framework features where they fit, sync `.agents/skills/`, and verify `slabs doctor` and `slabs check --no-docs --strict-explain`.
2. **`site/index.html`:** If slab/job counts changed in `slabsframework/reference-apps`, refresh the `#examples` counts in `site/index.html`.

To publish locally instead of via GitHub Actions:

```bash
CARGO_REGISTRY_TOKEN=cio... mise exec -- sh scripts/publish.sh --publish
```
