# Plan: several client ids per (tenant, issuer)

Status: proposed. It carries out decision D1 of [hosted-product.md](hosted-product.md): **support any OIDC provider**, including those that need a separate client id for each kind of app.

Today the browser sign-in (authorization code with PKCE, in the app), `login` (the device grant, in the CLI and the desktop app) and `join` (the loopback code flow, in the CLI and the desktop app) share one public client id per (tenant, issuer), with no client secret. Auth0 and Google do not fit that shape. This plan adds an optional client id for the device flow and for the loopback flow, and an optional client secret for each of those two, and keeps every single-id tenant as it is.

## Decisions

| # | Decision | Reason, in short |
| --- | --- | --- |
| 1 | `client_id` stays the tenant's client id. It serves the browser flow and every flow that has no own id. `device` and `loopback` can each name their own client id. | Every stored sign-in and every committed `cache.toml` keeps its meaning. The browser flow never needs its own key: the app is the only browser client. |
| 2 | Each distinct client id of a tenant is one row in `oidc_audiences`, under the same unique index on (issuer, audience) and the same 14-day reservation. | The index, the reservation and the release route already hold any number of audiences per issuer. Only the sign-in record held one id. |
| 3 | The browser id is proven as today (a fresh, unused `id_token` for it). A device or loopback id is proven by a fresh `id_token` for that id, either at once or later: it waits as a **pending** id until the admin who named it signs in with it. | A browser cannot get a token for a device or loopback client. The first `login` or `join` of the admin is the earliest place where a token for that id exists. |
| 4 | A pending id holds nothing: it is not an accepted audience and it does not reserve the pair. It is completed only by a token whose subject is the subject of the admin who named it. It expires after 24 hours. | A squatter cannot block an id by naming it. A token phished from another organization's member cannot complete it. |
| 5 | A device or loopback client may have a client secret, for installed-app clients whose IdP documents the secret as not confidential (Google). The server stores it in plain text, as it stores webhook secrets, and hands it out in `login-config` for its flow only. The browser flow never has a secret. | `login` runs before the person has a session, so the secret must come from an unauthenticated route. Sealing a value that this route publishes protects nothing. |
| 6 | The CLI's `[login]` table gains `device_client_id` and `loopback_client_id`. `client_id` keeps its meaning: one id for every flow without its own key. No secret is ever read from `cache.toml`. | The committed file stays the root of trust for ids. A secret in it would be in the repository's history, and its rotation would need a commit. |
| 7 | The owner's vault keeps format version 2. Its `client_id` is the id that join tokens carry: the loopback id. | The owner checks only join tokens. When no loopback id is set, it is `client_id`, which is what every existing vault pins. |
| 8 | Google's browser leg is not confirmed (see the table below). The wizard lists Google as supported only after the live check of its browser leg passes. | The documents disagree on whether a web client may exchange a code without its secret, and do not say whether the token endpoint answers a browser's CORS request. |

## What the providers need

Facts come from the pages named in the last column, read on 2026-12-05. "Not confirmed" means that no page says it.

| Provider | Browser (app) | Device (`login`) | Loopback (`join`) | Secret | Pages |
| --- | --- | --- | --- | --- | --- |
| Keycloak | One public client for all three. | Same client. | Same client, `http://127.0.0.1/*`. | None. | Verified by `app/tests/idp-spike/`. |
| Entra ID | One app registration: a single-page-application platform. | Same registration, "allow public client flows". | Same registration, "mobile and desktop" platform; the port of a localhost redirect is ignored when it is matched. | None. | learn.microsoft.com `entra/identity-platform/v2-oauth2-device-code`, `reply-url` ("the port component … is ignored for the purposes of matching a localhost redirect URI"). |
| Okta | Single-page app. | The developer guide says "Device Authorization is only supported for use with a native application"; the admin help lists "Device Authorization" among the grant types of a single-page app too. Not confirmed which is right. | Native app. | None. | developer.okta.com `docs/guides/device-authorization-grant/main/`; help.okta.com `apps_app_integration_wizard_oidc.htm`. |
| Auth0 | Single-page application: Allowed Callback URLs, Allowed Web Origins. | Native application: "Native Apps can also use the `device_code` grant type"; public applications have `token_endpoint_auth_method` `none`. | Native application with a loopback callback (the impersonation page names `http://127.0.0.1:51089/callback` as a CLI's callback). Whether Auth0 ignores the port of a loopback callback is not confirmed. Whether one Native application can also serve the browser flow (CORS on its token endpoint) is not confirmed. | None. | auth0.com/docs `get-started/applications/application-grant-types`, `get-started/applications/application-settings`, `get-started/authentication-and-authorization-flow/device-authorization-flow` ("For use with native apps"), `secure/security-guidance/measures-against-app-impersonation`. |
| Google | Web application client. The web-server page marks `client_secret` "Optional" at the token endpoint; the OpenID Connect page lists it with no such mark. CORS on `https://oauth2.googleapis.com/token` is not documented. Not confirmed. | "TVs and Limited Input devices" client. The poll request carries `client_id` and `client_secret`; `openid`, `email` and `profile` are allowed scopes; the response carries an `id_token`. | "Desktop app" client, `http://127.0.0.1:<random port>`. "Desktop apps are public clients and cannot keep secrets confidential"; `client_secret` is "Optional" at the token endpoint. | Device: yes. Desktop: optional. | developers.google.com `identity/protocols/oauth2/limited-input-device`, `identity/gsi/web/guides/devices`, `identity/protocols/oauth2/native-app`, `identity/protocols/oauth2/web-server`, `identity/openid-connect/openid-connect`; the discovery document at `accounts.google.com/.well-known/openid-configuration` (`device_authorization_endpoint`, `client_secret_post`). |
| Zitadel | Native application (Authorization Code with PKCE), or a User Agent application. | Native application with "Device Code". | Native application; an `http` redirect needs "Development mode", which allows glob patterns. That one Native application serves all three is read from these pages, not confirmed. | None. | zitadel.com/docs `guides/manage/console/applications`, `guides/integrate/login/oidc/device-authorization`. |

Two more facts shape the design. Entra's `sub` "is a pairwise identifier and is unique to an application ID" (learn.microsoft.com `entra/identity-platform/id-token-claims-reference`), so a person has another subject at another client id. Google's `sub` is "unique among all Google Accounts and never reused". Auth0's documents show `sub` as the user id (`auth0|123456`) but do not say that it is the same across applications: not confirmed. The server knows a person by (issuer, subject), so several ids work only where they give one subject. Decision 4 checks this on the first sign-in with each id and fails closed.

## 1. The data

**The sign-in.** `SignIn` becomes `{issuer, client_id, device: Option<FlowClient>, loopback: Option<FlowClient>}`, with `FlowClient {client_id, secret: Option<ClientSecret>, state: Active | Pending {subject, until} | Held}`. `ClientSecret` is a newtype whose `Debug` prints `ClientSecret(..)`, as `ClaimKey` does. The id a flow uses is its own id, else `client_id`.

**A new table, the same in both meta stores** (`0013_sign_in_clients.sql`; `BYTEA`/`BIGINT` in Postgres, `BLOB`/`INTEGER` in SQLite, nothing SQLite-only):

```sql
CREATE TABLE sign_in_clients (
    tenant_id     BYTEA NOT NULL REFERENCES tenants (tenant_id),
    flow          TEXT NOT NULL CHECK (flow IN ('device', 'loopback')),
    client_id     TEXT NOT NULL,
    client_secret TEXT,
    state         TEXT NOT NULL CHECK (state IN ('active', 'pending', 'held')),
    subject       TEXT,
    pending_until BIGINT,
    set_at        BIGINT NOT NULL,
    PRIMARY KEY (tenant_id, flow)
);
```

The issuer is the one of `tenant_sign_in`: a tenant has one sign-in. `tenant_sign_in` does not change. `sign_in_clients` joins `MIGRATED_TABLES` (`ports/migration.rs`), so the SQLite-to-Postgres migration and its digest test carry it.

**Existing rows.** The migration adds a table and rewrites no row. A tenant without `sign_in_clients` rows uses `client_id` for every flow, which is today's behaviour. A test migrates a store at version 12 with a sign-in, and checks that `login-config` answers the same `client_id` and that the same tokens open sessions.

**Accepted audiences.** The audiences of the sign-in issuer are `oxabl-cache:<tenant>`, `client_id`, and each `active` flow id. A pending or held id is never an accepted audience. Ids are compared exactly; a flow id equal to `client_id` or to the other flow's id is the same row in `oidc_audiences`, and naming it is stored as no own id.

**Claim and release.** `claim` and `release` (`usecases/sign_in.rs`) take an (issuer, audience) pair instead of a `SignIn`. When a flow id leaves the sign-in (changed, cleared, the issuer changed, the sign-in cleared, the issuer removed, the tenant torn down), it is released into the 14-day reservation unless another flow of the tenant still uses it. A change of the sign-in issuer clears both flow ids: they belong to the old issuer.

**Reservation and the index.** Unchanged: `oidc_audiences_pair` is unique on (issuer, audience) across tenants, a released pair stays reserved for 14 days (`AUDIENCE_RESERVATION_SECS`) for the tenant that released it, and the `oxabl-cache:` prefix stays reserved for each tenant's own default. A flow id goes through the same `check_client_id`.

## 2. Proof of each pair

| Id | How it is proven | Who can do it | The attack it stops |
| --- | --- | --- | --- |
| `client_id` (browser) | A fresh `id_token` for it, at most 10 minutes old, used once, carrying the issuer's required claim (`prove_pair`, unchanged). The wizard's test sign-in or the sign-in settings page gets it in the browser; the CLI gets it by a device sign-in only when the id allows the device grant, else from `--id-token-file`. | An admin who can sign in at the issuer as that client. | A tenant that names a client id of an IdP where it cannot sign in, to accept that organization's tokens: a join token of 14 days or less, which the server stores and shows to owners, could then be replayed at the tenant that owns the id. |
| `device`, at once | `PUT /v1/tenant/sign-in/clients/device` with an `id_token` for the id. `oxabl-cache tenant sign-in client set --flow device` gets it by a device sign-in. | An admin with a session. | As above. |
| `loopback`, at once | The same with `--flow loopback`; the CLI gets the token by a loopback sign-in. | An admin with a session. | As above. |
| `device` or `loopback`, pending | Named without a token: at tenant creation (`admin.clients`), through the admins route, or by `PUT …/clients/{flow}` without `id_token`. The row stores the naming admin's subject and expires after 24 hours. `POST /v1/auth/oidc` completes it: when the token's issuer is the sign-in issuer and its audience is not accepted but is the pending id, the token is checked by `prove_pair` for that id, its subject must be the stored subject, and in one global transaction the token is consumed, the pair is claimed, and the row becomes `active`. Then the exchange goes on as for any token. A token that fails any check gets the same 401 as any refused token. | Only the admin who named it, on their first `login` (device) or `join` (loopback). | (a) An id that the admin cannot get a fresh token for. (b) A pending id completed by another person's token, for example one phished from another organization's member through a crafted `cache.toml`: the subject differs. (c) A replayed token: 10 minutes, used once. (d) On a shared issuer, an admin of another organization: the required claim. (e) An IdP with pairwise subjects across clients: the subject differs, so the id never becomes active and the admin sees why. |

More rules:

- **A pending id reserves nothing.** The first tenant to prove an id holds it. When another tenant holds the pair or has it reserved, completion stores the row as `held`, opens no session, and the admin sees `held` in `GET /v1/tenant/sign-in`; the operator's release route settles the dispute, as for a browser id today.
- **Who may name a pending id.** Only a caller that is a user at the sign-in issuer (its subject is the binding). A tenant admin token, which has no subject, must send an `id_token`.
- **Not used: the IdP's metadata.** OpenID discovery lists no client ids, and neither Auth0 nor Google offers a client's registration to a third party. Nothing in metadata ties a device client to a browser client.
- **Not used: a device sign-in run by the app's server.** The app would fetch a URL the customer chose, outside the server's egress guard, and it still could not prove a loopback id.

## 3. The client secret

- **Which.** Only an installed-app client's secret, on the `device` or `loopback` flow: Google's "TVs and Limited Input devices" client (the poll request carries it) and, when the person adds it, its "Desktop app" client (optional there). A web client's secret is confidential, and the server has no field for a browser secret.
- **Stored.** In `sign_in_clients.client_secret`, plain text. The server encrypts nothing at rest today: webhook secrets are plain text (`webhooks.secret`), and claim values are keyed hashes (`ClaimKey`, blake3), which are one-way and so of no use here. A new sealing key would protect a value that `login-config` gives to anyone who asks.
- **Who reads it.** Anyone who calls `GET /v1/auth/login-config` for the tenant, in `clients.device.client_secret` or `clients.loopback.client_secret`, because `login` and `join` run before a session exists. That is the model Google documents: an installed app ships its secret inside the program. `GET /v1/tenant/sign-in` shows only `secret_set: true`, never the value.
- **Set and rotated.** `PUT /v1/tenant/sign-in/clients/{flow}` with `client_secret` sets or replaces it, `null` removes it, and an absent member keeps it. A secret-only change needs no proof (the server cannot test a secret), but the CLI first runs a sign-in with the new secret and refuses to send a secret that the IdP refused. Each change writes an audit line with the flow, the client id and `secret_set`.
- **Never logged or shown.** No log line, audit line, error text or `Debug` output holds it. The app reads `login-config` into a struct that has no secret field, takes the secret only in the wizard's confirm form and the sign-in settings form (a password input, posted once to the server, kept in no session and rendered on no page). Leak tests follow the rule of the common brief: the test secret is at least 20 characters and is searched for whole, in the server's log lines, every app page, prop and JSON response, and the app's log.
- **What the client does with it.** The client sends a secret only as `client_secret` in the body of a token request (`client_secret_post`) to the token endpoint of the pinned issuer's discovery document, and only when `login-config` names the same issuer and the same client id as the one in use. It never sends it to the device authorization endpoint, never writes it to disk, and holds it in a `SecretString`. A wrong secret from a hostile server can only make the sign-in fail: no check takes the secret as input.
- **What the docs tell the person.** "Google documents that an installed app cannot keep this secret confidential. The cache server gives it to anyone who reads your tenant's sign-in settings, as an installed app ships it inside its program. Paste only the secret of the TVs and Limited Input client, or of the Desktop client. Never paste a Web application client's secret: that one is confidential. Set the OAuth consent screen to Internal, so that only your organization's accounts can use these clients."

## 4. What each piece learns

**`GET /v1/auth/login-config`.** Keeps every member. Adds `clients`, with all three flows resolved: `{"browser": {"client_id"}, "device": {"client_id", "state", "client_secret"?}, "loopback": {"client_id", "state", "client_secret"?}}`. `state` is `active`, `pending` or `held`. The CLI uses a pending id (its first sign-in completes it) and, for a held one, says that another tenant holds the id.

**`GET /v1/tenant/sign-in`.** Adds the same `clients`, with `pending_until` and `secret_set` and never a secret.

**`PUT /v1/tenant/sign-in`.** Unchanged body and proof: it sets the issuer and `client_id`. Flows without their own id follow the new `client_id`. A new issuer clears both flow ids (released).

**`PUT /v1/tenant/sign-in/clients/{flow}`** (new; `flow` is `device` or `loopback`; tenant admin). Body `{client_id, id_token?, client_secret?}`. With `id_token`: proven at once, 204. Without: pending, 202 with `{state, pending_until}`. 409 when another tenant holds the pair or has it reserved, 403 when the proof fails, 400 for a bad id or secret (1 to 256 printable ASCII characters). **`DELETE …/clients/{flow}`**: the flow falls back to `client_id` and its id is released; 204.

**Tenant creation (`POST /admin/v1/tenants`, `admin`) and the admins route** (the `client_id` + `id_token` form). Both accept an optional `clients: {"device": {client_id, client_secret?}, "loopback": {...}}`. The `id_token` still proves `client_id`; the flow ids are stored as pending, bound to the subject that token names. The audit line gains the flow ids; the `admin.bound` event does not change.

**`POST /admin/v1/audiences/release`.** Same body. When the pair is a flow id of the named tenant, its `sign_in_clients` row is deleted (the flow falls back to `client_id`), as a pair that is the `client_id` clears the sign-in today.

**`POST /v1/caches/{cache}/join-requests`.** The join token's audience must be the tenant's loopback id (its own id, else `client_id`); else 400, "the ID token is not for the tenant's loopback client". The owner's check stays the authority; this is earlier and clearer feedback.

**The client library.** Each flow picks its id in this order: the command's `--client-id`; the file's `device_client_id` or `loopback_client_id`; the file's `client_id`; the server's `clients.<flow>.client_id` when `login-config` names the same issuer; the server's `client_id` for that issuer; `oxabl-cache:<tenant>`. When the file pins an id that differs from the server's id for the flow, the command prints that the pin may be stale, as `server_hint.rs` intends; it never uses the server's id over the file's. `Audiences` takes the id of the flow it checks.

**The CLI.** `--client-id` on `login` and `join` keeps its meaning: the id for this command. `init` and `invite` gain `--device-client-id` and `--loopback-client-id`. `approve` and `owner vault` take the loopback id from the file (its own key, else `client_id`, else the default). New: `oxabl-cache tenant sign-in client set --flow device|loopback --client-id ID [--client-secret-file PATH] [--pending]` (proves by a device or loopback sign-in unless `--pending`) and `… client clear --flow …`. `tenant sign-in show` prints each flow. The parser of `cache.toml` accepts the two new keys and refuses `client_secret` with "the client secret comes from the server; remove it from cache.toml".

**The desktop app.** The invite gains optional `device_client_id` and `loopback_client_id` (version 1 still; written only when they differ from `client_id`; no secret, as today). The device sign-in takes the device id, the join takes the loopback id, and the secret comes from `login-config` by the client library's rule.

**The app.**

- The wizard's provider list: Keycloak, Microsoft Entra ID, Auth0, Okta, Google (shown as "not supported yet" until decision 8 clears it), and another OpenID Connect provider. Keycloak and Entra ID keep one id. Auth0 shows two registrations: a Single-Page Application (Allowed Callback URLs: the redirect address; Allowed Web Origins: the app's origin, and Allowed Origins (CORS) when the live check shows that the token request needs it) and a Native application (grant types Device Code and Authorization Code; Allowed Callback URLs: `http://127.0.0.1/callback`, the exact form fixed by the Auth0 live check), and the issuer with its trailing slash. Okta shows a Single-Page app (and "use it for the CLI too when Okta offers it the device grant") plus a Native app. Google shows a Web application client (Authorized JavaScript origin, redirect URI), a TVs and Limited Input devices client and a Desktop app client, the text of section 3, and the required claim `hd`. Another provider: one id, with "my provider needs another client for the CLI" opening the two fields.
- The pair step takes the issuer, `client_id` and the two optional flow ids, kept in the pending sign-in as `client_id` is today. The confirm step takes the optional secrets, sends them with tenant creation in `admin.clients`, and keeps them nowhere.
- The done step shows the `[login]` table (the flow keys only when they differ) and says: "Run `oxabl-cache login` within 24 hours: your first sign-in proves the CLI client. `oxabl-cache join` proves the loopback client." It shows each flow's state from `login-config`.
- The sign-in settings page shows each flow (id, state, `secret_set`) and sets or clears it (`PUT`/`DELETE …/clients/{flow}` with the member's session; pending, since the browser cannot prove these ids).
- The `cache.toml` panel and generator write the new keys only when they differ. A new owner vault pins the loopback id from `login-config`'s `clients.loopback`, the owner panels name the pinned id "loopback client id", and the repin form reads `loopback_client_id` before `client_id`.

## 5. Compatibility

| Pair | What happens |
| --- | --- |
| Older CLI, newer server, single-id tenant | Unchanged: `login-config` still has `client_id`, and the server accepts the same tokens. |
| Older CLI, newer server, tenant with flow ids | The older parser refuses the new `[login]` keys and names the unknown key. With an older file, `login` uses `client_id` and the IdP refuses it for the device grant; `--client-id <device id>` works, since that id is an accepted audience, and it even completes a pending id. The docs name the first CLI release that reads the keys. |
| Newer CLI, older server | `login-config` has no `clients`: every flow uses the file's ids, else the server's `client_id`. `tenant sign-in client set` gets 404 and says the server is too old. |
| Older app, newer server | The app ignores unknown response members (no `deny_unknown_fields` in `app/src/cache/protocol.rs`); its tenant creation sends no `clients`, which is still valid. |
| Newer app, older server | The server's `deny_unknown_fields` answers 400 to `admin.clients`. The server release goes out before the app release that sends it. |
| Owner vaults | No format change (decision 7). |
| Desktop invites | Older desktop builds refuse the new members (`deny_unknown_fields` in `invite.rs`); they are written only when an id differs. |

The `/v1` contract changes only by adding: optional response members, optional request members, and two routes. `check:fixtures` compares members by shape, so the first task records `login_config.200.json`, `sign_in.200.json` and the tenant creation answers again, and the app task adds the recordings of the new routes to `scripts/record-server-fixtures.sh`.

## 6. Tasks

Each task runs only the checks of its area (the common brief), updates the docs of what it changes, and reports a break check for each new test.

| Task | Scope | Tests (behaviour) | Break checks |
| --- | --- | --- | --- |
| **T1 server and core** | `oxabl-cache-core` (domain, `sign_in.rs`, `sign_in_proof.rs`, `tenant_bootstrap.rs`, `tenant_create.rs`, `oidc_exchange.rs`, `join.rs`, `audience_dispute.rs`, `oidc_issuer.rs`, teardown, `MIGRATED_TABLES`), both meta stores (`0013`), `oxabl-cache-http` routes, the fake IdP of `tests/e2e/src/idp` (section 7), the app's recorded fixtures. Docs: `docs/protocol.md`, `docs/security.md`, `docs/operations.md`. | `-p oxabl-cache-core -p oxabl-cache-meta-sqlite -p oxabl-cache-meta-postgres -p oxabl-cache-http`, `-p oxabl-cache-e2e --test oidc`, and in `app/` `check:fixtures`. E2E with the fake IdP: a pending device id becomes active on the naming admin's first login; another subject's token, a token older than 10 minutes, a used token and an expired pending id do not complete it; a pending id opens no session before completion; a second tenant gets 409 for an active id and `held` on completion; a cleared flow id stays reserved 14 days; a new issuer releases both flow ids; the release route frees a flow id; a join token for the device id is refused; `login-config` shows a secret only for its flow; no log line holds the secret. Store: a version-12 store migrates with the same `login-config`. Migration tool: the digest covers the new table. | Drop the subject comparison: "another subject does not complete" goes red. Put pending ids in the accepted audiences: "no session before completion" goes red. Skip the release of a flow id: the reservation test goes red. Log the request body in the audit line: the leak test goes red. |
| **T2 client, CLI and desktop** | `oxabl-cache-client` (`login`, `auth`, `tenant`, `config/repo_file.rs`, `invite.rs`, `owner`), `oxabl-cache-cli`, `desktop/`. Docs: `docs/client.md`, `docs/desktop/`. | `-p oxabl-cache-client -p oxabl-cache-cli`, `-p oxabl-cache-e2e --test oidc`, `cargo test --manifest-path desktop/Cargo.toml --locked`. The id order of section 4 for each flow; the stale-pin notice; a secret is sent only in the token request for the same client id (the fake IdP records each request); `client_secret` in `cache.toml` is refused; `approve` and `owner vault` use the loopback id; an older file still parses; an invite with flow ids round-trips, and an older one still opens; `tenant sign-in client set` and `clear` against the real server; the CLI against a server without `clients` falls back. Desktop: an invite with flow ids signs in with the device id and joins with the loopback id. | Swap the file's flow key and `client_id` in the order: the order test goes red. Send the secret to the device authorization endpoint: the fake IdP's assertion goes red. Take `client_id` in `approve`: the loopback test goes red. |
| **T3 app** | `app/src/hosted/identity_provider/`, `app/src/http/handlers/sign_in_settings.rs`, `app/src/cache/` (client, `cache_toml.rs`), the pages and parts (`IdentityProvider.tsx`, the sign-in settings, `CacheTomlPanel`, `OwnerPanels`, `RepinForm`, `cache-toml.ts`), the browser world's fake provider, the recordings of the new routes. Docs: `docs/hosted.md` (the IdP setup texts), `app/README.md`, the "IdP setup" row of `hosted-product.md`. | In order: `pnpm run wasm`, `check`, `types:check`, `build`, `check:csp`, `test:scripts`, `cargo test --locked -q`, `check:fixtures`, `test:full-stack`, `test:browser`. The wizard with two ids sends `admin.clients`; the confirm step's secret reaches the server and appears in no page, prop, response or app log; the done step's `[login]` table has the flow keys only when ids differ; the settings page sets and clears a flow; `HOSTED=false` still answers 404; the browser suite runs the two-id wizard with no CSP or Trusted Types violation. | Put the secret in a prop: the leak test goes red. Always write the flow keys: the single-id test goes red. |
| **T4 live harness and docs** | `app/tests/idp-spike/` (a Zitadel spec and an Auth0 spec), `docs/testing.md`, D1 and the IdP texts with what the runs found. | The live checks of section 7. | Each live spec, once, with one registration setting removed (as Keycloak's tests A to D do). |

Order: T1 first. T2 and T3 then run in parallel: they touch disjoint trees, and both read the `/v1` shape and the fake IdP that T1 sets. T4's Zitadel spec needs no new code (one id is today's path), so it can run in parallel with T1. T4's Auth0 spec runs after T2 and T3. A task that changes `oxabl-cache-client` or `tests/e2e/src/idp` also runs the desktop tests.

## 7. Verification

**The fake IdP** (`tests/e2e/src/idp`). Today a prefix has one `Device` and one `CodeLogin`, each with its own client id. It gets a list of clients per prefix: `Client {id, grants: {code, device}, secret: Option<String>, redirects}`. The token endpoint answers `invalid_client` (401) when a client with a secret gets none or a wrong one, and `unauthorized_client` (400) for a grant the client does not allow. It records, per request, the endpoint and whether a `client_secret` came, so a test asserts that the secret reaches only the token endpoint. Tokens carry the subject of the login, the same for every client of a prefix, and a switch gives a pairwise subject per client for the test of decision 4 (e). The browser world of `app/tests/browser/world` gets the same client list.

**Live checks.**

- **Zitadel in Docker, one id** (the generic path): `app/tests/idp-spike/zitadel.spec.ts`, as `keycloak.spec.ts` does it: the image pinned by digest, its Postgres container next to it, port 443 bound by Docker. One Native application with Authorization Code and Device Code, the app's redirect address, `http://127.0.0.1:*/callback` under Development mode, and the app's origin as an additional origin. It runs the browser sign-in, `login`, `join`, and the hosted wizard. It records whether one Native application serves all three; when it does not, the spec runs again with a User Agent application and a Native application, on the two-id path.
- **Auth0's free tier, two ids** (later; the person makes the account): `app/tests/idp-spike/auth0.spec.ts`, skipped unless its environment is set (`AUTH0_DOMAIN`, the two client ids, a test user's credentials from `agent-secret`). It first tries one Native application for all three and records the answer (settles the CORS question of the providers table), then runs a Single-Page Application plus a Native application: the wizard with both ids, `login` completing the pending device id, `join` completing the pending loopback id, the owner's approval. It records whether Auth0 ignores the port of a loopback callback and whether `sub` is the same across the two applications.
- **Google** (no account yet): the same spec shape with three clients and a secret, after the two runs above. Its browser leg decides decision 8.

## Open questions

1. Is 24 hours the right window for a pending id? A longer window keeps a squatted pending id around longer; it holds nothing either way.
2. If Google's web client refuses a browser code exchange without its secret, Google tenants cannot use the app's browser sign-in. Leave Google's browser leg out, or design an exchange on the app's server with a confidential web secret (a new design: the app would hold a per-tenant confidential secret)?
3. If Auth0 does not ignore the port of a loopback callback, `join` needs a fixed port: a `[login] loopback_port` key, or a range of ports registered at Auth0?
