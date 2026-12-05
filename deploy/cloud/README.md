# Laravel Cloud

The hosted service on Laravel Cloud: the cache server and the app as two applications from this repository. The runbook, with every setting, variable and check in order, is [docs/hosting/deploy-cloud.md](../../docs/hosting/deploy-cloud.md). Nothing here changes Cloud, Stripe or DNS; a person does that in their dashboards.

| File | What it is |
| --- | --- |
| `server.toml` | The server's configuration. No secret and no address of one deployment: secrets come through `*_env` keys, the addresses through `OXABL_CACHED_*` variables set in Cloud. `crates/oxabl-cache-server/tests/single_node/cloud_config.rs` loads it with the server's own loader. |
| `build-app.sh` | The app's build command on Cloud (`sh ../deploy/cloud/build-app.sh`): the WebAssembly bindings, the frontend and the release binary, with the exact `wasm-bindgen-cli` and pnpm versions the repository pins. |
| `smoke.sh` | Checks a deployed pair from outside, with no secret: `smoke.sh https://cache.example.com https://app.example.com`. |
| `smoke-local.sh` | Runs `smoke.sh` against a local pair, then breaks the pair twice and checks that `smoke.sh` fails. |

The two applications:

| | Server | App |
| --- | --- | --- |
| Root directory | `/` | `app/` |
| Build command | `cargo build --release --locked -p oxabl-cache-server` | `sh ../deploy/cloud/build-app.sh` |
| Deploy command | none (the server migrates at start) | `oxabl-cache-app migrate --force` |
| Start command | `oxabl-cache-server --config deploy/cloud/server.toml serve` | `oxabl-cache-app` |
| Compute | Flex 1 GiB, one replica, scale to zero off | Flex 1 GiB, one replica, scale to zero off, scheduler on, one queue worker |
| Health checks | startup and readiness `/v1/health` | startup and readiness `/up` |
| Database | Serverless Postgres 18, never suspends | Serverless Postgres 18 |
| Other | a private bucket as the default disk | email (Resend) |

Check the server's configuration where it runs, with its environment: `oxabl-cache-server --config deploy/cloud/server.toml check-config`.

Test the scripts locally (inside `nix develop`), after `cargo build -p oxabl-cache-server` and `sh deploy/cloud/build-app.sh`:

```sh
deploy/cloud/smoke-local.sh
```
