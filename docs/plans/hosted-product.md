# Plan: the headless server and the full product

Status: accepted, revised after two reviews and milestone 0.

## Decisions taken

1. **Two editions from one public repository, all MIT.**
   - *Headless*: `oxabl-cache-server`, the CLI, the admin CLI and the desktop app. No web UI.
   - *Full product*: the same cache server, plus `app/`: the dashboard and every feature a hosted service needs (accounts, organizations, sign-up, billing, mail, notices, operator console).
2. **The Astro dashboard (`web/`) is dropped.** The server stops serving files under `/app/`.
3. **Moving from headless to full is seamless.** The cache server, its configuration and its metadata do not change. An operator adds the app next to it and points the app at it.
4. **Features we sell are off unless configured.** Sign-up, billing and organizations stay off in a self-hosted install. A self-hosted full product gets the dashboard and the operator console.
5. **No private repository for code.** Stripe price ids, plan limits, company identity, legal pages and runbooks live outside the repository, in the deployment's configuration.

## Target shape

### Repository

```
crates/                 unchanged set; oxabl-cache-http loses the dashboard
app/                    the full product (Laravel for Rust, Inertia, React, ui-sdk)
  src/cache/            typed client of the server's /v1 and /admin/v1 APIs, cache.toml renderer
  src/http/             handlers, middleware (CSP, member session), webhook receivers
  src/hosted/           accounts, organizations, provisioning, billing (registered only when hosted)
  src/operator/         operator console
  src/console/ src/events/ src/listeners/ src/mail/
  resources/js/pages/   Inertia pages
  resources/js/owner/   the owner worker, its messages and the approval code (no npm runtime dependency)
  resources/js/wasm/    the WebAssembly build of oxabl-cache-web-crypto (built, not committed)
  scripts/              build-wasm.sh, check-csp.ts
  tests/                feature tests; tests/browser/ (Playwright); tests/full_stack.rs (real server)
deploy/app/             the app's container image and its Cloud notes
desktop/                unchanged
tests/e2e/              unchanged
web/                    removed
```

### Runtime

| Edition | Processes | State |
| --- | --- | --- |
| Headless | `oxabl-cache-server` | its metadata (SQLite or Postgres) and its store (directory or S3) |
| Full, self-hosted | `oxabl-cache-server` and the app (web process, queue worker, scheduler) | the server's state as above, plus the app's database (SQLite or Postgres) |
| Hosted (ours) | the server and the app as two Laravel Cloud applications (Fly.io for the server as the fallback) | the server's Cloud Serverless Postgres and a Cloud bucket (R2); the app's own Cloud Serverless Postgres |

## The main design choice: the app is a client of the server

The app talks to the cache server only through the protocol: `/v1` with the signed-in member's own session token, and `/admin/v1` with an operator token. It does not link `oxabl-cache-core`, does not open the server's metadata database, and serves no `/v1` route.

Why:

- **The server stays the authority.** Every dashboard action runs as the person who asked, under their scopes. The app cannot do more than the member could do with the CLI.
- **The headless binary is the same in both editions.** One thing to test, release and upgrade. Adding the app needs no migration of the server.
- **No shared schema.** The server's migrations and the app's migrations never meet. A version skew between the two is a protocol question, which the contract test holds.
- **No second database stack in one binary.** The evaluation slice linked the core next to sqlx and needed Cargo to downgrade `libsqlite3-sys`. This removes that.
- **The data plane scales apart from the dashboard.**

The cost: one more network hop for dashboard pages, a typed client to write (about 600 lines), and the admin API must be reachable from the app (see [Hosting](#hosting-the-hosted-service)).

Rejected: mounting `public_router` inside the app. It saves the hop, but the app would then own the scheduler, the garbage collector's leader election, the three listeners and the server's configuration, and the full product would run a different binary from the headless one.

The app needs two server addresses: `CACHE_SERVER_URL`, which it calls (it can be an internal address), and `CACHE_SERVER_PUBLIC_URL`, which it writes into `.oxabl/cache.toml` and shows to people. The Astro dashboard used its own origin, because it shared one with the server.

## What is dropped

### From `web/`, the server and deploy

| Path | Size | Note |
| --- | --- | --- |
| `web/` (all of it) | 106 files: 10,947 lines of text, plus `pnpm-lock.yaml` and one font | Logic worth keeping moves to `app/` (see [What is moved](#what-is-moved)). |
| `crates/oxabl-cache-http/src/dashboard.rs` | 228 lines | File serving and the `/app/` headers. |
| `crates/oxabl-cache-http/src/routes/app_files.rs` | 44 lines | The `/app/` routes, and `.merge(app_files::router(app))` in `routes/mod.rs`. |
| `App::dashboard`, `App::with_dashboard`, `pub use dashboard::Dashboard` | ~15 lines | `crates/oxabl-cache-http/src/app.rs`, `lib.rs`. |
| `[dashboard]` config | ~40 lines | `crates/oxabl-cache-server/src/config/{mod,raw}.rs`, `wiring.rs`. Removed outright (decision D7). |
| `crates/oxabl-cache-server/tests/single_node/dashboard.rs` | 168 lines | And `mod dashboard;` in `single_node/main.rs:14` and `single_node_postgres/main.rs:11-12`. |
| `deploy/container/Containerfile` dashboard stages | ~25 lines | The `wasm` and `web` stages, `ARG NODE_IMAGE`, and `COPY --from=web`. The `web/` lines in `Containerfile.dockerignore`. |
| Helm `dashboard.*` values | ~25 lines | `values.yaml`, `templates/configmap.yaml`, `deploy/helm/check.sh` lines 58-64. |
| CI job `web` | ~45 lines | `.github/workflows/ci.yml` "Web dashboard". Its steps move to the `app` job. |
| `CONTRIBUTING.md` web section | lines 49-69 | Replaced by an app section. The `oxabl-cache-web-crypto` wasm clippy line (63-67) stays. |

### From the evaluation slice in `app/`

Everything that links the core or serves `/v1`: `src/services/`, `src/routes/api.rs` and `.api(...).api_prefix("/v1")` in `src/app.rs`, `src/http/handlers/me.rs`, `src/http/guards.rs`, `src/http/envelope.rs` and its error renderer in `src/app.rs`, `src/http/handlers/sessions.rs` (the pasted-token form), `tests/me.rs`, `tests/support/`, and in `Cargo.toml` the path dependencies on `oxabl-cache-core`, `oxabl-cache-meta-sqlite`, `oxabl-cache-store-fs`, and `getrandom` and `ed25519-dalek`. The `/caches` page stays and is rewired to the server in milestone 1.

## What is moved

From `web/` into `app/`, rewritten where the frame changes:

| From | To | How |
| --- | --- | --- |
| `src/worker/owner-worker.ts`, `src/lib/owner-worker.ts`, `src/lib/owner-messages.ts` | `resources/js/owner/` | Kept nearly as is. Its own Vite entry, with no npm runtime dependency: only the WebAssembly build and typed messages. |
| `src/lib/approval.ts`, `src/lib/issuer-keys.ts`, `src/lib/vault-api.ts` | `resources/js/owner/` | Kept. The browser fetches the pinned issuer's documents itself, never through the app. The calls to `/v1` become calls to app routes. |
| `scripts/build-wasm.sh` | `app/scripts/build-wasm.sh` | Writes to `resources/js/wasm/`; `pnpm run wasm` runs it. |
| `src/lib/oidc.ts`, `src/lib/signin.ts`, `src/entry/home.ts`, `src/entry/callback.ts` | `resources/js/sign-in/`, `src/http/handlers/sign_in.rs` | Discovery and the PKCE verifier stay in the browser; `state` and `nonce` move to the app's session (see [Sign-in](#sign-in)). The page states stay: sign-in not set up (404), tenant needed (400), `?reason=expired` and `signedout`. |
| `src/lib/cache-toml.ts` | `src/cache/cache_toml.rs` | Rendered on the server with `CACHE_SERVER_PUBLIC_URL`. |
| `src/lib/decode.ts`, `protocol.ts`, `api.ts`, `session.ts`, `tenant.ts`, `access.ts` | `src/cache/` | Become the Rust typed client. The browser no longer calls `/v1`. |
| `src/views/*`, `src/entry/*`, `src/pages/*`, `src/components/*` | `resources/js/pages/*`, `resources/js/parts/*` | Rewritten as Inertia pages with ui-sdk parts. The usage bar keeps its severity (ink below 80%, warn from 80%, error at 100% or when pending reaches the quota). |
| `public/theme-init.js`, `src/lib/theme.ts`, `src/entry/theme-control.ts`, `src/entry/menu.ts` | `resources/js/chrome/` | The theme script is loaded with the CSP nonce, before the first paint. The menu panel below 640 px. |
| `src/styles/global.css`, `src/assets/fonts/`, `scripts/measure-fallback-faces.ts` | `resources/css/`, `resources/fonts/`, `app/scripts/` | The oxabl.org tokens theme ui-sdk (decision D6). |
| `scripts/check-csp.ts` | `app/scripts/check-csp.ts` | Split: strict static checks on the owner worker's bundle and on the rendered root view; the main bundle is checked at run time (see [Page lock-down](#page-lock-down)). |
| `tests/*.spec.ts`, `tests/support/` | `app/tests/browser/` | Retargeted at the app plus a real cache server. The fake IdP and the join IdP stay; the fake cache API goes. |

## What is tweaked

### Cache server

| Change | Where | Why |
| --- | --- | --- |
| Remove the dashboard (above). | `oxabl-cache-http`, `oxabl-cache-server` | Decision 2. |
| Hosted first admin at tenant creation: with a scoped token, `POST /admin/v1/tenants` must carry `admin: {issuer, client_id, id_token, required_claim?}`. The server verifies the token (signature, `iss` = issuer, audience = `client_id`, age at most 10 minutes, its `jti` or hash not used before, `required_claim` holds) and, in one transaction, creates the tenant with its limits, registers the issuer and the (issuer, client id) pair, sets the sign-in pair and binds the subject as `tenant:admin`. A retry of the same request with the same token returns 200; the same token for another tenant name is refused. Without `admin`, and `POST /admin/v1/tenants/{t}/admins` (the `id_token` and `subject` forms), need an unscoped token on the private admin listener (headless bootstrap and lockout recovery). | `routes/admin/tenants.rs:23-29` (`NewTenant`), `usecases/tenant_create.rs`, `usecases/tenant_bootstrap.rs` | No tenant exists on the hosted server without an admin, so a stolen app token has nothing to claim, and it binds no admin on any tenant. A tenant is born with its sign-in pair, so `login-config` never answers 404 (`tenant_bootstrap.rs` never calls `set_sign_in_issuer` today). |
| Organization restriction on the issuer: each (tenant, issuer) registration may carry `required_claim {claim, value}` (value stored as a hash with the claim key, like access policy values), checked on every token for that pair right after `verify` and before workloads, access policies and the user lookup: sign-in exchange, join requests, the first-admin bind, co-admin flows and `PUT /v1/tenant/sign-in`. Mandatory for a shared issuer (a built-in list plus `[oidc] shared_issuers`: Google, GitLab.com, GitHub Actions, the Entra consumer tenant), optional for a dedicated issuer (a Keycloak realm, a single-tenant Entra ID issuer), and it cannot be cleared on a shared issuer. The proof token must carry the value before it is stored. | `domain/oidc.rs:37-48` (`Issuer`), both meta stores (`oidc_issuers`), `usecases/oidc_exchange.rs:63-64`, `usecases/join.rs:84-85`, `routes/tenant/sign_in.rs` | Access policies only grant (`oidc_exchange.rs:110-115`) and need a cache (`access_policy.rs:68-70`), so they cannot restrict a first admin. An AND-gate on the issuer is how Vault (`bound_claims`), Dex (`hostedDomains`) and Kubernetes (`claimValidationRules`) bound shared issuers, and a later broad policy cannot get around it. |
| `GET /admin/v1/tenants/{tenant}`. | `routes/admin/tenants.rs` | The app reads one tenant; today only the list exists. |
| Scoped operator tokens, one scope per route group: `tenants:read`, `tenants:write` (create with limits in one call, status, quota), `tenants:admins` (the admins route), `tenants:delete` (only a tenant `suspended` for at least 30 days by the server's clock; see Teardown), `tenant-tokens` (`POST /admin/v1/tenants/{t}/tokens`), `scrub`, `usage`, `health`, `tokens` (operator tokens), `audiences:write` (the dispute route). The app's token gets `tenants:read`, `tenants:write`, `tenants:delete`, `usage`, `health`; never `tenants:admins`, `tenant-tokens`, `scrub`, `tokens` or `audiences:write`. Unscoped tokens (from `init`) work only on the private admin listener. | core, both meta stores, `routes/admin/*` (`routes/mod.rs:157-193`), `oxabl-cache-admin` | What a stolen app token can do is bounded on the server: no tenant admin tokens, no admin binding on any tenant, no release of a sign-in pair, no delete before 30 days of suspension. A stolen token can create an orphan tenant with an IdP of its own; it attaches to no organization, and billing reconciliation and the console show it. |
| Per-issuer audience. Each (tenant, issuer) registration carries its accepted audiences: `oxabl-cache:<tenant>` always (workload issuers such as GitHub Actions mint for it, `client/src/auth/github.rs:47-50`), plus the client id of the tenant's IdP registration for the sign-in issuer. The verifier takes the audience set per issuer (`exchange_identity` and `file_join_request` pass all of a tenant's issuers to one `verify`, `oidc_exchange.rs:46-63`, `join.rs:83-84`). Setting or changing a tenant's (issuer, client id) pair, through tenant creation, the admins route or `PUT /v1/tenant/sign-in` (`routes/tenant/sign_in.rs:145-155` takes it from the body today), needs an `id_token` for that pair, at most 10 minutes old and not reused. A disputed pair is released by `POST /admin/v1/audiences/release` with `{tenant, issuer, audience, skip_reservation}` (JSON body, since an issuer is a URL; scope `audiences:write`, never the app's; audit-logged). It refuses a pair held by another tenant than the one named, or by an `active` tenant (suspend the squatter first), and with `skip_reservation` the pair is free at once; voluntary releases keep the reservation. A unique index across tenants on (issuer, audience), in both meta stores, with the default stored explicitly and the `oxabl-cache:` prefix reserved for its own tenant; a released pair stays reserved for 14 days (`MAX_SIGN_IN_AGE_SECS`). The Entra `common` and `organizations` issuers are refused (their discovery `issuer` is a template; `verify` matches `iss` exactly, `verifier.rs:74-80`). A shared issuer needs `required_claim` (see the organization restriction row). `login-config` returns the client id and the origins of the issuer's `token_endpoint` and `jwks_uri` (read by the server behind its SSRF guard); `cache.toml` gains `[login] client_id`. The client's audience checks (`client/src/auth/id_token.rs:9-10`, `login/mod.rs`, `auth/mod.rs`) and the owner's join check (`crypto/src/join.rs:39-40`) take the expected audience, and the vault pins the client id next to the issuer, inside the sealed document (`crypto/src/vault.rs:91-121`; vault format version bump), so a server cannot name another client id at the pinned issuer. A v1 vault means the client id `oxabl-cache:<tenant>`. When the tenant changes its client id, owners re-pin, never from the server's value. The CLI owner: `oxabl-cache approve` checks against `[login] client_id` in `.oxabl/cache.toml` (`config/repo_file.rs:34-37`; default `oxabl-cache:<tenant>`), and `oxabl-cache owner vault` re-seals from it. The browser owner: approval fails closed on a mismatch; the page shows only the vault's pinned pair, never the server's new client id, and re-pins (`OwnerVault::repin` in the worker) from a `cache.toml` the owner drops or pastes (its `tenant` and `cache` must match the vault) or a client id the owner types from the IdP console, with a warning when it still disagrees with `login-config`. | core (`access_policy.rs:225`), `oxabl-cache-oidc/src/verifier.rs:89`, both meta stores, `PUT /v1/tenant/sign-in`, the admins route, `oxabl-cache-client`, `oxabl-cache-crypto`, `oxabl-cache-web-crypto`, the vault format | Keycloak lets an admin choose the client id; Entra ID, Okta and Auth0 generate one (Entra: a GUID), so today only Keycloak-like IdPs work, in the server, the CLI and the owner's check alike. The index and reservation stop one tenant from receiving another's sign-ins. |
| Admin routes on the public listener: `[server] admin_on_public = true` (default false). Only scoped operator tokens are accepted there; the separate admin listener stays the default. A global token bucket limits unauthenticated `/admin/v1` attempts, and each refused operator token is counted (a metric) and logged without the token. `/metrics` on the public listener behind `[server] metrics_token_env`, compared in constant time, same switch. | `serve.rs`, `routes/mod.rs:51-54`, `auth.rs:72-88`, `routes/metrics_page.rs` | Cloud and Fly publish one port. The admin routes already require an operator token (`auth.rs:69-85`); `/metrics` has no check today (`metrics_page.rs:11-20`), so its token is new code. Decision D4. |
| Secrets from the environment: `*_env` next to each secret `*_file` (`metadata.password_file`, `store.access_key_id_file`, `store.secret_access_key_file`, `keys.claim_hash_key_file`, `keys.url_key_file`, `tls.key_file`), and `[metadata] url_env`, which may carry a password because it never sits in a file. Every value read this way is a secret type that prints as `[redacted]` (`PostgresOptions` and `config::Metadata` derive `Debug` with the URL today, `meta-postgres/src/store.rs:21-26`, `config/metadata.rs:14-20`); an `*_env` name that starts with `OXABL_CACHED_` is refused, so the overlay's type errors never echo a secret. The URL guard refuses a host whose first label ends in `-pooler`; what it does with `sslmode` and `channel_binding` waits for the shape of Cloud's `DATABASE_URL` (first deploy), with `tls-server-end-point` channel binding preferred over refusing. Files stay the documented default; the permission check stays for files. | `config/raw.rs`, `config/metadata.rs`, `config/store.rs`, `config/env.rs`, `keys.rs`, `commands.rs` (`init` skips env keys), `oxabl-cache-store-s3` (`S3Config` takes a secret, not only a path), `oxabl-cache-meta-postgres` | Cloud injects environment variables, not files, and its `DATABASE_URL` carries the password (`metadata.rs:60` refuses that today). Decision D3. |
| `keys.url_key_file` optional when `store.kind = "s3"`. | `config/raw.rs:75`, `config/mod.rs:333`, `commands.rs:15-19` | The key is never read in S3 mode (`store.rs:27,45`). Not needed for Cloud (a dummy path works); a clean-up. |
| The server reads `PORT` when `server.listen` is unset, and binds `[::]`. | `config/raw.rs:30`, `config/mod.rs:70-73` | Cloud probes over IPv6, so `0.0.0.0` fails its startup check. Not strictly needed: a committed `listen = "[::]:3000"` works today (spike 0(c)). |
| Bootstrap without `init`: `oxabl-cache-server keygen` prints a claim key once (64 lowercase hex, `keys.rs:115-124`); `oxabl-cache-server operator-token create --scopes … --expires …` writes a hashed scoped token to the metadata database, as `init` does, and prints it once. | `commands.rs`, `cli.rs` | On Cloud the admin listener is on loopback inside the serving instance, a one-off command runs elsewhere, and the public listener refuses unscoped tokens: nothing else can make the first scoped token. |
| Hosted runs with an empty `[oidc] issuer_allowlist`; the SSRF guard and per-tenant registration bound the issuers. | `docs/security.md:333`, `docs/operations.md:107-108` | An allowlist of issuers conflicts with bring your own IdP. |
| Quotas that bound stored bytes: each cache's `hard_bytes` is capped at the tenant's `hard_bytes`; a tenant-level stored ceiling (the factor × tenant `hard_bytes`) at admission; a cache count limit per tenant. | `usecases/admission.rs:25-40`, `cache_create.rs:46`, `domain/tenant.rs` | Today a cache's stored bytes may reach 3 × its own `hard_bytes` (`stored_ceiling_factor`), a tenant admin picks each cache's `hard_bytes` freely (default 20 GiB), and caches are unlimited, so a plan's quota does not bound what R2 bills. |
| Event sink: `[notify] url`, `secret_file`. A leader-fenced ticker (every 5 s, separate from `gc_tick`) posts signed events from an outbox table: `join_request.created`, `token.expiring` (14 and 3 days, deduplicated by token and threshold), `quota.warning` and `quota.full` (with hysteresis: a new event only after usage drops below 75%), `tenant.suspended`. | core port `EventSender`, both meta crates (outbox table, dedup keys), `scheduler.rs`, a POST-only, no-redirect adapter in the server | Notices (M2 of the onboarding plan, operator-wide first). Useful headless too. |
| A shared egress guard crate `oxabl-cache-egress` (address, CIDR and DNS rules moved out of `oxabl-cache-oidc`, which then depends on it). | new crate; `oxabl-cache-oidc` | Webhook calls need the same SSRF rules. The core cannot depend on `oxabl-cache-oidc` (it depends on the core). |
| Customer webhooks per cache: `GET, POST, DELETE /v1/caches/{cache}/webhooks`, on the same outbox, through the egress guard. | `routes/`, core, meta | As designed in M2 of the onboarding plan. After the sink. |

The server's dependency gate (`scripts/check-server-deps.sh`) and `check-release-graph.sh` must still pass: nothing here adds a client-side crate, and the new crate sits below `oxabl-cache-oidc`.

On Cloud the server needs Postgres (no persistent disk, so no SQLite) and the **direct** connection string, not the pooled one. The probe deploy found that Cloud's Serverless Postgres gives a direct `DATABASE_URL` on a `*.pg.laravel.cloud` host with no parameters (no `sslmode`, no `channel_binding`), so the URL guard accepts its shape. The first real deploy (region `us-east-2`) found that inside Cloud the host `ep-<endpoint>.aws-<region>.pg.laravel.cloud` resolves to Neon's proxy, which serves a `*.<region>.aws.neon.tech` certificate, so the server's TLS (which always checks the chain and the host name) fails with `invalid peer certificate`. The same endpoint under `ep-<endpoint>.<region>.aws.neon.tech` works. Cloud injects only `DATABASE_URL` for a Rust application, so the URL cannot be built from parts in a setting. `deploy/cloud/server.sh` rewrites the host at start and exports `OXABL_DB_URL`, which `server.toml` names in `url_env`; any other URL passes through unchanged. Measured through pgbouncer in Neon's settings (spike 0(c)): the server cannot connect at all, because Neon's pooler refuses the startup `options` that set `statement_timeout` (`meta-postgres/src/store.rs:84-88`); with those ignored, two nodes both win the session-level leader lock (`leader.rs:61`) and a node that exits leaks the lock. Transaction-scoped advisory locks and cached prepared statements work through it. Every deploy overlaps two releases, so the leader lock matters even with one replica; it also means the previous release must run on the new schema (expand, then contract), and since the server refuses a schema newer than it knows (`migrate.rs:24-25,59-62`), a rollback past a migration fails: the server records a minimum compatible release in `schema_migrations` and refuses only a schema below its own floor, or deploy-cloud.md says "roll forward only". The app's migrations follow the same rule and run as Cloud's deploy command. The pool (16 connections per node by default) fits Neon's smallest size (about 105 usable).

### CLI (headless parity)

The Astro dashboard is the only UI today for writing these, so the headless edition needs commands:

| Command | Calls |
| --- | --- |
| `oxabl-cache tenant issuer list\|add\|remove`, with `add --required-claim <claim>=<value>` | `/v1/tenant/oidc/issuers`. A shared issuer (Google, GitLab.com, GitHub Actions, the Entra ID consumer tenant) is refused without a required claim, and no CLI command registers an issuer today, so `add --required-claim` is the only headless way to register one. |
| `oxabl-cache tenant sign-in show\|set\|clear` | `/v1/tenant/sign-in` |
| `oxabl-cache tenant access-policy list\|add\|remove` | `/v1/tenant/access-policies` |
| `oxabl-cache tenant users\|grants\|policies` (read) | `/v1/tenant/users`, `grants`, `oidc/policies` |
| `oxabl-cache join-requests list` | `/v1/caches/{cache}/join-requests` (`approve` already exists) |
| `oxabl-cache cache-toml` | prints the ready `.oxabl/cache.toml` |
| `oxabl-cache webhook list\|add\|remove` | the new webhook routes |

### Deploy, CI and release

| Change | Where | Milestone |
| --- | --- | --- |
| The app's image: `deploy/app/Containerfile` with a `wasm` stage (`wasm-bindgen-cli` at the exact `Cargo.lock` version), a Node stage (`pnpm run build`), a Rust stage, and a runtime that holds the binary, `resources/views/` and `public/`. The Rust stage runs on the target platform and builds for `x86_64-unknown-linux-musl` or `aarch64-unknown-linux-musl` with Alpine's musl C compiler (`ring` needs one), so the runtime is `distroless/static`: spike 0(b) built a static-pie binary of 55 MiB in 143 s that serves `/up` on IPv4 and IPv6. The app reads `PORT` itself (no launcher). | new | 1 |
| `image.yml` builds both images: server on `v*` tags and server paths, app on `oxabl-cache-app-v*` tags and `app/**`, `deploy/app/**`. Both images are `linux/amd64` and `linux/arm64` (Cloud runs on aarch64): each platform builds natively on a runner of its architecture, is smoke-tested, pushed by digest, then joined in one manifest and signed. | `.github/workflows/image.yml` | 1 |
| CI `app` job: `pnpm run wasm`, the CSP check, Playwright with the nix Chromium (`OXABL_APP_CHROMIUM`, renamed from `OXABL_WEB_CHROMIUM`) and the user-namespace step, the recording check and the full-stack test (both build the server from the workspace). The browser world (`app/tests/browser/world`, the fake IdP's process) is a member of the root workspace, so it shares the root `Cargo.lock` and `target` and `check-release-graph.sh` lists it as unreleased. `app/.cargo/config.toml` sets `build-dir` to each checkout's own `target`: a shared build directory let one worktree run another worktree's test binaries, which read that worktree's views and recordings. | `.github/workflows/ci.yml`, `flake.nix` | 1 |
| `app/` becomes a release-please package (`oxabl-cache-app`). It has no path dependency on a workspace crate, so no `extra-files` entry. | `release-please-config.json`, `RELEASING.md` | 1 |
| `app/package.json`: build tools to `devDependencies`, exact versions as `web/` had. `laravel-rust = "=0.1.2"`. | `app/` | 1 |
| Container image of the server without the dashboard; `Containerfile.dockerignore` without `web/`. | `deploy/container/` | 2 |
| Helm chart drops `dashboard.*`. A second chart `oxabl-cache-app` for the full product. | `deploy/helm/` | 2 |
| CI drops the `web` job. | `.github/workflows/ci.yml` | 2 |
| Fly and systemd: headless only, with a note that the full product adds the app. | `deploy/fly/`, `deploy/systemd/` | 2 |

## What is added: the app

### Configuration

A typed section `AppMode` read from the environment at start (not a Laravel feature flag, which stores its first value in the database and answers 400):

- `HOSTED=false` (default): no account routes, no organizations, no billing, no provisioning jobs. Those routes, listeners and scheduled tasks are not registered at all, so their paths fall through to the 404 fallback.
- `OPERATOR_CONSOLE=false` (default). `OPERATOR_TENANT`: in a self-hosted install with the console on, the tenant whose admins are the console's operators; the app does not start without it.
- `CACHE_SERVER_URL`, `CACHE_SERVER_PUBLIC_URL`, `CACHE_EXTRA_CONNECT_SRC` (origins for `connect-src`, as Helm's `dashboard.extraConnectSrc` today).
- `OXABL_OPERATOR_TOKEN`, a scoped token (only for the console and hosted).

Production settings: `trust_proxies` for Cloud's edge or the ingress, `SESSION_DRIVER=database`, `SESSION_ENCRYPT=true`, a shared `CACHE_STORE` so `on_one_runner()` and `without_overlapping()` hold across replicas, `Throttle` on sign-in, account, webhook and console routes. The sign-in throttle (`SIGN_IN_ATTEMPTS_PER_MINUTE`, default 10) counts the posts of one client address in one bucket: `POST /sign-in/start`, `POST /sign-in/callback`, and the settings page's `POST /settings/sign-in/proof` and `/proof/token`. A sign-in spends two, so one address signs in at most five times a minute.

### Sign-in

The member's cache session is held by a custom `RequestGuard` (`MemberSession`), not by Laravel's session guard: Laravel for Rust allows one session guard per application (authentication.md, "a single session guard for one user type"), and in hosted mode that one belongs to accounts. `MemberSession` reads the cache token and tenant from the encrypted session, redirects a guest to `/sign-in` (keeping `?tenant=`), and drops the token on any 401 from the server.

The flow (discovery and the PKCE verifier stay in the browser, so the app never fetches a URL a tenant chose):

1. `GET /sign-in` calls `GET /v1/auth/login-config` and renders the page with its states (not set up, tenant needed, expired, signed out). It changes no session state.
2. "Sign in" sends `POST /sign-in/start` (CSRF-protected). The app stores a single-use pending sign-in in the session (`state`, `nonce`, tenant, issuer, client id, expiry in 10 minutes) and returns `state` and `nonce`.
3. The browser reads the issuer's discovery document, checks its `issuer`, makes the PKCE verifier, keeps it and the token endpoint in `sessionStorage`, and goes to the authorization endpoint.
4. On `/sign-in/callback` the browser posts the code and the verifier to the token endpoint, then posts `{state, id_token}` to `POST /sign-in/callback` (CSRF-protected).
5. The app takes the pending sign-in out of the session (so it works once), checks `state` and the token's `nonce` claim, posts `{tenant, id_token}` to `/v1/auth/oidc` (the server checks the signature, audience and issuer), checks `expires_at` is in the future, regenerates the session id, and stores the token.

Sign-out calls `DELETE /v1/auth/session`, invalidates the session, and clears Inertia's history; `encrypt_history(true)` is on, so Back after sign-out shows nothing.

**Breaking change for self-hosters**: the IdP redirect address moves from `<server>/app/callback/` to `<app>/sign-in/callback`, and the web origin to the app's origin. operations.md and dashboard.md say so; the server has never been released, so no installed base is affected (decision D7).

### Pages

Parity with the Astro dashboard. Each page fetches its panels concurrently on the server and renders once, with fixed panel geometry, so nothing moves after the first paint. A panel whose call failed carries its message.

| Page | Route | Server calls (by the app) |
| --- | --- | --- |
| Sign-in | `/sign-in`, `/sign-in/start`, `/sign-in/callback`, `DELETE /session` | `GET /v1/auth/login-config`, `POST /v1/auth/oidc`, `DELETE /v1/auth/session` |
| Caches | `/caches` | `GET /v1/me`, `GET /v1/tenant/caches` (admin), `GET /v1/caches/{c}/join-requests` counts (at most 32) |
| One cache | `/caches/{cache}` | `GET /v1/me`, `GET /v1/auth/login-config`, `GET /v1/caches/{c}`, `GET /v1/tenant/caches/{c}/owner-keys`, `GET /v1/tenant/{tokens,users,grants}`, `GET /v1/tenant/oidc/{issuers,policies}`, `GET /v1/caches/{c}/vault`, join request count |
| Owner actions (JSON, for the worker) | `/caches/{cache}/owner/*` | `GET /v1/caches/{c}/join-requests` (opaque, with ID tokens), `GET, PUT /v1/caches/{c}/roster` (`If-Match`), `POST /v1/caches/{c}/join-requests/{id}/state`, `GET, PUT /v1/caches/{c}/vault`; `POST /caches/{cache}/owner/owner-keys` reads and writes `GET, PUT /v1/tenant/caches/{c}/owner-keys` (tenant admin, one key appended, only while the cache has no roster: 409 otherwise) |
| Sign-in settings | `/settings/sign-in` | `GET, PUT, DELETE /v1/tenant/sign-in`, `GET /v1/tenant/oidc/issuers` (with each issuer's `token_endpoint_origin`, `jwks_uri_origin` and `required_claim`), `GET, POST, DELETE /v1/tenant/access-policies`, `GET /v1/me` |
| Webhooks | `/caches/{cache}/webhooks` | the new webhook routes |

**ID tokens stay out of the page.** The cache page's props carry the join request count and the safe fields only. The worker gets the opaque join request list from an owner route, and only after the vault is unlocked. The browser test "no ID token anywhere in the page" stays.

**Owner key.** The worker and its rules stay: one dedicated module worker, the vault and passphrase sent once, public facts back, 60-second limit, 1 MiB messages, typed decoders on both sides. One exception: `create` returns the new passphrase once, so the page can show it; the page drops it when the owner confirms they kept it, and a browser test checks that it is in no request and no storage. The issuer's discovery document and key set are still fetched by the browser from the issuer the vault pins.

**The first owner.** A tenant admin makes a cache's first owner in the browser: the worker makes the owner key, stores the vault (pinning the tenant's current issuer and client id), registers the key through `POST /caches/{cache}/owner/owner-keys` and publishes roster 1. The route appends one key and only while the cache has no roster, so it cannot change whom a published roster trusts; it needs `tenant:admin`, the server's rule for owner keys. A cache owner who is not a tenant admin is told that a tenant admin makes the first owner. A cache that already has a roster gets its next owner through `oxabl-cache owner vault`.

**A changed client id.** When an unlocked vault's pinned pair differs from `login-config`, approval fails closed, the owner re-pins from a client id they type or a `cache.toml` they paste, and the `.oxabl/cache.toml` panel withholds the server's client id (the line becomes a comment and the copy button is off) until the owner re-pins or locks the vault. The CLI's `oxabl-cache approve` pins the issuer and client id from the `[login]` table of `.oxabl/cache.toml` and never opens the vault; it refuses the pass when the server names another client id.

### Page lock-down

A middleware sets a per-request nonce (`view::use_csp_nonce`) and these headers on every page:

```
Content-Security-Policy: default-src 'none'; script-src 'nonce-…' 'strict-dynamic' 'wasm-unsafe-eval'; style-src 'self' 'nonce-…'; img-src 'self' data:; font-src 'self'; connect-src 'self' <origins>; worker-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'; require-trusted-types-for 'script'; trusted-types oxabl-worker
Cross-Origin-Opener-Policy: same-origin
Referrer-Policy: no-referrer
```

- `style-src 'self' 'nonce-…'`: ui-sdk uses constructed style sheets, and React and the Tailwind sheet need no nonce (spike 0(a)); the nonce covers a `<style>` element that carries it. In development (`vp dev`) the nonce is replaced by `'unsafe-inline'`, since Vite's injected style elements cannot read it and a nonce would make the browser ignore `'unsafe-inline'`.
- The root view has ui-sdk's `<meta property="csp-nonce">` **without** a value, on purpose: ui-sdk then adds its CSS as constructed style sheets. Without the tag a Dialog adds a `<style>` element, which the policy blocks.
- Inertia's progress bar, `<Head>` (even with only a title) and `serverHead` write `innerHTML` and fail Trusted Types; all three are off. The title comes from the server on a full load and from our own `document.title` on a client visit.
- One Trusted Types policy, `oxabl-worker`: Chromium requires a `TrustedScriptURL` for `new Worker`. Its `createScriptURL` accepts only the built worker's address. Vite builds the worker with `worker.format: 'es'`.
- Static files under `/build/` get a fixed policy of their own (no nonce, so they stay cacheable): `default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'`. The worker runs under it, since a worker's policy comes from its own response. Milestone 1 checks that Laravel for Rust's static file serving can set headers. The browser fixture also watches `page.on('worker')` and asserts the worker response's policy. In development (`vp dev`) the policy adds the Vite origin to `script-src` and `connect-src`.
- `form-action 'self'`, because Inertia forms post to the app.
- `<origins>` does not depend on the person's scopes, and is fixed when the page loads: the origins of the issuer, `token_endpoint` and `jwks_uri` that the server returns (so the app fetches no tenant URL): from `login-config` on the sign-in pages and the cache page, and from `GET /v1/tenant/oidc/issuers` for every registered issuer on the settings page and the callback page of a check, so a check on an issuer whose token endpoint is on another origin (Google) works; (the vault is not a source: it is sealed, and `connect-src` is an availability control, not a trust boundary; an approval for an issuer the tenant no longer lists fails closed); and `CACHE_EXTRA_CONNECT_SRC`, parsed into https origins at start (anything else is left out). A visit that changes tenant or cache is a full page load (`inertia::location`), so the policy follows. A browser test uses an IdP whose token endpoint is on a second origin. The fake IdP of `tests/e2e` sends no CORS header (the CLI needs none), so the browser world puts a TLS front before it on :443, for its name and a second name (`token.<name>`), that adds the header a real provider sends and moves the discovery document's `token_endpoint` to the second name. The token endpoint stays on port 443, as the hosted wizard requires of it.
- The static check fails when the owner worker's bundle imports a package or uses `innerHTML`, `eval`, `document.cookie` or storage, and when the rendered root view has a script without the nonce. The main bundle is held at run time: the browser fixture fails a test on any CSP or Trusted Types violation, on every page.

### Hosted features

Registered only when `HOSTED=true`.

| Feature | What it does | Laravel parts |
| --- | --- | --- |
| Accounts | Sign-up with email and password or Google, GitHub, Microsoft; email verification; password reset. Laravel's one session guard. Two-factor sign-in (TOTP, RFC 6238, with ten recovery codes): optional, required for operators, asked at every sign-in and re-authentication; the deployer's `account:mfa-reset` for a lost phone. The framework has none, so the app builds it on its encrypted columns and throttles. | authentication, verification, passwords, social login, encryption, rate limiting |
| Organizations | An organization owns one tenant. Roles: owner, billing, admin, member. Invitations by email. A person in several organizations picks one; routes carry it (`/orgs/{org}/…`), and each organization has its own cache session in the person's session. | models, policies, mail |
| Provisioning | No tenant before the IdP wizard ends: `organizations.tenant_id` stays empty until then, and plan changes before it only update the organization. The wizard's last step calls `POST /admin/v1/tenants` with the organization's random id as the name, no limits (the server's defaults, until billing sets them) and the `admin` proof, with the app's operator token scoped to `tenants:write` (which also allows suspend, resume and quota, as billing needs) and `tenants:read`; a timeout or a 5xx retries the identical request once. The same ID token then starts the owner's first cache session. If both answers were lost, a later `409 exists` is recovered: the name is the organization's random public id, which only the app's token uses, so the app reads the tenant list, and an active tenant with exactly that name is stored as `tenant_id` with the audit row `tenant.adopted`; the owner then signs in to the caches. | |
| IdP setup | A wizard for the organization's owner, after a recent re-authentication (and MFA when the account has it). The owner names the IdP's issuer and the client id of the app registration made there; the wizard shows what the registration needs: the redirect address, the web origin, the device grant (for `login`) and a loopback redirect (for `join`), with no client secret and "Require PKCE" On. Keycloak: client authentication Off, standard flow and the device authorization grant On, valid redirect URIs `<app>/sign-in/callback` and `http://127.0.0.1/*`, web origin `<app>`, and a Group Membership mapper (token claim name `groups`, full path, in the ID token) on the client's dedicated scope. Entra ID: a "single-page application" platform with the app's redirect address, a "mobile and desktop" platform with `http://127.0.0.1/callback` (added in the manifest, `replyUrlsWithType`, since the portal refuses an http address), and "allow public client flows"; app roles as the claim for access policies, since Entra's `groups` holds object ids and overflows above 200 groups. Zitadel (v4.21.0, verified at the identity provider by `app/tests/idp-spike/`): one Native application with Authorization Code and Device Code serves the browser sign-in, `login` and `join`; Development mode off; redirect URIs `<app>/sign-in/callback` and `http://127.0.0.1/callback` (Zitadel ignores the port, the host form and the scheme of a loopback address, and the Keycloak form `http://127.0.0.1/*` matches no port); no additional origin (its token, key and discovery endpoints answer every origin); the project's "Assert roles on authentication" On, and an Action (Complement Token flow, trigger Pre Userinfo creation) that sets the top-level `groups` claim from the user's role keys, since Zitadel's own `urn:zitadel:iam:org:project:roles` claim is an object (policies then name `groups=<role key>`, with no leading slash); the issuer is the instance's origin with no trailing slash. Zitadel's ID tokens list every application's client id of the project and the project id in `aud`, and the client in `azp`; the server, the CLI and the owner take them because `azp` is the client id (security.md, "Audience and `azp`"); the wizard lists its panel with the Action's code. Auth0 (not verified at the identity provider): a Single-Page Application (Allowed Callback URLs `<app>/orgs/{id}/sign-in/callback`, Allowed Web Origins and Allowed Origins (CORS) `<app>`) for the browser, and a Native application (grant types Authorization Code and Device Code, token endpoint authentication None, Allowed Callback URLs `http://127.0.0.1/callback`) for `login` and `join`; the wizard takes the Native application's client id as both flows' own id. Okta (not verified): a single-page app (Authorization Code with PKCE, sign-in redirect `<app>/orgs/{id}/sign-in/callback`, Trusted Origin `<app>`) and a native app (Authorization Code and Device Authorization, client authentication None, sign-in redirect `http://127.0.0.1/callback`), or the single-page app alone when Okta offers it the device grant. Google: listed as not supported yet (oidc-clients.md, decision 8), with the three clients it will need and no pair form. Another provider: one public client, and "my provider needs another client for the CLI" opens a device and a loopback client id. The wizard's confirm step takes an optional secret for each flow's own client, sends it once in `admin.clients` and keeps it nowhere; the last step writes a flow key in the `[login]` table only when that flow's id differs from `client_id`, and says that the owner's first `login` (within 24 hours) proves the device client and the first `join` the loopback client. The sign-in settings page names, re-keys and clears each flow's own id (pending until the admin's first sign-in with it). The wizard also says: the issuer is `https` on port 443 with no port in the address (the server's egress guard connects to port 443 only); Auth0's issuer keeps its trailing slash (the server compares `iss` exactly); the claim for access policies must be a top-level claim, a scalar or an array of strings, not a nested one such as Keycloak's `realm_access.roles`. The wizard runs its own single-use pending sign-in with that issuer and client id, a nonce and `prompt=login`, shows the token's identity (name, email, subject), and creates the tenant with that `admin` proof only after the owner confirms. The last step sends the owner to the `cache.toml` panel: `oxabl-cache approve` refuses until `[login] client_id` in `.oxabl/cache.toml` names the tenant's client id. For a shared issuer the wizard asks for the organization claim, suggested from the preview token (`hd`, `tid`). Co-admins: D8. A later change of IdP goes through `PUT /v1/tenant/sign-in` by a tenant admin, with the same proof. Every binding goes to the server's audit lines and, through its `admin.bound` event, to a notice to the organization's owners (the app cannot know the tenant's administrators, who are the server's principals). Decision D1. | |
| Billing | Plans from the deployment's configuration (`BILLING_PLANS`: limits and Stripe price ids; one default plan without a price, which may be a free tier). Stripe Checkout for the first plan, the Stripe customer portal for plan changes (its `subscription_update_confirm` flow, so the app warns first) and the payment method, and signed webhooks at `POST /hooks/stripe`, outside the CSRF middleware with the signature checked over the raw body (`checkout.session.completed`, `customer.subscription.created`, `customer.subscription.updated`, `customer.subscription.deleted`, `invoice.paid`, `invoice.payment_failed`: `created` is needed because Stripe sends no `updated` after a Checkout, and the subscription's item and paid period come with it), each stored by event id so a replay does nothing, and refused when its `livemode` is not the secret key's mode. Every call sends one pinned `Stripe-Version`, and the webhook endpoint is created with the same version. Events change the organization only; a job after each event and a daily command set the tenant's limits and suspend or resume it. Stripe may send events out of order: the newest event's subscription state wins, a cancelled subscription stays cancelled, and payments and failures each keep their newest time. See [Billing rules](#billing-rules) and docs/hosted.md, "Billing". | HTTP client (no Cashier in Laravel for Rust), queues, mail, scheduling |
| Usage | A daily job reads `GET /admin/v1/usage?month=` (the current month, and the previous one during a month's first three days) and keeps it per organization, month and metric; the organization's home shows this month's to owners, admins and billing, and the billing page will too. | scheduling (`on_one_runner`) |
| Notices | `POST /hooks/cache` receives the server's event sink: outside the CSRF middleware, HMAC over the raw body checked against `CACHE_EVENTS_SECRET` (the server's `[notify]` secret) before any parse, the timestamp within 5 minutes, event id deduplicated in `cache_events`; an event of a tenant no organization owns is stored and mails nobody. Mail through the framework's queued mail (Resend in production), one for each event and person: join requests (owners and admins), tokens expiring in 14 and 3 days (owners and admins), the server's `quota.warning` (its own threshold, 80% today: the app computes none) and `quota.full` (owners, admins and billing), suspension (owners and billing), a new tenant administrator from `admin.bound` (owners), and payment failed (owners and billing, with billing). Each person can turn each kind off for each organization at `/orgs/{org}/notices`, except a suspension for an owner. | mail, queues |
| Teardown | Deleting an organization cancels the subscription, suspends the tenant, and sets `delete_after` from the server's `suspended_at` in the response plus 31 days. The server stamps `suspended_at` only on `active` to `suspended` (a repeated suspend keeps it, a resume clears it), returns it in the tenant JSON, and refuses a scoped delete before 30 days with 409 `delete_hold` and `deletable_at`. A daily scheduled sweep calls `DELETE /admin/v1/tenants/{t}` for every organization past `delete_after`; on `delete_hold` it re-reads the tenant (clears `delete_after` when `active`, moves it when `suspended_at` moved) and tries again the next day; 404 means done. No long workflow sleep: on Cloud's queue that would wake a worker every 15 minutes. | scheduling |
| Audit log | Every admin, billing and console action, with actor and time, read 50 a page with keyset paging. | models |
| Audit log search (later) | Free-text search of the audit logs. | models |

**Billing rules.**

- A plan sets `hard_bytes`, `egress_bytes`, `rate` and `burst`.
- Payment failed: a 7-day grace period starts, from the failure's time. `invoice.paid` within it ends the grace. After it, the daily run sends `PATCH /admin/v1/tenants/{t}` to `suspended`. `invoice.paid` later sets `active` again. When no payment succeeds, Stripe's retry settings end the subscription, and the next rule applies.
- `customer.subscription.deleted`: suspended at the end of the paid period, then teardown unless a new subscription starts: the organization lapses with `delete_after` 31 days after the later of the server's `suspended_at` and the paid period's end, and the teardown sweep deletes lapsed organizations as it deletes deleting ones. With a free default plan, the organization falls back to it instead.
- Downgrade below current usage: the new quota applies; writes fail with `quota_exceeded` until usage drops (the server already enforces this); the billing page says so before the person confirms.
- A suspended organization keeps its account pages (billing, members, delete): they use the account guard, not a cache session, which the server refuses for a suspended tenant (`session.rs:64-67`).

### Operator console

Registered only when `OPERATOR_CONSOLE=true` (hosted or self-hosted). Tenants with status, quota and usage; suspend and resume; set a quota; server health. It does not mint or revoke operator tokens: that stays in `oxabl-cache-admin`, and the app's own token has no `tokens` scope.

Who may use it: in hosted mode, accounts with the operator role, which only the deployer's commands `operator:grant` and `operator:revoke` change, with a verified email and a re-authentication within ten minutes for each write. In a self-hosted install, people who sign in through the member sign-in of a tenant named in `OPERATOR_TENANT` and hold a `tenant:admin` grant there; a write needs a cache session signed in within the last ten minutes, else the person signs in again and comes back to the page. That reuses the server's own token check (`GET /v1/me` with the member's session token, on each console request), so the app needs no OIDC verifier of its own. In the hosted service an operator's resume, suspension or new limits override billing's rules on that tenant until cleared or until billing's state changes, and a read-only Stripe panel checks the webhook endpoint and the customer portal (docs/hosted.md, "The operator console").

### Data the app keeps

`users`, `social_accounts`, `organizations` (tenant id, plan, Stripe customer id, the subscription's id, item, status and paid period, the payment grace, what the app set on the tenant, status, `delete_after`; one subscription for each organization, so no `subscriptions` table), `memberships`, `invitations`, `stripe_events` (the event id, type and time, no payload), `cache_events`, `notice_preferences`, `audit_log`, `console_audit` (the operator console's record of who changed a tenant and why; no retention, rows are kept), `billing_overrides`, `sessions`, `cache`, `jobs`, `failed_jobs`. The member's cache token sits only in the encrypted session. The cache server's metadata keeps everything about caches; the app never copies roster, token or member data.

## Hosting the hosted service

Both parts run on Laravel Cloud, as two applications from the same repository. Fly.io stays the fallback for the server: the Fly instance that hosted it before was retired once both ran on Cloud, and `deploy/fly/` deploys a new one when needed.

| Part | Cloud application | Notes |
| --- | --- | --- |
| Cache server | root directory `/` (the workspace; the probe deploy showed Cloud accepts it), build `cargo build --release --locked -p oxabl-cache-server`, start `sh deploy/cloud/server.sh serve` (it runs `oxabl-cache-server --config deploy/cloud/server.toml serve` after deriving the database URL) | Flex 1 GiB on aarch64 (Graviton), one replica always on once an organization exists (no scale to zero in production: garbage collection runs in-process, and the heartbeat keeps the database awake; until the first customer both applications and databases scale to zero, see deploy-cloud.md, "Idle phase"), `admin_on_public`, secrets through `*_env`, Cloud's Serverless Postgres by its direct `DATABASE_URL` (a `*.pg.laravel.cloud` host, no parameters), a Cloud bucket (R2; Cloud injects the `AWS_*` set, with the checksum settings at `when_required`; endpoint, bucket and region through `OXABL_CACHED_STORE_*`), the server on `[::]:$PORT` (the startup probe passes), health checks on `GET /v1/health`. The start command runs through a shell, so it may read the injected variables (`$PORT`, `$AWS_BUCKET`). `init` is never a deploy command: the claim key is made once and stored as a Cloud secret, and the first operator token is rotated once the app holds a scoped one. The config file without secrets is committed under `deploy/cloud/`; `OXABL_CACHED_*` overrides the rest. Bytes go between clients and R2 directly, so the server's own traffic is small JSON. |
| App | root directory `app/`, build `sh ../deploy/cloud/build-app.sh` (Cloud's Rust image has no pnpm and no `wasm-bindgen-cli`), deploy command `oxabl-cache-app migrate --force`, start `oxabl-cache-app` (both replace the commands Cloud detects: `npm install -g pnpm …` and `/var/www/bin/oxabl-cache-app`) | Flex 1 GiB on aarch64, scheduler on, the database queue with one queue worker (or a managed queue with the `sqs` feature), its own Serverless Postgres, Resend for mail. A platform that runs images takes the multi-arch app image. |

What Cloud does not give, and what replaces it:

| Missing on Cloud | Instead |
| --- | --- |
| A private network between two applications (only Private Cloud has one) | The app calls the server's public address with a scoped operator token. The same holds for Fly with the app on Cloud. |
| More than one published port | `admin_on_public` and a token-protected `/metrics`. |
| Secret files | `*_env`. |
| A persistent disk | Postgres and the bucket; SQLite is for the other shapes. |
| Prometheus scraping | Cloud's own CPU and memory charts, the JSON logs, and `/metrics` read by an outside scraper with its token. |

Cloud's edge is Cloudflare with a managed WAF. The app and the CLI send a descriptive `User-Agent` (the WAF can flag a default library one); the edge's opt-in rate limiter stays off, because the server limits per tenant and many clients share one address behind a NAT; and if a browser ever fetches packs, the app's domain goes into the bucket's allowed origins. Cloud documents no body limit or timeout of its own; Cloudflare's defaults (100 MB, 125 s) apply, against a largest request of 9 MiB (the commit frame) and a longest wait of 120 s (the statement timeout).

**Fallback: the server on Fly.io.** If a deploy finds a blocker (for example an edge limit that breaks a protocol route; the probe found a direct database string), the server runs on Fly as it does today (`deploy/fly/`), and only the app is on Cloud. Fly maps secrets to files, so D3 is then not needed for it; `admin_on_public` still is, because the app reaches Fly over the internet. Today's Fly shape is one machine with SQLite on a volume; a second machine needs Postgres.

**Cost, one region, prototype.** Laravel Cloud's rates, read on 2026-12-05 (effective 2026-11-30): Starter 5 USD a month with 5 USD of usage credit (one replica, 10 custom domains, logs kept 1 day); Growth 20 USD a month (logs kept 7 days, basic WAF, autoscaling; Cloud's pricing page gives every paid plan the same 5 USD credit); Flex 1 GiB 12 USD a month always on; Serverless Postgres 0.106 USD per CU-hour, 0.50 USD per GB-month of storage and 0.25 USD per GB-month of restore history, not offered in Canada (US East is the nearest, so the whole service runs in `us-east-2`, Ohio, where Serverless Postgres and Resend are both offered); bucket 0.02 USD per GB-month, 0.005 USD per thousand Class A and 0.0005 USD per thousand Class B operations, no egress fee; bandwidth beyond each instance's allowance 0.10 USD per GB. The shape is deploy-cloud.md's: both applications on Flex 1 GiB, one replica each, always on (the app's queue worker must run; the idle phase before the first customer scales all four parts to zero, which cuts compute to the time they are awake); both databases at their 0.25 CU minimum and always on (the server's never suspends, and the app's worker keeps its own awake), with about 1 GB of data and 1 GB of restore history each; 10 tenants at provider-analysis.md's base case (5 GB stored, packed: 490 Class A and 21,800 Class B operations a month each); the server's own traffic is small JSON, inside the allowance.

| Item | Arithmetic | USD a month |
| --- | --- | --- |
| Server compute | Flex 1 GiB | 12.00 |
| App compute | Flex 1 GiB | 12.00 |
| Server database compute | 0.25 CU × 730 h × 0.106 | 19.35 |
| App database compute | 0.25 CU × 730 h × 0.106 | 19.35 |
| Database storage | 2 × 1 GB × 0.50 | 1.00 |
| Restore history | 2 × 1 GB × 0.25 | 0.50 |
| Bucket storage | 50 GB × 0.02 | 1.00 |
| Bucket operations | 4,900 A × 0.005 / 1,000 + 218,000 B × 0.0005 / 1,000 | 0.13 |
| Bandwidth | inside the allowance | 0.00 |
| **Usage** | | **65.32** |

On Starter: 5.00 + 65.32 − 5.00 credit = **65.32 USD a month**. On Growth: 20.00 + 65.32 − 5.00 credit = **80.32 USD a month**. Production takes Growth, because a day of logs is too short to look into an incident. About 63 USD of it is fixed (compute and database minimums); each further 100 tenants at the base case add about 11.34 USD (500 GB stored 10.00, operations 1.34). Scale to zero on the app (allowed, but it delays queued mail and billing jobs) would save at most its 12 USD and part of its database's 19.35.

## Security changes

| Today | After | Held by |
| --- | --- | --- |
| No cookie, no CSRF; session token in `sessionStorage` | Session cookie (`HttpOnly`, `Secure`, `SameSite=Lax`), CSRF on every form and app POST; the cache token stays on the server, encrypted | feature tests: CSRF refused, the token in no page, prop or response |
| No runtime npm dependency | React, React DOM, Inertia and ui-sdk in the main bundle; the owner worker has none | exact pins; the static check on the worker bundle |
| `script-src 'self'`, `style-src 'self'` | nonces, `'strict-dynamic'` | the run-time CSP and Trusted Types fixture on every page |
| `form-action 'none'` | `'self'` | as above |
| The server serves the page that can hold an owner key | The app does | security.md's trust note, now naming the app |
| The admin API never leaves the private network | Hosted: on the public listener with scoped operator tokens only; the app's token cannot mint or revoke tokens | server tests: off by default; on, an unscoped or missing token is refused before routing; a token without the scope gets 403 |
| No outbound call to a customer URL from the server | Webhooks | the egress guard; tests with a private address, a redirect, and a non-https URL |
| The app holds no credential | A scoped operator token (see the scopes above), Stripe keys, the session key | environment only; the console checks its own role first |

## Tests

- **App feature tests** (in process, rolled-back database): every handler, with `client::fake()` for the cache server and Stripe. The fakes use responses recorded from the real server, which the contract test checks.
- **Contract test**, in three parts, each starting a real `oxabl-cache-server` built from the workspace and the fake IdP of `tests/e2e/src/idp` in a network namespace:
  - `pnpm run check:fixtures` (`app/scripts/check-server-fixtures.sh`, `compare-fixtures.ts`) records the answers again and compares them by shape with the recordings the feature tests replay: method, route, status, header names, and every member of a JSON body with its type, at every depth. It fails, naming the path, when the server adds, drops or retypes a member or changes a status.
  - `pnpm run test:full-stack` (`app/tests/full_stack.rs`, run by `tests/e2e/tests/app_fixtures.rs`) makes every call of the app's typed client over HTTP with real ID tokens. It fails when a call is refused or a decoder rejects a real answer.
  - The browser suite runs sign-in, the caches page, a cache page, the settings page and an owner's approval against the same server.
  The recordings carry one run's ids and times. `Recorded::load` moves every time in a body by the recording's age (the recorder writes `recorded_at`), so a replay gives the same result on any day.
- **Browser tests**: the Playwright suites of `web/tests/` against the app, the real server and the fake IdPs. Kept word for word: wrong `state` and `nonce`, the callback works once, no passphrase or identity in any request, a forged or rebound join request rejected, a swapped roster refused, a stale roster retried once, no ID token in the page, CSP and Trusted Types clean, Back after sign-out shows nothing. The look tests (CLS, fonts, usage bar pixels, style laws, theme) port with decision D6.
- **Server tests**: admin invites (a member cannot create one; an expired, revoked, used or other tenant's invite is refused; a token for another pair, without `required_claim`, old or reused is refused and leaves the invite unused; a good redemption binds `tenant:admin` once, audits and notifies); hosted first admin (a scoped create without `admin` is refused; a bad, old, reused or wrong-audience token creates nothing; a retry returns 200; the app's token gets 403 on the admins route); `required_claim` (a shared issuer without it is refused, a token without the value is refused at sign-in and at join even after a broad policy, a dedicated issuer works without it); the dispute route (403 for the app's token, 409 on an active or wrongly named holder, the pair free at once with `skip_reservation`); delete hold (a repeated suspend keeps `suspended_at`, resume and suspend restart it, 409 one second before 30 days, unscoped delete immediate); the admins route with an `id_token` (a token for another tenant, another issuer, another client id, an old or reused token, or a bad signature is refused; a scoped token cannot add an admin to a tenant that has one) and `set_sign_in`; per-issuer audiences (a GitHub workload token still works after a client id is set; one tenant cannot register another's pair, nor a reserved or recently released one; a race of two tenants for one pair leaves one); each operator scope refused outside its routes; `tenants:delete` refused before 30 days of suspension, and again after a resume and a new suspension; a scoped token plus a valid member ID token for the current pair cannot add an admin to a tenant that has one; a `PUT /v1/tenant/sign-in` without a matching token is refused; `keygen` and `operator-token create`; quota caps per cache and per tenant; errors and logs never hold a secret from the environment; `GET /admin/v1/tenants/{t}`, scoped operator tokens, `admin_on_public`, `*_env` and `url_env` (a secret never appears in a log or an error), the per-tenant client id (a token for another tenant's client id is refused), the event sink (signed body, retry, survives a restart, deduplicated thresholds, refuses a private address and a redirect), customer webhooks. Each broken once to see it go red.
- **CLI tests**: each new `tenant`, `join-requests`, `cache-toml` and `webhook` command against a real server.
- **Audience across the stack**: a CLI login and a `join` against an IdP with a GUID audience, and an owner's approval of such a join request, in the CLI and in the browser; a v1 vault approves a request for `oxabl-cache:<tenant>`; after a client id change, approval fails until the owner re-pins.
- **Billing**: signature checked over the raw body, a replayed event ignored, an event of the other Stripe mode than the key's refused, every call pinned to one API version, payment failed suspends after the grace period, paid within it cancels, paid later reactivates, subscription deleted leads to teardown. A live check against a Stripe sandbox (`app/tests/stripe-live/`, not in CI) runs Checkout, the portal's plan change, the deletion's cancellation, the grace on a test clock and the end of a paid period with real events, and compares the shapes the app reads with them.
- **Hosted**: provisioning is idempotent; the IdP wizard ends with a member who can sign in; a person in two organizations never uses one's cache session for the other.

## Docs

| Page | Change |
| --- | --- |
| `docs/dashboard.md` | Rewritten: the app's dashboard, build and serving, sign-in, pages, owner key, lock-down, tests. |
| `docs/hosted.md` (new) | Accounts, organizations, provisioning, the IdP wizard, billing rules, notices, teardown, the operator console. |
| `docs/operations.md` | The two editions; `[notify]`; `admin_on_public`; `*_env`; the sign-in client id; scoped operator tokens; `[dashboard]` gone; the IdP redirect address. |
| `docs/security.md` | Sessions and CSRF, the new CSP, runtime dependencies, the admin API on the public listener and its scopes, secrets in the environment (and that `/proc/<pid>/environ` then holds them for the process's user), webhooks and the egress guard, per-issuer audiences, the app's credentials. |
| `docs/protocol.md` | Webhooks, the event sink, `set_sign_in`, `GET /admin/v1/tenants/{t}`, operator token scopes. |
| `docs/architecture.md` (lines 110, 130), `docs/hosting/deploy-container.md` (18-19), `deploy-kubernetes.md` (108), `docs/start/owner.md` (130) | `web/` and `/app/` references. |
| `docs/hosting/deploy-cloud.md` (new) | Both applications on Cloud, step by step, with the bootstrap order (`keygen`, the claim key as a secret, `operator-token create`) and the migration rule; deploy-fly.md gains the Postgres variant. |
| `docs/start/operator.md` | Headless first; "add the full product" as the last step. |
| ADRs | The next free numbers after the onboarding plan's 0008 (warm rotation): the app is a client of the server; sessions and CSP in the app; the admin API on the public listener with scoped tokens; secrets from the environment. |
| `README.md`, `app/README.md`, `CONTRIBUTING.md`, `RELEASING.md`, `docs/README.md` | The two editions. |

## Milestones

Each milestone is one local integration branch, one pull request and one CI run. Sizes: S under a day of agent work, M one to two, L three or more.

| # | Milestone | Tasks | Ships |
| --- | --- | --- | --- |
| 0 | Spikes | (a) the evaluation slice's stack (Inertia, React, ui-sdk) plus a Vite-built module worker loading the WebAssembly, under the CSP above in Chromium: list every violation and fix (S-M); (a) done: no violation after the changes in [Page lock-down](#page-lock-down); (b) local part done: the static musl build works; left for a first deploy: a Cloud build with `app/` as root (S); (c) local part done: the server fits Cloud with the changes listed under Cache server; left for a first deploy (with approval): root `/`, the exact `DATABASE_URL` and `AWS_*` values, the config file's path at run time, R2 against a presigned PUT (M) | findings, folded into this page |
| 1 | Dashboard parity in the app | remove the slice's core link and `/v1` (S); typed client, `cache.toml`, recorded fakes (M); sign-in and `MemberSession` (M); caches and cache pages (L); sign-in settings (M); owner worker, wasm build and approvals, after milestone 3's audience change (L); chrome: theme, menu, fonts, look (M); CSP middleware, the static files' policy and checks (S-M); browser tests port (L); contract test (M); app image, `image.yml`, CI, release-please (M) | the app reaches parity; `web/` still exists |
| 2 | Headless clean-up | drop `web/` and the server's dashboard (M); CLI parity commands (M); server image, Helm, CI, docs (M) | headless edition final |
| 3 | Server additions | first: per-issuer audience through the server, the client, the crypto crate and the vault format (L); tenant creation with the first admin, the admins route with `id_token` (unscoped), `required_claim` on issuers, the dispute route, `suspended_at` and the delete hold, admin invites and their redemption, `GET` tenant, operator scopes (M-L); `admin_on_public`, `*_env`, `url_env`, `keygen`, `operator-token create`, `PORT`, quota caps (M); egress crate, event sink and outbox in both meta stores (L); customer webhooks (M); the CLI's `--client-id` | the server the hosted service needs |
| 4 | Accounts, organizations, provisioning | accounts and social login (M); organizations, roles, invitations, the org-scoped cache session (M); provisioning (S); IdP wizard (M) | sign-up to a working cache |
| 5 | Billing and notices | Stripe and billing rules (L); usage job (S); notices and preferences (M); teardown sweep (S) | paid plans |
| 6 | Operator console | console pages and role checks, in both modes (M); the operator's override of billing's rules and the read-only Stripe panel (S-M) | the console (docs/hosted.md, "The operator console") |
| 7 | Hosted deploy | two Cloud applications, their Serverless Postgres databases, the bucket, domains, secrets, a restore drill, `deploy/cloud/` (M); every Cloud change needs approval. Bootstrap step: mint the app's operator token with `tenants:read,tenants:write,tenants:delete,usage,health` (the console's health page needs `health`; without it the page names the missing scope and nothing else breaks) | the hosted service |

Milestones 1 and 3 can run at the same time, except that milestone 1's approvals task waits for milestone 3's audience change. 2 waits for 1; 4 waits for 1 and 3. Before milestone 3's URL guard work, one approved probe deploy settles what spike 0(c) left open: the root `/`, the binary's path, and the shape of `DATABASE_URL` and `AWS_*` (done: see [Hosting](#hosting-the-hosted-service)). The server cannot start there yet (secrets come from files until `*_env`), so the probe is a one-off command that prints only the host, port and parameter names of `DATABASE_URL` and the names of the `AWS_*` variables; its acceptance check is that no value appears in Cloud's logs. The milestone 4 spike (`app/tests/idp-spike/`) is done: it ran the browser sign-in (code with PKCE, no secret, CORS on the token endpoint), `login` (device grant) and `join` (loopback code flow) against Keycloak 26.8.2 with one registration, with the real server, CLI and app. It did not run against Entra ID, Okta, Auth0 or Google: for those, the vendors' documentation is the only source, and each needs a trial tenant to be verified.

## Decisions for the person

- **D1. Cache sign-in for hosted customers.** Taken: **bring your own IdP at launch**, through the wizard. The browser sign-in, `login` (the device grant only) and `join` (the loopback code flow only) share one registration, so an IdP must serve all three with one client id and no secret. **Keycloak is verified** with the registration in the IdP setup row ("Require PKCE" On: `login` sends PKCE S256 on the device grant). **Entra ID is expected to work** with one registration (a single-page-application platform, a "mobile and desktop" platform with `http://127.0.0.1/callback` through the manifest, public client flows; app roles as the claim); it is not verified. **Okta is unclear**: its device guide says Native only and its admin help lists the grant for single-page applications too. **Auth0** (the device grant only on Native applications, the browser flow on a single-page application) and **Google** (three client types, and a client secret for the device client) need several client ids per (tenant, issuer), and Google also a secret. The server supports one client id and no secret per (tenant, issuer). **Taken: support any OIDC provider.** A tenant's sign-in gains an optional client id for the device flow and for the loopback flow, each proven by a fresh token for it (at once, or on the naming admin's first `login` or `join`), and an optional installed-app client secret for each; the design is [oidc-clients.md](oidc-clients.md). An issuer in the app (A) or a managed IdP (B) can follow if teams without an IdP ask for it.
- **D2. Hosting.** Taken: **both on Laravel Cloud**, as two applications; the server on Fly.io if spike 0(c) finds a blocker.
- **D3. Secrets from the environment in the server.** Taken, as a consequence of D2: `*_env` and `url_env`, files stay the default.
- **D4. The admin API across the internet.** Taken: **`admin_on_public` with scoped operator tokens**. Cloud's edge ends TLS and the server has no client-certificate check, and Cloud's egress addresses may change, so an address allowlist is not a boundary. The scopes and the server-side limits above bound what the app's token can do; it lives only in the app's environment and is rotated with `oxabl-cache-admin`.
- **D5. Billing.** Taken: **flat tiers by stored-bytes quota**, see [Pricing](#pricing). Not by cache count, not by egress.
- **D6. Look.** Taken: **ui-sdk for the components**, themed with the oxabl.org look (tokens, the four faces, square corners, no shadow). New parts are built from ui-sdk parts, not by hand. The look tests port.
- **D7. `[dashboard]` removal.** Taken: removed outright in milestone 2.
- **D8. Adding co-admins.** Taken: **direct admin invites**, next to promotion. A tenant admin promotes a member who has signed in through `PUT /v1/tenant/grants` (`routes/mod.rs:125`), or invites someone who has never signed in: `POST|GET|DELETE /v1/tenant/admin-invites` (tenant admin session; a 256-bit single-use secret stored as a hash, 24 hours by default, at most 168, at most 16 pending), redeemed by `POST /v1/auth/admin-invite` with `{tenant, invite, id_token}` (unauthenticated, rate-limited; the token must be for the tenant's current pair, pass `required_claim`, be at most 10 minutes old and unused). Redemption consumes the invite, binds the subject as `tenant:admin`, audits it and notifies the existing admins; promotion does the same. The app emails the link. The single-request `POST /v1/tenant/admins` is dropped: it needs the admin's session and the new person's fresh `id_token` in one request, which two people in two browsers cannot do.

## Pricing

What costs us money on this stack (provider-analysis.md, section 3):

- **Fixed:** the two Cloud applications, the two databases and the plan: about 65 USD a month on Starter and 80 USD on Growth for the prototype ([Hosting](#hosting-the-hosted-service)), rising in steps with replicas and database size.
- **Stored bytes:** 0.02 USD per GB-month on a Cloud bucket. The largest variable cost.
- **Operations:** writes 5 USD and reads 0.50 USD per million. With packed segments this is cents per tenant.
- **Egress: free** on R2. A tenant that reads a lot costs reads, not bytes.
- **Number of caches:** nothing measurable; a cache is a few metadata rows.

So a price per cache or per GB of egress would track no cost, and would push customers to share one cache or to avoid reading it, which works against the product. Stored bytes track the real variable cost and also how much the customer uses the cache. Flat tiers by stored-bytes quota cover the costs: at the base case of 5 GB stored per tenant, the variable cost is about 0.10-0.20 USD a month against any price we would charge. `egress_bytes` stays as a fair-use limit against abuse, not a price. Seats (people who sign in) are a value metric we could add later; they do not track cost either. The tier prices themselves are a business decision and live in the deployment's configuration. Tiers are priced against the worst case the server allows, the tenant's stored ceiling, not the quota alone; `stored_byte_days` per tenant is watched. Reads through presigned GET addresses are not metered by the server: an address can be fetched any number of times until it expires. Their lifetime stays short, and R2 operation counts per bucket prefix are watched; a Cloudflare rate rule on the bucket's domain is the lever if one tenant abuses it.

## Risks

- **Laravel for Rust is beta (0.1.2).** Pinned exactly. The app stays thin over `src/cache/`, so a framework change touches handlers, not logic. Its published crate lacks the docs its skills point to; report upstream.
- **ui-sdk is beta**, and the pnpm release-age rule holds new versions back 48 hours. Pinned exactly.
- **Two services must agree.** The contract test holds it.
- **The CSP.** Spike 0(a) showed the stack runs clean under it; a future component that inserts `<style>` or uses `innerHTML` breaks it, and the browser fixture catches that.
- **Bundle weight.** About 131 kB gzip of JavaScript on every page (measured on the slice), against under 15 kB today.

## Review record

One review (an independent model, read-only) found 5 blockers, 7 major, 1 minor and 1 nit. All were taken except 4.3 (the issuer allowlist), which the second review caught. After the review the person set D2 back to Cloud (with Fly.io as the fallback) and took D3, so the server gains `admin_on_public`, `*_env` and `url_env`; mTLS was dropped because Cloud's edge ends TLS. The per-tenant client id was added after checking that the audience is hard-coded, which would have limited BYO IdP to Keycloak-like providers. The blockers were: the CSP against the real bundles, the sign-in flow's discovery and verifier custody, the single session guard, provisioning that left tenants unable to sign in, and the server's fit on Cloud.

The second review (after milestone 0) found 2 blockers, 7 major, 10 minor and 3 nits, all taken: the operator scopes and server-side limits on the app's token; the audience per issuer through the server, the client, the crypto crate and the vault; the `connect-src` origins from the server; the IdP spike before milestone 4; the bootstrap commands; expand and contract migrations; quotas that bound stored bytes; the wizard's own sign-in with confirmation; and fixes to the spike's code.

The third review checked those fixes and found 1 major (a stolen app token plus any account at the tenant's IdP still made an admin), 4 minor (squatting a pair through `PUT /v1/tenant/sign-in`, the vault as a CSP source and a client-id change against pinned vaults, the presigned GET claim, a probe deploy that could not start the server) and one test that could not fail; all taken.

The fourth review found 1 major (access policies cannot restrict a first admin on a shared issuer) and 5 minor (no co-admin route task, the browser re-pin, the dispute route against live tenants, an unbound tenant open to the app's token, the delete clock). An independent model answered them: the tenant is created with its first admin in one call and the app loses `tenants:admins`; a `required_claim` on the issuer restricts shared issuers; the dispute route gets its own scope; the server's clock rules the delete hold; the browser re-pins only from the owner's input. The person chose direct admin invites for co-admins (D8).
