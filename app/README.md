# oxabl-cache app

The web application for the hosted oxabl-cache service, on [Laravel for Rust](https://laravel.com/rust/docs) with an Inertia, React and [ui-sdk](https://ui-sdk.dev) frontend. It is a client of the cache server: it calls the server's `/v1` API with the signed-in member's session token, links no crate of the server, and serves no `/v1` route.

- `/sign-in`: a member signs in through the tenant's identity provider. The browser reads the provider's discovery document and keeps the PKCE verifier (`resources/js/sign-in/`); the app keeps `state` and `nonce` in a single-use pending sign-in in its session, checks them on `POST /sign-in/callback`, and exchanges the ID token at `POST /v1/auth/oidc` (`src/http/handlers/sign_in*.rs`). The server's session token stays in the app's session (`MemberSession`, `src/http/member.rs`) and never reaches a page. A 401 from the server drops it and sends the member back to `/sign-in?reason=expired`. `DELETE /session` signs out and clears Inertia's encrypted history. `SIGN_IN_ATTEMPTS_PER_MINUTE` (default 10) limits sign-in posts from one address.
- `/settings/sign-in`: a tenant admin's sign-in settings (`src/http/handlers/sign_in_settings.rs`, `sign_in_proof*.rs`, `access_policies.rs`); anyone else gets a 403 page. It shows the pair people sign in with (issuer and client id), the registered issuers and the access policies, and adds and deletes policies. Setting a pair needs a proof: the admin names the issuer and the client id, signs in with that pair once (the same browser flow as sign-in, with `prompt=login` and its own single-use pending check in the session; the provider sends the browser to the same `/sign-in/callback`), sees the identity of the token and confirms. Only then does the app send `PUT /v1/tenant/sign-in` with the ID token as proof. The proof stays in the app's session until then, never reaches a page and never becomes a session. The page is always a full page load, since its `connect-src` names every registered issuer.
- `/caches`: the caches the member can see (`GET /v1/me`), the tenant's own view for a tenant admin (`GET /v1/tenant/caches`) and the pending join requests of the caches the member owns (at most 32 calls), fetched together and rendered once. A panel whose call failed shows the server's message. Each name links to its cache page.
- `/caches/{cache}`: one cache (`src/http/handlers/cache.rs`). The page calls `GET /v1/me`, `GET /v1/caches/{cache}` and `GET /v1/auth/login-config` first, then, from the member's scopes in `/v1/me`, the calls they allow, all at once: the tenant's owner keys, tokens, users, grants, issuers and workload policies for a tenant admin, and the vault and the join request count for a cache owner. A call the scopes do not allow is not made, and its panel says what it needs. The `.oxabl/cache.toml` panel is written by the server (`src/cache/cache_toml.rs`) with `CACHE_SERVER_PUBLIC_URL`, the tenant's sign-in issuer and its client id. The page carries the join request count and safe fields only: no ID token and no sealed vault. A cache the server does not show, and an address that is not a cache id, answer 404. The page may reach the tenant's sign-in issuer and the origins of its token endpoint and key set, so a visit from another page is a full page load.
- The owner key (`resources/js/owner/`, `resources/js/parts/OwnerPanels.tsx`, `src/http/handlers/owner/`): one dedicated module worker holds the WebAssembly build of `oxabl-cache-web-crypto` and at most one unlocked vault. The page sends the passphrase once and gets back public facts only (60-second call limit, 1 MiB messages, typed decoders on both sides, `messages.ts`). The worker calls the JSON owner routes `/caches/{cache}/owner/*` itself, behind `MemberSession` and CSRF: `join-requests` (the server's list with its ID tokens, read only after an unlock), `roster` (`If-Match`), `join-requests/{id}/state`, `vault` and `owner-keys`. The page reads the discovery document and key set of the issuer the vault pins, from that issuer, and gives the keys to the worker; an origin outside the page's `connect-src` fails closed with a message. The worker checks each join request against the vault's pinned issuer and client id, signs and publishes the next roster (a stale `If-Match` is read again once), marks the requests and stores the vault with its raised mark. A tenant admin makes a cache's first owner in the browser: the worker makes the owner key, stores the vault (format 2, pinning the tenant's current issuer and client id from `login-config`), registers the key (`owner-keys`, only while the cache has no roster) and publishes roster 1, and the page shows the passphrase once. When the vault's pinned pair differs from `login-config`, approval fails closed; the page shows only the vault's pair and re-pins (`OwnerVault.repin`) from a client id the owner types or a `cache.toml` the owner drops or pastes, whose `tenant` and `cache` must be the vault's, with a warning when the new pair still differs from `login-config`. While an unlocked vault's pair differs from `login-config`, the `.oxabl/cache.toml` panel withholds the server's client id (the line becomes a comment, and the copy button is disabled) and says the owner confirms the new client id in the identity provider's console and re-pins first. Locking the vault, or a re-pin, restores the panel.

It is its own Cargo workspace and its own pnpm project, as `desktop/` and `web/` are, so the framework's dependency tree stays out of the server's lockfile and its dependency gate.

Local work uses SQLite. Production and CI use Postgres. The tests need no `.env`: without `DB_CONNECTION` and `DATABASE_URL` they run on SQLite in memory.

```sh
cd app
cp .env.example .env
cargo run -- key:generate
cargo run -- migrate
pnpm install
laravel dev            # the server, a queue worker and Vite; or pnpm run dev
```

Every page response carries a strict Content-Security-Policy with a per-request nonce, `Cross-Origin-Opener-Policy` and `Referrer-Policy` (`src/http/middleware/page_lockdown.rs`). `CACHE_EXTRA_CONNECT_SRC` adds origins to `connect-src`. The sign-in pages and the cache page add the issuer and the origins of its token endpoint and key set that `login-config` names (they may be `null`); the settings page adds every registered issuer. An origin that is not https (or http on this computer) is left out. In `local` and `development`, the address in `public/hot` adds the Vite origin to `script-src`, `font-src` and `connect-src`, its `ws://` or `wss://` form to `connect-src` for hot reload, and changes `style-src` to `'self' 'unsafe-inline'` for Vite's injected style elements. Production never reads that file, and its policy does not change. The root view keeps its `csp-nonce` meta tag without a value on purpose: ui-sdk then uses constructed style sheets, not nonce-bearing `<style>` elements. The owner worker (`resources/js/owner/`) loads the WebAssembly build of `oxabl-cache-web-crypto`; `pnpm run wasm` builds it into `resources/js/wasm/` and needs the nix dev shell (`nix develop`). `pnpm run test:browser` builds the app, the cache server and `tests/browser/world` (the fake identity provider of `tests/e2e`; `scripts/build-browser-world.sh`). Both are members of the root workspace, so they share the root `Cargo.lock` and `target`, and runs the Playwright tests in `tests/browser/` with the nix Chromium (`OXABL_APP_CHROMIUM`) inside a network namespace of their own (`scripts/in-netns.sh`, which needs unprivileged user namespaces, as the e2e OIDC tests do). Each worker signs in against a real server and its own provider, whose token endpoint is on a second origin (port 8443), as some real providers have. The world also files join requests as `oxabl-cache join` does, seals a format 1 vault, and changes a stored request or the roster behind the owner's back, as a lying server would (`tests/browser/support/world.ts`). The tests fail on any CSP or Trusted Types violation. Run `pnpm run wasm` and `pnpm run build` first.

The app is a client of the cache server. `src/cache/` holds the typed client of its `/v1` API, which takes the member's session token on each call, and the `.oxabl/cache.toml` renderer. `AppMode` (`src/config/mode.rs`) reads the environment at start: `CACHE_SERVER_URL` is the address the app calls, `CACHE_SERVER_PUBLIC_URL` (default: the same) the one written into `cache.toml`, `HOSTED` and `OPERATOR_CONSOLE` default to `false`, and `OXABL_OPERATOR_TOKEN` is optional and never printed. The client's tests replay answers recorded from a real server in `tests/fixtures/server/`; `scripts/record-server-fixtures.sh` records them again (inside `nix develop`, with user namespaces, as the e2e OIDC tests need). Two checks keep the app and the server in agreement; both start a real `oxabl-cache-server` built from the workspace and the fake identity provider of `tests/e2e`, in a network namespace:

- `pnpm run check:fixtures` (`scripts/check-server-fixtures.sh`) records into a scratch directory and compares with the committed files by shape (`scripts/compare-fixtures.ts`): each call's method, route, status and headers, and every member of a JSON body with its type, at every depth. Ids, times, tokens and other values are ignored, except the `code` and `reason` of an error. A server change that adds, drops or retypes a member, or changes a status, fails and names the path (`me.200.json: $.tenant_admin: dropped (was boolean)`). When the change is on purpose, run `scripts/record-server-fixtures.sh`, adapt the client and commit the new files. `pnpm run test:scripts` tests the comparison itself.
- `pnpm run test:full-stack` (`scripts/full-stack.sh`) runs `tests/full_stack.rs`: the app's `CacheClient` makes every call of milestone 1 over HTTP against a fresh server with real ID tokens (sign-in, the member's caches, a cache and the tenant's lists, access policies, owner keys, the vault, a join request decided, the roster under `If-Match`, the sign-in pair, sign-out). The test is ignored in a plain `cargo test`, because the e2e harness (`tests/e2e/tests/app_fixtures.rs`) starts the world and runs the app's test binary. The browser suite covers the pages against the same server; this one covers the client without a browser.

Checks, as CI runs them (the `app` job in `.github/workflows/ci.yml`):

```sh
pnpm install --frozen-lockfile
pnpm run wasm
pnpm run check
pnpm run types:check
pnpm run build
pnpm run check:csp
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
pnpm run test:scripts
pnpm run check:fixtures
pnpm run test:full-stack
pnpm run test:browser
```

## Image

`deploy/app/Containerfile` builds the app into a `distroless/static` image: the WebAssembly bindings, the Vite build, and one static musl binary with `resources/views/` and `public/`. It runs as `65532:65532`, listens on `PORT` (default 3000) on every interface, IPv4 and IPv6, and answers `GET /up`. The app reads `PORT` itself when `SERVER_PORT` is unset, and then listens on `::` unless `SERVER_HOST` is set; a `PORT` that is not a port stops it with status 2. The context is the repository root, because the WebAssembly stage builds `crates/oxabl-cache-web-crypto`:

```sh
docker build -f deploy/app/Containerfile -t oxabl-cache-app .
deploy/app/smoke.sh oxabl-cache-app
```

The image has no shell and no curl, so it has no `HEALTHCHECK`: point the platform's probe at `/up`. Configuration comes from the environment (`APP_KEY`, `APP_URL`, `DATABASE_URL`).

`.github/workflows/image.yml` builds it on `app/**` and `deploy/app/**` changes and publishes it on a tag `oxabl-cache-app-v<version>`. The tag comes from release-please ([RELEASING.md](../RELEASING.md)). The pins in `package.json` and `Cargo.toml` (`laravel-rust = "=0.1.2"`) are exact on purpose: a framework upgrade is a commit of its own.

[AGENTS.md](AGENTS.md) holds the conventions and the skills for agents.
