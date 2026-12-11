# Releasing

Three library crates are published to crates.io so that oxabl can depend on them as normal semver dependencies:

| Crate | Purpose |
| --- | --- |
| `oxabl-cache-format` | Byte formats, no keys |
| `oxabl-cache-crypto` | Client-side cryptography |
| `oxabl-cache-client` | Client library used by oxabl |

Every other crate (server, admin, member CLI, stores, metadata, http, oidc, core and the test crates) is `publish = false`. The server image and the binaries are not part of this flow.

release-please's `cargo-workspace` plugin reads every workspace member, so:

- each crate states a literal `version` (the plugin cannot read `version.workspace = true`);
- the unpublished crates are in the config with `skip-github-release` and `skip-changelog`: their versions move with their dependencies, but they get no tag, release or changelog;
- the dependency graph has no cycle, dev-dependencies included. A suite that needs a crate and the crates built on it lives in its own test crate, as `tests/core-behaviour` does.

The gate fixture (`scripts/gate-fixture`), the fuzz targets (`fuzz`), the desktop app (`desktop`) and the web app (`app`) are separate workspaces with their own lock files. Each member a lock file pins has an `extra-files` entry for that file, so a release bumps it too; otherwise the lock goes stale and a `--locked` build fails. release-please parses TOML values as `{value: ...}`, so a filter compares `@.name.value`.

A package that was never released sets `initial-version` (the desktop app: `0.1.0`). Without it, release-please makes its first release `1.0.0`.

`scripts/check-release-graph.sh` checks all of this on every PR (CI job `dependency-gate`).

## Versions

The three crates version independently, starting at `0.1.0`. [release-please](https://github.com/googleapis/release-please) reads conventional commits on `main` and keeps a release PR open with the version bumps and changelogs (`feat` bumps the minor, `fix` the patch, while the major is 0). Dependents of a bumped crate are bumped with it. Path dependencies between the published crates carry `version` as well as `path`; release-please keeps both in step.

A change that a published dependent needs (a new feature or API) must be a `feat` or `fix` commit, not `refactor` or `chore`: release-please bumps only for those, and the publish job would otherwise package the dependent against the old version on crates.io. `scripts/check-publishable.sh` packages each crate against crates.io on the release PR (CI job `publishable`) and fails on a missing bump.

Merging the release PR tags `<crate>-v<version>` and starts the build and publish jobs of `.github/workflows/release.yml`:

1. build and test the workspace with `--locked --release`;
2. `scripts/publish-workspace.sh` publishes every workspace crate that is not `publish = false`, in dependency order, skipping versions crates.io already has. A crates.io rate limit is waited out for up to 30 minutes; re-running the workflow is always safe.

The first release, `0.1.0`, is already in the manifest: run the `Release` workflow manually (`workflow_dispatch`) to publish it.

## The desktop app

`desktop/` is a `simple` release-please package (tag `oxabl-cache-desktop-v<version>`): its
version lives in `desktop/Cargo.toml` and `desktop/Cargo.lock`, both `extra-files`, and the format,
crypto and client packages list `desktop/Cargo.lock` too, so a bump of theirs keeps the app's lock
file in step. A desktop release runs the `desktop` job of `release.yml`, which builds the binary
against glibc 2.34 (`desktop/scripts/package.sh`, cargo-zigbuild) and attaches the tarball and its
SHA-256 to the GitHub release.

## The web app

`app/` is a `simple` release-please package (component `oxabl-cache-app`, tag `oxabl-cache-app-v<version>`, first release `0.1.0`). Its version lives in `app/Cargo.toml` and `app/Cargo.lock`, both `extra-files`, so a release keeps the app's lock file in step. The app's one path dependency on a workspace crate is `oxabl-cache-format` (the `.oxabl/cache.toml` format table, without features), so that package lists `app/Cargo.lock` in its `extra-files`. Another path dependency needs the same entry; `scripts/check-release-graph.sh` fails without it.

A release publishes no crate and no tarball. The tag starts `.github/workflows/image.yml`, which builds `deploy/app/Containerfile`, runs `deploy/app/smoke.sh` on it, pushes `ghcr.io/oxabl-project/oxabl-cache-app` with the tags `<version>`, `<major>.<minor>` and `latest`, and signs the digest. The server image has its own tags (`v*`) and does not build on an app tag.

## Secrets

| Secret | Used for |
| --- | --- |
| `RELEASE_TOKEN` | release-please opens the release PR with it, so the PR triggers CI (the default `GITHUB_TOKEN` does not) |
| `CARGO_REGISTRY_TOKEN` | crates.io token that may publish the three crates |

## Checking a release locally

```sh
cargo package -p oxabl-cache-format -p oxabl-cache-crypto -p oxabl-cache-client --locked
cargo publish --dry-run -p oxabl-cache-format -p oxabl-cache-crypto -p oxabl-cache-client --locked
cargo package -p oxabl-cache-client --list
scripts/check-publishable.sh
```

The first two resolve the three crates from this tree; the script resolves each crate's dependencies from crates.io, as the publish job does for every version crates.io already has.

A package holds `src/`, the manifest and a README only; tests and examples are excluded.
