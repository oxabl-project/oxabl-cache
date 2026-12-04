#!/usr/bin/env bash
# Runs the billing live check against the real Stripe sandbox. Needs `STRIPE_TEST_KEY` (a sandbox
# key: rk_test_ or sk_test_), `pnpm run build`, `cargo build --bins` in app/ and the cache server's
# debug build in the workspace. Run it inside `nix develop`, from app/. Not part of CI.
set -euo pipefail

if [ -z "${STRIPE_TEST_KEY:-}" ]; then
    echo "stripe-live: STRIPE_TEST_KEY is not set: skipped" >&2
    exit 0
fi
case "$STRIPE_TEST_KEY" in
rk_test_* | sk_test_*) ;;
*)
    echo "stripe-live: STRIPE_TEST_KEY is not a sandbox key (rk_test_ or sk_test_): stopped" >&2
    exit 2
    ;;
esac
if ! command -v faketime >/dev/null; then
    echo "stripe-live: faketime is missing: run inside nix develop" >&2
    exit 2
fi
if [ -z "${STRIPE_CLI:-}" ]; then
    if command -v stripe >/dev/null; then
        STRIPE_CLI=$(command -v stripe)
    else
        STRIPE_CLI="$(nix build --no-link --print-out-paths nixpkgs#stripe-cli)/bin/stripe"
    fi
fi
export STRIPE_CLI

pnpm exec playwright test -c tests/stripe-live/playwright.config.ts "$@"
