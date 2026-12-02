#!/usr/bin/env bash
# Records the answers of a real oxabl-cache-server, built from this workspace, into a scratch
# directory and compares them by shape with the committed recordings the app's tests replay
# (tests/fixtures/server/): the calls, statuses and headers, and the members of every JSON body and
# their types. Fails, naming each difference, when the server and the app disagree on a route or a
# field. Ids, times and tokens are not compared.
#
# Usage: check-server-fixtures.sh   (inside `nix develop`; needs unprivileged user namespaces)
# OXABL_APP_FIXTURES_SCRATCH names an empty directory to use; it is kept. Without it a temporary
# one is made and removed.
set -euo pipefail

app=$(cd "$(dirname "$0")/.." && pwd)
committed="$app/tests/fixtures/server"

if [[ -n "${OXABL_APP_FIXTURES_SCRATCH:-}" ]]; then
    scratch="$OXABL_APP_FIXTURES_SCRATCH"
else
    scratch=$(mktemp -d)
    trap 'rm -rf "$scratch"' EXIT
fi
fresh="$scratch/recorded"
if [[ -e "$fresh" ]]; then
    echo "check-server-fixtures: $fresh exists; give an empty scratch directory" >&2
    exit 2
fi

"$app/scripts/record-server-fixtures.sh" "$fresh"
cd "$app"
node --experimental-strip-types scripts/compare-fixtures.ts "$committed" "$fresh"
