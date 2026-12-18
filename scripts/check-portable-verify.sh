#!/usr/bin/env bash
# Runs the pure Rust ID token tests, which compile out whenever `seal` is on, and fails when
# none ran. Usage: check-portable-verify.sh
set -euo pipefail

out="$(cargo test --locked -p oxabl-cache-crypto --no-default-features --features portable \
  --test portable_tokens 2>&1)" || {
  echo "$out" >&2
  exit 1
}
echo "$out"
grep -Eq 'test result: ok\. [1-9][0-9]* passed' <<<"$out" || {
  echo "check-portable-verify: no portable test ran" >&2
  exit 1
}
