# Laravel Cloud

The hosted service on Laravel Cloud: the cache server and the app as two applications from this repository. The runbook, with every setting, variable and check in order, is [docs/hosting/deploy-cloud.md](../../docs/hosting/deploy-cloud.md). Nothing here changes Cloud, Stripe or DNS; a person does that in their dashboards.

| File | What it is |
| --- | --- |
| `server.sh` | The server's start and check command (`sh deploy/cloud/server.sh serve`). It derives `OXABL_DB_URL` from the injected `DATABASE_URL` with `db-url.sh`, then runs the server with `server.toml`. It prints no URL. |
| `db-url.sh` | Reads a database URL on stdin and prints the one the server connects with. Inside Cloud the host `ep-<endpoint>.aws-<region>.pg.laravel.cloud` serves a certificate that does not match its name, so it becomes `ep-<endpoint>.<region>.aws.neon.tech`. Any other URL passes through unchanged. |
| `server.toml` | The server's configuration. No secret and no address of one deployment: secrets come through `*_env` keys, the addresses through `OXABL_CACHED_*` variables set in Cloud. `crates/oxabl-cache-server/tests/single_node/cloud_config.rs` loads it with the server's own loader. |
| `build-app.sh` | The app's build command on Cloud (`sh ../deploy/cloud/build-app.sh`): the WebAssembly bindings, the frontend and the release binary, with the exact `wasm-bindgen-cli` and pnpm versions the repository pins. |
| `wasm-std.sh` | Adds the `wasm32-unknown-unknown` standard library to a toolchain that lacks it, as Cloud's buildpack does: the official `rust-std` archive of the pinned version, checked against its pinned SHA-256. `build-app.sh` runs it; with the target present it does nothing. `crates/oxabl-cache-server/tests/single_node/cloud_build.rs` tests it with a stub `rustc`. |
| `smoke.sh` | Checks a deployed pair from outside, with no secret: `smoke.sh https://cache.example.com https://app.example.com`. |
| `smoke-local.sh` | Runs `smoke.sh` against a local pair, then breaks the pair twice and checks that `smoke.sh` fails. |

The two applications:

| | Server | App |
| --- | --- | --- |
| Root directory | `/` | `app/` |
| Build command | `cargo build --release --locked -p oxabl-cache-server` | `sh ../deploy/cloud/build-app.sh` (replaces the detected `npm install -g pnpm …`) |
| Deploy command | none (the server migrates at start) | `oxabl-cache-app migrate --force` |
| Start command | `sh deploy/cloud/server.sh serve` | `oxabl-cache-app` (replaces the detected `/var/www/bin/oxabl-cache-app`) |
| Compute | Flex 1 GiB, one replica, scale to zero off in production | Flex 1 GiB, one replica, scale to zero off in production, scheduler on, one queue worker |
| Health checks | startup and readiness `/v1/health` | startup and readiness `/up` |
| Database | Serverless Postgres 18, never suspends in production | Serverless Postgres 18 |
| Other | a private bucket as the default disk | email (Resend) |

Region: `us-east-2` for everything. Until the first customer both applications and both databases scale to zero (the runbook's "Idle phase" has the settings and the switch to always on); the table above is the production shape.

Check the server's configuration where it runs, with its environment: `sh deploy/cloud/server.sh check-config`, then `check-store`.

Test the scripts locally (inside `nix develop`), after `cargo build -p oxabl-cache-server` and `sh deploy/cloud/build-app.sh`:

```sh
deploy/cloud/smoke-local.sh
```
