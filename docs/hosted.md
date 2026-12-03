# The hosted service

The app in [`app/`](../app/README.md) is also the hosted service. With `HOSTED=true` it adds what a service sells: accounts first, then organizations, provisioning, the identity provider wizard and billing ([plans/hosted-product.md](plans/hosted-product.md), "Hosted features"). With `HOSTED=false`, the default and the self-hosted install, none of it exists: no route, no page and no session guard, so each of its paths is the app's 404 page. This page says what the hosted parts do, as they land.

## Accounts

An account belongs to a person of the hosted service: a name, an email and a way to log in. It is not a cache sign-in. A member signs in to a cache at `/sign-in` with the tenant's own identity provider, and that cache session (`MemberSession`) is kept apart from the account. One browser session can hold both.

| Path | What it does |
| --- | --- |
| `/sign-up` | A new account with a name, an email and a password, or through a provider. |
| `/log-in`, `POST /log-out` | Log in with the email and password, or through a provider; log out. |
| `/verify-email` | The one page an account reaches until it opens the link of its verification mail, with "send a new link". |
| `/forgot-password`, `/reset-password/{token}`, `/reset-password` | A reset link by email, and the form that sets the new password. |
| `/account` | The account's name, its password and the providers it logs in with. |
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

**Sessions.** `SESSION_DRIVER=database` and `SESSION_ENCRYPT=true`. Sign-up and log-in give the session a new id and a new CSRF token. Log-out ends the whole browser session, the cache session in it too, after asking the cache server to revoke that cache session. Every form is a CSRF-protected post.

**Throttles.** Sign-up, log-in (with the password confirmation and the provider's way back), reset requests and new verification links each have a bucket of `ACCOUNT_ATTEMPTS_PER_MINUTE` (default 10) for each client address. A refusal is the 429 page.

**Mail.** The verification and reset mails are the framework's, short and plain. Locally and in tests the `log` mailer writes them to the log. Production sets `MAIL_MAILER=resend` and `RESEND_API_KEY` in its environment.

Not yet: two-factor authentication, and deleting an account, which belongs to the organization teardown.
