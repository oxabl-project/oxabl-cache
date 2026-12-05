#!/usr/bin/env bash
# Runs the app's typed client against a real oxabl-cache-server, with the fake identity provider
# of tests/e2e and no browser: tests/full_stack.rs makes every call the app makes in milestone 1,
# and hands the hook a batch the server's event sink signed. The e2e harness
# (tests/e2e/tests/app_fixtures.rs) starts the server, the provider, a tenant and the receiver at
# the app's hook address in a network namespace, and runs the app's two tests against them.
#
# Run inside `nix develop`; it needs unprivileged user namespaces, as the e2e OIDC tests do.
set -euo pipefail

app=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$app/.." && pwd)

if [[ -n "${OXABL_APP_FULL_STACK_SCRATCH:-}" ]]; then
    scratch="$OXABL_APP_FULL_STACK_SCRATCH"
else
    scratch=$(mktemp -d)
    trap 'rm -rf "$scratch"' EXIT
fi
report="$scratch/full-stack-report.txt"
rm -f "$report"

binary=$(cd "$app" && cargo test --locked --no-run --test full_stack --message-format=json \
    | jq -r 'select(.reason == "compiler-artifact" and .profile.test == true and .target.name == "full_stack") | .executable' \
    | tail -n 1)
if [[ -z "$binary" || ! -x "$binary" ]]; then
    echo "full-stack: the app's full_stack test did not build" >&2
    exit 1
fi

cd "$root"
OXABL_APP_FULL_STACK_BIN="$binary" OXABL_APP_FULL_STACK_REPORT="$report" \
    cargo test --locked -p oxabl-cache-e2e --test app_fixtures -- --exact --nocapture \
    run_the_apps_client_against_a_real_server

# The e2e test returns at once when it is not set up; only the app's own result counts.
if ! grep -q 'test result: ok. 2 passed; 0 failed' "$report" 2>/dev/null; then
    echo "full-stack: the app's test did not report a pass" >&2
    exit 1
fi
echo "full-stack: ok"
