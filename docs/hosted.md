# The hosted service

The app in [`app/`](../app/README.md) is also the hosted service. With `HOSTED=true` it adds what a service sells: accounts first, then organizations, provisioning, the identity provider wizard and billing ([plans/hosted-product.md](plans/hosted-product.md), "Hosted features"). With `HOSTED=false`, the default and the self-hosted install, none of it exists: no route, no page and no session guard, so each of its paths is the app's 404 page. This page says what the hosted parts do, as they land.

## Accounts

An account belongs to a person of the hosted service: a name, an email and a way to log in. It is not a cache sign-in. A member signs in to a cache on an organization's pages (`/orgs/{org}/sign-in`, see [Organizations](#organizations)) with the identity provider of the organization's tenant, and that cache session (`MemberSession`) is kept apart from the account. One browser session holds the account and one cache session for each organization.

| Path | What it does |
| --- | --- |
| `/sign-up` | A new account with a name, an email and a password, or through a provider. |
| `/log-in`, `POST /log-out` | Log in with the email and password, or through a provider; log out. |
| `/verify-email` | The one page an account reaches until it opens the link of its verification mail, with "send a new link". |
| `/forgot-password`, `/reset-password/{token}`, `/reset-password` | A reset link by email, and the form that sets the new password. |
| `/account` | The account's name, its password, the providers it logs in with and its organizations. |
| `/confirm-password` | A re-authentication for the actions that need one. |
| `/auth/{provider}/redirect`, `/auth/{provider}/callback` | Social login with Google, GitHub or Microsoft. |

**Passwords** have at least 12 characters and are hashed with bcrypt (`BCRYPT_ROUNDS`). The framework has no check against breached or common passwords, and the service calls no outside one. A wrong email and a wrong password get the same answer.

**Email verification.** Sign-up sends a signed link that works for 60 minutes, for the account's current address only. Until it is opened, the account logs in but reaches only `/verify-email` and log-out. A changed or expired link, or another account's, verifies nothing; opening a used link again does nothing more.

**Password reset.** The answer to a reset request is the same whether or not an account has the email, and a second request within a minute sends nothing. The token is single-use, works for 60 minutes and is stored only as an HMAC (the framework's password broker, in the cache store). Opening the link puts the token in the encrypted session and moves the browser to `/reset-password`, so no page, prop or later address carries it. A reset ends every session of the account; the person then logs in with the new password. A password change on `/account` asks for the current password and ends the account's other sessions.

**Social login.** The app runs the OAuth 2.0 authorization code flow on the server, with `state` and PKCE (S256), through the framework's social login. The providers' addresses are fixed in its drivers (`GITHUB_URL` and `MICROSOFT_TENANT` are the deployment's choice, never a request's). A provider is offered only when both `<PROVIDER>_CLIENT_ID` and `<PROVIDER>_CLIENT_SECRET` are set; register `<APP_URL>/auth/<provider>/callback` with it. For Microsoft work and school accounts, add the `xms_edov` optional claim to the ID token, or their email is not counted as verified.

- `social_accounts` binds a provider's subject (its stable id for the person) to one account. A bound subject logs in to its account, whatever email the provider now sends.
- A subject that is not bound makes a new account only when the provider marks the email verified and no account has that email. When one does, the log-in is refused with a message to log in to that account and link the provider from `/account`. An email is never enough to link an account, and an email the provider does not mark verified is trusted for nothing.
- Linking and unlinking a provider happen on `/account`, after a re-authentication. One provider identity links to one account, and an account links one identity of each provider. The last way to log in (no password and one provider) cannot be unlinked.

**Re-authentication.** `/confirm-password` takes the password, or for an account without one a fresh log-in with a provider linked to it (Google and Microsoft are asked to sign the person in again; GitHub has no such parameter). It lasts ten minutes, for that account only. The `require_recent_auth` middleware (`app/src/hosted/accounts/recent.rs`) guards the routes that need it and sends the person to `/confirm-password` otherwise.

**Sessions.** `SESSION_DRIVER=database` and `SESSION_ENCRYPT=true`. Sign-up and log-in give the session a new id and a new CSRF token. Log-out ends the whole browser session, every organization's cache session in it too, after asking the cache server to revoke each one. Every form is a CSRF-protected post.

**Throttles.** Sign-up, log-in (with the password confirmation and the provider's way back), reset requests, new verification links and invitation links each have a bucket of `ACCOUNT_ATTEMPTS_PER_MINUTE` (default 10) for each client address. A refusal is the 429 page.

**Mail.** The verification and reset mails are the framework's, short and plain. Locally and in tests the `log` mailer writes them to the log. Production sets `MAIL_MAILER=resend` and `RESEND_API_KEY` in its environment.

Not yet: two-factor authentication, and deleting an account, which belongs to the organization teardown.

## Organizations

An organization is what will own one tenant of the cache server. A verified account makes one with a display name at `/orgs/create` and becomes its owner. Each organization has a random public id, `o_` and 26 lowercase base32 characters, which is its address (`/orgs/{id}`) and will be its tenant's name on the cache server (the server needs a name that is not empty and is unique). Its `tenant_id` stays empty until the tenant is provisioned; until then its cache pages say that the identity provider is not set up yet, and that an owner or an admin sets it up.

| Path | What it does |
| --- | --- |
| `/orgs` | The account's organizations. A person in one goes straight to it; in several, picks one; in none, may make one. |
| `/orgs/create`, `POST /orgs` | A new organization, with the account as its owner. |
| `/orgs/{org}` | The organization's home: whether its caches can be reached yet, and the account's role. |
| `/orgs/{org}/members` | The members and their roles; a role changed, a member removed, leaving. |
| `/orgs/{org}/invitations` | A new invitation by email with a role, and the invitations not accepted yet, each with resend and revoke. |
| `/orgs/{org}/audit-log` | What was done in the organization, newest first (the last 200 actions). |
| `/invitations/{token}`, `/invitation` | The mailed link, and the page that shows the invitation and accepts it. |
| `/orgs/{org}/sign-in`, `/caches`, `/caches/{cache}`, `/settings/sign-in`, `DELETE /orgs/{org}/session` | The member's cache pages and sign-out, as a self-hosted install has them at the root. |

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
| Set up the identity provider (later) | yes | yes | no | no |

The organization keeps at least one owner: the last owner cannot leave, be removed or be demoted. The handler counts the owners inside the change's transaction, after it writes the organization's row, so two changes at once cannot each count the other owner. Billing reaches the billing pages when they come. Deleting an organization is the owner's, with the teardown.

**The roles grant nothing on the cache server.** They are the app's own. Who reads, writes or administers a cache is decided by the tenant's identity provider, its access policies and its grants; a tenant admin there is bound through the identity provider ([plans/hosted-product.md](plans/hosted-product.md), D8). The members page says so.

**Invitations.** An owner or an admin invites an email with a role. The mail carries a link to `/invitations/{token}`: 43 letters and digits (256 bits), stored only as its SHA-256. A link works once, for seven days, until it is revoked or a resend replaces it (a resend mails a new link and the old one stops working). At most 50 invitations wait in one organization, and one account sends at most `INVITATIONS_PER_HOUR` (default 20) invitations and resends an hour, from any address. An email that belongs to a member, or that has an invitation waiting, is not invited again.

Opening the link puts the token in the encrypted session and moves the browser to `/invitation`, so no page, prop or later address carries it. A guest logs in or signs up first and comes back. Accepting needs a logged-in account whose verified email is the invited one, compared without case. Anyone else learns only which email the invitation is for, never the organization. A changed, used, revoked, replaced or expired link gets the same answer. The acceptance marks the invitation used only while it is still open, in the same transaction as the membership, so it works once. An accepted invitation never changes the role of someone who is already a member.

**Each organization's cache session.** In the hosted service the member's pages are an organization's, under `/orgs/{org}`, and the root has none. The cache session is kept in the person's session for each organization apart (`org_members.{id}`), and the tenant is always the organization's: a tenant named in the address or the request is ignored, a sign-in started for one organization finishes only at that organization's callback, and a cache session for a tenant that is no longer the organization's is dropped. The identity provider sends the browser back to `<APP_URL>/orgs/{id}/sign-in/callback`, which the organization's app registration names. Each organization's page policy (`connect-src`) follows its tenant's identity provider, and a visit into an organization is a full page load.

Signing out of a cache (`DELETE /orgs/{org}/session`) revokes that cache session on the server, forgets it and the organization's pending checks, and gives the browser session a new id; the account stays logged in and the other organizations' cache sessions stay. A 401 from the cache server drops only that organization's cache session. Logging out of the account ends everything.

**Audit log.** `audit_log` keeps the organization, the actor, the action, the target (an email, or the organization's name) and the time, with small JSON details that never hold a token: `organization.created`, `invitation.sent`, `invitation.resent`, `invitation.revoked`, `invitation.accepted`, `member.role_changed`, `member.removed` and `member.left`. An owner and an admin read it at `/orgs/{org}/audit-log`. The rows go with their organization.

The tables are `organizations` (public id, name, `tenant_id`), `memberships`, `invitations` and `audit_log`. Like `users`, they are made in both modes and stay empty self-hosted.

