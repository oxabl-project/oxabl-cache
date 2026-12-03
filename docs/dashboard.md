# Dashboard

> **This page describes the Astro dashboard in `web/`, which milestone 2 of [plans/hosted-product.md](plans/hosted-product.md) removes.** Its replacement is the app in `app/` (Laravel for Rust, Inertia, React): see [app/README.md](../app/README.md) for its pages, sign-in, owner key, page lock-down and tests. The IdP redirect address moves from `<server>/app/callback/` to `<app>/sign-in/callback`. Milestone 2 rewrites this page for the app.

The dashboard is a static web app in `web/`. It signs a person in through the tenant's identity provider and shows what the API already knows about a cache: the ids, the owner keys, the tokens and users, and a ready `.oxabl/cache.toml`. This page says how it is built, how it is served and how it is tested. The plan is in [plans/onboarding-dashboard.md](plans/onboarding-dashboard.md) (milestone M5, the web shell).

The dashboard holds no owner key until an owner unlocks one. It changes the sign-in issuer and the access policies for a tenant admin. For a cache owner who unlocks the owner key in the tab, it also approves join requests: it publishes a roster and saves the owner vault ([Owner key](#owner-key)). Without an unlocked key it changes no cache and no roster.

## How it is built

`web/` is its own pnpm project, as `desktop/` is its own Cargo workspace. It uses Astro in static output mode and TypeScript. The pages are Astro components. The behaviour is plain TypeScript modules. There is no component framework.

| Path | What it holds |
| --- | --- |
| `web/src/pages/` | The five pages: `index` (sign-in), `callback`, `caches`, `cache` and `sign-in` (settings). |
| `web/src/layouts/`, `web/src/components/` | The page layout, the bar (wordmark, links, theme control, menu panel) and the panel frame. |
| `web/src/styles/global.css` | The design tokens, type roles and parts ([Look](#look)). |
| `web/src/assets/fonts/` | The Martian Mono chrome subset, with its README. |
| `web/public/` | `theme-init.js`, the script that sets the theme before the first paint. |
| `web/src/entry/` | One TypeScript module for each page. It reads the address, calls the API and fills the page. `chrome.ts` runs on every page: the theme control and the menu panel. |
| `web/src/views/` | Functions that build DOM from typed values. They know nothing of the network. |
| `web/src/worker/` | The owner worker, the only code that calls the WebAssembly build (`web/src/wasm/`, made by `pnpm wasm`, not committed). |
| `web/src/lib/` | The protocol: decoders, the API client, the OIDC code, the session store, the `cache.toml` renderer. |
| `web/tests/` | Browser tests and the fakes they run against. |
| `web/scripts/` | `check-csp.ts` and `check-suppressions.ts`, and `measure-fallback-faces.ts`, which measures the numbers of the fallback faces. |

The build writes `web/dist/`: HTML, one script for each page and one stylesheet, all with content-hashed names, four font files, and `theme-init.js`. The base path is `/app/`. The routes are `/app/`, `/app/callback/`, `/app/caches/` and `/app/cache/?id=<cache id>`.

The code style is [web/STYLE.md](../web/STYLE.md): TigerStyle for TypeScript, with every rule tied to the check that holds it. Everything that comes from the network goes through a hand-written decoder that returns a typed value or an error. The page holds a session token, so the dependency tree is small. There are no runtime dependencies. Every package in `web/package.json` is a build or test tool, Tailwind and the font packages included: they run at build time and leave CSS and font files, and no script, in `dist/`.

## How it is served

The server serves the files of `web/dist/` under `/app/` and nothing else. The container image builds them and ships them in `/usr/share/oxabl-cache/dashboard`. The Helm chart serves them by default (`dashboard.enabled`), and adds the origins of `oidc.issuerAllowlist` and `dashboard.extraConnectSrc` to `connect_src`. It sets these headers on every `/app/` response:

```
Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self' <issuers>; worker-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'; require-trusted-types-for 'script'
Cross-Origin-Opener-Policy: same-origin
Referrer-Policy: no-referrer
```

`<issuers>` is the origin of each OIDC issuer the tenant uses for sign-in. The dashboard calls the cache API on its own origin, so the API and the dashboard share one address.

The built site must work under that policy. So the build holds these rules, and `web/scripts/check-csp.ts` fails when `dist/` breaks one:

- No `<script>` without a `src`, no `<style>`, no `style=` attribute and no `on*=` attribute.
- No file in `dist/` of a type the server does not serve: it refuses to start on one. Fonts are `woff2` only.
- No `javascript:` address, no frame, no form and no address on another origin.
- No code that assigns an HTML string (`innerHTML`, `outerHTML`, `insertAdjacentHTML`), calls `eval` or `document.write`, or uses `localStorage` or cookies. The theme choice is kept in `sessionStorage`, with the session.

The code builds DOM nodes and sets `textContent`, so Trusted Types holds. A lint rule bans the HTML-string properties in the source.

## Look

The dashboard is the third member of the oxabl.org family, after oxabl.org and its docs site. It takes the design of oxabl.org as written in that site's `DESIGN.md`: the same token values, the same four faces and the same part construction. It does not copy the page structure of the home page.

- **Materials.** Paper for what is read, screen for what is touched. The chrome is colourless: 1px rules, square corners, no fill, no shadow, no radius. The token blocks in `web/src/styles/global.css` are copied from oxabl.org with the same names and values.
- **Type.** Five sizes: display 56, heading 24, body 17, chrome 12 and code 14 px. The dashboard uses every size but display. Two weights: 400 and 500. The wordmark `oxabl` is Michroma. Labels, table headers, readouts and badges are Martian Mono, uppercase and tracked, and it never sets prose or code. Prose is IBM Plex Sans. Ids, keys, descriptors, commands and `cache.toml` are IBM Plex Mono.
- **Colour is real output.** Green is the `--ok` of a passing check: a "verified" join request. Red is `--error`: a "rejected" request, a failure notice and a full cache. Amber is `--warn`: a cache near its quota. Nothing else is coloured. A primary action is an ink border, not a hue.
- **Usage bars.** A bar is a 1px `--rule-strong` box with square corners. The used part (live bytes against the hard quota) is a solid fill: `--ink-muted` below 80% of the hard quota, `--warn` from 80%, and `--error` at 100% or when the pending bytes push live plus pending to the quota. These are severity, which the design allows. A quota of zero draws no bar.
- **Screens.** Law 3 of the design says dark means interactive. The one screen is the owner key panel while it is unlocked, because there the person touches a live key that sits in the owner worker. Every other panel, the forms included, is printed. A copyable snippet is printed, never a dark terminal.
- **The bar.** The wordmark, the page links, and the Auto, Light and Dark control. Below 640 px the bar holds the wordmark and a menu control, and the links, "Sign out" and the theme control move to a panel that opens from the bottom. Without script the links print as plain anchors.
- **The theme.** Auto follows the system, and keeps following it while the page is open. Light and Dark stay until the tab closes: the choice is in `sessionStorage`, because the dashboard keeps nothing in `localStorage`. A render-blocking script from `web/public/theme-init.js` settles the theme in the head, so the first paint already has the right material. It is a file because the policy forbids an inline script.
- **Fonts.** The faces are self-hosted `woff2` files, which `font-src 'self'` allows. The page requests no other origin. Each page preloads the faces of its first paint (the wordmark, the chrome and the prose on every page, and the code face on the pages after sign-in), with the hashed address the stylesheet names, so the browser fetches each file once. The faces use `font-display: optional`: a face that is ready in the first 100 ms is the one the page uses, and a late face waits for the next page. No text changes its shape after it is painted. The fallback for a late face is a system face scaled to the face's advance widths and line metrics (`size-adjust`, `ascent-override`, `descent-override`), measured by `web/scripts/measure-fallback-faces.ts`. Prose can still break at a different word at a narrow width, because an average width cannot match every word.
- **A calm first load.** Nothing on a page moves after it is painted. The cache page and the sign-in settings page keep their panels out of the layout until the last one has its answer, and show them together in place of one "Loading…" line. The caches page shows its list, its admin columns and its pending badges in one step. The home page shows the reason for the visit ("Your session ended") in the same frame as the state it belongs to.

The tests hold the look: `tests/load.spec.ts` loads every page at 1280 px and 390 px with a delay on every API call, every font and every page script, and fails when the cumulative layout shift is above 0.001. `tests/fonts.spec.ts` checks the preloads and that the stand-in faces lay a page out like the real ones. `tests/usage.spec.ts` samples the pixels of the usage bars. `tests/style.spec.ts` measures every element of each page in both themes (no radius, no shadow, five sizes, two weights, no hue outside the signal elements) and checks which font the browser painted the wordmark, a chrome label, prose and code with. `tests/theme.spec.ts` drives the control. The test fixture fails a test when a font is blocked, answered with an error or cannot be decoded, and `tests/policy.spec.ts` compares the test server's policy with the one in `crates/oxabl-cache-http/src/dashboard.rs`.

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
| One cache | `GET /v1/me`, `GET /v1/caches/{cache}`, `GET /v1/tenant/caches/{cache}/owner-keys`, `GET /v1/tenant/tokens`, `GET /v1/tenant/users`, `GET /v1/tenant/grants`, `GET /v1/tenant/oidc/issuers`, `GET /v1/tenant/oidc/policies`; `GET /v1/caches/{cache}/vault` and the join requests for an owner; with the owner key unlocked also the roster and the calls under [Owner key](#owner-key). | Each panel that gets a 403 shows "This needs a tenant admin". The connection facts and the quota still show. The owner key and join request panels show "This needs a cache owner". |

The cache page also has a "Join requests" panel, which needs `cache:admin` on the cache. Without it the panel says that it needs a cache owner. The page shows the server URL, tenant id, cache id, display name, epoch, roster version, dictionary version, quota and usage, the owner public keys, the tokens that reach the cache with their expiry, the users with their access, the grants, the OIDC issuers and the workload policies. Each panel loads on its own, so one failure does not hide the others. The page shows the panels together, when the last one has its answer.

The ready `.oxabl/cache.toml` has the keys the client reads (`server`, `tenant`, `cache`, `owner_keys`, `min_roster_version`). The server URL is the origin of the dashboard. The owner keys come from the owner-keys route as hex and are written as `ed25519:` and unpadded base64. `min_roster_version` is the current roster version, or 1 when the cache has no roster yet. When the server answers `GET /v1/auth/login-config`, the file ends with the `[login]` table (a blank line, then `issuer` and `client_id`), which tells the client how to sign in. The panel has a copy button. Without `tenant:admin` the owner keys are not readable, so this panel shows the admin notice too.

## Sign-in settings

The page has two panels. Both are for a tenant admin.

**Sign-in issuer.** It shows the issuer that people sign in with and its client id (`GET /v1/tenant/sign-in`; a 404 means that none is set, and the page says that nobody can sign in). A list of the registered issuers has a button that sets one (`PUT`). Another button clears it (`DELETE`).

**Access policies.** A policy says: people whose identity provider token holds a value in a claim may sign in and get grants on caches. A person who leaves the group loses the grants at the next sign-in. The list shows each policy's name, issuer, claim, grants and creation time, and a delete button. The server never returns a policy's value, so the page cannot show it. The form below the list has a name, an issuer from the registered list, a claim (default `groups`), a value, and for each cache a `read` box and a `write:personal` box (which needs `read`). The page checks the limits the server states (name 1 to 128 characters without control characters, claim 1 to 128 printable ASCII characters, value 1 to 512 bytes, at least one cache) and does not send a request that breaks them. The server stays the authority: its 400, 409 and 501 answers show next to the form, with the server's message. After a save, the form is empty again, and the value is in no page, no storage and no request except the one that sends it.

The page has no `<form>` element: the Content-Security-Policy sets `form-action 'none'`, so every action is a button that calls `fetch`. A button is disabled while its request runs.

## Join requests

A device that asks to join a cache files a join request (protocol.md, `…/join-requests`). The "Join requests" panel of the cache page lists the pending ones with the person's label, when they asked, and the device descriptor with its middle cut out (the full text is in the tooltip). The badge in the panel title shows the count. The caches list shows the same badge for each cache where the person holds `cache:admin`. A failed count call leaves out the badge and never fails the list.

Without an unlocked owner key the dashboard cannot approve a request, because approval needs the owner key. The panel shows the command that an owner runs, `oxabl-cache approve --admit groups=<group>`, with a copy button. The owner's client reads the issuer's keys, verifies each ID token, recomputes the request's nonce, and trusts nothing this server says (client.md, "Approving join requests"). With the key unlocked the panel changes: see [Owner key](#owner-key).

The server also sends each person's raw ID token with the request. The page never reads it, keeps it or shows it. With the owner key unlocked, the page hands the server's list, as one opaque text, to the owner worker, which verifies each token. No decoder in the page reads a token field.

## Owner key

An owner can keep their identity in an owner vault, an age file sealed under a passphrase that the CLI prints once (`oxabl-cache owner vault`; security.md, "The owner key in the browser"). The server stores the sealed bytes and cannot open them. The "Owner key" panel of the cache page needs `cache:admin`; without it the panel says that it needs a cache owner.

| State | What the panel shows | Call |
| --- | --- | --- |
| No vault | The command `oxabl-cache owner vault` with a copy button, and a line to keep the passphrase in a password manager. No passphrase field. | `GET /v1/caches/{cache}/vault` answers 404. |
| Locked | A passphrase field (`autocomplete="current-password"`) and "Unlock". A wrong passphrase says that the vault did not open and keeps nothing. The field is cleared as soon as the passphrase is sent. | `GET` answers 200. |
| Unlocked | The owner's signing key, the line that the vault belongs to this cache, the trust note, and "Lock". A vault of another cache is refused and locked at once. | None. |

**The worker.** Every call to the WebAssembly build runs in one dedicated module worker (`src/worker/owner-worker.ts`). The page sends the vault bytes and the passphrase once, in `open`. The worker holds at most one opened vault and answers with public facts only: the vault's cache, signing key and issuer, a roster's version and members, the outcome of each request, a roster to publish, and the vault sealed again. The page holds no key, no passphrase and no secret the build returns. "Lock" frees the vault in the worker and ends the worker. A call that takes longer than 60 seconds ends the worker, and the vault is locked. Messages are typed and checked by decoders on both sides, carry a request id, and are at most 1 MiB.

The page's policy requires Trusted Types for scripts, so a worker cannot start from a string. The page makes a Trusted Types policy whose only job is to accept the address of the built worker, and passes the worker address through it. The WebAssembly module loads under the existing policy (`script-src 'self' 'wasm-unsafe-eval'`, `worker-src 'self'`).

**Approving.** With the key unlocked the "Join requests" panel changes:

1. It reads the discovery document of the issuer **the vault pins**, never the issuer in the server's login configuration. The document's `issuer` must equal the pinned one and its `jwks_uri` must be an https address. It then reads the key set. Both documents are at most 256 KiB, and a redirect is an error. The Content-Security-Policy must allow both origins in `connect_src` (operations.md, `[dashboard]`): an issuer whose key set lives on another origin needs that origin in the list too.
2. It reads the roster and the pending requests, and the owner worker verifies the roster against the vault's pinned owner keys and high-water mark. A roster that does not verify is refused, with a message, and nothing is sent.
3. It runs a dry run in the worker. Each request shows "verified", or "rejected: <reason>" when its sign-in, its audience, its age or the device it binds to does not check out. A verified request has a role choice: reader (the default), developer, or leave waiting. "Add to the roster" is disabled when no request is verified.
4. "Add to the roster" reads everything again and runs one pass: the worker signs the next roster; the page sends `PUT …/roster` with `If-Match: "v<current>"`, then `POST …/join-requests/{id}/state` with `approved` for each admitted request and `rejected` for each rejected one, then the worker raises the vault's high-water mark and the page sends `PUT …/vault` with the next vault version.
5. A stale `If-Match` means that another owner published first. The protocol answers 412 (protocol.md); the page treats 409 the same. The page reads everything again and runs the pass once more. A second stale answer stops with a message, and nothing is added.

The "run `oxabl-cache approve`" block is gone while the key is unlocked. The pending badge keeps counting.

**What never leaves.** The passphrase and the identity are in no request, no URL and no header: the page does not hold them after `open`, and the worker has no network. The page sends the vault only sealed, and only to `PUT …/vault`. The only requests to the issuer are the two documents above, with no credentials and no referrer.

**The trust note.** The key stays in the tab until the owner locks it or closes the tab. The page's code comes from the server, so whoever controls the server could serve a page that steals the key the next time an owner unlocks it there. An owner who does not accept that risk keeps the key out of the browser and approves with `oxabl-cache approve`. security.md, "The owner key in the browser", says the same.

## How it is tested

The tests are black box. Playwright drives the built `dist/` in the Chromium of the nix shell (`OXABL_WEB_CHROMIUM`), not a downloaded browser. The environment is faked by small Node servers in `web/tests/support/`:

- A fake identity provider with discovery, an authorize redirect and a token endpoint. It refuses a request with a wrong PKCE verifier, redirect address or client id, so a test only passes when the page sends what a real provider needs. A test can make it send a wrong `state` or a wrong `nonce`.
- A fake cache server with the routes above, the real status codes and the error envelope. It checks a new access policy as the server does (names, claim, value, grants, registered issuer, 200 for an identical policy, 409 for another with the same name, 501 without the key) and keeps each value out of every answer. A test can switch off `tenant:admin` or `cache:admin`, make a route fail, or revoke every session.

- A fake issuer for join requests. It signs real ES256 ID tokens with `node:crypto`, serves its discovery document and key set with CORS, and records every request. The page reaches it at `https://join-idp.example.test`, an address that Playwright routes to this fake, because a vault accepts only an https issuer. A test can make the discovery document name another issuer or give a key address that is not https.

The fake cache server also has the roster routes (`If-Match`, a stale answer on demand in 412 or 409), the join request state route and the vault routes, with the rules of protocol.md. It does not check a roster's signature: the tests open the vault in Node and verify what the page sent. A test owner (a vault, its passphrase and roster version 1) and the devices of join requests come from the WebAssembly build itself, loaded in Node with `initSync`.

A further server serves `dist/` under `/app/` with the production headers, and puts the fake API under `/v1/`. Every test starts its own set of servers. The test fixture fails a test on any CSP violation, Trusted Types error or page error that the browser reports, and on a font that is blocked, answered with an error status, or that the browser cannot decode.

The tests cover: sign-in end to end; a wrong `state` and a wrong `nonce` refused; a callback address that works once; a 401 and an expired session returning to sign-in; sign-out; sign-in not set up (404); sign-in with and without a tenant in the address (multi-tenant and single-tenant servers); the cache page with its ids and a `cache.toml` that matches the API, with and without `[login]`, copied to the clipboard; the admin-needed panels; a panel that fails for another reason; and a bad cache id. For the sign-in settings and the join requests: the link for admins only; clearing and setting the sign-in issuer; creating a policy (the exact request, the empty form after, no value in any answer or page); deleting a policy by name alone; the 409, 400 and 501 messages; the form's own limits with no request sent; the needs-admin states; the join request list, the command with its copy button and no approve button; no ID token anywhere in the page; and the badge in the title and in the list, with no badge for a failed or an empty count. For the owner key: the 404 state with its command; a wrong passphrase that unlocks nothing; unlocking, with the passphrase cleared; a vault of another cache refused; approving as reader and as developer, where the roster the page sent verifies under the vault's key and lists the member with the chosen role, and the roster, the marks and the vault go in that order with the vault's mark raised; a token signed by another key, or bound to another device, rejected and never added; a roster swapped for a stranger's refused, at load and at the click, with no PUT; a login configuration naming another issuer changing nothing; a discovery document naming another issuer, and a key address that is not https, not followed; no passphrase and no identity in any request; a stale roster running the pass again once (409 and 412), and a second one stopping; and locking. For the look: the theme control (Auto follows the system, also while the page is open; Light and Dark stay across a reload and are in place before the page script runs; Auto hands the choice back); the menu panel below 640 px; the laws of the design measured on four pages in both themes; the four faces painted on the wordmark, a chrome label, prose and code; and the test server's policy equal to the server's.

To run all the checks:

```sh
cd web
nix develop -c pnpm install --frozen-lockfile
nix develop -c pnpm check
```

`pnpm check` runs, in order: `pnpm wasm` (builds the owner cryptography to `web/src/wasm/`), `fmt:check`, `lint`, `typecheck`, `build`, `check:csp` and `test`. CI runs the same steps in the `web` job.
