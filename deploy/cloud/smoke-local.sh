#!/usr/bin/env bash
# Runs smoke.sh against a local pair shaped like the Cloud deploy: the server with the operator
# API and /metrics on its public listener, and the hosted app with its hook secrets. It then
# breaks the pair twice and checks that smoke.sh fails each time, naming the fault: the app
# without CACHE_EVENTS_SECRET, and the server without admin_on_public.
# Usage: smoke-local.sh [server-binary] [app-binary]
#   defaults: target/debug/oxabl-cache-server and app/target/release/oxabl-cache-app, built by
#   `cargo build -p oxabl-cache-server` and deploy/cloud/build-app.sh (the app needs its
#   built frontend in app/public/build).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
server_bin="${1:-$root/target/debug/oxabl-cache-server}"
app_bin="${2:-$root/app/target/release/oxabl-cache-app}"
work="$root/target/cloud-smoke"
pids=()

cleanup() {
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }
free_port() { python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'; }
wait_for() {
  for _ in $(seq 1 100); do
    [ "$(curl -s -o /dev/null -w '%{http_code}' "$1" || true)" = "$2" ] && return 0
    sleep 0.1
  done
  fail "$1 did not answer $2"
}

[ -x "$server_bin" ] || fail "no server binary at $server_bin"
[ -x "$app_bin" ] || fail "no app binary at $app_bin"
[ -f "$root/app/public/build/manifest.json" ] || fail "no built frontend in app/public/build"
rm -rf "$work"
mkdir -p "$work"
export TMPDIR="$work"

# start_server <admin_on_public>
start_server() {
  local dir="$work/server-$1"
  mkdir -p "$dir"
  server_port="$(free_port)"
  cat >"$dir/server.toml" <<EOF
[server]
listen = "127.0.0.1:$server_port"
admin_listen = "127.0.0.1:0"
metrics_listen = "127.0.0.1:0"
admin_on_public = $1
$([ "$1" = true ] && echo 'metrics_token_env = "SMOKE_METRICS_TOKEN"')
[metadata]
url = "sqlite://$dir/meta.db"
[store]
kind = "fs"
root = "$dir/objects"
[keys]
url_key_env = "SMOKE_URL_KEY"
EOF
  SMOKE_METRICS_TOKEN="fake-metrics-token-local-smoke-0001" \
    SMOKE_URL_KEY="$(printf '%064d' 0)" \
    "$server_bin" --config "$dir/server.toml" serve >"$dir/stdout" 2>"$dir/stderr" &
  pids+=($!)
  server="http://127.0.0.1:$server_port"
  wait_for "$server/v1/health" 204
}

# start_app <name> [VAR=value ...]: the hosted app with fake hook secrets, then the overrides.
start_app() {
  local dir="$work/app-$1"
  shift
  mkdir -p "$dir"
  app_port="$(free_port)"
  app="http://127.0.0.1:$app_port"
  local env=(
    "APP_KEY=base64:$(head -c 32 /dev/urandom | base64)" APP_ENV=production APP_DEBUG=false
    "APP_URL=$app" "DATABASE_URL=sqlite://$dir/app.sqlite?mode=rwc"
    SESSION_DRIVER=database SESSION_ENCRYPT=true CACHE_STORE=database QUEUE_CONNECTION=database
    SERVER_HOST=127.0.0.1 "SERVER_PORT=$app_port" LOG_CHANNEL=stderr MAIL_MAILER=log
    HOSTED=true OPERATOR_CONSOLE=true "CACHE_SERVER_URL=$server" "CACHE_SERVER_PUBLIC_URL=$server"
    CACHE_EVENTS_SECRET=fake-cache-events-secret-local-smoke-0001
    STRIPE_SECRET_KEY=sk_test_fake-local-smoke-key-0001
    STRIPE_WEBHOOK_SECRET=whsec_fake-local-smoke-secret-0001
    "$@"
  )
  (cd "$root/app" && env "${env[@]}" "$app_bin" migrate --force >"$dir/migrate.log" 2>&1) ||
    fail "the app's migrations failed: $(tail -5 "$dir/migrate.log")"
  (cd "$root/app" && exec env "${env[@]}" "$app_bin" >"$dir/stdout" 2>"$dir/stderr") &
  pids+=($!)
  wait_for "$app/up" 200
}

# expect_failure <what> <message part>: smoke.sh must exit non-zero and name the fault.
expect_failure() {
  local out code=0
  out="$("$here/smoke.sh" "$server" "$app" 2>&1)" || code=$?
  [ "$code" != 0 ] || fail "smoke.sh passed $1"
  grep -qF -- "$2" <<<"$out" || fail "smoke.sh failed $1 without naming it: $out"
  echo "ok   smoke.sh fails $1"
}

start_server true
start_app good
"$here/smoke.sh" "$server" "$app"

start_app no-events-secret CACHE_EVENTS_SECRET=
expect_failure "without CACHE_EVENTS_SECRET" "CACHE_EVENTS_SECRET is not set"

start_server false
expect_failure "without admin_on_public" "GET /admin/v1/health without a token (admin_on_public): expected 401, got 404"

echo "cloud smoke, local pair: ok"
