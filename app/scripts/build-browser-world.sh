#!/usr/bin/env bash
# Builds what the browser tests start besides the app: the cache server, and
# tests/browser/world, which starts the fake identity provider of tests/e2e. Both are members of
# the root workspace, so one build with the root's Cargo.lock and target directory makes them.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)

cargo build --locked --manifest-path "$root/Cargo.toml" -p oxabl-cache-server -p oxabl-cache-app-browser-world
