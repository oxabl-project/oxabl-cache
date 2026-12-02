#!/usr/bin/env bash
# Builds what the browser tests start besides the app: the cache server from the root workspace,
# and tests/browser/world, which starts the fake identity provider of tests/e2e. The world's
# lockfile starts as a copy of the root Cargo.lock, so it builds the versions the root workspace
# pins and none newer.
set -euo pipefail

app=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$app/.." && pwd)
world="$app/tests/browser/world"

cargo build --locked --manifest-path "$root/Cargo.toml" -p oxabl-cache-server
cp "$root/Cargo.lock" "$world/Cargo.lock"
cargo build --manifest-path "$world/Cargo.toml"
