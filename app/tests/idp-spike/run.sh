#!/usr/bin/env bash
# Runs the Keycloak spike. Needs Docker, `pnpm run build`, `cargo build --bins` in app/, and
# `scripts/build-browser-world.sh` (the world binary only makes the test authority and its DNS).
# Run it inside `nix develop`, from app/. The Keycloak container is named below; the script
# refuses to start when one of that name exists, and removes its own on every exit.
set -euo pipefail

container=oxabl-idp-spike-keycloak
if [ -n "$(docker ps -a --filter "name=^${container}\$" --format '{{.ID}}')" ]; then
    echo "a container named ${container} exists: not started by this run" >&2
    exit 2
fi
trap 'docker rm -f "'"${container}"'" >/dev/null 2>&1 || true' EXIT

pnpm exec playwright test -c tests/idp-spike/playwright.config.ts "$@"
