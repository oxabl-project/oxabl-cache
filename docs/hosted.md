# The hosted service

The app in [`app/`](../app/README.md) is also the hosted service. With `HOSTED=true` it adds what a service sells: accounts first, then organizations, provisioning, the identity provider wizard and billing ([plans/hosted-product.md](plans/hosted-product.md), "Hosted features"). The [operator console](#the-operator-console) is the service's own tool, in both modes. With `HOSTED=false`, the default and the self-hosted install, none of it exists: no route, no page and no session guard, so each of its paths is the app's 404 page. This page says what the hosted parts do, as they land.

## Accounts

An account belongs to a person of the hosted service: a name, an email and a way to log in. It is not a cache sign-in. A member signs in to a cache on an organization's pages (`/orgs/{org}/sign-in`, see [Organizations](#organizations)) with the identity provider of the organization's tenant, and that cache session (`MemberSession`) is kept apart from the account. One browser session holds the account and one cache session for each organization.

| Path | What it does |
| --- | --- |
| `/sign-up` | A new account with a name, an email and a password, or through a provider. |
| `/log-in`, `POST /log-out` | Log in with the email and password, or through a provider; log out. |
| `/verify-email` | The one page an account reaches until it opens the link of its verification mail, with "send a new link". |
| `/forgot-password`, `/reset-password/{token}`, `/reset-password` | A reset link by email, and the form that sets the new password. |
| `/account` | The account's name, its password, the providers it logs in with and its organizations. |
| `/confirm-password`, `/confirm-password/two-factor` | A re-authentication for the actions that need one, with the second factor when the account has two-factor sign-in. |
| `/two-factor-challenge` | The second factor of a log-in, for an account with two-factor sign-in. |
| `/account/two-factor` | Two-factor sign-in: its setup, its recovery codes, and turning it off. |
| `/auth/{provider}/redirect`, `/auth/{provider}/callback` | Social login with Google, GitHub or Microsoft. |

**Passwords** have at least 12 characters and are hashed with bcrypt (`BCRYPT_ROUNDS`). The framework has no check against breached or common passwords, and the service calls no outside one. A wrong email and a wrong password get the same answer.

**Email verification.** Sign-up sends a signed link that works for 60 minutes, for the account's current address only. Until it is opened, the account logs in but reaches only `/verify-email` and log-out. A changed or expired link, or another account's, verifies nothing; opening a used link again does nothing more.

**Password reset.** The answer to a reset request is the same whether or not an account has the email, and a second request within a minute sends nothing. The token is single-use, works for 60 minutes and is stored only as an HMAC (the framework's password broker, in the cache store). Opening the link puts the token in the encrypted session and moves the browser to `/reset-password`, so no page, prop or later address carries it. A reset ends every session of the account; the person then logs in with the new password. A password change on `/account` asks for the current password and ends the account's other sessions.

**Social login.** The app runs the OAuth 2.0 authorization code flow on the server, with `state` and PKCE (S256), through the framework's social login. The providers' addresses are fixed in its drivers (`GITHUB_URL` and `MICROSOFT_TENANT` are the deployment's choice, never a request's). A provider is offered only when both `<PROVIDER>_CLIENT_ID` and `<PROVIDER>_CLIENT_SECRET` are set; register `<APP_URL>/auth/<provider>/callback` with it. For Microsoft work and school accounts, add the `xms_edov` optional claim to the ID token, or their email is not counted as verified.

- `social_accounts` binds a provider's subject (its stable id for the person) to one account. A bound subject logs in to its account, whatever email the provider now sends.
- A subject that is not bound makes a new account only when the provider marks the email verified and no account has that email. When one does, the log-in is refused with a message to log in to that account and link the provider from `/account`. An email is never enough to link an account, and an email the provider does not mark verified is trusted for nothing.
- Linking and unlinking a provider happen on `/account`, after a re-authentication. One provider identity links to one account, and an account links one identity of each provider. The last way to log in (no password and one provider) cannot be unlinked.

**Re-authentication.** `/confirm-password` takes the password, or for an account without one a fresh log-in with a provider linked to it (Google and Microsoft are asked to sign the person in again; GitHub has no such parameter). An account with two-factor sign-in then gives its code at `/confirm-password/two-factor`. It lasts ten minutes, for that account only. A confirmation without the second factor does not count for an account that has two-factor sign-in, so one made before it was turned on stops counting. The `require_recent_auth` middleware (`app/src/hosted/accounts/recent.rs`) guards the routes that need it and sends the person to `/confirm-password` otherwise; the identity provider wizard, the deletion of an organization, the billing writes and the console's writes check the same confirmation.

**Sessions.** `SESSION_DRIVER=database` and `SESSION_ENCRYPT=true`. Sign-up and log-in give the session a new id and a new CSRF token. Log-out ends the whole browser session, every organization's cache session in it too, after asking the cache server to revoke each one. Every form is a CSRF-protected post.

**Throttles.** Sign-up, log-in (with the password confirmation and the provider's way back), reset requests, new verification links and invitation links each have a bucket of `ACCOUNT_ATTEMPTS_PER_MINUTE` (default 10) for each client address. A refusal is the 429 page.

**Mail.** The verification and reset mails are the framework's, short and plain. Locally and in tests the `log` mailer writes them to the log. Production sets `MAIL_MAILER=resend` and `RESEND_API_KEY` in its environment.

**Two-factor sign-in.** An account may turn on a second factor: a code of an authenticator app (TOTP, RFC 6238: HMAC-SHA-1, six digits, 30-second steps), with ten recovery codes (`app/src/hosted/accounts/two_factor/`). It is optional, except for an operator of the console ([below](#the-operator-console)). The framework has no two-factor support of its own; the app uses its encrypted columns, its throttles and its session.

- **Where it is asked.** At every log-in of the account, with the password or through any provider, and at every re-authentication. A log-in whose first factor passed gets a new session id, which holds only the account's id and the time: no account is logged in, and the person reaches only `/two-factor-challenge`. The right code within five minutes logs the account in; later, the person logs in again.
- **The code.** The code of the current step, or of the step before or after it, is accepted, and only when its step is later than the last one the account accepted: a code never works twice, and an older one never works after a newer one. Recovery codes are typed in the same field. A wrong code of any kind gets "The code is wrong." and nothing more.
- **Throttles.** Each code check counts against the client's address (`ACCOUNT_ATTEMPTS_PER_MINUTE`, as the other account forms) and each wrong code against the account, from any address: 5 a minute and 20 an hour. A refusal is the 429 page, even for a right code.
- **Setup.** `/account/two-factor` needs a recent re-authentication. "Set up" makes a new 160-bit secret and shows it as text and as a QR code of its `otpauth://` address: an SVG image the server draws (`GET /account/two-factor/qr.svg`, `Cache-Control: no-store`), with no script or style, so the page policy needs no change. The app's code turns it on. The answer shows the ten recovery codes once; reopening its address goes back to the settings. After that, no page, prop, flash, session or log shows the secret or a code.
- **Storage.** The secret is encrypted with the app's key (`APP_KEY`, the framework's encrypted columns) in `users.two_factor_secret`. `users.two_factor_last_step` keeps the last accepted step. Recovery codes (20 base32 characters, 100 bits) are kept only as their SHA-256 in `two_factor_recovery_codes`, and each works once.
- **Changes.** New recovery codes replace the old ones; turning it off removes the secret and the codes. Both need a re-authentication with the second factor.
- **A lost phone.** A recovery code logs in once. Without one, the deployer resets the account; nothing is reset by email:

```sh
oxabl-cache-app account:mfa-reset ada@example.com --reason "lost phone; identity checked on a call"
```

The reset turns two-factor sign-in off; the person then logs in with the password or a provider and may set it up again. Self-hosted, the command refuses.

**Account audit.** `account_audit` keeps each change of two-factor sign-in: `two_factor.enabled`, `two_factor.disabled`, `two_factor.recovery_codes_made`, `two_factor.recovery_code_used` (actor `account`) and `two_factor.reset` (actor `console`, with the reason). A row holds the account and its email, never a secret or a code. The app never changes or deletes a row.

Not yet: deleting an account, which belongs to the organization teardown.

## Organizations

An organization is what will own one tenant of the cache server. A verified account makes one with a display name at `/orgs/create` and becomes its owner. The name follows the same rule as a tenant's ([protocol.md](protocol.md#tenant-names)): 1 to 64 ASCII letters, digits, spaces and `. , - _ & '`, starting with a letter or a digit, with no space at the end and no two spaces in a row. The form shows the rule as a field error, and the server refuses a name that breaks it. Organizations made before the rule keep their names. Each organization has a random public id, `o_` and 26 lowercase base32 characters, which is its address (`/orgs/{id}`) and will be its tenant's name on the cache server (the server needs a name that is not empty and is unique). Its `tenant_id` stays empty until the tenant is provisioned; until then its cache pages say that the identity provider is not set up yet, and that an owner sets it up through the identity provider wizard ([below](#the-identity-provider-wizard-and-provisioning)).

| Path | What it does |
| --- | --- |
| `/orgs` | The account's organizations. A person in one goes straight to it; in several, picks one; in none, may make one. |
| `/orgs/create`, `POST /orgs` | A new organization, with the account as its owner. |
| `/orgs/{org}` | The organization's home: whether its caches can be reached yet, and the account's role. A tenant admin also gets a link to the sign-in settings. |
| `/orgs/{org}/members` | The members and their roles; a role changed, a member removed, leaving. |
| `/orgs/{org}/invitations` | A new invitation by email with a role, and the invitations not accepted yet, each with resend and revoke. |
| `/orgs/{org}/audit-log` | What was done in the organization, newest first, 50 a page. Every stored action can be read: "Older" opens the next page and "Newest" returns to the first. |
| `/orgs/{org}/billing` | Owners and billing: the plan, the subscription and Stripe ([below](#billing)). |
| `/orgs/{org}/deletion` | An owner deletes the organization ([below](#deleting-an-organization)). |
| `/invitations/{token}`, `/invitation` | The mailed link, and the page that shows the invitation and accepts it. |
| `/orgs/{org}/sign-in`, `/caches`, `POST /caches`, `/caches/{cache}`, `POST /caches/{cache}/owner-scope`, `/settings/sign-in`, `DELETE /orgs/{org}/session` | The member's cache pages, a new cache ([below](#the-first-cache)) and sign-out, as a self-hosted install has them at the root. |

**The organization's navigation.** Home, caches, members and notices for everyone; billing for owners and billing; invitations and the audit log for owners and admins. Sign-in settings shows when the person's cache session in this organization was opened with `tenant:admin` (the app keeps that with the cache session, from the grants `POST /v1/auth/oidc` answered); the settings page itself asks the server. The caches and the sign-in settings are a full page load: their policy names the tenant's identity provider. A deleting organization offers neither.

**Who reaches an organization.** Every `/orgs/{org}` route first finds the organization and the account's membership in it. Someone who is not a member gets 404, never 403, and the page names nothing of the organization. A verified email is needed, as for `/account`.

**Roles.** Owner, admin, billing and member, decided by `OrganizationPolicy` (`app/src/models/organization.rs`) from the actor's membership:

| | Owner | Admin | Billing | Member |
| --- | --- | --- | --- | --- |
| See the organization and its members | yes | yes | yes | yes |
| Invite, resend and revoke | with any role | with any role but owner | no | no |
| Change a role | any | not an owner's, and never to owner | no | no |
| Remove a member | any | not an owner | no | no |
| Leave | yes | yes | yes | yes |
| Read the audit log | yes | yes | no | no |
| Set up the identity provider (the wizard) | yes | no | no | no |
| Read this month's usage | yes | yes | yes | no |
| Billing: the plan, Checkout and Stripe's portal | yes | no | yes | no |
| Delete the organization | yes | no | no | no |

The organization keeps at least one owner: the last owner cannot leave, be removed or be demoted. The handler counts the owners inside the change's transaction, after it writes the organization's row, so two changes at once cannot each count the other owner.

**The roles grant nothing on the cache server.** They are the app's own. Who reads, writes or administers a cache is decided by the tenant's identity provider, its access policies and its grants; a tenant admin there is bound through the identity provider ([plans/hosted-product.md](plans/hosted-product.md), D8). The members page says so.

**Invitations.** An owner or an admin invites an email with a role. The mail carries a link to `/invitations/{token}`: 43 letters and digits (256 bits), stored only as its SHA-256. A link works once, for seven days, until it is revoked or a resend replaces it (a resend mails a new link and the old one stops working). At most 50 invitations wait in one organization, and one account sends at most `INVITATIONS_PER_HOUR` (default 20) invitations and resends an hour, from any address. An email that belongs to a member, or that has an invitation waiting, is not invited again.

Opening the link puts the token in the encrypted session and moves the browser to `/invitation`, so no page, prop or later address carries it. A guest logs in or signs up first and comes back. Accepting needs a logged-in account whose verified email is the invited one, compared without case. Anyone else learns only which email the invitation is for, never the organization. A changed, used, revoked, replaced or expired link gets the same answer. The acceptance marks the invitation used only while it is still open, in the same transaction as the membership, so it works once. An accepted invitation never changes the role of someone who is already a member.

**Each organization's cache session.** In the hosted service the member's pages are an organization's, under `/orgs/{org}`, and the root has none. The cache session is kept in the person's session for each organization apart (`org_members.{id}`), and the tenant is always the organization's: a tenant named in the address or the request is ignored, a sign-in started for one organization finishes only at that organization's callback, and a cache session for a tenant that is no longer the organization's is dropped. The identity provider sends the browser back to `<APP_URL>/orgs/{id}/sign-in/callback`, which the organization's app registration names. Each organization's page policy (`connect-src`) follows its tenant's identity provider, and a visit into an organization is a full page load.

Signing out of a cache (`DELETE /orgs/{org}/session`) revokes that cache session on the server, forgets it and the organization's pending checks, and gives the browser session a new id; the account stays logged in and the other organizations' cache sessions stay. A 401 from the cache server drops only that organization's cache session. Logging out of the account ends everything.

**Audit log.** `audit_log` keeps the organization, the actor, the action, the target (an email, or the organization's name) and the time, with small JSON details that never hold a token: `organization.created`, `invitation.sent`, `invitation.resent`, `invitation.revoked`, `invitation.accepted`, `member.role_changed`, `member.removed`, `member.left`, `tenant.created` (the tenant id, with the issuer, the client id and the name of a required claim), `tenant.adopted` (the tenant id only), `organization.deleting` (the tenant id, `delete_after` and how many invitations were revoked), `organization.deletion_stopped` (the tenant id; no actor: the teardown sweep found the tenant active again, a new subscription started, or an operator resumed a lapsed organization's tenant), the billing actions ([below](#billing)), and what the service's operators did to the tenant: `operator.suspended`, `operator.resumed`, `operator.quota_set` and `operator.override_ended` (the tenant id, or the override's kind; no actor and no reason, which stay in the [console's audit](#the-operator-console)). An owner and an admin read it at `/orgs/{org}/audit-log`. The page shows the newest 50 rows; `?before=<id>` shows the 50 rows older than that row. Rows are ordered by `id`, which is unique and grows with each insert, so no two rows tie and the clock of an app node never reorders them. The cursor must be the `id` of a row of this organization: a malformed one, or one that belongs to another organization or to no row, is a 404. Who may read the log does not change with a cursor. The rows go with their organization.

The tables are `organizations` (public id, name, `tenant_id`, `status`, `delete_after`, and the billing columns [below](#billing)), `memberships`, `invitations`, `audit_log`, `organization_usage`, `deleted_organizations` and `stripe_events`. Like `users`, they are made in both modes and stay empty self-hosted.

## The identity provider wizard and provisioning

An organization has no tenant on the cache server until its owner finishes the identity provider wizard at `/orgs/{org}/identity-provider` (`app/src/hosted/identity_provider/`). The wizard creates the tenant with the owner's own sign-in as proof, so a tenant never exists without its sign-in pair and its first administrator.

**Who and when.** Only an owner of the organization, after a re-authentication in the last ten minutes (`/confirm-password`, with the second factor when the owner has [two-factor sign-in](#accounts)), and only while the organization has no tenant. An admin, billing or member gets 403 on each wizard route; someone outside the organization gets 404. Afterwards the page shows the tenant's sign-in pair and each flow's client id with its state, read from `GET /v1/auth/login-config`, and points to `/orgs/{org}/settings/sign-in`, where a tenant admin changes them.

| Step | What happens |
| --- | --- |
| 1. The registration | The owner picks Keycloak, Entra ID, Zitadel, Auth0, Okta, Google or another OpenID Connect provider and sees what the registration needs at it, with this organization's values and a copy button for each: the redirect address `<APP_URL>/orgs/{id}/sign-in/callback`, the web origin `<APP_URL>`, the device grant, the loopback address (`http://127.0.0.1/*` for Keycloak, `http://127.0.0.1/callback` for the others) and PKCE S256. Keycloak, Entra ID and Zitadel use one public client. Zitadel's panel also names the project's "Assert roles on authentication" and shows the code of the Action (Complement Token flow, trigger Pre Userinfo creation) that sets a top-level `groups` claim. Zitadel's ID tokens name every client of the project in `aud` and the client in `azp`; the server accepts them ([security.md](security.md), "Audience and `azp`"). Auth0 uses a Single-Page Application for the browser and a Native application for `login` and `join`; Okta a single-page app and a native app, or the single-page app alone when Okta offers it the device grant. Google is named as not supported yet, with the reason (oidc-clients.md, decision 8), and has no pair form. Another provider uses one public client, and "my provider needs another client for the CLI" opens a field for the device flow's client id and one for the loopback flow's. |
| 2. The pair | The owner types the issuer, the client id the browser signs in with and, when the provider needs them, the device and loopback flows' own client ids (`POST /orgs/{org}/identity-provider/pair`; Auth0's and Okta's one native client id is sent as both). The app checks them as the cache server will: `https`, no port (the server connects on 443 only), no query or fragment, no user name, not Entra ID's `common` or `organizations` template; a trailing slash is kept as typed, because the server compares `iss` exactly. A client id is 1 to 256 printable characters and does not start with `oxabl-cache:`. A flow id that is empty or equal to the client id is no own id. The flow ids stay in the pending sign-in with the pair; no secret is taken here. |
| 3. The test sign-in | The app keeps a pending test sign-in in the session: the pair, `state`, `nonce`, ten minutes, bound to the organization and the account. The page is a full page load whose `connect-src` names the issuer's origin. The browser reads the discovery document, then names its token endpoint (`POST …/identity-provider/start`); the app keeps the token endpoint's origin in the pending sign-in when it is https on port 443, and refuses anything else. The browser then runs the code flow with PKCE S256 and `prompt=login`, as the member's sign-in does. The identity provider sends it back to the organization's callback address, whose `connect-src` names the pending sign-in's issuer and token endpoint origins; the browser trades the code and posts `{state, id_token}` to `POST …/identity-provider/token`. The pending sign-in leaves the session before any check, so it works once. |
| 4. The preview | The page shows the token's name, email and subject, and the claims an access policy could match: top-level texts and lists of texts. It names nested claims, such as Keycloak's `realm_access.roles`, and says they cannot be used. The app does not trust this token for anything: the server checks it in the next step. For a shared issuer (the server's `SHARED_ISSUERS`, such as `https://accounts.google.com` or the Entra ID consumer tenant) the owner picks the claim that names the organization, suggested from the token (`hd`, `tid`); its value is the token's. |
| 5. The tenant | The confirm form takes the optional client secret of each flow's own client (a password field; one field when both flows share a client). `POST …/identity-provider/tenant` sends `POST /admin/v1/tenants` with the organization's public id as `name`, the `admin` proof (issuer, client id, the ID token, `required_claim` when needed, and `clients` with each flow's own client id and its secret when there is one) and the limits of the organization's plan ([Billing](#billing)); without plans configured it sends none, and the server's defaults apply. A timeout, no connection or a 5xx sends the identical request once more; the server answers it with the tenant the first made. If that fails too, the proof stays in the session and the owner may send it again while the token is under ten minutes old. A 403 (the token is too old, used before or for another client id), and a 409 `audience_held` are said in plain words and lead back to the test sign-in with the same pair. A 409 `exists` is the recovery described below. A 400 `required_claim_needed` (an issuer the operator made shared) asks for the claim. On success one transaction stores `tenant_id` on the organization, only while it is empty, with the limits it was made with and the audit row `tenant.created`. Then the app starts the owner's cache session in the organization from the same ID token (`POST /v1/auth/oidc`); the server allows it, because only proofs are single-use. If the server refuses, the page asks the owner to sign in once more. The audit row names the flow ids, never a secret. The last page sends the owner to create the first cache ([below](#the-first-cache)) and shows the `[login]` table: `oxabl-cache approve` refuses until `.oxabl/cache.toml` names the tenant's client ids, and each cache page's `.oxabl/cache.toml` panel holds the whole file. The table writes `device_client_id` and `loopback_client_id` only when a flow's id differs from `client_id`, writes a pending id and leaves out a held one, as the client does. When a flow's own id is pending, the page says: run `oxabl-cache login` within 24 hours, since your first sign-in proves the CLI client, and `oxabl-cache join` proves the loopback client. |

**The client secret.** A flow's secret is for an installed-app client whose provider documents it as not confidential (Google's TVs and Limited Input and Desktop clients); the server gives it to anyone who reads the tenant's sign-in settings, and the form says so ([plans/oidc-clients.md](plans/oidc-clients.md), section 3). The app takes it only in the wizard's confirm form and in the sign-in settings' flow form, posts it once to the cache server and keeps it nowhere: not in the session (the form fields are never flashed as old input, `app.rs`), not in a page, a prop, a log line or an audit row. If the server does not create the tenant, the owner types it again. The app reads `login-config` into a struct with no secret field. Tests search the whole secret in every page, prop and response, in every stored session and in the app's log.

**`connect-src`.** The app never fetches an address the owner typed: the browser reads the issuer's documents, as in every sign-in. The policy follows the session's pending sign-in for this organization and account, so another organization's pages, and the wizard page before a pair is named, carry none of it. As the plan says, `connect-src` here is an availability control and not a trust boundary: the owner already chose the issuer, the browser checks the discovery document's `issuer`, and the server checks the token's signature, issuer and audience. Limiting the token endpoint to https on port 443 keeps an origin the owner's provider names to the shape a real provider has.

**The operator token.** `OXABL_OPERATOR_TOKEN` is a scoped operator token with exactly these scopes:

| Scope | What the app does with it |
| --- | --- |
| `tenants:write` | `POST /admin/v1/tenants` with `admin` (the wizard); `PATCH /admin/v1/tenants/{t}` to suspend the tenant of an organization an owner deletes, and for billing to suspend and resume a tenant; `PUT /admin/v1/tenants/{t}/quota` to set the limits of an organization's plan. |
| `tenants:read` | `GET /admin/v1/tenants` to find a tenant by name (the recovery below), and `GET /admin/v1/tenants/{t}` when the teardown sweep meets a delete hold. |
| `tenants:delete` | `DELETE /admin/v1/tenants/{t}` in the teardown sweep. The server refuses it before the tenant has been suspended for 30 days. |
| `usage` | `GET /admin/v1/usage` in the daily usage job, and this month's usage on the [operator console](#the-operator-console). |
| `health` | `GET /admin/v1/health` on the operator console's health page. |

The console also reads the tenants with `tenants:read` and suspends, resumes and sets limits with `tenants:write`. It never gets `tenants:admins`, `tenant-tokens`, `scrub`, `tokens` or `audiences:write`. It is used on the cache server's public listener, so the server runs with `[server] admin_on_public = true`. Make it with `oxabl-cache-admin operator-token create --scopes tenants:read,tenants:write,tenants:delete,usage,health --name app`. It lives only in the app's environment and is never in a page, a prop, a log line or an error message. Without it the wizard says the service is not set up to create tenants, and nothing else changes. If the server refuses the read with 403, the wizard names the missing scope `tenants:read` (never the token) and links nothing.

**Recovery from lost answers.** The server may create the tenant and both answers may be lost (a timeout after the one retry). The proof is then older than ten minutes, and a new test sign-in gets 409 `exists`, because the organization's name is taken. The name is the organization's random public id (122 bits), and only the app's operator token creates tenants with such names, so a tenant under it was made for this organization by an earlier request. On 409 `exists` the app reads `GET /admin/v1/tenants` (the route has no filter and the app reads at most 4 MiB of it), finds the tenant whose name is exactly this organization's public id and, if it is `active`, stores its id as `tenant_id` (the same conditional update, one transaction) with the audit row `tenant.adopted`. The administrator was bound by the earlier request's proof, which was an owner's of this organization, so the page says so and sends the owner to sign in to the caches; the app starts no cache session, because the new proof may be for another pair. A tenant that is not found, not active, or a read that fails changes nothing: the owner gets the plain `exists` message, or, for a 403, the message that names `tenants:read`.

## The first cache

A new tenant has no cache. A tenant admin creates one on the caches page, from the browser alone, and becomes its first owner. The routes are the member routes, so a self-hosted install has them at the root.

1. **The form.** On `/orgs/{org}/caches` a tenant admin names the cache (1 to 64 printable characters, unique in the tenant). The server takes no cache without an owner key (`POST /v1/tenant/caches`, protocol.md), and the owner vault the browser makes names its cache id, which the server picks. So the owner worker first makes a placeholder key and drops its private half at once; nobody can sign with it.
2. **The cache.** `POST /orgs/{org}/caches` checks `GET /v1/me` (anyone but a tenant admin gets 403), creates the cache with the placeholder, keeps the placeholder in the session and grants the admin `read`, `write:personal` and `cache:admin` on it (`PUT /v1/tenant/grants`). A taken name, the tenant's cache limit and the server's other refusals are said on the field. A session keeps the grants it was opened with, so the app sends the admin to the sign-in, which comes back to the new cache's page.
3. **The first owner.** On the cache's page the Owner key panel makes the owner key, stores the vault, registers the key and publishes roster 1, as for any cache without a roster. The key replaces the placeholder, so the cache's owner keys, and its `.oxabl/cache.toml`, name the real owner only.

No step that fails leaves a cache that nobody can own. Until it has a roster, a tenant admin can always give a cache an owner: on the caches page, which lists every cache of the tenant to a tenant admin, a cache with no roster that the admin holds no `cache:admin` on has a button that takes the owner's scopes (`POST …/caches/{cache}/owner-scope`, 409 once the cache has a roster); the admin then signs in again. The cache's own page offers it too, when the admin's scopes open it. When the grant fails after the cache was created, the app sends the admin back to the caches page. A placeholder the session no longer knows stays next to the owner's key; it signs nothing.

**Next steps.** With no cache, the caches page shows a tenant admin the steps to a cache in use; each cache's page shows them to a tenant admin too: the first owner, `.oxabl/cache.toml` committed, the command line, `oxabl-cache join` from the admin's own computer (approved on the cache's page as a developer; `oxabl-cache login` signs in again later), `oxabl-cache status` and a first build, an access policy on the sign-in settings so people can join, and `oxabl-cache onboard ci` (docs/start/ci.md). Anyone else with no cache is told that a tenant admin creates caches and lets people in. Two gaps stay open: no release ships the command line (the page gives `cargo install --locked --git https://github.com/oxabl-project/oxabl-cache oxabl-cache-cli`), and `onboard ci` needs an owner identity file, which an owner made in the browser does not have.

## Notices

The cache server tells the app what happened in each tenant through its event sink ([protocol.md](protocol.md#event-sink)), and the app mails the people of the organization that owns the tenant (`app/src/hosted/notices/`).

**The hook.** `POST /hooks/cache` receives the sink's batches. It sits outside the `web` middleware group: no session, no cookie and no CSRF check, because the server signs each request instead. In order, the app refuses with 429 a client address over `CACHE_EVENTS_PER_MINUTE` (default 60), with 413 a body over 256 KiB, with 503 any request while `CACHE_EVENTS_SECRET` is unset or shorter than 32 characters, and with 401 a request without both `Oxabl-Cache-Timestamp` and `Oxabl-Cache-Signature`, with a timestamp more than five minutes from the app's clock either way, or whose signature is not `v1=` and the lowercase hex HMAC-SHA256 of `<timestamp>.<raw body>` under the secret (or the previous one during a rotation), compared in constant time. All of this happens before the body is parsed and before anything is stored. A signed body that is not a batch of events, each with an `e_…` id, a kind, a `t_…` tenant, a time and a `data` object, is a 400 and stores nothing. Otherwise the app stores each event in `cache_events` once by its id, in one transaction, and answers 200: an event sent again, as the server does when it lost an answer, is a 200 that does nothing more. Self-hosted the path is the 404 page; without the secret the rest of the service works as before.

**The server's side.** The server that the app calls names the hook in its `[notify]` section ([operations.md](operations.md)), with the same secret:

```toml
[notify]
url = "https://app.example.com/hooks/cache"      # https on port 443
secret_file = "/etc/oxabl-cache/notify.secret"   # or secret_env; at least 32 characters
# allowed_private_ranges = ["10.0.0.0/8"]        # when the app is on the platform's private network
```

The app reads the secret from `CACHE_EVENTS_SECRET`, without a final line break, as the server does. To rotate it, as the server's docs say, first let the receiver accept both: set the new secret in `CACHE_EVENTS_SECRET` and the old one in `CACHE_EVENTS_PREVIOUS_SECRET`, then give the server the new one, then empty `CACHE_EVENTS_PREVIOUS_SECRET`. The previous secret alone sets up nothing.

**Who gets what.** The app maps the event's tenant to the organization whose `tenant_id` it is. An event of a tenant that no organization owns, and an event of a kind the app does not know, is stored and mails nobody. The kinds, and the roles of the organization each reaches:

| Event | Notice | Owner | Admin | Billing | Member |
| --- | --- | --- | --- | --- | --- |
| `join_request.created` | Someone asked to join cache X, with a link to the cache's page | yes | yes | no | no |
| `token.expiring` | An API token expires in 14 days, and again in 3 | yes | yes | no | no |
| `quota.warning` | A cache, or the tenant's storage, reached the server's warning level (80% of a hard quota) | yes | yes | yes | no |
| `quota.full` | A cache, or the tenant's storage, is full | yes | yes | yes | no |
| `tenant.suspended` | The organization is suspended | yes, always | no | yes | no |
| `admin.bound` | A principal became a tenant administrator, and how | yes | no | no | no |
| `invoice.payment_failed` (Stripe's) | A payment failed, with the end of the grace and a link to the billing page | yes | no | yes | no |

The quota threshold is the server's: the app sends what the server raises and computes none. A mail names the organization, ids and numbers from the event's data, and a link to the page where someone acts; it takes each field only when it has the exact shape of a server id, a token's public id, a number or a time, so no token, ID token, descriptor or secret reaches a mail, even from a server that sent one.

**Preferences.** Each person chooses on the organization's page `/orgs/{org}/notices` (linked as "notices" in the organization's menu), for that organization only. The page lists the kinds that reach the person's role, each on until turned off; a member sees that the role gets none. An owner cannot turn off the notice of a suspension, and the page says so; billing can. `notice_preferences` keeps one row for each person, organization and kind chosen.

**Sending.** A new event of a known kind for an organization queues one job (`notices.send`, the framework's queue: the `database` driver locally and on the hosted service). The job finds the people its kind reaches and, for each, writes a row in `notices` (unique for the event and the person) and queues the mail in the same transaction, so a job tried again, or the same event received twice, mails nobody twice. The job is tried up to five times, after 10 s, 1 minute and 5 minutes; each mail is the framework's queued mail, which tries three times. The mails are short and plain, through the framework's mail: the `log` mailer locally, `MAIL_MAILER=resend` with `RESEND_API_KEY` in production, as for the account mails.

The tables are `cache_events` (the event id, kind, tenant, organization when one owns the tenant, the data as JSON text, when it happened and when it arrived), `notice_preferences` and `notices`. Like the other hosted tables, they are made in both modes and stay empty self-hosted. An event keeps its row when its organization is deleted.
## Usage

A daily job reads each tenant's usage from the cache server and keeps it for its organization (`app/src/hosted/usage.rs`). It is the console command `usage:read`, scheduled at 01:00 UTC with `on_one_runner` and `without_overlapping`, only when `HOSTED=true`. The scheduler needs a shared cache store for both (`CACHE_STORE=database`); self-hosted, the command refuses to run.

- It reads `GET /admin/v1/usage?month=YYYY-MM` for the current month in UTC, and during the first three days of a month for the previous month too, so the ledger's last rows of that month are kept.
- It sums each tenant's rows over its caches and keeps one row for each organization, month and metric in `organization_usage`, with the time of the read; a later read replaces the value. `stored_byte_days`, `egress_bytes` and `requests` are kept as zero when the server has no row for them, so a read without usage still says when it was made. The other metrics the server gives are kept as they come.
- A tenant of no organization is left out, and an organization without a tenant gets nothing.
- A month the server does not give (403 for a token without `usage`, a 5xx, no answer) changes nothing for that month. The job logs the failure without the token and exits non-zero, so the scheduler reports it.

The organization's home shows this month's stored bytes (as byte-days: the sum of each day's stored bytes), egress and requests, with the time of the read, to owners, admins and billing. An organization without a tenant shows nothing.

## Deleting an organization

An owner deletes the organization at `/orgs/{org}/deletion`, after a re-authentication in the last ten minutes (with the second factor when the owner has two-factor sign-in) and with the organization's name typed exactly. An admin, billing or member gets 403; someone outside the organization gets 404.

- **Without a tenant**, the organization goes at once with its memberships, invitations, audit rows and usage, in one transaction. The audit rows go with it, so the app keeps a `deleted_organizations` row (the public id, the tenant id and the time, no name and no person) and logs the deletion.
- **With a tenant**, the app sends `PATCH /admin/v1/tenants/{t}` `{"status": "suspended"}`. The server stamps `suspended_at` when the tenant goes from active to suspended and returns it. In one transaction the app marks the organization `deleting`, sets `delete_after` to that `suspended_at` plus 31 days, revokes the open invitations and writes the audit row `organization.deleting`. The owner's own cache session of the organization is dropped. If the server does not suspend the tenant, nothing changes and the page says why (a 403 names `tenants:write`).
- A deleting organization's pages say so. It offers only its home, members, audit log and deletion page; its cache pages, invitations and the wizard send a page to the home and refuse any other request with 409. The server refuses the tenant's sessions, because it is suspended.
- A live subscription (active, trialing or past due) is cancelled first, at once, with Stripe's `DELETE /v1/subscriptions/{id}` (`cancel_subscription` in `app/src/hosted/organizations/deletion.rs`), and the audit row `billing.subscription_canceled`. If Stripe does not cancel it, or billing is not configured, nothing else happens and the page says why. A failure after the cancellation says that the subscription is cancelled already.

The deletion cannot be undone from the app. An operator who resumes the tenant on the cache server before the sweep deletes it stops the deletion (see below).

## The teardown sweep

A daily job deletes the tenants of deleting and lapsed organizations (`app/src/hosted/teardown.rs`); a lapsed organization is one whose subscription ended ([Billing](#billing)). It is the console command `teardown:sweep`, scheduled at 02:00 UTC with `on_one_runner` and `without_overlapping`, only when `HOSTED=true`. Nothing sleeps for a month: each day the sweep tries every deleting organization whose `delete_after` has passed, with `DELETE /admin/v1/tenants/{t}`.

| The server answers | The sweep |
| --- | --- |
| 202, or 404 (deleted already) | Deletes the organization's rows, as for an organization without a tenant, and keeps a `deleted_organizations` row. |
| 409 `delete_hold` | Reads the tenant. Active: someone resumed it, so the organization is no longer deleting (`delete_after` and a billing suspension cleared, audit row `organization.deletion_stopped`; billing suspends it again on its next run if its rules still say so). Suspended at another time: `delete_after` moves to the new `suspended_at` plus 31 days. Otherwise (the server's clock is behind) it tries again the next day. |
| Anything else | Logs the failure without the token and tries again the next day. The command exits non-zero. |

The server's hold is 30 days by its own clock; the extra day of `delete_after` covers a clock that runs a little behind.


## Billing

Billing is Stripe's: Checkout takes the first payment, the customer portal keeps the payment method, the invoices and plan changes, and Stripe's signed webhook tells the app what happened (`app/src/hosted/billing/`). The app calls Stripe's HTTP API with the framework's HTTP client; there is no Cashier. Prices live in Stripe and in the deployment's configuration, never in the code (plans/hosted-product.md, D5: flat tiers by stored-bytes quota).

**Plans.** `BILLING_PLANS` lists the plans as JSON. Each has a `name` (lowercase letters, digits and `-`), a `title`, the tenant's limits `hard_bytes` (stored bytes), `egress_bytes` (a fair-use limit for a month, not a price), `rate` and `burst`, and for a paid plan its Stripe `price` (`price_…`) and a `price_label` the page shows. Exactly one plan has no price: the default plan, for an organization without a subscription. With `"free": true` it is a free tier: an organization stays on it, and an ended subscription falls back to it. Without, an ended subscription suspends the tenant and the teardown follows (below). A list that breaks a rule (no default plan or two, a name or price twice, a price that is not a price id, `free` on a paid plan, a rate or burst of zero, an unknown field) stops the app at start, naming `BILLING_PLANS`.

```sh
BILLING_PLANS='[
  {"name": "starter", "title": "Starter", "free": true,
   "hard_bytes": 1073741824, "egress_bytes": 10737418240, "rate": 10, "burst": 20},
  {"name": "team", "title": "Team", "price": "price_…", "price_label": "20 USD a month",
   "hard_bytes": 53687091200, "egress_bytes": 536870912000, "rate": 50, "burst": 100}
]'
```

**Settings.** `STRIPE_SECRET_KEY` is Stripe's secret API key (a restricted key needs write access to customers, Checkout sessions, customer portal sessions and subscriptions). `STRIPE_WEBHOOK_SECRET` is the signing secret (`whsec_…`) of the endpoint below. Both live only in the app's environment and are never in a page, a prop, a log line or an error: an error names Stripe's status and error code only. The app always calls `https://api.stripe.com`; `STRIPE_API_BASE` names another address for tests only, and the app refuses to start with one that is not an http or https origin on a loopback address. Without the key or the plans the billing page says billing is not configured, the plans are not offered, and nothing else changes; the wizard then creates tenants with the server's defaults.

**The API version.** Every call to Stripe sends `Stripe-Version: 2026-06-24.dahlia` (`API_VERSION` in `app/src/hosted/billing/stripe.rs`), whatever the account's default version is. Stripe renders a webhook event in the endpoint's version, so create the webhook endpoint with the same `api_version` (`2026-06-24.dahlia`). The app reads both shapes of Stripe's API versions: the period's end on the subscription (older versions) or on its item (this one), and an invoice's subscription on the invoice (older) or under `parent.subscription_details` (this one). The live check (`app/tests/stripe-live/`) compares the shapes the app reads with a sandbox's real events; run it before a change of the version.

**The webhook.** Register `<APP_URL>/hooks/stripe` as a webhook endpoint in Stripe, with the API version above, and enable these events: `checkout.session.completed`, `customer.subscription.created`, `customer.subscription.updated`, `customer.subscription.deleted`, `invoice.paid` and `invoice.payment_failed`. Configure the customer portal in Stripe (its default configuration) to allow plan changes between the plans' prices and to update the payment method. Without plan changes on, Stripe refuses the portal session that confirms a change with a 400 ("the subscription update feature in the portal configuration is disabled"), and the billing page says that Stripe did not take the request.

`POST /hooks/stripe` sits outside the `web` middleware group, as `POST /hooks/cache` does: no session, no cookie and no CSRF check. In order, the app refuses with 429 a client address over `STRIPE_EVENTS_PER_MINUTE` (default 300), with 413 a body over 512 KiB, with 503 any request while `STRIPE_WEBHOOK_SECRET` is unset or `STRIPE_SECRET_KEY` is of neither mode (no `_live_` or `_test_` after its prefix), and with 400 a request whose `Stripe-Signature` does not hold a `t=` within 300 seconds of the app's clock either way and at least one `v1=` equal to the lowercase hex HMAC-SHA256 of `<t>.<raw body>` under the secret, compared in constant time, as Stripe documents (other schemes, such as `v0`, are ignored; during a secret roll Stripe sends several `v1`, and one match is enough). All of this happens before the body is parsed and before anything is stored. A signed body that is not an event (an `evt_…` id, a type, a `created` time, `livemode`, `data.object`) is a 400 and stores nothing. An event whose `livemode` is not the secret key's mode (a live event with an `sk_test_…` or `rk_test_…` key, a test event with a live key) is a 400 and stores nothing: Stripe signs each mode's endpoint with its own secret, so such an event means a misconfigured endpoint. Otherwise one transaction stores the event in `stripe_events` once by its id (without its payload, which may hold a customer's personal data) and applies it; a redelivered event is a 200 that does nothing more. An event of another type is stored and ignored. After the commit the app queues the job `billing.reconcile` for the organization the event changed.

**What the events change.** An organization keeps its plan, its Stripe customer, its subscription (id, item, Stripe's status, the end of the paid period) and the time of the event that state came from, the times of the last payment and the last failure, the end of a grace, and what the app set on its tenant (the limits as JSON, and the time of a suspension for billing).

| Event | Effect |
| --- | --- |
| `checkout.session.completed` | A session of this app's (subscription mode, `client_reference_id` the organization, the organization's customer): its subscription, active when paid, on the plan the session named. |
| `customer.subscription.created`, `.updated`, `.deleted` | The subscription's state: its status, its plan (from its price), its item, and the end of the paid period. |
| `invoice.paid` | The newest payment. A payment not older than the failure that started the grace ends the grace. |
| `invoice.payment_failed` | The newest failure. Unless a later payment is known, it starts a grace of 7 days from the failure's time (a grace already running keeps its end), and mails the owners and billing (the notice `payment_failed`). |

Stripe may deliver events late, twice or out of order, so the app never assumes an order. A subscription event carries the subscription's whole state, and the app keeps the state of the newest event (`subscription_changed_at`, the event's `created`): an older event of the same subscription changes nothing, and a cancelled subscription stays cancelled, because Stripe never revives one. A completed Checkout session only says that the subscription started and whether it was paid. Stripe makes it about a second after the subscription's `customer.subscription.created` and may deliver it first, so its time is compared but never kept as `subscription_changed_at`: the subscription's own event, which carries the item and the paid period, still applies. Another subscription id replaces the kept one only when the kept one has ended, or when the new one has not ended and its event is not older; a late event of a replaced subscription changes nothing. An invoice of another subscription than the organization's live one changes nothing.

**The rules on the tenant.** The job `billing.reconcile` after each event, and the daily console command `billing:enforce` (03:00 UTC, `on_one_runner`, `without_overlapping`, hosted only) for every organization with a tenant that is not being deleted, bring the tenant to what billing asks. They call the server only when the tenant differs from what the app last set:

- **Limits.** The tenant has the limits of the organization's plan: `PUT /admin/v1/tenants/{t}/quota` (audit row `billing.quota_set`). After an ended subscription's paid period, the default plan's. A plan chosen before the tenant exists only changes the organization; the wizard then creates the tenant with that plan's limits. A changed plan in the configuration reaches every tenant within a day.
- **A failed payment.** Once the 7 days of grace have passed without a payment, the next daily run sends `PATCH /admin/v1/tenants/{t}` `{"status": "suspended"}` and keeps the server's `suspended_at` (audit row `billing.suspended`, reason `unpaid`). The server then sends its `tenant.suspended` event, which mails the owners and billing. An `invoice.paid` within the grace ends it and nothing is suspended; one after the suspension sends `{"status": "active"}` (audit row `billing.resumed`). When no payment succeeds, Stripe's own retry settings decide when the subscription ends; then the next rule applies.
- **An ended subscription** (`canceled` or `incomplete_expired`). The tenant keeps its plan until the end of the paid period. After it, unless the default plan is free, the tenant is suspended (reason `ended`) and the organization **lapses**: its `status` is `lapsed` and `delete_after` is 31 days after the later of the server's `suspended_at` and the end of the paid period (audit row `organization.lapsed`). A tenant suspended for a failed payment whose subscription then ends lapses at once, with the same rule.
- **A new subscription** that is paid for (active, trialing or past due) stops the teardown of a lapsed organization: it is `active` again with no `delete_after` (audit row `organization.deletion_stopped`), and the tenant is resumed and gets the new plan's limits.

**How a lapse meets the teardown.** The teardown sweep deletes deleting and lapsed organizations alike, each at its `delete_after`, with the same calls and answers as for a deletion ([The teardown sweep](#the-teardown-sweep)). The server holds a scoped delete for 30 days from its own `suspended_at`, and `delete_after` is at least 31 days after it, so the sweep is never early. A new subscription before `delete_after` clears it, so the sweep never finds the organization; a tenant resumed on the server by an operator outside the console is found active by the sweep, which stops the teardown, and billing suspends it again on its next run if its rules still say so. A resume on the operator console stops the teardown at once and records an override that billing respects ([The operator's word over billing](#the-operators-word-over-billing)). An owner may still delete a lapsed organization; it is then `deleting`, and billing leaves it alone.

**A suspended organization** keeps every page that does not need a cache session: its home, members, invitations, audit log, notices, billing and deletion. Its cache pages are routed as before, and the server refuses its sessions. A lapsed organization's billing page says when the teardown comes.

**The billing page** `/orgs/{org}/billing`, for owners and billing (an admin or a member gets 403, someone outside the organization 404), shows the plan the tenant has with its limits, the subscription's status and paid period, a grace and its end, a suspension, and this month's stored bytes from the usage job against the plan's quota. The server gives operators no current stored figure, so the page shows the month's average: the byte-days over the days of the month up to the read. The page itself needs no re-authentication. Its two writes, `POST /orgs/{org}/billing/plan` and `POST /orgs/{org}/billing/portal`, need one in the last ten minutes (`/confirm-password`, with the second factor when the account has two-factor sign-in). Without one the app sends nothing to Stripe: the person goes to `/confirm-password` and, after it, back to the billing page. The role check comes first, so an admin or a member still gets 403 and someone outside the organization 404. Stripe's webhook is not affected. Each paid plan has a button:

- Without a subscription paid for, the app makes the organization's Stripe customer the first time (`POST /v1/customers`, kept in `stripe_customer_id`, the idempotency key `customer-<public id>`, so two requests at once make one customer) and a Checkout session (`POST /v1/checkout/sessions`, subscription mode, the plan's price, quantity 1, `client_reference_id` the organization, `success_url` and `cancel_url` back to the billing page with `?checkout=done` or `?checkout=canceled`), and sends the browser to Stripe's page (audit row `billing.checkout_started`).
- With one, it opens the customer portal's confirmation of the change to that plan's price (`POST /v1/billing_portal/sessions` with `flow_data[type]=subscription_update_confirm`, audit row `billing.portal_opened`). "Open the Stripe portal" opens the portal itself, for the payment method, the invoices and cancelling.

Every create carries an `Idempotency-Key`, and a call that got no answer (no connection, a timeout, a 5xx) is sent once more with the same key. A plan whose `hard_bytes` is below the stored bytes is marked on the page: its quota applies at once and writes fail with `quota_exceeded` until the stored bytes drop below it (the server enforces this). The person must tick that they understand before the button works, and the app refuses the choice without it.

**The operator's word over billing.** An operator's suspension, resume or new limits on the console can hold part of the tenant against these rules, until an operator clears it or billing's own state changes ([below](#the-operators-word-over-billing)).

**Audit log.** `billing.checkout_started` and `billing.portal_opened` (the account, the plan, whether it was below the stored bytes), and without an actor `billing.subscription_changed` (status and plan), `billing.payment_failed` (the grace's end), `billing.payment_recovered`, `billing.quota_set` (the plan and its limits), `billing.suspended` (the reason), `billing.resumed`, `organization.lapsed` (`delete_after`), and `billing.subscription_canceled` (by the deleting owner).

## The operator console

The operator console at `/console` is for the people who run the service (`app/src/operator/`). It shows the cache server's tenants and changes their status and limits through `/admin/v1` with the app's operator token. It is registered only when `OPERATOR_CONSOLE=true`, in either mode; otherwise each of its paths is the 404 page. It does not make or revoke operator tokens: that stays in `oxabl-cache-admin`, and the app's token has no `tokens` scope.

| Path | What it does |
| --- | --- |
| `/console` | The tenants, 50 to a page, sorted by name, filtered by status (`?status=active` or `suspended`). Each row has the status, the stored and egress limits, this month's usage summed over the tenant's caches (stored bytes as the month's average, egress, requests), and in the hosted service the organization that owns it. |
| `/console/tenants/{tenant}` | One tenant: its limits, status, `suspended_at`, the delete hold (`suspended_at` plus 30 days, when the server lets a scoped delete through), its usage by metric, in the hosted service its organization's billing state with the overrides, and the console's actions on it, newest first, 50 a page (`?before=<id>`, with "Older" and "Newest" links; a cursor that is not a row of this tenant is a 404). |
| `POST /console/tenants/{tenant}/status` | Suspend (`PATCH /admin/v1/tenants/{t}` `suspended`) or resume (`active`). |
| `PUT /console/tenants/{tenant}/quota` | Set the stored bytes, the egress (each empty for no limit), the rate and the burst (`PUT /admin/v1/tenants/{t}/quota`). |
| `DELETE /console/tenants/{tenant}/overrides/{kind}` | Hosted only: clear an override of `status` or `limits`. |
| `/console/health` | The server's health (`GET /admin/v1/health`): the metadata store, the object store, and whether this server leads the garbage collection. In the hosted service, the Stripe panel. |

**Who may use it.** In the hosted service, an account with the operator role, a verified email and [two-factor sign-in](#accounts) on; a guest goes to `/log-in`, and any other account gets 403. An operator without two-factor sign-in gets 403 with "Set up two-factor sign-in first" and a link to `/account/two-factor`. Every write (status, limits, an override) also needs a re-authentication in the last ten minutes, with the second factor, as the identity provider wizard does: without one the app sends the person to `/confirm-password` and back to the tenant's page, and sends nothing to the server. Self-hosted, a write needs a cache session signed in in the last ten minutes, the same window: an older session sends nothing, and the person goes to the operator tenant's sign-in (`/sign-in?tenant=<OPERATOR_TENANT>`) and, after it, to the tenant's page; see also [operations.md](operations.md#the-operator-console). Reads need no fresh sign-in. Both modes throttle the console to 120 requests a minute from one address.

**The operator role.** Only the deployer's console commands grant and revoke it; no page does. Each change is written to the console audit:

```sh
oxabl-cache-app operator:grant ada@example.com [--reason "on call this quarter"]
oxabl-cache-app operator:revoke ada@example.com [--reason "left the team"]
oxabl-cache-app operator:list
```

`operator:grant` refuses an account whose email is not verified, and an email no account has. It warns when the account has no two-factor sign-in, and `operator:list` marks such an operator: the console refuses it until it turns it on. Self-hosted, all three refuse: there the console's operators are the operator tenant's administrators on the cache server.

**Scopes.** The console uses `OXABL_OPERATOR_TOKEN` with `tenants:read` (the list and one tenant), `tenants:write` (suspend, resume, limits), `usage` (this month's usage) and `health` (the health page). A call the token's scopes do not allow is refused by the server with 403, and the page says which scope is missing in place of that panel, never the token. Without `CACHE_SERVER_URL` or the token, each panel says the console has no server to call.

**The console audit.** `console_audit` keeps every console action: the operator (the account's email and id, or self-hosted the member's principal on the cache server), the action (`tenant.suspended`, `tenant.resumed`, `tenant.quota_set`, `override.cleared`, `override.ended`, `operator.granted`, `operator.revoked`), the tenant and its organization, the state before and after (the status and `suspended_at`, or the four limits, as the server answered them), and the reason. Each action needs a reason of 1 to 500 characters. A grant or revoke has the account in its before and after, no tenant, and the actor `console`. Rows are never changed or deleted by the app, and an organization's deletion leaves them. The table has no retention: it is the record of who changed a tenant and why, so the app keeps every row for the life of the service, and a tenant's page can page back to its first row. A grant or revoke has no tenant and no page. `account_audit` has no page either. When an organization owns the tenant, its own audit log gets a row without the reason.

### The operator's word over billing

In the hosted service, billing sets an organization's tenant's limits and suspends and resumes it ([Billing](#billing)). An operator who acts on such a tenant on the console records an **override** on the organization (`billing_overrides`: the kind, what the operator set, billing's state at the time, who, when, and the reason). While an override stands, `billing.reconcile` and `billing:enforce` leave that part of the tenant alone. The rule, for each kind:

- **Status, after a resume.** An operator resumes a tenant that billing suspended, or would suspend now. The override keeps billing's reason at the time: `unpaid:<end of the grace>` or `ended:<end of the paid period>`. The app stops counting the tenant as suspended for billing, and a lapsed organization is active again, with no `delete_after` (audit row `organization.deletion_stopped`). The override ends as soon as billing asks something else: a payment ends the grace (billing then asks for an active tenant, as the operator did), a later failed payment starts another grace, or a subscription ends and its paid period is over. Billing then applies its rules from where its state is. A resume of a tenant billing does not suspend records nothing, and ends any status override.
- **Status, after a suspension.** An operator's suspension holds until an operator resumes the tenant or clears the override: no change of billing's state ends it, so billing never resumes a tenant an operator suspended.
- **Limits.** An operator sets the limits of a tenant whose limits billing sets (billing has plans). The override keeps the plan billing sets, and the app keeps the limits the server answered. It ends when the plan changes: a new subscription, a plan change in the portal, or the fall back to the default plan after an ended subscription. A renewal of the same plan does not end it.

An operator clears an override on the tenant's page, with a reason; the app then queues `billing.reconcile`, so billing applies its rules at once. An override that ends because billing's state changed is written to the console audit as `override.ended` with the actor `billing`. Both ends write `operator.override_ended` to the organization's audit log.

### The Stripe panel

With billing configured, the health page reads Stripe and says what it finds. It only reads, and changes nothing at Stripe:

- `GET /v1/webhook_endpoints`: an endpoint must point at `<APP_URL>/hooks/stripe`, be enabled, send events in the API version the app pins (`2026-06-24.dahlia`), and enable the six events the app handles (or `*`). The panel names each missing event, and the addresses of the endpoints when none is the app's.
- The account's default API version: the `Stripe-Version` Stripe answers to a request that names none (one `GET /v1/webhook_endpoints?limit=1`, the only call without the pinned version). An endpoint made without an `api_version` sends events in it.
- `GET /v1/billing_portal/configurations?is_default=true&expand[]=data.features.subscription_update.products`: the customer portal must allow plan changes, and offer each paid plan's price. Stripe leaves the portal's products out of the answer unless the request expands them; when they are still missing, the price finding is unknown, not a problem.

Each finding is OK, a problem, or unknown. A restricted key that may not read something leaves that finding unknown and names the permission to give it ("Webhook Endpoints: Read", "Customer portal: Read"); the page still works. Without billing configured the panel says so and calls nothing.
