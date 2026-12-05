#!/usr/bin/env bash
# Runs the identity provider spikes, Keycloak's and then Zitadel's. Needs Docker, `pnpm run build`,
# `cargo build --bins` in app/, and `scripts/build-browser-world.sh` (the world binary only makes
# the test authority and its DNS). Run it inside `nix develop`, from app/.
#
#   bash tests/idp-spike/run.sh                      both, one after the other
#   bash tests/idp-spike/run.sh zitadel -g "A no"    one, with Playwright arguments
#
# Each spike refuses to start when a container or network of its names exists, and the script
# removes them on every exit, so a name that exists at the end of a run was made by it. The exit
# code is the first non-zero exit of a spike; every spike runs.
set -euo pipefail

keycloak_containers=(oxabl-idp-spike-keycloak)
zitadel_containers=(oxabl-idp-spike-zitadel-proxy oxabl-idp-spike-zitadel-login oxabl-idp-spike-zitadel-api oxabl-idp-spike-zitadel-db)
zitadel_network=oxabl-idp-spike-zitadel

for name in "${keycloak_containers[@]}" "${zitadel_containers[@]}"; do
    if [ -n "$(docker ps -a --filter "name=^${name}\$" --format '{{.ID}}')" ]; then
        echo "a container named ${name} exists: not started by this run" >&2
        exit 2
    fi
done
if [ -n "$(docker network ls --filter "name=^${zitadel_network}\$" --format '{{.ID}}')" ]; then
    echo "a network named ${zitadel_network} exists: not started by this run" >&2
    exit 2
fi

cleanup() {
    docker rm -f -v "${keycloak_containers[@]}" "${zitadel_containers[@]}" >/dev/null 2>&1 || true
    docker network rm "${zitadel_network}" >/dev/null 2>&1 || true
}
trap cleanup EXIT

specs=(keycloak zitadel)
if [ "${1:-}" = keycloak ] || [ "${1:-}" = zitadel ]; then
    specs=("$1")
    shift
fi

status=0
for spec in "${specs[@]}"; do
    code=0
    pnpm exec playwright test -c tests/idp-spike/playwright.config.ts "${spec}.spec.ts" "$@" || code=$?
    echo "${spec}: exit ${code}"
    if [ "${status}" -eq 0 ]; then
        status=${code}
    fi
done
exit "${status}"
