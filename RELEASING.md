# Releasing Slabs to crates.io

All 16 workspace crates share one version in the root `Cargo.toml` (`[workspace.package].version` and internal `[workspace.dependencies]` versions). The main facade package publishes to `crates.io` as `slabs-framework` and exposes the Rust library name `slabs` (`use slabs::prelude::*;`).

## One-time setup

The release workflow publishes with crates.io trusted publishing, so the repository holds no crates.io token. Each run gets a temporary token from crates.io that is revoked when the job ends.

1. For each of the 16 crates, open its settings on crates.io as an owner, add a trusted publisher for GitHub, and enter owner `slabsframework`, repository `slabs`, workflow `release.yml`, and environment `release`.
2. In `slabsframework/slabs`, the `release` environment (Settings -> Environments) must list at least one required reviewer and allow deployments only from tags matching `v*.*.*`. Without a required reviewer, a pushed tag publishes with no approval.
3. A crate that has never been published cannot use trusted publishing yet. Publish its first version locally with a personal API token from [crates.io/settings/tokens](https://crates.io/settings/tokens) (scopes `publish-new` and `publish-update`), then add the trusted publisher and revoke the token.

## Release checklist

1. Update `[workspace.package].version` and every internal `slabs-*` version under `[workspace.dependencies]` in `Cargo.toml`.
2. Update `docs/` (`docs/src/`, `docs/versions.json`, `docs/scripts/build-llms.sh`, `docs/theme/theme-switcher.js`) and `site/index.html` for the new version, run `sh docs/scripts/sync-crate-docs.sh` to sync `docs/src/` into `crates/slabs/docs/`, and regenerate `crates/slabs/docs/INDEX.md`.
   Also bump the version in the SEO and agent discovery metadata: the JSON-LD `softwareVersion` and `version` fields and the footer in `site/index.html`, "Current release" in `site/llms.txt`, `version` in `site/.well-known/ai-catalog.json`, and the opening paragraph and "Slabs at a glance" table in `docs/src/introduction.md`. Run `git grep -n 'OLD_VERSION' -- site docs/src docs/scripts` to catch stragglers; the only expected hit is the archived-release list in `docs/src/introduction.md`.
3. Refresh the actions pinned in the workflows that `slabs new app` and `slabs deploy init --target fly` write. Every app created from this release starts with these hashes, so they should be current when it ships. A pin one major behind also makes Dependabot open a pull request in every new app on its first push. For each `CI_USES_*` const in `crates/slabs-cli/src/main.rs`, find the newest tag, including a new major version, and resolve it to its commit:

   ```bash
   gh api repos/docker/build-push-action/git/matching-refs/tags/v --paginate --jq '.[].ref' | sort -V | tail -1
   gh api repos/docker/build-push-action/commits/v7.4.0 --jq .sha
   ```

   `superfly/flyctl-actions` dropped the `v` prefix after `v1.4`, so match `tags/1` there, or the next major, instead of `tags/v`.

   Before moving an action to a new major, read its release notes for removed inputs, changed defaults, and a higher minimum runner version, and fix the generated workflow if it relies on any of them. Say in `CHANGELOG.md` what the move changes for apps, such as the Actions Runner version that self-hosted runners need.

   An action that this repository's workflows also use, such as `actions/checkout`, stays on the major that `.github/workflows/` uses. Its new major arrives here first through Dependabot, and the const follows; `generated_checkout_follows_this_repositorys_major_version` fails while the `actions/checkout` majors differ.

   Point `dtolnay/rust-toolchain` at the head of its `stable` branch (`gh api repos/dtolnay/rust-toolchain/commits/stable --jq .sha`), in `CI_USES_RUST_TOOLCHAIN` and in every workflow under `.github/workflows/`. Dependabot cannot bump it, because the action publishes no release tags. Copy the new hashes into the workflow example in `docs/src/getting-started/development.md` and run `sh docs/scripts/sync-crate-docs.sh`; the `development_guide_shows_the_generated_ci_workflow` test fails until the two match.

   The `TAILWIND_*`, `LITESTREAM_*`, and `BOMBADIL_*` consts pin the binaries that generated apps download and check before running. When you move one to a new release, change its version and every hash with it. Tailwind CSS publishes `sha256sums.txt` with each release. GitHub records a digest for each Bombadil asset:

   ```bash
   gh api repos/antithesishq/bombadil/releases/tags/v0.8.1 --jq '.assets[] | "\(.name) \(.digest)"'
   ```

   Litestream 0.3 publishes no checksums. The v0.3.13 hashes match the ones unrelated projects have recorded for the same archives since January 2025, which `gh search code <hash>` lists. Litestream 0.5 and later publish `checksums.txt` and GitHub records a digest for each asset, so take the hashes from there once Slabs moves to 0.5. That move replaces Litestream's backup storage format, so plan it on its own rather than as part of a routine refresh. Copy the new values into the workflow example in `docs/src/getting-started/development.md` too, and update the version wherever the docs name it (`git grep -n OLD_VERSION -- docs/src`).

   Refresh `CARGO_CHEF_IMAGE` too, to the newest `<cargo-chef>-rust-<rust>-slim-bookworm` tag whose Rust version is at least the workspace `rust-version`:

   ```bash
   curl -fsS 'https://hub.docker.com/v2/repositories/lukemathwalker/cargo-chef/tags?name=slim-bookworm&ordering=last_updated&page_size=25' | jq -r '.results[].name'
   ```

   Then update the tag in `docs/src/getting-started/deployment.md`; the `deployment_guide_names_the_pinned_cargo_chef_image` test fails until it matches. The reference apps' Dockerfiles use the same tag, so set it there too when you upgrade them for the release.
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

Pushing a `v*.*.*` tag triggers [`.github/workflows/release.yml`](.github/workflows/release.yml). Its `verify` job checks formatting, Clippy, Rustdoc, doctests, and `cargo nextest` with a read-only token. The `publish` job then waits for a reviewer to approve the `release` environment in the workflow run, so open the run and approve it. Only after approval does it get a temporary crates.io token and run `scripts/publish.sh --publish-only`, which publishes each crate in dependency order and skips versions already on crates.io. A last job creates the GitHub Release. To check the workflow without publishing, run it by hand with `dry_run` left on: only the `verify` job runs, ending with `cargo publish --workspace --dry-run`. When crates.io rate limits a crate with HTTP 429, the script retries it up to 10 times, 60 seconds apart (`PUBLISH_MAX_ATTEMPTS`, `PUBLISH_RETRY_DELAY_SECS`). If the job still fails, rerun it, and it picks up where it stopped. Pushing `main` (and publishing the GitHub Release) triggers [`.github/workflows/pages.yml`](.github/workflows/pages.yml) to deploy `site/` and versioned `docs/` to GitHub Pages.

## Post-release companion updates

Once the new version is live on crates.io, update the reference applications repository:

1. **`slabsframework/reference-apps`:** Upgrade `beacon/`, `campfire/`, `fizzy/`, and `writebook/` to the published `slabs-framework` and `slabs-build` version, adopt new framework features where they fit, sync `.agents/skills/`, and verify `slabs doctor` and `slabs check --no-docs --strict-explain`. Review any removed workflow tests against their replacements. For Rung 3, confirm the production-backed Stateright model and SQLite conformance tests both run. Report any lost properties or reduced bounds.
2. **`site/index.html`:** If slab/job counts changed in `slabsframework/reference-apps`, refresh the `#examples` counts in `site/index.html`.

To publish locally instead of via GitHub Actions, create a short-lived personal API token on crates.io, export it as `CARGO_REGISTRY_TOKEN` in your shell, run the script, and revoke the token afterwards:

```bash
mise exec -- sh scripts/publish.sh --publish
```
