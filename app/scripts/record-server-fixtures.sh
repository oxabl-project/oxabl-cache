#!/usr/bin/env bash
# Records the answers of a real oxabl-cache-server, built from this workspace, into
# tests/fixtures/server/. The app's client tests replay them through client::fake().
#
# Run inside `nix develop` from anywhere. It needs unprivileged user and network namespaces,
# as the e2e OIDC tests do: the fake identity provider listens on its own address.
set -euo pipefail

app=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$app/.." && pwd)
output="$app/tests/fixtures/server"

mkdir -p "$output"
cd "$root"
OXABL_APP_FIXTURES_DIR="$output" cargo test --locked -p oxabl-cache-e2e --test app_fixtures -- --exact \
    record_the_answers_the_app_client_is_tested_with
echo "recorded $(find "$output" -name '*.json' | wc -l) files in $output"
