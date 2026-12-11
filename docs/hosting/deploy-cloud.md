# Deploy the hosted service on Laravel Cloud

The hosted service runs as two Laravel Cloud applications from this repository: the cache server (root `/`) and the app (root `app/`). Each has its own Serverless Postgres database. The server also has a bucket for the packs. The app calls the server's public address with a scoped operator token, because Cloud has no private network between two applications ([plans/hosted-product.md](../plans/hosted-product.md), "Hosting the hosted service"). The monthly cost is in the same section of the plan.

The first real deploy ran in the idle phase: [scale to zero until the first customer](#idle-phase-scale-to-zero-until-the-first-customer). The steps below describe the always-on shape that production needs, and the idle section says what to turn off for now and the exact switch back.

This page is the runbook. Do the steps in order, in Cloud's dashboard. Nothing in this repository changes Cloud, Stripe or DNS for you. After each step, run its check. The scripts are in `deploy/cloud/` ([README](../../deploy/cloud/README.md)).

The examples use `cache.example.com` for the server, `app.example.com` for the app and `notifications.example.com` for mail. Use your own domains.

## What the first deploy of the probe showed

A probe deploy (one application, one database, one bucket, deleted the same day) settled the shape that this page uses:

- Cloud accepts the repository root as the root directory. It detects a Rust application from the root `Cargo.toml`, builds on aarch64 (Graviton) and copies the release binaries to `/var/www/bin`, which is on `PATH`. The application runs from `/workspace`, which holds the repository, so `deploy/cloud/server.sh` and `deploy/cloud/server.toml` are found by their relative paths.
- The start command runs through a shell.
- The server on `[::]:$PORT` passes Cloud's startup probe, which connects over IPv6.
- `DATABASE_URL` is the direct string, with no `-pooler` host and no parameters. The server's URL guard accepts its shape, but its host does not match the certificate inside Cloud: see [The database host name](#the-database-host-name).
- A bucket attached as the default disk injects `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_BUCKET`, `AWS_ENDPOINT_URL` (also as `AWS_ENDPOINT`) and `AWS_REGION=auto`. The endpoint names neither the bucket nor a path.

## The database host name

Cloud injects `DATABASE_URL=postgresql://<user>:<password>@ep-<endpoint>.aws-<region>.pg.laravel.cloud:5432/<database>` and nothing else about the database: no `DB_HOST`, no `DB_PASSWORD`. From the internet that host serves a valid `*.aws-<region>.pg.laravel.cloud` certificate. Inside Cloud the same name resolves to an internal address of Neon's proxy, which serves `*.<region>.aws.neon.tech`. The server checks the host name, so the connection fails with `error performing TLS handshake: invalid peer certificate`. The same endpoint under Neon's own name, `ep-<endpoint>.<region>.aws.neon.tech`, works: Neon routes by the endpoint id and the certificate matches.

Because the URL carries the password and Cloud injects no parts, you cannot build the Neon URL in a setting, and you must never type a URL with the password into one. Instead `deploy/cloud/server.sh` derives it at start: it rewrites a host of the form `ep-….aws-<region>.pg.laravel.cloud` and exports the result as `OXABL_DB_URL`, which `server.toml` names in `[metadata] url_env`. Any other URL, such as the `<endpoint>.<region>.pg.laravel.cloud` form the earlier probe saw in `us-east-1`, passes through unchanged. The script prints no URL. Run every server command that needs the database through it: `sh deploy/cloud/server.sh serve`, `check-config`, `check-store`, `operator-token create`.

## Before you start

- A Cloud organization. Starter is enough for the [idle phase](#idle-phase-scale-to-zero-until-the-first-customer). For production use Growth: Starter keeps logs for one day only, which is too short to look into an incident reported the next day.
- The GitHub repository connected to Cloud as a source.
- A Resend account, connected to the Cloud organization (**Settings, Integrations, Resend**, with **Full access**).
- Access to the DNS of your domains.
- A Stripe account in live mode, and a sandbox. Staging uses the sandbox.
- A password manager for the values in [Secrets made once](#secrets-made-once). Cloud shows a secret's value never again after you save it.
- A local build of the server and the admin command (`cargo build --release --locked -p oxabl-cache-server -p oxabl-cache-admin`), and `openssl`.

**Region.** Use `us-east-2` (US East, Ohio) for both applications, both databases, the bucket and the Resend sending domain: Serverless Postgres and Resend are both offered there. Do not choose Canada: Serverless Postgres is not offered there. A database must be in the region of the environment that uses it.

**Postgres version.** Choose Postgres 18 for both clusters. Cloud makes new clusters on 19 by default, but the server's tests and the probe ran on 18.

## Secrets made once

Make these values on your computer, keep each one in the password manager, then create each one in Cloud under **Settings, Secrets** (or [seal it first](#sealed-secrets)) and link it to the environments named below. Cloud injects a linked secret as an environment variable when it deploys. A value with a `$` followed by an upper-case letter needs single quotes in Cloud's editor; the values below have none.

| Secret | How to make it | Linked to |
| --- | --- | --- |
| `CLAIM_HASH_KEY` | `oxabl-cache-server keygen` (64 lowercase hex characters). It cannot be rotated without re-entering every trust policy: keep it safe. | server |
| `CACHE_EVENTS_SECRET` | `openssl rand -hex 32`. The server signs its events with it and the app checks them. | server and app |
| `OXABL_METRICS_TOKEN` | `openssl rand -hex 32`. An outside scraper sends it as a bearer for `/metrics`. | server |
| `OXABL_OPERATOR_TOKEN` | Made in [step 2](#2-bootstrap-the-operator-tokens), after the server runs. | app |
| `STRIPE_SECRET_KEY`, `STRIPE_WEBHOOK_SECRET` | Made in [step 3](#3-stripe). | app |
| `GOOGLE_CLIENT_SECRET`, `GITHUB_CLIENT_SECRET`, `MICROSOFT_CLIENT_SECRET` | Made in [step 4](#4-social-sign-in). | app |

Cloud makes two more secrets itself: the app's `APP_KEY` when you create its environment, and each database's password inside `DATABASE_URL`. Copy the app's `APP_KEY` from its environment variables into the password manager after the first deploy: the app encrypts its sessions with it, and the [restore drill](#restore-drill) needs it.

### Sealed secrets

The dashboard's **Settings, Secrets** is the manual way. The other way keeps a value out of every browser and transcript: make it on your computer, seal it with the organization's public key (a libsodium sealed box), and send the sealed value through Cloud's API. Cloud's API receives only the sealed value. Either way, keep the plain value in the password manager.

## 1. The server application

1. **Create the application.** **New application**, the repository, branch `main`, region `us-east-2`. When Cloud asks for the root directory, keep the repository root (`/`). Name it `oxabl-cache-server` and its environment `production`.
2. **Database.** On the environment's canvas, **Add database**, **Create new cluster**:
   - type Laravel Serverless Postgres, version 18, name `oxabl-cache-server-db`, region `us-east-2`;
   - compute 0.25 to 1 CU;
   - **scale to zero off** in production. The server holds pooled connections and the garbage collector's leader lock (a session lock) all the time, and its heartbeat writes every 10 seconds, so the cluster would not sleep anyway. With it off, a quiet hour can never end the lock's session or make the next request wait for the compute to wake, and the bill stays fixed. The [idle phase](#idle-phase-scale-to-zero-until-the-first-customer) turns it on until the first customer;
   - point-in-time recovery 7 days (the Prod preset);
   - database name `oxabl_cache`.

   Cloud sets `DATABASE_URL` in the environment. Leave it as it is: `server.sh` derives the connection URL from it ([The database host name](#the-database-host-name)). Do not change its host to the `-pooler` one: the server refuses a pooler, which breaks its statement timeouts and its leader lock (operations.md, `[metadata]`).
3. **Bucket.** **Add bucket**, **Create new**, type Laravel Object Storage:
   - name `oxabl-cache-packs`, disk name `packs`, **private** visibility;
   - jurisdiction Automatic, location hint Eastern North America (you cannot change either later);
   - attach it as the environment's **default disk**, so that Cloud injects the `AWS_*` variables.

   **Allowed origins:** add none, and never `*`. Cloud adds the environment's own domains. Clients fetch and upload packs through presigned URLs from the command line, not from a browser, so no other origin needs CORS. If the app ever lets a browser fetch packs, add `https://app.example.com` here.
4. **Compute.** Click the App cluster: Flex, 1 GiB, autoscaling **None** (one replica), **scale to zero off** in production. The garbage collection, the orphan scan and the event sink run inside the server process, so it must stay up once an organization exists. Add no background process and no scheduler.
5. **Build and deploy commands.** **Settings, Deployments**:
   - build command: `cargo build --release --locked -p oxabl-cache-server`
   - deploy commands: none. The server migrates its schema at start, under an advisory lock. Never use `init` here.
   - start command: `sh deploy/cloud/server.sh serve`. It derives `OXABL_DB_URL` from `DATABASE_URL` and starts `oxabl-cache-server --config deploy/cloud/server.toml serve`. Set no `OXABL_CACHED_METADATA_URL_ENV`.
6. **Health checks.** **Settings, Deployments, Health checks, Configure**:
   - startup: custom endpoint `/v1/health`, interval 1 s, tries 60 (the server opens the database and runs the store probe before it answers);
   - readiness: custom endpoint `/v1/health`;
   - liveness: the default check.

   `/v1/health` answers 204 and touches no dependency. The readiness probe that checks the database and the store (`/readyz`) is on the metrics listener, which stays on loopback: Cloud reaches only `PORT`.
7. **Environment variables.** **Settings, General, Environment variables**, then link the secrets `CLAIM_HASH_KEY`, `CACHE_EVENTS_SECRET` and `OXABL_METRICS_TOKEN`. The [server's table](#the-servers-variables) lists every variable.
8. **Domain.** **Network settings, Add domain**, `cache.example.com`, no wildcard, no `www` redirect. Add the records Cloud shows (see [Domains and DNS](#domains-and-dns)).
9. **Deploy.** A missing or malformed variable stops the server at start, and the deployment log names the variable or the key, never a value.

**Check.** On the environment's **Commands** tab, open a console and run:

```sh
sh deploy/cloud/server.sh check-config
{"admin_on_public":true,"claim_key":true,"listen":"[::]:3000","metadata":"postgres","metrics_on_public":true,"notify":true,"public_url":"https://cache.example.com","store":"s3","tls":false}
sh deploy/cloud/server.sh check-store
```

`check-config` reads every secret the server reads at start and prints no value. `check-store` runs the bucket's startup probe (a few objects under `probe/`, deleted again) and prints its capabilities. Then, from your computer, once the domain shows **Connected**:

```sh
deploy/cloud/smoke.sh https://cache.example.com https://app.example.com --server-only
```

It checks `GET /v1/health`, the shape of `GET /v1/auth/login-config`, and that `/admin/v1` and `/metrics` refuse a request without a token. Until the domain connects, use the environment's `laravel.cloud` domain.

### The server's variables

| Name | Value | Secret | Set by |
| --- | --- | --- | --- |
| `PORT` | 3000 | no | Cloud |
| `DATABASE_URL` | the direct string of `oxabl_cache` | yes (masked) | Cloud, when the database is attached |
| `OXABL_DB_URL` | the same URL with the host rewritten | yes | `server.sh`, at each start; never set it in Cloud |
| `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | the bucket's key | yes (masked) | Cloud, for the default disk |
| `AWS_ENDPOINT_URL`, `AWS_BUCKET` | the bucket's endpoint and name | no | Cloud, for the default disk |
| `OXABL_CACHED_SERVER_PUBLIC_URL` | `https://cache.example.com` | no | you |
| `OXABL_CACHED_NOTIFY_URL` | `https://app.example.com/hooks/cache` | no | you |
| `OXABL_CACHED_STORE_ENDPOINT` | `${AWS_ENDPOINT_URL}` | no | you; Cloud resolves the reference |
| `OXABL_CACHED_STORE_BUCKET` | `${AWS_BUCKET}` | no | you; Cloud resolves the reference |
| `CLAIM_HASH_KEY` | see [Secrets made once](#secrets-made-once) | yes | linked secret |
| `CACHE_EVENTS_SECRET` | see [Secrets made once](#secrets-made-once) | yes | linked secret |
| `OXABL_METRICS_TOKEN` | see [Secrets made once](#secrets-made-once) | yes | linked secret |

`deploy/cloud/server.toml` names each secret by its `*_env` key and holds no address of one deployment. The `OXABL_CACHED_*` variables fill the rest (operations.md, "Configuration"). A reference such as `${AWS_BUCKET}` resolves only to a variable that Cloud injects or a custom variable above it, never to a linked secret, so the overrides name only injected values. The bucket's region (`auto`) and path-style addressing are in the file.

## 2. Bootstrap the operator tokens

The server's admin listener is on loopback inside its instance, and its public listener takes only scoped operator tokens, so the first token comes from the server binary itself. A console's transcript stays in Cloud's history, so that first token lives one day and is revoked at once. A scoped token makes only tokens within its own scopes, so the bootstrap token holds every scope of the two tokens it makes.

1. On the server's **Commands** tab, open a console and run:

   ```sh
   sh deploy/cloud/server.sh operator-token create \
     --scopes tenants:read,tenants:write,tenants:delete,usage,health,scrub,tokens,audiences:write \
     --expires 1d --name bootstrap
   ```

   It prints the token on stdout and its id on stderr. Copy the token into a file of mode 0600 on your computer, such as `~/.config/oxabl-cache/bootstrap-token`.
2. On your computer, make the app's token and your own:

   ```sh
   export OXABL_CACHE_ADMIN_SERVER=https://cache.example.com
   export OXABL_CACHE_ADMIN_TOKEN_FILE=~/.config/oxabl-cache/bootstrap-token
   oxabl-cache-admin operator-token create --scopes tenants:read,tenants:write,tenants:delete,usage,health --expires 90d --name app
   oxabl-cache-admin operator-token create --scopes tenants:read,tenants:write,tenants:delete,usage,health,scrub,tokens,audiences:write --expires 90d --name operator
   ```

   Each command prints a table with the token's `id`, `expires_at`, `scopes` and `token`. The secret is the `token` value only (`oxo_…`), with no newline. Put the first one in the Cloud secret `OXABL_OPERATOR_TOKEN` and the second in the password manager and a 0600 file. The app's token never gets `tenants:admins`, `tenant-tokens`, `scrub`, `tokens` or `audiences:write` (plans/hosted-product.md, "Scoped operator tokens"). Set a reminder before day 90 to rotate both.
3. Revoke the bootstrap token with your own token, and delete the file:

   ```sh
   export OXABL_CACHE_ADMIN_TOKEN_FILE=~/.config/oxabl-cache/operator-token
   oxabl-cache-admin operator-token list
   oxabl-cache-admin operator-token revoke <the bootstrap token's id>
   ```

**Check.** `oxabl-cache-admin health` prints `metadata ok`, `store ok` and `gc_leader true`. `oxabl-cache-admin operator-token list` shows `app` and `operator` with their scopes, and `bootstrap` revoked.

## 3. Stripe

Do this first in a sandbox with test keys (the staging deployment stays on the sandbox), then again in live mode.

1. **Products and prices.** One product with a recurring price for each paid plan. Put the price ids in `BILLING_PLANS` (docs/hosted.md, "Billing").
2. **Webhook endpoint.** **Developers, Webhooks, Add endpoint**:
   - URL `https://app.example.com/hooks/stripe`;
   - API version `2026-06-24.dahlia`, the version the app pins (an endpoint made without one sends events in the account's default version);
   - the six events: `checkout.session.completed`, `customer.subscription.created`, `customer.subscription.updated`, `customer.subscription.deleted`, `invoice.paid`, `invoice.payment_failed`.

   You can make the endpoint through Stripe's API instead of the dashboard, with `api_version` `2026-06-24.dahlia` and the six events; the response holds the signing secret once. The signing secret (`whsec_…`) goes in the Cloud secret `STRIPE_WEBHOOK_SECRET`.
3. **Customer portal.** **Settings, Billing, Customer portal**, the default configuration: allow customers to update the payment method, see invoices, cancel subscriptions, and **switch plans** between the paid plans' prices (add each product and price under the plan-change products). Without plan changes on, Stripe refuses the portal session that confirms a change.
4. **Key.** A restricted key: write on Customers, Checkout Sessions, Customer portal and Subscriptions; read on Webhook Endpoints. The read lets the console's Stripe panel check the endpoint and the portal. It goes in the Cloud secret `STRIPE_SECRET_KEY`. In the sandbox the key starts with `rk_test_`, and the endpoint is the sandbox's. A key of the other mode than the endpoint's events is refused by the hook.

Steps 3 and 4 need only the app's final address, so they come before the app's first deploy, and the app starts with billing and social sign-in on. A later change of a Stripe or provider secret needs a redeploy of the app.

**Check**, after the app's deploy ([step 5](#5-the-app-application)). `deploy/cloud/smoke.sh` shows the Stripe hook answering 400, not 503. Open `/console/health` as an operator ([step 6](#6-the-first-operator-and-an-end-to-end-check)): the Stripe panel shows the endpoint, its API version, the six events and the portal's prices as OK. In Stripe, **Send test event** reaches the endpoint with 200.

## 4. Social sign-in

Each provider is offered only when both its client id and secret are set. Register the callback `https://app.example.com/auth/<provider>/callback`:

- **GitHub:** an OAuth App, homepage `https://app.example.com`, callback `https://app.example.com/auth/github/callback`.
- **Google:** an OAuth client of type Web application, authorized redirect URI `https://app.example.com/auth/google/callback`.
- **Microsoft:** an Entra ID app registration for any organizational directory and personal accounts, a Web redirect URI `https://app.example.com/auth/microsoft/callback`, a client secret, and the optional claim `xms_edov` in the ID token (without it, the email of a work or school account does not count as verified).

**Check**, after the app's deploy. `/log-in` offers each provider, and a log-in with each one ends signed in.

## 5. The app application

The app needs the operator token of [step 2](#2-bootstrap-the-operator-tokens). Without the Stripe settings of [step 3](#3-stripe) the billing page says that billing is not configured, and without a provider's pair of [step 4](#4-social-sign-in) that provider is not offered; the rest works.

1. **Create the application.** **New application**, the same repository, branch `main`, region `us-east-2`. Cloud sees a monorepo: choose the `app` directory as the root. Cloud detects Laravel Rust from `app/Cargo.toml` and pins the toolchain from `app/rust-toolchain.toml`. Name it `oxabl-cache-app` and its environment `production`.
2. **Database.** **Add database**, **Create new cluster**: Laravel Serverless Postgres 18, name `oxabl-cache-app-db`, region `us-east-2`, compute 0.25 to 1 CU, scale to zero off in production, point-in-time recovery 7 days, database name `oxabl_cache_app`. The queue worker polls the jobs table, so the cluster would not sleep while the app runs. The [idle phase](#idle-phase-scale-to-zero-until-the-first-customer) turns scale to zero on until the first customer. Cloud sets `DATABASE_URL`.
3. **Email.** **Add resource, Emails**. Create the sending domain `notifications.example.com` in region `us-east-2`, add the DNS records Cloud shows, and wait until Resend reports it verified. Sender address `hello@notifications.example.com`, a sender name, **Create a new key**. Cloud injects `MAIL_MAILER=resend`, `RESEND_API_KEY`, `MAIL_FROM_ADDRESS` and `MAIL_FROM_NAME`.
4. **Compute.** The App cluster: Flex, 1 GiB, autoscaling **None** (one replica), **scale to zero off** in production (on in the [idle phase](#idle-phase-scale-to-zero-until-the-first-customer)).
   - **Scheduler** on. Cloud runs `oxabl-cache-app schedule:work`, which runs `usage:read` (01:00 UTC), `teardown:sweep` (02:00) and `billing:enforce` (03:00), each on one runner through the database cache store.
   - **Background processes, New background process, Queue worker**, one process. Cloud runs `oxabl-cache-app queue:work` on the `database` connection and restarts it after each deploy. It sends the mail and runs `billing.reconcile` and `notices.send`.

   Scale to zero is allowed by the app's design, but a sleeping app does not run queued jobs, so mail and billing would wait for the next request. Keep it off once an organization exists.
5. **Build and deploy commands.** **Settings, Deployments**:
   - build command: `sh ../deploy/cloud/build-app.sh`. Replace the build command Cloud detects (`npm install -g pnpm …`). Cloud's Rust image has no pnpm and no `wasm-bindgen-cli`, and its buildpack installs the toolchain of `rust-toolchain.toml` without rustup and without the `wasm32-unknown-unknown` target; the script adds that target's standard library with `deploy/cloud/wasm-std.sh` (the official archive of the pinned version, checked against its pinned SHA-256), builds the WebAssembly bindings (with the `wasm-bindgen-cli` of the exact `Cargo.lock` version, built once), installs the frontend with the pnpm version of `package.json`, runs `pnpm run build` and `cargo build --release --locked`. A cold build takes several minutes, under Cloud's 15-minute limit.
   - deploy command: `oxabl-cache-app migrate --force`. Migrations run before the new release goes live.
   - start command: `oxabl-cache-app`. Replace the one Cloud detects (`/var/www/bin/oxabl-cache-app`); the binary is on `PATH` in `/var/www/bin`. Laravel Rust listens on `[::]:$PORT` on Cloud by itself.
6. **Health checks.** Startup and readiness: custom endpoint `/up` (Cloud fills it in from `.health("/up")` in `src/app.rs`). Liveness: the default check.
7. **Environment variables.** Set the [app's variables](#the-apps-variables) and link the secrets `CACHE_EVENTS_SECRET`, `OXABL_OPERATOR_TOKEN`, `STRIPE_SECRET_KEY`, `STRIPE_WEBHOOK_SECRET` and the social sign-in secrets.
8. **Domain.** `app.example.com`, no wildcard, no `www` redirect.
9. **Deploy.**

**Check.** Once both domains show **Connected**:

```sh
deploy/cloud/smoke.sh https://cache.example.com https://app.example.com
```

The app's part checks `GET /up`, that `/log-in` carries the page lock-down headers (the Content-Security-Policy with its nonce on the page's script, `Cross-Origin-Opener-Policy`, `Referrer-Policy`), and that `POST /hooks/cache` (401) and `POST /hooks/stripe` (400) refuse an unsigned post. A 503 from a hook means its secret is not set, and the script says which.

### The app's variables

| Name | Value | Secret | Set by |
| --- | --- | --- | --- |
| `APP_KEY` | generated | yes | Cloud, at environment creation |
| `APP_ENV`, `APP_DEBUG` | `production`, `false` | no | Cloud |
| `APP_URL` | `https://app.example.com` | no | you (Cloud sets one too; yours takes priority) |
| `LARAVEL_CLOUD` | `1` | no | Cloud. With it the framework trusts Cloud's proxies, so the throttles see the client's address. |
| `DATABASE_URL` | the direct string of `oxabl_cache_app` | yes (masked) | Cloud |
| `MAIL_MAILER`, `RESEND_API_KEY`, `MAIL_FROM_ADDRESS`, `MAIL_FROM_NAME` | from the email resource | `RESEND_API_KEY` | Cloud |
| `SESSION_DRIVER` | `database` | no | you |
| `SESSION_ENCRYPT` | `true` | no | you |
| `CACHE_STORE` | `database` | no | you (the scheduler's `on_one_runner` and `without_overlapping` need a shared store) |
| `QUEUE_CONNECTION` | `database` | no | you |
| `LOG_LEVEL` | `info` | no | you |
| `HOSTED` | `true` | no | you |
| `OPERATOR_CONSOLE` | `true` | no | you |
| `CACHE_SERVER_URL` | `https://cache.example.com` | no | you |
| `CACHE_SERVER_PUBLIC_URL` | `https://cache.example.com` | no | you |
| `OXABL_OPERATOR_TOKEN` | the app's scoped token ([step 2](#2-bootstrap-the-operator-tokens)) | yes | linked secret |
| `CACHE_EVENTS_SECRET` | the server's events secret | yes | linked secret (the same one) |
| `STRIPE_SECRET_KEY` | a live restricted key ([step 3](#3-stripe)) | yes | linked secret |
| `STRIPE_WEBHOOK_SECRET` | the endpoint's signing secret ([step 3](#3-stripe)) | yes | linked secret |
| `BILLING_PLANS` | the plans as JSON, with the live price ids (docs/hosted.md, "Billing") | no | you |
| `GOOGLE_CLIENT_ID`, `GITHUB_CLIENT_ID`, `MICROSOFT_CLIENT_ID` | from each provider ([step 4](#4-social-sign-in)) | no | you |
| `GOOGLE_CLIENT_SECRET`, `GITHUB_CLIENT_SECRET`, `MICROSOFT_CLIENT_SECRET` | from each provider | yes | linked secrets |
| `MICROSOFT_TENANT` | `common` | no | you |

The other settings keep their defaults (`app/.env.example`): `SIGN_IN_ATTEMPTS_PER_MINUTE`, `ACCOUNT_ATTEMPTS_PER_MINUTE`, `INVITATIONS_PER_HOUR`, `CACHE_EVENTS_PER_MINUTE`, `STRIPE_EVENTS_PER_MINUTE`. Leave `STRIPE_API_BASE`, `OPERATOR_TENANT` and `CACHE_EVENTS_PREVIOUS_SECRET` unset. `CACHE_EXTRA_CONNECT_SRC` stays empty.

## 6. The first operator and an end-to-end check

1. Sign up at `https://app.example.com/sign-up` with your email, and open the verification mail. This also checks Resend.
2. On the app's **Commands** tab, open a console and run `oxabl-cache-app operator:grant you@example.com --reason "first operator"`.
3. Open `/console/health`: metadata ok, store ok, this server leads the garbage collection, and the Stripe panel is OK.
4. Create an organization, run the identity provider wizard against a test realm of your identity provider, and create a cache. Then, from a repository with the `.oxabl/cache.toml` the app shows, run `oxabl-cache login`, a build that pushes to the cache, and a clean build that fetches from it (docs/start/owner.md, docs/start/developer.md). This is the check that Cloud's edge passes every protocol route and that clients reach the bucket through presigned URLs.
5. Check that the server's events reach the app: approve a join request or create one, and look for the mail. The server's log shows the sink's deliveries; `oxabl_cache_events_pending` stays near zero.

## Idle phase: scale to zero until the first customer

Until the first organization onboards, both applications and both databases sleep when nobody uses them. Nothing is lost, because with no organization there is nothing to collect, scan, bill or send. The settings:

| Where | Setting |
| --- | --- |
| Server and app, App cluster | scale to zero **on**, `hibernation_timeout` 10 minutes without a request |
| Server and app databases | scale to zero **on**, `suspend_seconds` 300 |
| App | the queue worker sleeps with the app; wake-ups are off, so only a request wakes anything |
| Plan | Starter is enough; the Growth note under [Before you start](#before-you-start) is for production |

**What pauses while asleep:** the server's garbage collection, orphan scan and event sink, and the app's scheduled tasks (`usage:read`, `teardown:sweep`, `billing:enforce`) and queued jobs. They resume when a request wakes the application.

**Cost while idle:** the plan fee, the storage of the two databases and their restore history, and the bucket's storage. Compute is billed for the time an application or a database is awake, so an idle deployment adds little to the plan's usage credit ([plans/hosted-product.md](../plans/hosted-product.md), "Cost"). Read the first invoice to confirm.

**The first request waits.** A request to a sleeping application waits a few seconds for the wake, and a suspended database adds its own wake. A health check or `smoke.sh` that times out the first time should be run again. Send a request to each application a minute before any demonstration.

**Switch to always on, before the first organization is created.** Do this in the dashboard, for both the server and the app:

1. App cluster: **scale to zero off**, autoscaling **None**, one replica.
2. Database cluster: **scale to zero off**.
3. Check that the app's **Scheduler** and its queue worker are on.
4. Leave wake-ups as they are; with scale to zero off they have no effect.
5. After 15 minutes without traffic, open `/console/health` as an operator: metadata ok, store ok, and this server leads the garbage collection. Run `deploy/cloud/smoke.sh`: both applications answer without a wait.

The always-on setup in steps 1 to 6 applies from then on.

## Domains and DNS

| Name | Record | Where it comes from |
| --- | --- | --- |
| `cache.example.com` | A (or CNAME with Cloudflare DNS), and for the uninterrupted path `TXT _cf-custom-hostname.cache` and `TXT _acme-challenge.cache` | the server environment's **Network settings** |
| `app.example.com` | the same three, for the app | the app environment's **Network settings** |
| `notifications.example.com` | Resend's SPF and DKIM records (usually MX and TXT on `send.notifications` and TXT on `resend._domainkey.notifications`) | the email resource |

Copy each record's type, name and value exactly as Cloud shows it. Choose the uninterrupted (pre-verification) path, so the certificate exists before traffic moves. A domain is ready when Cloud shows **Connected**; most connect within 15 minutes.

`APP_URL` is `https://app.example.com` and `CACHE_SERVER_PUBLIC_URL` and `OXABL_CACHED_SERVER_PUBLIC_URL` are `https://cache.example.com`. The server's `public_url` is the origin that object URLs and `cache.toml` carry, so set it to the custom domain before the first customer, never to the `laravel.cloud` one. Each tenant's identity provider registers the app's address (`https://app.example.com/orgs/<id>/sign-in/callback`), which the wizard shows.

## Later deploys

- **Order:** the server first, then the app, as for the first deploy. The app is a client of the server's protocol, and the server keeps old fields working.
- **Roll forward only.** The server refuses a schema newer than it knows, so a rollback in Cloud past a release that migrated fails to start. Fix forward. A rollback also redeploys the secret values of that older deployment.
- **Rotation.** `CACHE_EVENTS_SECRET`: set the new value in the app with the old one in `CACHE_EVENTS_PREVIOUS_SECRET`, deploy the app, then the server, then clear the previous one (docs/hosted.md, "Notices"). Operator tokens: make the new one with `oxabl-cache-admin`, change the secret, redeploy the app, revoke the old one. `CLAIM_HASH_KEY` is not rotated.
- After each deploy, run `deploy/cloud/smoke.sh`.

## Restore drill

Run it every month, and before the first paying customer. It proves that each database restores, opens and holds what it should. Never point a restored copy at the live bucket with `serve` running: the copy's garbage collector would delete packs that the live server still uses (operations.md, "Restore drill").

**The server's database.**

1. **Organization, Resources, Databases**, `oxabl-cache-server-db`, **Backups, Restore point-in-time**. Choose a time in the last hour, and name the new cluster `oxabl-cache-server-drill`.
2. In the server application, **Replicate** the `production` environment as `drill`. In the replication options, keep the new bucket (the default) and the new database, then attach the database of `oxabl-cache-server-drill` in place of the new one. The empty bucket keeps the drill away from the live packs.
3. In `drill`, set `OXABL_CACHED_SERVER_PUBLIC_URL` to the drill's `laravel.cloud` address and remove the custom domain. Give it its own `CACHE_EVENTS_SECRET` (a new random value, as a custom variable): the live app then refuses every event the drill sends, so no person gets a mail from it. Deploy.
4. Check, with your operator token and `OXABL_CACHE_ADMIN_SERVER` set to the drill's address: `oxabl-cache-admin health` (metadata ok, store ok), `oxabl-cache-admin tenant list` (the tenants you expect at that time), and `oxabl-cache-admin operator-token list` (the tokens you expect). Every pack is missing from the empty bucket, so `scrub` reports them all, which is expected: packs are a cache, and the provider's durability keeps them.
5. Delete the `drill` environment, its bucket and the `oxabl-cache-server-drill` cluster.

**The app's database.**

1. Restore `oxabl-cache-app-db` to `oxabl-cache-app-drill` the same way.
2. **Replicate** the app's `production` environment as `drill`, with the database of `oxabl-cache-app-drill`. Before it deploys: turn the **Scheduler** off and remove the queue worker, so no billing, usage or teardown job runs; set `CACHE_SERVER_URL` to the server drill's address (or remove `OXABL_OPERATOR_TOKEN`), so no page or job can change a live tenant; unlink `STRIPE_SECRET_KEY` and `STRIPE_WEBHOOK_SECRET`; detach the email resource and set `MAIL_MAILER=log`; set `APP_KEY` to the production value from the password manager, so data encrypted with it reads back; remove the custom domain and set `APP_URL` to the drill's address. Deploy.
3. Check: on the drill's **Commands** tab, `oxabl-cache-app migrate:status` shows nothing pending and `oxabl-cache-app operator:list` shows the operators you expect; log in as an operator at the drill's address and open `/console` and one organization's pages.
4. Delete the `drill` environment and the `oxabl-cache-app-drill` cluster.

Write the date, the restore time and what each check showed in the operations log.

## If a step fails

- The server stops at start with a message that names a key or a variable: fix that variable, then redeploy. Run `sh deploy/cloud/server.sh check-config` in a console to check without a deploy.
- The database connection fails with `error performing TLS handshake: invalid peer certificate`: the server connected with the `pg.laravel.cloud` name. The start command is not `sh deploy/cloud/server.sh serve`, or `server.toml`'s `url_env` is not `OXABL_DB_URL` ([The database host name](#the-database-host-name)).
- The first request after a quiet time is slow or times out: the application or its database was asleep ([idle phase](#idle-phase-scale-to-zero-until-the-first-customer)). Repeat it.
- The startup check fails: the server did not listen in time. Look at the deployment log for the database or store message; a cold database can take seconds to wake.
- The app's build passes 15 minutes: the build cache was empty. Redeploy; later builds reuse the compiled dependencies and the `wasm-bindgen-cli` build.
- The app's build fails with `can't find crate for core` and `the wasm32-unknown-unknown target may not be installed`: the build command is not `sh ../deploy/cloud/build-app.sh`, which adds the target. If the log shows `wasm-std: rustc is …, but deploy/cloud/wasm-std.sh pins rust-std …`, the toolchain channel changed: update `version` and `sha256` in `wasm-std.sh`.
- The build log warns that `pnpm-lock.yaml` is out of sync with `package.json`: the buildpack reads only the first document of the lockfile, which in pnpm 12 holds only the pnpm version. If `pnpm install --frozen-lockfile` passes locally with the pnpm version of `package.json`, ignore the warning.
- A hook answers 503 in `smoke.sh`: its secret is not linked to the app's environment, or the app was not redeployed after linking it.
- A client request is refused at the edge before it reaches the server: Cloud's edge is Cloudflare with a managed WAF, which can flag a request with no `User-Agent` or a default library one. The CLI, the desktop app and the library send `oxabl-cache/<version> (<program>; +https://github.com/oxabl-project/oxabl-cache)` on every request, to the server, the identity provider and the bucket (docs/client.md, "Transport and bounds"). A request in the server's log or the edge's firewall events that lacks it was not sent by this client. A caller of the library that sets no name sends `client`.
- If Cloud's edge blocks a protocol route, the server can move to Fly.io with Postgres, with only the app on Cloud ([deploy-fly.md](deploy-fly.md); plans/hosted-product.md, "Fallback"). No Fly instance is kept running for this: it is deployed from `deploy/fly/` when needed.
