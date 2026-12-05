#!/usr/bin/env bash
# Checks a deployed pair, the cache server and the app, from outside, with no secret, and stops
# at the first deviation. Run it after each deploy step (docs/hosting/deploy-cloud.md).
#   server: GET /v1/health answers 204; GET /v1/auth/login-config without a tenant answers 400
#           with the error envelope (with SMOKE_TENANT=t_..., 200 with the sign-in fields);
#           /admin/v1 and /metrics on the public listener refuse a request without a token.
#   app:    GET /up answers 200; the sign-in page carries the page lock-down headers;
#           POST /hooks/cache and /hooks/stripe refuse an unsigned post as configured
#           (401 and 400; a 503 means the hook's secret is not set).
# Usage: smoke.sh <server-url> <app-url> [--server-only | --app-only]
#   SMOKE_SIGN_IN_PAGE: the app's sign-in page (default /log-in, the hosted service's;
#                       a self-hosted app has /sign-in).
set -euo pipefail

fail() { echo "FAIL: $*" >&2; exit 1; }
[ $# -ge 2 ] || fail "usage: smoke.sh <server-url> <app-url> [--server-only | --app-only]"
server="${1%/}"
app="${2%/}"
only="${3:-}"
case "$only" in "" | --server-only | --app-only) ;; *) fail "unknown option $only" ;; esac
page="${SMOKE_SIGN_IN_PAGE:-/log-in}"
work="$(mktemp -d "${TMPDIR:-/tmp}/oxabl-cloud-smoke.XXXXXX")"
trap 'rm -rf "$work"' EXIT

# Sends one request; leaves the status in $code, the headers in $work/headers and the body in
# $work/body. A failed connection is status 000.
request() {
  code="$(curl -sS --max-time 20 -o "$work/body" -D "$work/headers" -w '%{http_code}' \
    -A "oxabl-cache-cloud-smoke" "$@" 2>"$work/error")" || code=000
}
expect() {
  local want="$1" what="$2"
  [ "$code" = "$want" ] || fail "$what: expected $want, got $code $(head -c 300 "$work/body") $(cat "$work/error")"
}
header() { grep -i "^$1:" "$work/headers" | head -1 | cut -d: -f2- | tr -d '\r' || true; }
ok() { echo "ok   $*"; }

check_server() {
  request "$server/v1/health"
  expect 204 "GET /v1/health"
  ok "server health"

  if [ -n "${SMOKE_TENANT:-}" ]; then
    request "$server/v1/auth/login-config?tenant=$SMOKE_TENANT"
    expect 200 "GET /v1/auth/login-config?tenant=$SMOKE_TENANT"
    for field in '"tenant":"' '"issuer":"https://' '"client_id":"' '"scopes":\[' '"clients":{'; do
      grep -q "$field" "$work/body" || fail "login-config lacks $field: $(head -c 300 "$work/body")"
    done
    ok "server login-config for $SMOKE_TENANT"
  else
    request "$server/v1/auth/login-config"
    expect 400 "GET /v1/auth/login-config without a tenant"
    for field in '"error":{' '"code":"' '"message":"' '"request_id":"'; do
      grep -q "$field" "$work/body" || fail "login-config error lacks $field: $(head -c 300 "$work/body")"
    done
    ok "server login-config asks for a tenant"
  fi
  case "$(header content-type)" in *application/json*) ;; *) fail "login-config is not JSON" ;; esac

  request "$server/admin/v1/health"
  expect 401 "GET /admin/v1/health without a token (admin_on_public)"
  ok "server operator API refuses a missing token"
  request "$server/metrics"
  expect 401 "GET /metrics without a token (metrics_token_env)"
  ok "server metrics refuse a missing token"
}

check_app() {
  request "$app/up"
  expect 200 "GET /up"
  ok "app up"

  request "$app$page"
  expect 200 "GET $page"
  local policy
  policy="$(header content-security-policy)"
  for part in "default-src 'none'" "script-src 'nonce-" "'strict-dynamic'" "frame-ancestors 'none'" \
    "base-uri 'none'" "form-action 'self'" "require-trusted-types-for 'script'"; do
    case "$policy" in *"$part"*) ;; *) fail "$page: the Content-Security-Policy lacks $part: $policy" ;; esac
  done
  case "$(header cross-origin-opener-policy)" in *same-origin*) ;; *) fail "$page: no Cross-Origin-Opener-Policy same-origin" ;; esac
  case "$(header referrer-policy)" in *no-referrer*) ;; *) fail "$page: no Referrer-Policy no-referrer" ;; esac
  local nonce
  nonce="$(sed -n "s/.*script-src 'nonce-\([^']*\)'.*/\1/p" <<<"$policy")"
  if [ -z "$nonce" ] || ! grep -q "nonce=\"$nonce\"" "$work/body"; then
    fail "$page: no script carries the policy's nonce"
  fi
  ok "app $page has the page lock-down"

  request -X POST -H 'content-type: application/json' --data '[]' "$app/hooks/cache"
  [ "$code" != 503 ] || fail "POST /hooks/cache answers 503: CACHE_EVENTS_SECRET is not set"
  expect 401 "POST /hooks/cache unsigned"
  ok "app /hooks/cache refuses an unsigned post"

  request -X POST -H 'content-type: application/json' --data '{}' "$app/hooks/stripe"
  [ "$code" != 503 ] || fail "POST /hooks/stripe answers 503: STRIPE_WEBHOOK_SECRET or STRIPE_SECRET_KEY is not set"
  expect 400 "POST /hooks/stripe unsigned"
  ok "app /hooks/stripe refuses an unsigned post"
}

[ "$only" = --app-only ] || check_server
[ "$only" = --server-only ] || check_app
echo "cloud smoke: ok (server $server, app $app)"
