#!/bin/sh
# Starts or checks the cache server on Laravel Cloud: derives OXABL_DB_URL (the `url_env` of
# server.toml) from the injected DATABASE_URL, then runs the server with this directory's
# configuration. It prints no URL.
# Start command: sh deploy/cloud/server.sh serve
# Console checks: sh deploy/cloud/server.sh check-config, then check-store
set -eu

here=$(cd "$(dirname "$0")" && pwd)
: "${DATABASE_URL:?DATABASE_URL is not set}"
OXABL_DB_URL=$(printf %s "$DATABASE_URL" | sh "$here/db-url.sh")
export OXABL_DB_URL
exec oxabl-cache-server --config "$here/server.toml" "$@"
