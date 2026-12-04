# Identity provider spike

One app registration at an identity provider, for three uses: the app's browser sign-in (authorization code with PKCE, no client secret, CORS on the token endpoint), `oxabl-cache login` (device grant) and `oxabl-cache join` (loopback redirect, then the ID token goes to the server).

`keycloak.spec.ts` runs the three against Keycloak 26.8.2 (the image digest is in `support/keycloak.ts`), with the real cache server and the real app. Each test records what it found in `test-results/idp-spike.log`, or in `$IDP_SPIKE_RESULTS`.

Run it from `app/`, inside `nix develop`, with `pnpm run build`, `cargo build --bins` and `scripts/build-browser-world.sh` done:

```sh
bash tests/idp-spike/run.sh
```

- It needs Docker, and port 443 free on `127.0.0.1`: the server fetches issuer documents on port 443 only. Docker binds the port.
- The Keycloak container is named `oxabl-idp-spike-keycloak`. The run refuses to start when a container of that name exists, and removes its own container at the end.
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
