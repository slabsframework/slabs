# Releasing Slabs to crates.io

All 16 workspace crates share one version in the root `Cargo.toml` (`[workspace.package].version` and internal `[workspace.dependencies]` versions). The main facade package publishes to `crates.io` as `slabs-framework` and exposes the Rust library name `slabs` (`use slabs::prelude::*;`).

## One-time setup

1. Create an API token on [crates.io/settings/tokens](https://crates.io/settings/tokens) with the `publish-new` and `publish-update` scopes.
2. Add the token as a repository secret named `CARGO_REGISTRY_TOKEN` in `sogamoso/slabs` (Settings -> Secrets and variables -> Actions), or export it locally in your shell.

## Release checklist

1. Update `[workspace.package].version` and every internal `slabs-*` version under `[workspace.dependencies]` in `Cargo.toml`.
2. Move release notes into a versioned heading in `CHANGELOG.md`.
3. Run the full verification and dry-run script:

   ```bash
   mise exec -- sh scripts/publish.sh --dry-run
   ```

4. Commit the version bump and tag the release:

   ```bash
   git commit -am "chore(release): v0.1.0"
   git tag -a v0.1.0 -m "v0.1.0"
   git push origin main v0.1.0
   ```

Pushing a `v*.*.*` tag triggers [`.github/workflows/release.yml`](.github/workflows/release.yml), which verifies formatting, Clippy, Rustdoc, doctests, and `cargo nextest`, then runs `cargo publish --workspace` in dependency order.

To publish locally instead of via GitHub Actions:

```bash
CARGO_REGISTRY_TOKEN=cio... mise exec -- sh scripts/publish.sh --publish
```
