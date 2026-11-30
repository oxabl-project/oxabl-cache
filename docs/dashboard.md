# Dashboard

The dashboard is a static web app in `web/`. It signs a person in through the tenant's identity provider and shows what the API already knows about a cache: the ids, the owner keys, the tokens and users, and a ready `.oxabl/cache.toml`. This page says how it is built, how it is served and how it is tested. The plan is in [plans/onboarding-dashboard.md](plans/onboarding-dashboard.md) (milestone M5, the web shell).

The dashboard holds no owner key. It changes two things on the server, both for a tenant admin: the sign-in issuer and the access policies. It changes no cache and no roster, and it approves no join request.

## How it is built

`web/` is its own pnpm project, as `desktop/` is its own Cargo workspace. It uses Astro in static output mode and TypeScript. The pages are Astro components. The behaviour is plain TypeScript modules. There is no component framework.

| Path | What it holds |
| --- | --- |
| `web/src/pages/` | The four pages: `index` (sign-in), `callback`, `caches` and `cache`. |
| `web/src/entry/` | One TypeScript module for each page. It reads the address, calls the API and fills the page. |
| `web/src/views/` | Functions that build DOM from typed values. They know nothing of the network. |
| `web/src/lib/` | The protocol: decoders, the API client, the OIDC code, the session store, the `cache.toml` renderer. |
| `web/tests/` | Browser tests and the fakes they run against. |
| `web/scripts/` | `check-csp.ts` and `check-suppressions.ts`. |

The build writes `web/dist/`: HTML, one script for each page and one stylesheet, all with content-hashed names. The base path is `/app/`. The routes are `/app/`, `/app/callback/`, `/app/caches/` and `/app/cache/?id=<cache id>`.

The code style is [web/STYLE.md](../web/STYLE.md): TigerStyle for TypeScript, with every rule tied to the check that holds it. Everything that comes from the network goes through a hand-written decoder that returns a typed value or an error. The page holds a session token, so the dependency tree is small. There are no runtime dependencies. Every package in `web/package.json` is a build or test tool.

## How it is served

The server serves the files of `web/dist/` under `/app/` and nothing else. It sets these headers on every `/app/` response:

```
Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; connect-src 'self' <issuers>; worker-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'; require-trusted-types-for 'script'
Cross-Origin-Opener-Policy: same-origin
Referrer-Policy: no-referrer
```

`<issuers>` is the origin of each OIDC issuer the tenant uses for sign-in. The dashboard calls the cache API on its own origin, so the API and the dashboard share one address.

The built site must work under that policy. So the build holds these rules, and `web/scripts/check-csp.ts` fails when `dist/` breaks one:

- No `<script>` without a `src`, no `<style>`, no `style=` attribute and no `on*=` attribute.
- No `javascript:` address, no frame, no form and no address on another origin.
- No code that assigns an HTML string (`innerHTML`, `outerHTML`, `insertAdjacentHTML`), calls `eval` or `document.write`, or uses `localStorage` or cookies.

The code builds DOM nodes and sets `textContent`, so Trusted Types holds. A lint rule bans the HTML-string properties in the source.

## Sign-in

The dashboard is a public OIDC client. It uses the authorization code flow with PKCE (S256), `state` and `nonce`, all in the browser. Nothing in it is specific to one provider.

1. The home page asks `GET /v1/auth/login-config`. It adds `?tenant=t_…` when the address of the dashboard has `?tenant=`, and sends no tenant otherwise. A single-tenant server needs none; a multi-tenant server answers 400, and the page tells the person to use the link that carries the tenant. The answer is `{"tenant", "issuer", "client_id", "scopes"}`. A 404 means that sign-in is not set up, and the page says so.
2. The person presses "Sign in". The page reads `<issuer>/.well-known/openid-configuration` and checks that its `issuer` equals the configured one. It makes a PKCE verifier, a `state` and a `nonce`, keeps them in `sessionStorage`, and goes to the `authorization_endpoint` with the S256 challenge.
3. The provider sends the browser back to `/app/callback/?code=…&state=…`. The page takes the pending sign-in out of `sessionStorage` (so the address works once), checks `state`, and posts the code and the verifier to the `token_endpoint`.
4. The page decodes the payload of the ID token and checks that its `nonce` claim equals the one it sent. It does not check the signature: the server does that.
5. The page posts `{"tenant", "id_token"}` to `POST /v1/auth/oidc`, and leaves `tenant` out when the address had none and gets `{"token", "expires_at", "grants"}`. It keeps the session in `sessionStorage`, which belongs to one tab and goes when the tab closes. There is no cookie, so there is no CSRF.

A 401 from any call, or an `expires_at` in the past, drops the session and returns to the sign-in page. The tenant of an explicit sign-in is kept in `sessionStorage`, so that page keeps its `?tenant=`. Sign-out calls `DELETE /v1/auth/session`, and drops the session whatever the answer was.

What the identity provider needs:

- A public client whose id is the `client_id` of the login configuration (`oxabl-cache:<tenant>`, the audience the exchange requires), with the standard flow and PKCE on.
- The redirect address `<server>/app/callback/`.
- The dashboard's origin allowed for cross-origin calls (CORS, "web origins" in Keycloak) on the token endpoint, because the browser posts the code to it.
- The `nonce` in the ID token. A provider that drops it makes every sign-in fail the nonce check.

The discovery document's `authorization_endpoint` and `token_endpoint` must be `https` addresses. A loopback `http` address is also accepted, for a provider on the same computer. The Content Security Policy allows calls only to the origins of `<issuers>`, so a token endpoint on another origin needs that origin in the list.

## Pages

| Page | Calls | Without `tenant:admin` |
| --- | --- | --- |
| Caches | `GET /v1/me`; `GET /v1/tenant/caches` for an admin (retention and creation time); `GET /v1/caches/{cache}/join-requests` for each cache where the person holds `cache:admin` (at most 32 caches), for the pending badge. | The list from `/v1/me` only. A tenant admin also gets a "Sign-in settings" link. |
| Sign-in settings (`/app/sign-in/`) | `GET /v1/tenant/sign-in`, `PUT` and `DELETE` the same; `GET /v1/tenant/oidc/issuers`; `GET`, `POST` and `DELETE /v1/tenant/access-policies`; `GET /v1/me` for the cache names. | Both panels show "This needs a tenant admin", and no form. |
| One cache | `GET /v1/me`, `GET /v1/caches/{cache}`, `GET /v1/tenant/caches/{cache}/owner-keys`, `GET /v1/tenant/tokens`, `GET /v1/tenant/users`, `GET /v1/tenant/grants`, `GET /v1/tenant/oidc/issuers`, `GET /v1/tenant/oidc/policies`. | Each panel that gets a 403 shows "This needs a tenant admin". The connection facts and the quota still show. |

The cache page also has a "Join requests" panel, which needs `cache:admin` on the cache. Without it the panel says that it needs a cache owner. The page shows the server URL, tenant id, cache id, display name, epoch, roster version, dictionary version, quota and usage, the owner public keys, the tokens that reach the cache with their expiry, the users with their access, the grants, the OIDC issuers and the workload policies. Each panel loads on its own, so one failure does not hide the others.

The ready `.oxabl/cache.toml` has the keys the client reads (`server`, `tenant`, `cache`, `owner_keys`, `min_roster_version`). The server URL is the origin of the dashboard. The owner keys come from the owner-keys route as hex and are written as `ed25519:` and unpadded base64. `min_roster_version` is the current roster version, or 1 when the cache has no roster yet. When the server answers `GET /v1/auth/login-config`, the file ends with the `[login]` table (a blank line, then `issuer` and `client_id`), which tells the client how to sign in. The panel has a copy button. Without `tenant:admin` the owner keys are not readable, so this panel shows the admin notice too.

## Sign-in settings

The page has two panels. Both are for a tenant admin.

**Sign-in issuer.** It shows the issuer that people sign in with and its client id (`GET /v1/tenant/sign-in`; a 404 means that none is set, and the page says that nobody can sign in). A list of the registered issuers has a button that sets one (`PUT`). Another button clears it (`DELETE`).

**Access policies.** A policy says: people whose identity provider token holds a value in a claim may sign in and get grants on caches. A person who leaves the group loses the grants at the next sign-in. The list shows each policy's name, issuer, claim, grants and creation time, and a delete button. The server never returns a policy's value, so the page cannot show it. The form below the list has a name, an issuer from the registered list, a claim (default `groups`), a value, and for each cache a `read` box and a `write:personal` box (which needs `read`). The page checks the limits the server states (name 1 to 128 characters without control characters, claim 1 to 128 printable ASCII characters, value 1 to 512 bytes, at least one cache) and does not send a request that breaks them. The server stays the authority: its 400, 409 and 501 answers show next to the form, with the server's message. After a save, the form is empty again, and the value is in no page, no storage and no request except the one that sends it.

The page has no `<form>` element: the Content-Security-Policy sets `form-action 'none'`, so every action is a button that calls `fetch`. A button is disabled while its request runs.

## Join requests

A device that asks to join a cache files a join request (protocol.md, `…/join-requests`). The "Join requests" panel of the cache page lists the pending ones with the person's label, when they asked, and the device descriptor with its middle cut out (the full text is in the tooltip). The badge in the panel title shows the count. The caches list shows the same badge for each cache where the person holds `cache:admin`. A failed count call leaves out the badge and never fails the list.

The dashboard cannot approve a request. Approval needs the owner key, and the dashboard holds none. The panel shows the command that an owner runs, `oxabl-cache approve --admit groups=<group>`, with a copy button. The owner's client reads the issuer's keys, verifies each ID token, recomputes the request's nonce, and trusts nothing this server says (client.md, "Approving join requests"). The server also sends each person's raw ID token with the request. The dashboard does not read it, keep it or show it.

## How it is tested

The tests are black box. Playwright drives the built `dist/` in the Chromium of the nix shell (`OXABL_WEB_CHROMIUM`), not a downloaded browser. The environment is faked by two small Node HTTP servers in `web/tests/support/`:

- A fake identity provider with discovery, an authorize redirect and a token endpoint. It refuses a request with a wrong PKCE verifier, redirect address or client id, so a test only passes when the page sends what a real provider needs. A test can make it send a wrong `state` or a wrong `nonce`.
- A fake cache server with the routes above, the real status codes and the error envelope. It checks a new access policy as the server does (names, claim, value, grants, registered issuer, 200 for an identical policy, 409 for another with the same name, 501 without the key) and keeps each value out of every answer. A test can switch off `tenant:admin` or `cache:admin`, make a route fail, or revoke every session.

A third server serves `dist/` under `/app/` with the production headers, and puts the fake API under `/v1/`. Every test starts its own set of servers. The test fixture fails a test on any CSP violation, Trusted Types error or page error that the browser reports.

The tests cover: sign-in end to end; a wrong `state` and a wrong `nonce` refused; a callback address that works once; a 401 and an expired session returning to sign-in; sign-out; sign-in not set up (404); sign-in with and without a tenant in the address (multi-tenant and single-tenant servers); the cache page with its ids and a `cache.toml` that matches the API, with and without `[login]`, copied to the clipboard; the admin-needed panels; a panel that fails for another reason; and a bad cache id. For the sign-in settings and the join requests: the link for admins only; clearing and setting the sign-in issuer; creating a policy (the exact request, the empty form after, no value in any answer or page); deleting a policy by name alone; the 409, 400 and 501 messages; the form's own limits with no request sent; the needs-admin states; the join request list, the command with its copy button and no approve button; no ID token anywhere in the page; and the badge in the title and in the list, with no badge for a failed or an empty count.

To run all the checks:

```sh
cd web
nix develop -c pnpm install --frozen-lockfile
nix develop -c pnpm check
```

`pnpm check` runs, in order: `fmt:check`, `lint`, `typecheck`, `build`, `check:csp` and `test`. CI runs the same steps in the `web` job.
