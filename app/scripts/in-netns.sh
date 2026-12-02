#!/usr/bin/env bash
# Runs a command in a user and network namespace of its own, as the e2e OIDC tests do: the
# loopback also answers on 10.99.0.10 to 10.99.0.25, one address for each browser test worker's
# identity provider, and any port may be bound, so the provider listens on 443 as a real one does.
# The command runs as the invoking user. It needs unprivileged user namespaces.
set -euo pipefail

exec unshare --user --map-root-user --net sh -c '
  set -e
  ip link set lo up
  for host in $(seq 10 25); do ip addr add "10.99.0.$host/32" dev lo; done
  sysctl -w net.ipv4.ip_unprivileged_port_start=0 >/dev/null
  uid="$1"
  shift
  exec unshare --user --map-user="$uid" "$@"
' sh "$(id -u)" "$@"
