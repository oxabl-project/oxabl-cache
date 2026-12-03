# Dashboard

The cache server serves no web pages. The dashboard is the separate app in [`app/`](../app/README.md) (Laravel for Rust, Inertia, React). It is a client of the server: it calls `/v1` with the signed-in member's session token. The headless edition (the server, the CLI, the admin CLI and the desktop app) has no dashboard. The full product adds the app next to the same server. The server's configuration and metadata do not change.

[app/README.md](../app/README.md) says what each page shows and changes, how sign-in, the owner key and the page lock-down work, how to run the app and its tests, and how to build its image. [app/AGENTS.md](../app/AGENTS.md) holds the look and the conventions.

A server config that still has a `[dashboard]` section fails to load, and a Helm values file that still sets `dashboard.*` fails to render. Both messages point to the app. [operations.md](operations.md) says what to change.

## What the identity provider needs

The app is a public OIDC client. It uses the authorization code flow with PKCE (S256), `state` and `nonce`. The browser reads the provider's discovery document and posts the code to the token endpoint itself. The app keeps `state` and `nonce` in its session.

- A public client whose id is the `client_id` of the tenant's login configuration (`GET /v1/auth/login-config`, by default `oxabl-cache:<tenant>`, the audience the exchange requires), with the authorization code flow and PKCE.
- The redirect address `<app>/sign-in/callback`, where `<app>` is the app's own address (`APP_URL`), not the server's.
- The app's origin allowed for cross-origin calls (CORS, "web origins" in Keycloak) on the token endpoint, because the browser posts the code to it.
- The `nonce` in the ID token. A provider that drops it makes every sign-in fail the nonce check.

The discovery document's `authorization_endpoint` and `token_endpoint` must be `https` addresses. A loopback `http` address is also accepted, for a provider on the same machine.
