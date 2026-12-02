#!/usr/bin/env bash
# Runs the built app image the way an operator would and fails on any deviation: non-root, no
# shell, read-only root filesystem, PORT honoured, /up on IPv4 and IPv6, a page that carries its
# Content-Security-Policy, a built asset, and a clean stop on SIGTERM.
# The container shares the host's network so that the IPv6 listener can be reached.
# Usage: smoke.sh [image]
set -euo pipefail

image="${1:-oxabl-cache-app:dev}"
name="oxabl-cache-app-smoke-$$"
volume="$name-storage"
host=localhost

cleanup() {
  docker rm -f "$name" >/dev/null 2>&1 || true
  docker volume rm -f "$volume" >/dev/null 2>&1 || true
}
trap cleanup EXIT
fail() { echo "FAIL: $*" >&2; docker logs "$name" >&2 2>&1 || true; exit 1; }

free_port() { python3 -c 'import socket; s = socket.socket(); s.bind(("", 0)); print(s.getsockname()[1])'; }
status() { curl -s -o /dev/null -w '%{http_code}' -H "Host: $host" "$@" || true; }

hardening=(--read-only --cap-drop ALL --security-opt no-new-privileges)
env=(-e "APP_KEY=base64:$(head -c 32 /dev/urandom | base64)" -e APP_ENV=production -e APP_DEBUG=false -e "APP_URL=http://$host")
docker volume create "$volume" >/dev/null

[ "$(docker image inspect "$image" --format '{{.Config.User}}')" = "65532:65532" ] || fail "image does not run as 65532"
docker run --rm "${hardening[@]}" --entrypoint /bin/sh "$image" -c true >/dev/null 2>&1 && fail "the image has a shell"

code=0
timeout 20 docker run --rm "${hardening[@]}" -e PORT=70000 "$image" >/dev/null 2>&1 || code=$?
[ "$code" = 2 ] || fail "a PORT out of range did not stop the launcher with 2 (exit $code)"

port="$(free_port)"
docker run -d --name "$name" --network host "${hardening[@]}" -v "$volume:/app/storage" "${env[@]}" -e "PORT=$port" "$image" >/dev/null
for _ in $(seq 1 50); do
  [ "$(status "http://127.0.0.1:$port/up")" = 200 ] && break
  sleep 0.2
done
[ "$(status "http://127.0.0.1:$port/up")" = 200 ] || fail "/up did not answer on IPv4, port $port"
[ "$(status "http://[::1]:$port/up")" = 200 ] || fail "/up did not answer on IPv6, port $port"

page="$(curl -s -D - -H "Host: $host" "http://127.0.0.1:$port/")"
grep -qi '^content-security-policy:.*script-src' <<< "$page" || fail "the page has no Content-Security-Policy"
asset="$(grep -o '/build/assets/[^"]*\.js' <<< "$page" | head -1)"
[ -n "$asset" ] || fail "the page names no built asset"
[ "$(status "http://127.0.0.1:$port$asset")" = 200 ] || fail "the built asset $asset is not served"

docker stop -t 15 "$name" >/dev/null
[ "$(docker inspect "$name" --format '{{.State.ExitCode}}')" = "0" ] || fail "no clean exit on SIGTERM"

echo "app image smoke: ok ($image)"
