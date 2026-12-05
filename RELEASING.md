# Releasing Slabs to crates.io

All 16 workspace crates share one version in the root `Cargo.toml` (`[workspace.package].version` and internal `[workspace.dependencies]` versions). The main facade package publishes to `crates.io` as `slabs-framework` and exposes the Rust library name `slabs` (`use slabs::prelude::*;`).

## One-time setup

1. Create an API token on [crates.io/settings/tokens](https://crates.io/settings/tokens) with the `publish-new` and `publish-update` scopes.
2. Add the token as a repository secret named `CARGO_REGISTRY_TOKEN` in `sogamoso/slabs` (Settings -> Secrets and variables -> Actions), or export it locally in your shell.

## Release checklist

1. Update `[workspace.package].version` and every internal `slabs-*` version under `[workspace.dependencies]` in `Cargo.toml`.
2. Update `sogamoso/slabs-docs` for the new version, sync the Markdown guides into `crates/slabs/docs/`, and regenerate `crates/slabs/docs/INDEX.md`.
3. Move release notes into a versioned heading in `CHANGELOG.md` and update supported versions in `SECURITY.md` if needed.
4. Run the full verification and dry-run script:

   ```bash
   mise exec -- sh scripts/publish.sh --dry-run
   ```

5. Commit the version bump and tag the release:

   ```bash
   git commit -am "chore(release): v0.10.0"
   git tag -a v0.10.0 -m "v0.10.0"
   git push origin main v0.10.0
   ```

Pushing a `v*.*.*` tag triggers [`.github/workflows/release.yml`](.github/workflows/release.yml), which verifies formatting, Clippy, Rustdoc, doctests, and `cargo nextest`, then runs `cargo publish --workspace` in dependency order.

## Post-release companion updates

Once the new version is live on crates.io, update all three companion repositories:

1. **`sogamoso/slabs-docs`:** Cut and push the matching `vX.Y.Z` tag (before pushing `main` so GitHub Pages builds from the new tag) and update `versions.json`.
2. **`sogamoso/slabs-reference-apps`:** Upgrade `beacon/`, `campfire/`, `fizzy/`, and `writebook/` to the published `slabs-framework` and `slabs-build` version, adopt new framework features where they fit, sync `.agents/skills/`, and verify `slabs doctor` and `slabs check --no-docs --strict-explain`.
3. **`sogamoso/slabs-website`:** Update the homepage code tabs in `index.html` to reflect the latest APIs and idioms, update the capability cards if new features landed, and refresh the slab/job counts for `beacon`, `campfire`, `fizzy`, and `writebook`.

To publish locally instead of via GitHub Actions:

```bash
CARGO_REGISTRY_TOKEN=cio... mise exec -- sh scripts/publish.sh --publish
```
