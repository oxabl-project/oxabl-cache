# Identity provider spike

One app registration at an identity provider, for three uses: the app's browser sign-in (authorization code with PKCE, no client secret, CORS on the token endpoint), `oxabl-cache login` (device grant) and `oxabl-cache join` (loopback redirect, then the ID token goes to the server).

`keycloak.spec.ts` runs the three against Keycloak 26.8.2 (the image digest is in `support/keycloak.ts`), with the real cache server and the real app. Each test records what it found in `test-results/idp-spike.log`, or in `$IDP_SPIKE_RESULTS`. `zitadel.spec.ts` does the same against Zitadel v4.21.0 (see "Zitadel" below) and records in `test-results/idp-spike-zitadel.log`, or in `$IDP_SPIKE_ZITADEL_RESULTS`.

Run it from `app/`, inside `nix develop`, with `pnpm run build`, `cargo build --bins` and `scripts/build-browser-world.sh` done:

```sh
bash tests/idp-spike/run.sh                    # Keycloak, then Zitadel
bash tests/idp-spike/run.sh zitadel -g "A no"  # one spike, with Playwright arguments
```

The script runs both spikes, prints each one's exit code, and exits with the first non-zero one.

- It needs Docker, and port 443 free on `127.0.0.1`: the server fetches issuer documents on port 443 only. Docker binds the port.
- The Keycloak container is named `oxabl-idp-spike-keycloak`. The Zitadel containers are `oxabl-idp-spike-zitadel-proxy`, `-login`, `-api` and `-db`, on the network `oxabl-idp-spike-zitadel`. The run refuses to start when one of these exists, and removes its own on every exit (the Zitadel API container's anonymous volume goes with it).
- `IDP_SPIKE_DIR` names a directory for the run's files (the default is the system temporary directory).
- The cache server runs with `admin_on_public`. Test 10 starts the app in hosted mode with an operator token scoped to `tenants:read` and `tenants:write`, as the service holds it.
- The world process of `tests/browser/world` only makes the test authority, its certificate for `keycloak.localhost` and a DNS server that names it. Its fake provider is not used.
- Tests 1 to 10 run in order and share one Keycloak. The tests in "each setting of the registration is needed" remove one setting each and restore it.

| Test | Shows |
| --- | --- |
| 1 | The ID token has no group or role claim until a mapper is added; the mapped claims |
| 2 | An access policy matches `groups` and `roles` |
| 3 | The member sign-in through the app, end to end, with no CSP or Trusted Types violation |
| 4 | Without the web origin the token request fails in the browser |
| 5 | `join` with a loopback redirect and PKCE required, and an approval by a claim rule |
| 6 | `login` works while the client requires PKCE (the device grant carries S256); the session reads the caches |
| 7 | The same with PKCE not required, and the browser sign-in still works |
| 8 | A policy cannot name a claim inside an object (`realm_access.roles`) |
| 9 | A device grant with a PKCE challenge works while the client requires PKCE |
| 10 | The hosted wizard end to end: an owner with a recent confirmation picks Keycloak, registers a client from the page's values, enters issuer and client id, signs in again (`prompt=login` makes Keycloak ask for the password though a session exists), sees the preview, creates the tenant, and has a cache session; `join` and `login` then work against the new tenant |
| A to D | No redirect address, no loopback address, no device grant and a confidential client each break one flow |

## Zitadel

`zitadel.spec.ts` starts the Zitadel API, its login pages (the separate `zitadel-login` image that v4 uses), PostgreSQL and an nginx that terminates TLS with the test authority's certificate for `zitadel.localhost` and routes the login pages and the API, as the release's own compose file does with Traefik. The images are pinned by digest in `support/zitadel.ts`. The spec sets everything up through Zitadel's API, with the administrator token that the first-instance settings write: a project (with "Assert roles on authentication" On), a role, a user with a grant, an Action that sets the top-level `groups` claim, and one Native application with Authorization Code, Device Code, no Development mode, the redirect addresses `<app>/sign-in/callback` and `http://127.0.0.1/callback`, and the app's origin as an additional origin. The database is in memory.

**Zitadel's ID tokens carry several audiences.** Zitadel puts the client id of every application of the project, then the project's id, in `aud`, and the client the token is for in `azp`. The cache server, the CLI and the owner take such a token when `azp` is the client id they expect (docs/security.md, "Audience and `azp`"), so every test runs against the code of the repository. The run sets the tenant's sign-in with the Native application's first token before test 1. Test 4 shows the rule that stops the attack: a token for another application of the same project holds this client id in `aud`, and the server refuses it because its `azp` names the other application.

The app's origin in these runs is a loopback `http` address. The hosted app's address is `https`; test 6 registers one and checks that a Native application takes it without Development mode.

| Test | Shows |
| --- | --- |
| 1 | The ID token has no `groups` and no `jti` until the action is added; the action's claim; the subject is the user's id |
| 2 | Zitadel's own roles claim (`urn:zitadel:iam:org:project:roles`) is an object, which an access policy cannot name |
| 3 | `aud` lists every client id of the project and the project id; `azp` names the client; `sub` is the same at a Native and a User Agent application of one project; the issuer has no trailing slash |
| 4 | A token for another application of the project holds this client id in `aud`, with `azp` naming the other application: the server refuses it as proof of the sign-in (403) and as a member sign-in (401); a token whose `azp` is the client id proves the sign-in (204) |
| 5 | Which loopback redirect addresses a Native application accepts: no port with Development mode off accepts any port, any loopback host and either scheme, but only its own path; a port glob and the Keycloak form `http://127.0.0.1/*` need Development mode and match only their own shape |
| 6 | A Native application takes an `https` redirect address and the loopback address without Development mode |
| 7 | The device grant works with and without a PKCE challenge; the authorization endpoint does not require PKCE |
| 8 | The token endpoint, the key set and the discovery document answer a browser at any origin |
| 9 | An access policy matches the `groups` claim (the role key, no leading slash) |
| 10 | The member sign-in through the app, end to end, with no CSP or Trusted Types violation |
| 11 | `join` with the loopback address, and an approval by a claim rule |
| 12 | `login` by device grant; the session reads the caches |
| 13 | The hosted wizard end to end, with the "Another OpenID Connect provider" panel's values: owner re-authentication (`prompt=login`), preview, tenant, `join` and `login` against the new tenant |
| A to E | No Device Code (Zitadel starts the device request, then the token endpoint answers `unauthorized_client`), no loopback address, no app redirect address, a different additional origin (changes nothing), and the project not asserting roles (no `groups` claim) |
| F to H | The same removals seen from the browser sign-in, `join` and `login` |
