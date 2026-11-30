# Plan: dashboard-first onboarding

Status: proposed. This page is the working plan; each milestone turns its parts into ADRs and
updates the pages it changes (security.md, protocol.md, architecture.md, client.md, start/).

## Goal

| Who | Holds today | Holds after |
| --- | --- | --- |
| Operator | operator token, tenant admin token | an operator token in a Kubernetes secret (break glass); daily work through sign-in |
| Cache admin (tenant admin plus owner) | owner passphrase, identity file, signing key, hex key, owner token, tenant id, cache id | an OIDC sign-in plus one generated passphrase; a printed recovery kit kept offline |
| CI | member token, identity file | one secret, `OXABL_CACHE_CREDENTIAL` (or only the identity on GitHub and GitLab, which use OIDC) |
| Reader | identity, passphrase, invite, token or sign-in, a round trip with an owner | an OIDC sign-in; nothing to keep |

Everything else (server URL, tenant and cache ids, public keys, `cache.toml`, members, tokens and
their expiry, quotas, usage) is shown in the dashboard and never needs saving. The CLI flows stay
and move to an "Advanced" page.

## Decisions taken

1. **Instant access is auto-confirm (option A).** Signing in files a join request; an online owner
   client approves it when a signed policy allows it. The server never releases keys.
2. **Removal is warm.** A removed member loses server access at once; a background rotation
   withholds every later key. The cache stays warm. Cold rotation remains for compromise.
3. **The web dashboard may hold the owner key**, with the page locked down (the trust model of a
   web password manager).
4. **The owner passphrase is generated** (six words), because its encrypted vault sits on the
   server.
5. **Readers are the default role** for people; `developer` (personal namespace) is opt-in.

## Roles

| Role | Authority over | Holds keys | Hosted | Self-hosted |
| --- | --- | --- | --- | --- |
| Operator | the installation: tenants, quotas, billing, backups | never | us | the customer's platform team |
| Admin | one tenant (server side) and its caches (owner key) | owner key, unlocked in the client | the customer | the customer; in single-tenant mode the first member of the admin group |
| CI | writing trusted entries | a `ci` key | | |
| Developer | own personal entries | device key | | |
| Reader | reading | device key | | |

"Admin" is `tenant:admin` plus `cache:admin` plus an owner key. The server keeps the scopes
separate; the dashboard presents one role and asks for the passphrase only for key operations.

## Milestones

Each milestone ships on its own, with docs and black-box tests, in the order below. M1 to M4 make
onboarding work without a dashboard; M5 and M6 add the dashboard; M7 retires the CLI
path from the guides; M8 is the hosted service. The web shell of M5 (the Astro app, its style
and checks, and the read-only pages over the existing API) runs in parallel with M1, since the
dashboard is what blocks real use of the cache.

### M1. Sign-in that provisions itself

**Server**
- Human access policies, per tenant: `issuer`, a claim name (default `groups`), a claim value
  and grants (`read`, optionally `write:personal`) on caches. Values are stored as keyed hashes,
  as workload policies are, with an admin-chosen display label. Tables `human_policies`,
  `human_policy_grants`. Admin scopes are never granted by a policy.
- `POST /v1/auth/oidc`: when no user matches the issuer and subject, a matching human policy
  creates the user (label from `preferred_username`, else `email`, else `sub`). For every user,
  grants that came from policies are recomputed on each exchange; manual grants are kept. The
  `grants` table gets a `source` column (`manual`, `policy`).
- Human sessions shorten from 12 h to 1 h; clients renew silently (below), so losing the group in
  the IdP removes access within the hour without any call to the cache.
- The issuer registration gains `login_client_id` (the public client) and `groups_claim`.
- **Single-tenant mode** for self-hosting: `[tenancy] mode = "single"`, plus
  `admin_issuer`, `admin_claim`, `admin_value` in the same section. `init` creates the one tenant; the
  first exchange by a matching identity becomes `tenant:admin`. No tenant admin token is ever
  minted. The tenant id still exists and is shown, but nobody types it.
- Routes: `GET, POST, DELETE /v1/tenant/access-policies`.

**Client and CLI**
- `.oxabl/cache.toml` gains `[login] issuer` and `client_id`. It stays public and committed (the
  root of trust; branch protection plus CODEOWNERS on `.oxabl/`).
- `oxabl-cache login` uses the authorization code flow with PKCE and a loopback redirect
  (RFC 8252), with a `nonce`. The device flow stays as the fallback for machines without a
  browser. The refresh token is kept in the OS keyring; the client renews the session before it
  ends and exchanges the new ID token. No arguments when run inside a repository.

**Tests** (`oidc`, `oidc_postgres`): the fake IdP gains a `groups` claim, the code flow and
refresh. A new user in the group gets `read` with no admin call; out of the group, the next
exchange drops it; manual grants survive recomputation; a policy cannot grant `cache:admin`.

### M2. Join requests and auto-approval

**Binding the request to the sign-in.** The server cannot be trusted to say who asked. So:
1. The client generates the device identity, computes `n = base64url(BLAKE3("oxabl-cache v1
   join" ‖ cache_id ‖ descriptor))`, and signs in with `nonce = n`.
2. It posts `{descriptor, id_token}` to `POST /v1/caches/{cache}/join-requests`. The server
   checks the token as in an exchange, checks the nonce, and stores the request: principal, label,
   descriptor, the raw ID token, `created_at`, `state` (`pending`, `approved`, `rejected`,
   `expired` after 14 days).
3. The approver fetches pending requests and, for each one, independently of the server:
   fetches the issuer's JWKS itself, verifies the ID token signature, `aud`, `iss` and `iat`
   (at most 14 days old), recomputes the nonce from the descriptor, and evaluates the **signed
   membership policy**. Only then does it add the member to the roster.

A server that forges or replays a request cannot get a key added unless it can also forge
the IdP's signature over a nonce bound to its own descriptor.

**Signed membership policy** (`OXMP`, new frame): `cache_id`, `version`, a list of
`(issuer, claim, value, role)` with role `reader` or `developer`, signed by an owner key. Stored
by the server (`GET, PUT /v1/caches/{cache}/membership-policy`, `cache:admin`, version must be
`current + 1`), verified by the approver against its pins. `ci` and `owner` are never granted by
policy.

**Approvers** (any client that holds an owner key):
- `oxabl-cache approve` (one pass) and `oxabl-cache approve --watch` (polls, or long-polls
  `GET …/join-requests?wait=30`), the approver until the dashboard exists.
- Later the dashboard (M6) and the desktop app when an owner has it open.

**Notices.** A new pending request raises a badge in the dashboard and the desktop app, and
posts to the cache's webhooks (`GET, POST, DELETE /v1/caches/{cache}/webhooks`, `cache:admin`):
a JSON body with the cache, the request id and the label, signed with HMAC-SHA256 under a
per-webhook secret shown once. The body carries no descriptor and no token.

Approval batches every pending request into one roster version. A request no policy matches stays
pending for a manual decision. Approved requests are marked by the approver
(`POST …/join-requests/{id}/state`), and the server also marks them when it sees the descriptor
in a new roster.

**Reader side.** `oxabl-cache login` in a repository: signs in, makes the device identity with a
random passphrase kept in the keyring (never shown, never asked to be saved; a lost one means
joining again), files the request and prints "waiting for approval". The build treats the cache
as off until the roster lists the device, then works. The desktop app does the same and drops
the "copy the request to an owner" step.

**Tests:** a new user is reading within one approver poll, with no input other than the sign-in;
a request with a mismatched nonce, a replayed token with another descriptor, a token from an
unregistered issuer, an expired token, and a forged policy are each refused by the approver
(the hostile proxy rewrites them); a request matching no policy stays pending.

### M3. Warm rotation (keyring version 2)

**Format.** `OXRS` version 2 changes the keyring and adds one field:
- `lookup_epoch` (`u32`): the epoch whose root key derives the lookup key.
- The keyring plaintext becomes `cache_id ‖ lookup_epoch ‖ n × (epoch, CRK_epoch)`, every epoch
  still in use, current one last, at most 64.
- The lookup key comes from `CRK_lookup_epoch`; segment, record and telemetry keys from the
  `CRK` of the record's own epoch (already in its header and associated data).

A version 1 roster reads as version 2 with `lookup_epoch = epoch` and one key, so existing caches
upgrade without going cold. Lookup ids do not change in a warm rotation; the server needs no
change to entries.

**Rotations.**
- *Warm* (removal of a reader, developer or departed admin): new `CRK_{e+1}`; `lookup_epoch`
  unchanged; every older key kept, wrapped only to remaining members. New writes seal under
  `e+1`. The removed member keeps what they could already open and nothing written after.
- *Cold* (compromise of a CI or owner key, or by choice): new `CRK`, `lookup_epoch = e+1`, the
  keyring keeps no older key, purge below `e+1`. As today.
- Old keys leave the keyring when no entry of their epoch is left: cache info reports the live
  epochs (`GET /v1/caches/{cache}` gains `epochs`), and the next roster drops the rest.

**Removal.** Removing someone (dashboard, `member remove`, or the approver finding a member whose
user was deprovisioned) disables their principal at once, and the approver publishes the warm
rotation in its next pass. `min_roster_version` in the repository need not change for a warm
rotation.

**Server.** `roster_put` accepts version 2, checks `lookup_epoch ≤ epoch` and that it never
decreases; it can read neither keyring.

**Docs.** ADR 0008. security.md: rotation table, the reduced guarantee of a warm rotation (a
removed member who also obtains the bucket can open entries of epochs they held; they could
already download those), and the lookup-key consequence (a removed member with a database leak
can test guesses of code they already know).

**Tests:** after a warm rotation the removed identity opens no record or telemetry written after
it, the remaining members' hit rate on existing entries is unchanged (no cold fetch), and a cold
rotation still changes every lookup id. A v1 cache upgrades in place.

### M4. One CI credential

- `OXABL_CACHE_CREDENTIAL`, Bech32 with HRP `oxabl-cache-ci-`: `u8 1 ‖ x25519_secret ‖
  ed25519_seed ‖ token id ‖ token secret`. The client splits it; `OXABL_CACHE_IDENTITY` and
  `OXABL_CACHE_TOKEN` keep working. The prefix is registered for secret scanning.
- `oxabl-cache onboard ci` emits it; the dashboard wizard (M6) does the same in the browser.
- On GitHub and GitLab the policy provides the session, so the credential carries a zero-length
  token and only the identity.
- Token expiry is shown in the dashboard, with a "rotate" that issues a new credential and
  revokes the old one after the next successful use.

**Tests:** a fill job with only `OXABL_CACHE_CREDENTIAL` stores and verifies; a truncated or
altered credential fails with a clear message, never as a silent cache-off.

### M5. Browser crypto and the dashboard shell

**Crypto in WebAssembly.**
- `oxabl-cache-crypto` gets a feature split: `roster` (age, Ed25519, BLAKE3, scrypt; pure Rust)
  builds for `wasm32-unknown-unknown`; `seal` keeps aws-lc-rs and is native only. Telemetry, the
  one AES use the dashboard needs, gets a RustCrypto `aes-gcm` backend behind the wasm target,
  with the same test vectors.
- A new crate `oxabl-cache-web-crypto` exposes, through `wasm-bindgen`: vault seal and open, the
  identity and descriptor, roster draft, sign and verify, join-request verification, `OXMP`
  sign and verify, the CI credential, and telemetry open. It runs in a Web Worker, so secrets
  never sit in the page's JavaScript heap longer than one call.

**The web app.** `web/` is its own pnpm project (as `desktop/` is its own Cargo workspace),
built with Astro in static output mode and written in TypeScript. Pages are static Astro
components with plain TypeScript modules for behaviour; a Svelte island is the last resort, used
only where Astro and plain TypeScript cannot express the reactivity. The style is TigerStyle
adapted to TypeScript (`web/STYLE.md`): `strict` TypeScript with every extra strictness flag,
oxlint with the strictest rule set and type-aware rules, oxfmt for formatting, no `any`, no
non-null assertions, bounded loops and retries, assertions for programmer errors, and a small,
pinned dependency tree (the page holds an owner key). It builds to static files with
content-hashed names. The server serves them from `[dashboard] dir` under `/app/`; the
container image ships them. The build gate is unchanged: the server's dependency tree still
contains no crypto crate, it only serves files.

**Page lock-down**, set by the server on `/app/`:
`Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval';
style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self' <issuers>; worker-src 'self';
frame-ancestors 'none'; base-uri 'none'; form-action 'none'; require-trusted-types-for
'script'`, plus `Cross-Origin-Opener-Policy: same-origin`, `Referrer-Policy: no-referrer`,
HSTS, and no third-party content. The bundle is reproducible; each release publishes its hashes
and `oxabl-cache dashboard verify <url>` compares a live deployment with them.

**Sign-in.** The dashboard is a public OIDC client using the code flow with PKCE, exchanges the
ID token at `/v1/auth/oidc`, and keeps the session token in `sessionStorage` (per tab, gone
when the tab closes; no cookie, so no CSRF). Owner secrets never leave the worker. Its client id
is `oxabl-cache:<tenant>`, the audience the exchange requires. `GET /v1/auth/login-config`
(no bearer; `?tenant=` unless the server is in single-tenant mode) answers
`{"tenant", "issuer", "client_id", "scopes"}`, or 404 when no issuer is set up for sign-in.

**Shell pages (read only):** caches, and for each one the "everything you need" page: server URL,
tenant and cache ids, owner public keys, a ready `.oxabl/cache.toml`, roster version, epochs,
members with role and last seen, tokens with expiry, issuers and policies, quota and usage, and
the team's numbers (telemetry opened in the browser once unlocked).

### M6. Keys in the dashboard

**Owner vault.**
- At cache creation the browser generates the owner identity and a six-word passphrase from the
  EFF long list (about 77 bits). The vault is the identity file format already in use (age,
  scrypt work factor 2^18) over a small document: the identity, the pinned owner keys and the
  roster high-water mark. Pins and high-water mark live inside the vault, so a lying server
  cannot swap the roster the dashboard trusts.
- Server: table `owner_vaults` (principal, cache, blob, version, updated_at);
  `GET, PUT /v1/caches/{cache}/vault`, only for the owning principal, `cache:admin`, with
  `version = current + 1`. The passphrase never leaves the worker.
- Changing the passphrase re-encrypts the vault. Losing it means using the recovery kit.

**Recovery kit.** Generated once, in the browser, as a printable page: the cache, the server, the
passphrase, and a second (offline) owner identity as text and QR code. The offline key is
registered as an owner key and co-signs roster version 1. It is never uploaded.

**Create a cache** (one wizard): name, then the browser makes both owner identities and the
passphrase, the server creates the cache with both owner keys, the browser publishes roster v1
and the default membership policy, uploads the vault, and shows the `cache.toml` to commit and
the kit to print. It ends with a check that the offline identity verifies the roster.

**Members page:** pending requests with the verification result, approve or reject, change role,
remove (warm rotation), the membership policy editor (group to role), and the approver loop,
which runs while the vault is unlocked in any tab.

**CI wizard:** pick GitHub, GitLab, Gitea or other; the browser makes the CI identity, adds it
to the roster, asks the server for the token (or registers the workload policy), and shows the
credential once, with a workflow snippet for that system.

**Co-admins:** invite by IdP group or user. The new admin's browser makes their owner
identity and files a join request for `owner`; an existing owner approves it manually (never by
policy), and the dashboard shows the `owner_keys` line to commit.

**Operator view** (self-hosted): health, tenants and usage, through the operator's sign-in
(`[operator] issuer`, `claim`, `value`) on the admin listener; the operator token stays as break
glass.

### M7. Docs

- `docs/start/` becomes: `admin.md` (sign in, create a cache, print the kit, commit
  `cache.toml`, add CI), `member.md` (sign in, done), `operator.md` (deploy, single-tenant mode,
  OIDC client setup with a groups claim; Keycloak as the worked example).
- The current CLI pages move to `docs/advanced/` unchanged in substance.
- `docs/roles.md` holds the roles table above.

### M8. Hosted service (separate ticket)

Self-service signup creating a tenant through the hosted IdP or the customer's own; billing;
email and webhook notices for pending requests and expiring tokens; delegated "enroller" keys
(option B) for approval with no owner online; an operator console for multiple tenants.

## Tests that must stay red when broken

Per the working rules, each is checked by breaking what it protects:
- **Zero-config reader:** a new IdP user in the readers group, with a clean home directory, runs
  `oxabl-cache login` in a repository and then `verify --sample 20` passes once an approver runs.
  The test counts the inputs it gave: only the sign-in.
- **Hostile server against the approver:** forged, replayed, re-bound and unsigned requests and
  policies are refused.
- **Warm removal:** the removed identity cannot open post-removal records; the others stay warm.
- **Vault:** the hostile proxy records every request body and asserts the passphrase and the
  identity never appear; a wrong passphrase opens nothing; a replaced vault with other pins is
  refused by the dashboard.
- **Dashboard:** driven through WebDriver (`fantoccini` against a nix-provided Chromium), the
  create-cache wizard ends with a cache a CLI reader can fetch from; the CSP headers are present
  on every `/app/` response.
- **CI credential:** the fill job with one variable.

## Decisions on the earlier open questions

1. **The sign-in is plain OIDC.** Nothing is specific to one provider; the first deployment uses
   Keycloak, which is the worked example in the docs. Keycloak carries the `nonce` through, so
   join requests bind to the sign-in as designed. A provider that drops the `nonce` leaves its
   joins pending for a manual decision.
2. **The dashboard is Astro and TypeScript**, not Leptos (see M5). The crypto stays in Rust,
   compiled to WebAssembly and called from a TypeScript Web Worker.
3. **Pending-request notices** come from both a dashboard badge (and the desktop app) and a
   webhook, before M8.

## Open questions

None at present.
