#!/bin/sh
# Reads a database URL on stdin and prints the one the server connects with.
# Inside Cloud, the host `ep-<endpoint>.aws-<region>.pg.laravel.cloud` resolves to Neon's proxy,
# which serves a certificate for `*.<region>.aws.neon.tech`, so the server's host name check
# fails. The same endpoint under Neon's own name, `ep-<endpoint>.<region>.aws.neon.tech`, matches.
# Any other URL passes through unchanged.
set -eu
sed -E 's#^(postgres(ql)?://[^@/]*@ep-[a-z0-9-]*)\.aws-([a-z0-9-]+)\.pg\.laravel\.cloud([:/?].*)?$#\1.\3.aws.neon.tech\4#'
