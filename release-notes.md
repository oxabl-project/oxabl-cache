:robot: I have created a release *beep* *boop*
---


<details><summary>oxabl-cache-desktop: 0.2.0</summary>

## [0.2.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-desktop-v0.1.0...oxabl-cache-desktop-v0.2.0) (2026-12-05)


### Features

* **app:** accounts, organizations and the identity provider wizard for the hosted service ([cbcf0fe](https://github.com/oxabl-project/oxabl-cache/commit/cbcf0fe6ef97be52c9bc5e1043c676a93d210619))
* **cli:** `approve` verifies join requests and admits devices by group ([01dd101](https://github.com/oxabl-project/oxabl-cache/commit/01dd1018597c2f8d43eac201847e52a280a3273b))
* **client:** several client ids per tenant sign-in in the client, the CLI and the desktop app ([2a1caef](https://github.com/oxabl-project/oxabl-cache/commit/2a1caef772f238a1bdd4e88efbc5f425d6ce2b35))
* dashboard-first onboarding with sign-in, join requests and in-browser approval ([099b5b7](https://github.com/oxabl-project/oxabl-cache/commit/099b5b748863734ce1109b400ceacb00a7b70377))
* **oidc:** accept an ID token with several audiences when azp names the client ([4fd091a](https://github.com/oxabl-project/oxabl-cache/commit/4fd091a7ef4f929041a753dc45bcedd9b4cdd8d4))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
</details>

<details><summary>oxabl-cache-app: 0.2.0</summary>

## [0.2.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-app-v0.1.0...oxabl-cache-app-v0.2.0) (2026-12-05)


### Features

* **app:** accounts and social login for the hosted service ([b22a65b](https://github.com/oxabl-project/oxabl-cache/commit/b22a65b9c06c75398b8e0abd5e7e75ab8387b647))
* **app:** accounts, organizations and the identity provider wizard for the hosted service ([cbcf0fe](https://github.com/oxabl-project/oxabl-cache/commit/cbcf0fe6ef97be52c9bc5e1043c676a93d210619))
* **app:** add a Laravel for Rust web app starter ([08a78c1](https://github.com/oxabl-project/oxabl-cache/commit/08a78c1b372d01d6f0073dec492f39b429b2978e))
* **app:** add the operator console, with its role checks and the override of billing ([df9e8e0](https://github.com/oxabl-project/oxabl-cache/commit/df9e8e063fb170eb4e2c1421d6a00602035bc193))
* **app:** add the typed cache server client, cache.toml and AppMode ([a9af56c](https://github.com/oxabl-project/oxabl-cache/commit/a9af56cec241d5f17b9c3dd9befdcbfc85f19bfe))
* **app:** adopt the tenant an earlier request made for the organization ([ffec6d3](https://github.com/oxabl-project/oxabl-cache/commit/ffec6d3c5e50296aff4c230693d5763c26ce8b7c))
* **app:** bill organizations with Stripe and apply the billing rules ([3f47407](https://github.com/oxabl-project/oxabl-cache/commit/3f47407c99f583f1d8de34eaaf6aee7ed55f46a6))
* **app:** give build files their own policy and check the worker bundle ([e75de4b](https://github.com/oxabl-project/oxabl-cache/commit/e75de4b3c4d76d57f5c4b97438c4938dc1ea6271))
* **app:** lock pages down with a strict CSP and run the owner worker ([e1f5e4a](https://github.com/oxabl-project/oxabl-cache/commit/e1f5e4afe0d7802e9570fb3d75dfc1d572fdb1ac))
* **app:** need a fresh cache session for a self-hosted console write ([79478c3](https://github.com/oxabl-project/oxabl-cache/commit/79478c334e6aecd95821b895f2f992025ef5e59a))
* **app:** notices, usage, teardown and Stripe billing for the hosted product ([0565934](https://github.com/oxabl-project/oxabl-cache/commit/05659343a317edd51216fde2080b5e99d37946f4))
* **app:** operator console for hosted and self-hosted installs ([aaace1d](https://github.com/oxabl-project/oxabl-cache/commit/aaace1d84b59299f7873084e9c0e29fb6afa68f0))
* **app:** organizations, roles, invitations and a cache session for each organization ([6d1c02e](https://github.com/oxabl-project/oxabl-cache/commit/6d1c02e4c2e0409d1eb1367de18074acb36fd7c4))
* **app:** pin Stripe's API version and refuse events of the other mode ([3ed2278](https://github.com/oxabl-project/oxabl-cache/commit/3ed2278b1c6aecd8bce817d3e443a13cb0f100bd))
* **app:** reach each issuer's own token endpoint and key set from the settings page ([fdf57ca](https://github.com/oxabl-project/oxabl-cache/commit/fdf57cafee75891dffc1a6133058397ff7708768))
* **app:** read usage daily, delete organizations and sweep their tenants ([6565fe0](https://github.com/oxabl-project/oxabl-cache/commit/6565fe0c5440e622dc7b077f0c29f2e0784e9ea2))
* **app:** say Zitadel works and name how a pending client id is proven ([fcb8a88](https://github.com/oxabl-project/oxabl-cache/commit/fcb8a8866a00d3c6fbe2d81329fb06685ac2d91d))
* **app:** serve GET /v1/me and a caches page from the core ([6605e82](https://github.com/oxabl-project/oxabl-cache/commit/6605e82846f69e0a29997c53c7092121cad9917d))
* **app:** several client ids per tenant sign-in ([903bbab](https://github.com/oxabl-project/oxabl-cache/commit/903bbab308950f0d4e75494768554c7258f0876c))
* **app:** sign members in through the tenant's identity provider ([20bef29](https://github.com/oxabl-project/oxabl-cache/commit/20bef29e4bcd951829a00f25e7cc06a91a62ad67))
* **app:** sign-in settings page, with a proven sign-in pair ([b81d9a4](https://github.com/oxabl-project/oxabl-cache/commit/b81d9a41d8b1e6e776dc169e0c0f8ac8cfd8c767))
* **app:** the cache page ([d07ff62](https://github.com/oxabl-project/oxabl-cache/commit/d07ff62db20a88029f4c8e5360cd3763e64cba21))
* **app:** the identity provider wizard creates an organization's tenant ([e4f4064](https://github.com/oxabl-project/oxabl-cache/commit/e4f406420f87e6165490f3fc1938b2f1bba29c7f))
* **app:** the owner key in the browser: vault, approvals, re-pin ([ece6c64](https://github.com/oxabl-project/oxabl-cache/commit/ece6c64a195efc47a47bf7c86516b579b992e308))
* **app:** theme the chrome with the oxabl.org look ([1a4ef42](https://github.com/oxabl-project/oxabl-cache/commit/1a4ef422b7004b7c43eb4bb1e89bbcf666446ae4))
* **app:** turn the cache server's events into notices by mail ([620a39c](https://github.com/oxabl-project/oxabl-cache/commit/620a39cd8f878ae561d90f4a0412d9fea47caee7))
* **app:** withhold the server's client id from cache.toml while the vault's pin differs ([42fe980](https://github.com/oxabl-project/oxabl-cache/commit/42fe9801e85d190bf899fef9da13d70768690e17))
* **deploy:** add the app's container image ([bc2b917](https://github.com/oxabl-project/oxabl-cache/commit/bc2b917d54b6f68f744888c4ccda292ce7471119))
* **server:** several client ids per tenant sign-in ([ece119c](https://github.com/oxabl-project/oxabl-cache/commit/ece119cac15176d9c4f06d3bf48604521796afcd))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))


### Bug Fixes

* **app:** ask the browser for no icon ([b9b98f4](https://github.com/oxabl-project/oxabl-cache/commit/b9b98f4a054d7566cac7d1ce9ee11e714f9adfec))
* **app:** build each checkout into its own target, and count passphrase words with hyphens ([e076b2b](https://github.com/oxabl-project/oxabl-cache/commit/e076b2b3f73b7f164525585a9377ba69b26ff114))
* **app:** check extra connect origins and tighten the spike's worker ([ae430b4](https://github.com/oxabl-project/oxabl-cache/commit/ae430b478c67f6964e2ca9e958bf2c223d9dbe60))
* **app:** expand the portal's products in the Stripe panel's read ([af2e9ed](https://github.com/oxabl-project/oxabl-cache/commit/af2e9ed24e06249b52029f6891d53be993e3d25a))
* **app:** keep a subscription's own event after its Checkout session's ([928ae50](https://github.com/oxabl-project/oxabl-cache/commit/928ae50ad2354c95c4be59c6a819de8e3331f54a))
* **app:** keep the account pages in the look and their props apart ([7cf645e](https://github.com/oxabl-project/oxabl-cache/commit/7cf645ee4b8cbc07e8a3f0bd4c76a5ef5843b527))
* **app:** let vp dev load under the page policy ([ff9f53e](https://github.com/oxabl-project/oxabl-cache/commit/ff9f53e09133bc184c9c33988cbc71c301d911d4))
* **app:** listen on the platform's PORT without a launcher ([28d3599](https://github.com/oxabl-project/oxabl-cache/commit/28d359920a5471732728802416be53f3bb6a2fde))
</details>

<details><summary>oxabl-cache-admin: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-admin-v0.3.0...oxabl-cache-admin-v0.4.0) (2026-12-05)


### Features

* **admin:** create, list and revoke operator tokens ([85ba168](https://github.com/oxabl-project/oxabl-cache/commit/85ba1684b4daf2a6b7bbeaca761e565c41284372))
* **admin:** operator command line for tenants, tokens, usage export, scrub and health ([eefd0f3](https://github.com/oxabl-project/oxabl-cache/commit/eefd0f37f9d23e51349820df7ff6f17abb575783))
* **core:** delete caches and tenants with a tombstone and a batched, resumable teardown ([958a2ea](https://github.com/oxabl-project/oxabl-cache/commit/958a2ea07fa1606233016bb563b2f1c6ddf7480d))
* **meta-postgres:** statement and idle-in-transaction timeouts as [metadata] keys ([5532e56](https://github.com/oxabl-project/oxabl-cache/commit/5532e56fc646ba10787bc97676a3a1581f848540))
* probes, migrate with packs, Kubernetes secret modes, store readiness and a grace floor ([5a578bb](https://github.com/oxabl-project/oxabl-cache/commit/5a578bb7bbcaff3884acaaa616126598ac989a2e))
* **server:** online SQLite backup and the SQLite to Postgres migration ([3ea2d76](https://github.com/oxabl-project/oxabl-cache/commit/3ea2d76d4b5af0cf7611b5f616f896425f6f8f1f))
* **server:** refuse a gc.grace that does not outlast server.url_lifetime ([c41b8c5](https://github.com/oxabl-project/oxabl-cache/commit/c41b8c509eab64f7a378b5d6081aed8dffd8a502))
* **server:** scoped operator tokens, a tenant born with its first admin, the delete hold and the dispute route ([fc42d3f](https://github.com/oxabl-project/oxabl-cache/commit/fc42d3fc31e594f0ba676f90c883b5cd1f534241))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))


### Bug Fixes

* **admin:** the global --json makes usage export JSON and conflicts with --format csv ([89d287b](https://github.com/oxabl-project/oxabl-cache/commit/89d287b19084eed4a7df489616f03b80656daf3e))
* fail closed where the CLIs reported success for nothing ([393c2b2](https://github.com/oxabl-project/oxabl-cache/commit/393c2b2f488d5a8c7197d42d958dae3f07a03379))
* **server:** a signed URL never lives shorter than its configured lifetime ([ebc6f5a](https://github.com/oxabl-project/oxabl-cache/commit/ebc6f5a81f45bc0b204e0164a5bc230c55ab3449))
* **server:** a signed URL never lives shorter than its configured lifetime ([8ad705c](https://github.com/oxabl-project/oxabl-cache/commit/8ad705c2c6b40212b0984cc101bdf4d26d75ccb7))
* **server:** scrubbing a cache that does not exist is refused instead of reporting it clean ([4464e31](https://github.com/oxabl-project/oxabl-cache/commit/4464e31ad849cf3a0a6436a4f2262851c1e1885b))
</details>

<details><summary>oxabl-cache-app-browser-world: 0.1.0</summary>

## [0.1.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-app-browser-world-v0.0.1...oxabl-cache-app-browser-world-v0.1.0) (2026-12-05)


### Features

* **app:** accounts, organizations and the identity provider wizard for the hosted service ([cbcf0fe](https://github.com/oxabl-project/oxabl-cache/commit/cbcf0fe6ef97be52c9bc5e1043c676a93d210619))
* **app:** reach each issuer's own token endpoint and key set from the settings page ([fdf57ca](https://github.com/oxabl-project/oxabl-cache/commit/fdf57cafee75891dffc1a6133058397ff7708768))
* **app:** several client ids per tenant sign-in ([903bbab](https://github.com/oxabl-project/oxabl-cache/commit/903bbab308950f0d4e75494768554c7258f0876c))
* **app:** sign members in through the tenant's identity provider ([20bef29](https://github.com/oxabl-project/oxabl-cache/commit/20bef29e4bcd951829a00f25e7cc06a91a62ad67))
* **app:** sign-in settings page, with a proven sign-in pair ([b81d9a4](https://github.com/oxabl-project/oxabl-cache/commit/b81d9a41d8b1e6e776dc169e0c0f8ac8cfd8c767))
* **app:** the cache page ([d07ff62](https://github.com/oxabl-project/oxabl-cache/commit/d07ff62db20a88029f4c8e5360cd3763e64cba21))
* **app:** the owner key in the browser: vault, approvals, re-pin ([ece6c64](https://github.com/oxabl-project/oxabl-cache/commit/ece6c64a195efc47a47bf7c86516b579b992e308))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))
</details>

<details><summary>oxabl-cache-cli: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-cli-v0.3.0...oxabl-cache-cli-v0.4.0) (2026-12-05)


### Features

* **app:** accounts, organizations and the identity provider wizard for the hosted service ([cbcf0fe](https://github.com/oxabl-project/oxabl-cache/commit/cbcf0fe6ef97be52c9bc5e1043c676a93d210619))
* **cache:** verify samples the cache without a key file ([90c9752](https://github.com/oxabl-project/oxabl-cache/commit/90c975205cd9ec528b12bee3b4c9d88b0a1cf6bf))
* **cli:** `approve` verifies join requests and admits devices by group ([01dd101](https://github.com/oxabl-project/oxabl-cache/commit/01dd1018597c2f8d43eac201847e52a280a3273b))
* **cli:** `join` makes the identity, signs in through the browser and asks to join ([c767024](https://github.com/oxabl-project/oxabl-cache/commit/c76702450d6b5b2d6e23e7376b3efc5bfad1999e))
* **cli:** `owner vault` keeps the owner key on the server for the dashboard ([f44d72e](https://github.com/oxabl-project/oxabl-cache/commit/f44d72e4e6c232de518cd14cd918b2efb7ec2e5a))
* **client:** `login` with no arguments, from a committed [login] table ([eae655a](https://github.com/oxabl-project/oxabl-cache/commit/eae655a1a132e4efc388c22ffcb09748fd73a3a2))
* **client:** a bounded failure log that status shows ([dd39662](https://github.com/oxabl-project/oxabl-cache/commit/dd39662b8768334a77ed513d911491261d26d3c6))
* **client:** owner, login, identity, status and dictionary APIs for the member command line ([f1c3d5c](https://github.com/oxabl-project/oxabl-cache/commit/f1c3d5c1f1029ab8c13dd3ab70c4a3f155bd994b))
* **client:** per-issuer audiences and a vault that pins the client id ([3e2ddbe](https://github.com/oxabl-project/oxabl-cache/commit/3e2ddbe8470463848c6a349fb38b4b1e416f5ef8))
* **client:** send PKCE S256 and profile scopes on the device grant ([5ef8139](https://github.com/oxabl-project/oxabl-cache/commit/5ef81391b8232b1a912a0d1075c7ab6d0b1488b2))
* **client:** several client ids per tenant sign-in in the client, the CLI and the desktop app ([2a1caef](https://github.com/oxabl-project/oxabl-cache/commit/2a1caef772f238a1bdd4e88efbc5f425d6ce2b35))
* **cli:** invite, and identity remember and forget ([e854f0f](https://github.com/oxabl-project/oxabl-cache/commit/e854f0f8d40a101e6439b61b5b5ed561dc2dc93c))
* **cli:** onboard a CI system in one command and manage tenant tokens ([1bdcfa4](https://github.com/oxabl-project/oxabl-cache/commit/1bdcfa4589bf7df685820e475e835e05c697d807))
* **cli:** onboard a CI system in one command and manage tenant tokens ([7936a6b](https://github.com/oxabl-project/oxabl-cache/commit/7936a6b222ceafeedddb081f47ca033fdbd5cc83))
* **cli:** secrets from the environment as the library reads them ([d501db7](https://github.com/oxabl-project/oxabl-cache/commit/d501db7e70f8155ffb7dd787705e1ef728aba0c9))
* **cli:** tenant, join-requests and cache-toml commands ([69d30a6](https://github.com/oxabl-project/oxabl-cache/commit/69d30a67aa24a452cde5f9042e66f1620c6cc025))
* **cli:** the oxabl-cache member command line ([4ef2af4](https://github.com/oxabl-project/oxabl-cache/commit/4ef2af452bb42f3069529472eec75c39ad7f2fa0))
* **cli:** the oxabl-cache member command line ([8dd1646](https://github.com/oxabl-project/oxabl-cache/commit/8dd16460993d3801e037d9efa8fed13381eab3aa))
* **cli:** webhook list, add, enable and remove, and the required claim in sign-in show ([7742cb6](https://github.com/oxabl-project/oxabl-cache/commit/7742cb6e96c5da477752b1c0fe703720ca78a7c2))
* dashboard-first onboarding with sign-in, join requests and in-browser approval ([099b5b7](https://github.com/oxabl-project/oxabl-cache/commit/099b5b748863734ce1109b400ceacb00a7b70377))
* **desktop:** join with an access token when the organisation has no sign-in ([71c997d](https://github.com/oxabl-project/oxabl-cache/commit/71c997d79f9abcc92139fc88c928c76d1cfee21a))
* **desktop:** Oxabl Cache for the desktop, with team telemetry, invites and the keyring ([3791edd](https://github.com/oxabl-project/oxabl-cache/commit/3791edd046d4a7036564ad0438a7114761f19a87))
* **oidc:** accept an ID token with several audiences when azp names the client ([4fd091a](https://github.com/oxabl-project/oxabl-cache/commit/4fd091a7ef4f929041a753dc45bcedd9b4cdd8d4))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))
* verify by sample, a failure log in status, and CLI secrets from the environment ([d4a2822](https://github.com/oxabl-project/oxabl-cache/commit/d4a2822c54fcfcada00956cb6d6a04ad58c6e5e2))


### Bug Fixes

* **client:** an unreachable identity provider names the URL and the reason ([c37d9f4](https://github.com/oxabl-project/oxabl-cache/commit/c37d9f46d74545995bfdcc84a9a08e5b601f6556))
* **cli:** the member command line fails closed until it is implemented ([e335389](https://github.com/oxabl-project/oxabl-cache/commit/e335389b6aadd8f6d9cbb1661f6c7b7872a2ab1d))
* fail closed where the CLIs reported success for nothing ([393c2b2](https://github.com/oxabl-project/oxabl-cache/commit/393c2b2f488d5a8c7197d42d958dae3f07a03379))
</details>

<details><summary>oxabl-cache-client: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-client-v0.3.0...oxabl-cache-client-v0.4.0) (2026-12-05)


### Features

* **app:** accounts, organizations and the identity provider wizard for the hosted service ([cbcf0fe](https://github.com/oxabl-project/oxabl-cache/commit/cbcf0fe6ef97be52c9bc5e1043c676a93d210619))
* **cli:** `approve` verifies join requests and admits devices by group ([01dd101](https://github.com/oxabl-project/oxabl-cache/commit/01dd1018597c2f8d43eac201847e52a280a3273b))
* **cli:** `join` makes the identity, signs in through the browser and asks to join ([c767024](https://github.com/oxabl-project/oxabl-cache/commit/c76702450d6b5b2d6e23e7376b3efc5bfad1999e))
* **cli:** `owner vault` keeps the owner key on the server for the dashboard ([f44d72e](https://github.com/oxabl-project/oxabl-cache/commit/f44d72e4e6c232de518cd14cd918b2efb7ec2e5a))
* **client:** `login` with no arguments, from a committed [login] table ([eae655a](https://github.com/oxabl-project/oxabl-cache/commit/eae655a1a132e4efc388c22ffcb09748fd73a3a2))
* **client:** per-issuer audiences and a vault that pins the client id ([3e2ddbe](https://github.com/oxabl-project/oxabl-cache/commit/3e2ddbe8470463848c6a349fb38b4b1e416f5ef8))
* **client:** send PKCE S256 and profile scopes on the device grant ([5ef8139](https://github.com/oxabl-project/oxabl-cache/commit/5ef81391b8232b1a912a0d1075c7ab6d0b1488b2))
* **client:** several client ids per tenant sign-in in the client, the CLI and the desktop app ([2a1caef](https://github.com/oxabl-project/oxabl-cache/commit/2a1caef772f238a1bdd4e88efbc5f425d6ce2b35))
* **client:** tenant issuers, sign-in, access policies, cache.toml and join request reads ([09ab977](https://github.com/oxabl-project/oxabl-cache/commit/09ab9776232bcc4848c0955d156740956e990951))
* **client:** webhook administration, and the required claim by its code ([5c2a0b1](https://github.com/oxabl-project/oxabl-cache/commit/5c2a0b17044bce01ee7ea4733524534e40374681))
* **crypto:** owner vault, shared join approval and a WebAssembly build ([19b8593](https://github.com/oxabl-project/oxabl-cache/commit/19b85933f8d4de9539d9b2b8c0c73292ff5639a5))
* dashboard-first onboarding with sign-in, join requests and in-browser approval ([099b5b7](https://github.com/oxabl-project/oxabl-cache/commit/099b5b748863734ce1109b400ceacb00a7b70377))
* **oidc:** accept an ID token with several audiences when azp names the client ([4fd091a](https://github.com/oxabl-project/oxabl-cache/commit/4fd091a7ef4f929041a753dc45bcedd9b4cdd8d4))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))


### Bug Fixes

* **client:** an unreachable identity provider names the URL and the reason ([c37d9f4](https://github.com/oxabl-project/oxabl-cache/commit/c37d9f46d74545995bfdcc84a9a08e5b601f6556))


### Dependencies

* The following workspace dependencies were updated
  * dependencies
    * oxabl-cache-crypto bumped from 0.3.0 to 0.4.0
    * oxabl-cache-format bumped from 0.3.0 to 0.4.0
</details>

<details><summary>oxabl-cache-core: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-core-v0.3.0...oxabl-cache-core-v0.4.0) (2026-12-05)


### Features

* **admin:** create, list and revoke operator tokens ([85ba168](https://github.com/oxabl-project/oxabl-cache/commit/85ba1684b4daf2a6b7bbeaca761e565c41284372))
* **cache:** verify samples the cache without a key file ([90c9752](https://github.com/oxabl-project/oxabl-cache/commit/90c975205cd9ec528b12bee3b4c9d88b0a1cf6bf))
* **core:** batch segment and entry inserts in one round trip ([7d31874](https://github.com/oxabl-project/oxabl-cache/commit/7d31874605256cd39449aec608522d3f95509d3b))
* **core:** delete caches and tenants with a tombstone and a batched, resumable teardown ([958a2ea](https://github.com/oxabl-project/oxabl-cache/commit/958a2ea07fa1606233016bb563b2f1c6ddf7480d))
* **core:** domain, use cases and ports with SQLite and filesystem adapters ([0da3948](https://github.com/oxabl-project/oxabl-cache/commit/0da3948ba2eb4098ca398f9e531e88fc1945f35e))
* **core:** object route checks and a typed error for a missing URL key ([35c46cc](https://github.com/oxabl-project/oxabl-cache/commit/35c46ccb1328264c99c6e123017d4fbe5a19c923))
* **core:** operator tokens, tenant listings, first roster at epoch 1, reclaimable bytes without framing ([3af2fe9](https://github.com/oxabl-project/oxabl-cache/commit/3af2fe9ae24975033cfbf20cbcbd14d80aa55ef3))
* **core:** reserve requires sha256 where the store verifies checksums ([ddec0e3](https://github.com/oxabl-project/oxabl-cache/commit/ddec0e36412d3dabc3a309e10a6a62f4e060d9cb))
* dashboard-first onboarding with sign-in, join requests and in-browser approval ([099b5b7](https://github.com/oxabl-project/oxabl-cache/commit/099b5b748863734ce1109b400ceacb00a7b70377))
* **desktop:** Oxabl Cache for the desktop, with team telemetry, invites and the keyring ([3791edd](https://github.com/oxabl-project/oxabl-cache/commit/3791edd046d4a7036564ad0438a7114761f19a87))
* **gc:** fence garbage-collection transactions by a leader epoch ([f6ee837](https://github.com/oxabl-project/oxabl-cache/commit/f6ee837797b9f897bae4b177c705d693e440717b))
* **http:** the dictionary route also locates the dictionary segment ([ee54ee0](https://github.com/oxabl-project/oxabl-cache/commit/ee54ee02037b0a2f230b28428f37cccde04d3ad2))
* **meta-postgres:** OIDC trust tables and the oidc scenarios on Postgres ([c221575](https://github.com/oxabl-project/oxabl-cache/commit/c2215757f67c7a724c789dc490129f2cdf55a86d))
* **meta-postgres:** Postgres metadata store, scoped advisory locks and GC leader election ([72a7297](https://github.com/oxabl-project/oxabl-cache/commit/72a7297ede504fad17d95b4a35c4aba105f0d650))
* **oidc:** ID-token exchange, issuer and policy routes, guarded issuer fetches, fake IdP tests ([03f588b](https://github.com/oxabl-project/oxabl-cache/commit/03f588be5ebbbe9fb487c2dc9a5527da18d9f677))
* probes, migrate with packs, Kubernetes secret modes, store readiness and a grace floor ([5a578bb](https://github.com/oxabl-project/oxabl-cache/commit/5a578bb7bbcaff3884acaaa616126598ac989a2e))
* **server:** a stable reason for the shared-issuer refusal, and the required claim in the sign-in answer ([118d555](https://github.com/oxabl-project/oxabl-cache/commit/118d5558e07f930a2a72bd82ed3f80d5154c0e65))
* **server:** an event sink fed by an outbox, through a shared egress guard ([ccccbcb](https://github.com/oxabl-project/oxabl-cache/commit/ccccbcb4754c767ae39456c8a39b31086758e667))
* **server:** customer webhooks per cache, on the event outbox ([6d75bc4](https://github.com/oxabl-project/oxabl-cache/commit/6d75bc48a2a103e685514a17296ca50c9782067b))
* **server:** GET /v1/me and a bounded sealed telemetry log per cache ([6738622](https://github.com/oxabl-project/oxabl-cache/commit/67386220ab17d908407bd7b6c1be79bae80c9ff8))
* **server:** join requests bound to the sign-in by its nonce ([c0d26f1](https://github.com/oxabl-project/oxabl-cache/commit/c0d26f192687b8e55a9fbaa0a49bc975ae2c739b))
* **server:** online SQLite backup and the SQLite to Postgres migration ([3ea2d76](https://github.com/oxabl-project/oxabl-cache/commit/3ea2d76d4b5af0cf7611b5f616f896425f6f8f1f))
* **server:** owner vault storage ([09f3a14](https://github.com/oxabl-project/oxabl-cache/commit/09f3a149b15ba1bfc9e0edd94beefc955a3cc55c))
* **server:** per-issuer audiences and a proven sign-in client id ([e4aa3a2](https://github.com/oxabl-project/oxabl-cache/commit/e4aa3a25facd863dd11525cc4336d5a2a0ab2b86))
* **server:** required claims on issuers and administrator invitations ([cc6db63](https://github.com/oxabl-project/oxabl-cache/commit/cc6db63dbf1b9f486951f26de7c9c25232bfa48b))
* **server:** run behind one published port with secrets from the environment ([a9372e1](https://github.com/oxabl-project/oxabl-cache/commit/a9372e16412f0185277d3cf7ef5fa0324b9a3081))
* **server:** scoped operator tokens, a tenant born with its first admin, the delete hold and the dispute route ([fc42d3f](https://github.com/oxabl-project/oxabl-cache/commit/fc42d3fc31e594f0ba676f90c883b5cd1f534241))
* **server:** several client ids per tenant sign-in ([ece119c](https://github.com/oxabl-project/oxabl-cache/commit/ece119cac15176d9c4f06d3bf48604521796afcd))
* **server:** sign people in by IdP group and serve the dashboard ([a860819](https://github.com/oxabl-project/oxabl-cache/commit/a860819909a8957cd2f7bd80bdd2c7200f545497))
* **server:** single-tenant mode with administrators named by the IdP ([5d12405](https://github.com/oxabl-project/oxabl-cache/commit/5d124052839ba792268f9ca1d14d0030ce2b960d))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
* **store-fs:** readiness checks that the store root exists and is writable ([77833bb](https://github.com/oxabl-project/oxabl-cache/commit/77833bb3c103f31f23ffc70711912ca39e444aa8))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))
* verify by sample, a failure log in status, and CLI secrets from the environment ([d4a2822](https://github.com/oxabl-project/oxabl-cache/commit/d4a2822c54fcfcada00956cb6d6a04ad58c6e5e2))


### Bug Fixes

* fail closed where the CLIs reported success for nothing ([393c2b2](https://github.com/oxabl-project/oxabl-cache/commit/393c2b2f488d5a8c7197d42d958dae3f07a03379))
* **server:** a signed URL never lives shorter than its configured lifetime ([ebc6f5a](https://github.com/oxabl-project/oxabl-cache/commit/ebc6f5a81f45bc0b204e0164a5bc230c55ab3449))
* **server:** a signed URL never lives shorter than its configured lifetime ([8ad705c](https://github.com/oxabl-project/oxabl-cache/commit/8ad705c2c6b40212b0984cc101bdf4d26d75ccb7))
* **server:** scrubbing a cache that does not exist is refused instead of reporting it clean ([4464e31](https://github.com/oxabl-project/oxabl-cache/commit/4464e31ad849cf3a0a6436a4f2262851c1e1885b))
</details>

<details><summary>oxabl-cache-core-behaviour: 0.1.0</summary>

## [0.1.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-core-behaviour-v0.0.3...oxabl-cache-core-behaviour-v0.1.0) (2026-12-05)


### Features

* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))
</details>

<details><summary>oxabl-cache-crypto: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-crypto-v0.3.0...oxabl-cache-crypto-v0.4.0) (2026-12-05)


### Features

* **cli:** `approve` verifies join requests and admits devices by group ([01dd101](https://github.com/oxabl-project/oxabl-cache/commit/01dd1018597c2f8d43eac201847e52a280a3273b))
* **client:** per-issuer audiences and a vault that pins the client id ([3e2ddbe](https://github.com/oxabl-project/oxabl-cache/commit/3e2ddbe8470463848c6a349fb38b4b1e416f5ef8))
* **crypto:** owner vault, shared join approval and a WebAssembly build ([19b8593](https://github.com/oxabl-project/oxabl-cache/commit/19b85933f8d4de9539d9b2b8c0c73292ff5639a5))
* dashboard-first onboarding with sign-in, join requests and in-browser approval ([099b5b7](https://github.com/oxabl-project/oxabl-cache/commit/099b5b748863734ce1109b400ceacb00a7b70377))
* **oidc:** accept an ID token with several audiences when azp names the client ([4fd091a](https://github.com/oxabl-project/oxabl-cache/commit/4fd091a7ef4f929041a753dc45bcedd9b4cdd8d4))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))


### Dependencies

* The following workspace dependencies were updated
  * dependencies
    * oxabl-cache-format bumped from 0.3.0 to 0.4.0
</details>

<details><summary>oxabl-cache-e2e: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-e2e-v0.3.0...oxabl-cache-e2e-v0.4.0) (2026-12-05)


### Features

* **app:** accounts, organizations and the identity provider wizard for the hosted service ([cbcf0fe](https://github.com/oxabl-project/oxabl-cache/commit/cbcf0fe6ef97be52c9bc5e1043c676a93d210619))
* **app:** adopt the tenant an earlier request made for the organization ([ffec6d3](https://github.com/oxabl-project/oxabl-cache/commit/ffec6d3c5e50296aff4c230693d5763c26ce8b7c))
* **app:** notices, usage, teardown and Stripe billing for the hosted product ([0565934](https://github.com/oxabl-project/oxabl-cache/commit/05659343a317edd51216fde2080b5e99d37946f4))
* **app:** operator console for hosted and self-hosted installs ([aaace1d](https://github.com/oxabl-project/oxabl-cache/commit/aaace1d84b59299f7873084e9c0e29fb6afa68f0))
* **app:** several client ids per tenant sign-in ([903bbab](https://github.com/oxabl-project/oxabl-cache/commit/903bbab308950f0d4e75494768554c7258f0876c))
* **app:** sign-in settings page, with a proven sign-in pair ([b81d9a4](https://github.com/oxabl-project/oxabl-cache/commit/b81d9a41d8b1e6e776dc169e0c0f8ac8cfd8c767))
* **cli:** `join` makes the identity, signs in through the browser and asks to join ([c767024](https://github.com/oxabl-project/oxabl-cache/commit/c76702450d6b5b2d6e23e7376b3efc5bfad1999e))
* **client:** send PKCE S256 and profile scopes on the device grant ([5ef8139](https://github.com/oxabl-project/oxabl-cache/commit/5ef81391b8232b1a912a0d1075c7ab6d0b1488b2))
* **client:** several client ids per tenant sign-in in the client, the CLI and the desktop app ([2a1caef](https://github.com/oxabl-project/oxabl-cache/commit/2a1caef772f238a1bdd4e88efbc5f425d6ce2b35))
* **cli:** invite, and identity remember and forget ([e854f0f](https://github.com/oxabl-project/oxabl-cache/commit/e854f0f8d40a101e6439b61b5b5ed561dc2dc93c))
* **cli:** the oxabl-cache member command line ([4ef2af4](https://github.com/oxabl-project/oxabl-cache/commit/4ef2af452bb42f3069529472eec75c39ad7f2fa0))
* **core:** delete caches and tenants with a tombstone and a batched, resumable teardown ([958a2ea](https://github.com/oxabl-project/oxabl-cache/commit/958a2ea07fa1606233016bb563b2f1c6ddf7480d))
* dashboard-first onboarding with sign-in, join requests and in-browser approval ([099b5b7](https://github.com/oxabl-project/oxabl-cache/commit/099b5b748863734ce1109b400ceacb00a7b70377))
* **desktop:** Oxabl Cache for the desktop, with team telemetry, invites and the keyring ([3791edd](https://github.com/oxabl-project/oxabl-cache/commit/3791edd046d4a7036564ad0438a7114761f19a87))
* **meta-postgres:** OIDC trust tables and the oidc scenarios on Postgres ([c221575](https://github.com/oxabl-project/oxabl-cache/commit/c2215757f67c7a724c789dc490129f2cdf55a86d))
* **oidc:** accept an ID token with several audiences when azp names the client ([4fd091a](https://github.com/oxabl-project/oxabl-cache/commit/4fd091a7ef4f929041a753dc45bcedd9b4cdd8d4))
* **oidc:** ID-token exchange, issuer and policy routes, guarded issuer fetches, fake IdP tests ([03f588b](https://github.com/oxabl-project/oxabl-cache/commit/03f588be5ebbbe9fb487c2dc9a5527da18d9f677))
* **server:** a stable reason for the shared-issuer refusal, and the required claim in the sign-in answer ([118d555](https://github.com/oxabl-project/oxabl-cache/commit/118d5558e07f930a2a72bd82ed3f80d5154c0e65))
* **server:** join requests bound to the sign-in by its nonce ([c0d26f1](https://github.com/oxabl-project/oxabl-cache/commit/c0d26f192687b8e55a9fbaa0a49bc975ae2c739b))
* **server:** several client ids per tenant sign-in ([ece119c](https://github.com/oxabl-project/oxabl-cache/commit/ece119cac15176d9c4f06d3bf48604521796afcd))
* **server:** sign people in by IdP group and serve the dashboard ([a860819](https://github.com/oxabl-project/oxabl-cache/commit/a860819909a8957cd2f7bd80bdd2c7200f545497))
* **server:** single-tenant mode with administrators named by the IdP ([5d12405](https://github.com/oxabl-project/oxabl-cache/commit/5d124052839ba792268f9ca1d14d0030ce2b960d))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))


### Bug Fixes

* **e2e:** a killed process group is gone before the next start and a cluster retries a lost port ([7a515fb](https://github.com/oxabl-project/oxabl-cache/commit/7a515fb67c78727377abe2d93767ffd188cec5eb))
</details>

<details><summary>oxabl-cache-egress: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-egress-v0.3.0...oxabl-cache-egress-v0.4.0) (2026-12-05)


### Features

* **server:** an event sink fed by an outbox, through a shared egress guard ([ccccbcb](https://github.com/oxabl-project/oxabl-cache/commit/ccccbcb4754c767ae39456c8a39b31086758e667))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))
</details>

<details><summary>oxabl-cache-format: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-format-v0.3.0...oxabl-cache-format-v0.4.0) (2026-12-05)


### Features

* **oidc:** accept an ID token with several audiences when azp names the client ([4fd091a](https://github.com/oxabl-project/oxabl-cache/commit/4fd091a7ef4f929041a753dc45bcedd9b4cdd8d4))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
</details>

<details><summary>oxabl-cache-http: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-http-v0.3.0...oxabl-cache-http-v0.4.0) (2026-12-05)


###   BREAKING CHANGES

* **server:** the [dashboard] section of server.toml is removed and the server answers 404 under /app/. Delete the section. The full product runs the app next to the server; its sign-in redirect address is <app>/sign-in/callback.

### Features

* **admin:** create, list and revoke operator tokens ([85ba168](https://github.com/oxabl-project/oxabl-cache/commit/85ba1684b4daf2a6b7bbeaca761e565c41284372))
* **cache:** verify samples the cache without a key file ([90c9752](https://github.com/oxabl-project/oxabl-cache/commit/90c975205cd9ec528b12bee3b4c9d88b0a1cf6bf))
* **core:** delete caches and tenants with a tombstone and a batched, resumable teardown ([958a2ea](https://github.com/oxabl-project/oxabl-cache/commit/958a2ea07fa1606233016bb563b2f1c6ddf7480d))
* dashboard-first onboarding with sign-in, join requests and in-browser approval ([099b5b7](https://github.com/oxabl-project/oxabl-cache/commit/099b5b748863734ce1109b400ceacb00a7b70377))
* **desktop:** Oxabl Cache for the desktop, with team telemetry, invites and the keyring ([3791edd](https://github.com/oxabl-project/oxabl-cache/commit/3791edd046d4a7036564ad0438a7114761f19a87))
* **gc:** fence garbage-collection transactions by a leader epoch ([f6ee837](https://github.com/oxabl-project/oxabl-cache/commit/f6ee837797b9f897bae4b177c705d693e440717b))
* **http:** livez, readyz and the public health route ([f9ab514](https://github.com/oxabl-project/oxabl-cache/commit/f9ab514c0c2dd70406408d6b3bd0762d1c83e1cb))
* **http:** the dictionary route also locates the dictionary segment ([ee54ee0](https://github.com/oxabl-project/oxabl-cache/commit/ee54ee02037b0a2f230b28428f37cccde04d3ad2))
* **meta-postgres:** Postgres metadata store, scoped advisory locks and GC leader election ([72a7297](https://github.com/oxabl-project/oxabl-cache/commit/72a7297ede504fad17d95b4a35c4aba105f0d650))
* **oidc:** ID-token exchange, issuer and policy routes, guarded issuer fetches, fake IdP tests ([03f588b](https://github.com/oxabl-project/oxabl-cache/commit/03f588be5ebbbe9fb487c2dc9a5527da18d9f677))
* probes, migrate with packs, Kubernetes secret modes, store readiness and a grace floor ([5a578bb](https://github.com/oxabl-project/oxabl-cache/commit/5a578bb7bbcaff3884acaaa616126598ac989a2e))
* **server:** a stable reason for the shared-issuer refusal, and the required claim in the sign-in answer ([118d555](https://github.com/oxabl-project/oxabl-cache/commit/118d5558e07f930a2a72bd82ed3f80d5154c0e65))
* **server:** allow the dashboard's own fonts ([e232229](https://github.com/oxabl-project/oxabl-cache/commit/e232229b326f0af3ebad6399079c56470abc613e))
* **server:** an event sink fed by an outbox, through a shared egress guard ([ccccbcb](https://github.com/oxabl-project/oxabl-cache/commit/ccccbcb4754c767ae39456c8a39b31086758e667))
* **server:** customer webhooks per cache, on the event outbox ([6d75bc4](https://github.com/oxabl-project/oxabl-cache/commit/6d75bc48a2a103e685514a17296ca50c9782067b))
* **server:** GET /v1/me and a bounded sealed telemetry log per cache ([6738622](https://github.com/oxabl-project/oxabl-cache/commit/67386220ab17d908407bd7b6c1be79bae80c9ff8))
* **server:** HTTP surface, single-node binary and end-to-end tests ([936f07c](https://github.com/oxabl-project/oxabl-cache/commit/936f07c66a559cd2f0497303d4d2c9a7d39d6680))
* **server:** join requests bound to the sign-in by its nonce ([c0d26f1](https://github.com/oxabl-project/oxabl-cache/commit/c0d26f192687b8e55a9fbaa0a49bc975ae2c739b))
* **server:** owner vault storage ([09f3a14](https://github.com/oxabl-project/oxabl-cache/commit/09f3a149b15ba1bfc9e0edd94beefc955a3cc55c))
* **server:** per-issuer audiences and a proven sign-in client id ([e4aa3a2](https://github.com/oxabl-project/oxabl-cache/commit/e4aa3a25facd863dd11525cc4336d5a2a0ab2b86))
* **server:** required claims on issuers and administrator invitations ([cc6db63](https://github.com/oxabl-project/oxabl-cache/commit/cc6db63dbf1b9f486951f26de7c9c25232bfa48b))
* **server:** run behind one published port with secrets from the environment ([a9372e1](https://github.com/oxabl-project/oxabl-cache/commit/a9372e16412f0185277d3cf7ef5fa0324b9a3081))
* **server:** scoped operator tokens, a tenant born with its first admin, the delete hold and the dispute route ([fc42d3f](https://github.com/oxabl-project/oxabl-cache/commit/fc42d3fc31e594f0ba676f90c883b5cd1f534241))
* **server:** several client ids per tenant sign-in ([ece119c](https://github.com/oxabl-project/oxabl-cache/commit/ece119cac15176d9c4f06d3bf48604521796afcd))
* **server:** sign people in by IdP group and serve the dashboard ([a860819](https://github.com/oxabl-project/oxabl-cache/commit/a860819909a8957cd2f7bd80bdd2c7200f545497))
* **server:** single-tenant mode with administrators named by the IdP ([5d12405](https://github.com/oxabl-project/oxabl-cache/commit/5d124052839ba792268f9ca1d14d0030ce2b960d))
* **server:** stop serving a dashboard under /app/ ([a0fcf93](https://github.com/oxabl-project/oxabl-cache/commit/a0fcf93bd194ea18a27243667fa162b1f8a376ac))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
* **store-fs:** readiness checks that the store root exists and is writable ([77833bb](https://github.com/oxabl-project/oxabl-cache/commit/77833bb3c103f31f23ffc70711912ca39e444aa8))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))
* verify by sample, a failure log in status, and CLI secrets from the environment ([d4a2822](https://github.com/oxabl-project/oxabl-cache/commit/d4a2822c54fcfcada00956cb6d6a04ad58c6e5e2))


### Bug Fixes

* **http:** unmatched API paths answer the JSON error envelope again ([f477cc3](https://github.com/oxabl-project/oxabl-cache/commit/f477cc3b7469e3be590587a6cad07ae0e6a39f32))
</details>

<details><summary>oxabl-cache-meta-postgres: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-meta-postgres-v0.3.0...oxabl-cache-meta-postgres-v0.4.0) (2026-12-05)


### Features

* **admin:** create, list and revoke operator tokens ([85ba168](https://github.com/oxabl-project/oxabl-cache/commit/85ba1684b4daf2a6b7bbeaca761e565c41284372))
* **cache:** verify samples the cache without a key file ([90c9752](https://github.com/oxabl-project/oxabl-cache/commit/90c975205cd9ec528b12bee3b4c9d88b0a1cf6bf))
* **core:** batch segment and entry inserts in one round trip ([7d31874](https://github.com/oxabl-project/oxabl-cache/commit/7d31874605256cd39449aec608522d3f95509d3b))
* **core:** delete caches and tenants with a tombstone and a batched, resumable teardown ([958a2ea](https://github.com/oxabl-project/oxabl-cache/commit/958a2ea07fa1606233016bb563b2f1c6ddf7480d))
* dashboard-first onboarding with sign-in, join requests and in-browser approval ([099b5b7](https://github.com/oxabl-project/oxabl-cache/commit/099b5b748863734ce1109b400ceacb00a7b70377))
* **desktop:** Oxabl Cache for the desktop, with team telemetry, invites and the keyring ([3791edd](https://github.com/oxabl-project/oxabl-cache/commit/3791edd046d4a7036564ad0438a7114761f19a87))
* **gc:** fence garbage-collection transactions by a leader epoch ([f6ee837](https://github.com/oxabl-project/oxabl-cache/commit/f6ee837797b9f897bae4b177c705d693e440717b))
* **meta-postgres:** OIDC trust tables and the oidc scenarios on Postgres ([c221575](https://github.com/oxabl-project/oxabl-cache/commit/c2215757f67c7a724c789dc490129f2cdf55a86d))
* **meta-postgres:** Postgres metadata store, scoped advisory locks and GC leader election ([72a7297](https://github.com/oxabl-project/oxabl-cache/commit/72a7297ede504fad17d95b4a35c4aba105f0d650))
* **meta-postgres:** statement and idle-in-transaction timeouts as [metadata] keys ([5532e56](https://github.com/oxabl-project/oxabl-cache/commit/5532e56fc646ba10787bc97676a3a1581f848540))
* **server:** an event sink fed by an outbox, through a shared egress guard ([ccccbcb](https://github.com/oxabl-project/oxabl-cache/commit/ccccbcb4754c767ae39456c8a39b31086758e667))
* **server:** customer webhooks per cache, on the event outbox ([6d75bc4](https://github.com/oxabl-project/oxabl-cache/commit/6d75bc48a2a103e685514a17296ca50c9782067b))
* **server:** GET /v1/me and a bounded sealed telemetry log per cache ([6738622](https://github.com/oxabl-project/oxabl-cache/commit/67386220ab17d908407bd7b6c1be79bae80c9ff8))
* **server:** join requests bound to the sign-in by its nonce ([c0d26f1](https://github.com/oxabl-project/oxabl-cache/commit/c0d26f192687b8e55a9fbaa0a49bc975ae2c739b))
* **server:** online SQLite backup and the SQLite to Postgres migration ([3ea2d76](https://github.com/oxabl-project/oxabl-cache/commit/3ea2d76d4b5af0cf7611b5f616f896425f6f8f1f))
* **server:** owner vault storage ([09f3a14](https://github.com/oxabl-project/oxabl-cache/commit/09f3a149b15ba1bfc9e0edd94beefc955a3cc55c))
* **server:** per-issuer audiences and a proven sign-in client id ([e4aa3a2](https://github.com/oxabl-project/oxabl-cache/commit/e4aa3a25facd863dd11525cc4336d5a2a0ab2b86))
* **server:** required claims on issuers and administrator invitations ([cc6db63](https://github.com/oxabl-project/oxabl-cache/commit/cc6db63dbf1b9f486951f26de7c9c25232bfa48b))
* **server:** run behind one published port with secrets from the environment ([a9372e1](https://github.com/oxabl-project/oxabl-cache/commit/a9372e16412f0185277d3cf7ef5fa0324b9a3081))
* **server:** scoped operator tokens, a tenant born with its first admin, the delete hold and the dispute route ([fc42d3f](https://github.com/oxabl-project/oxabl-cache/commit/fc42d3fc31e594f0ba676f90c883b5cd1f534241))
* **server:** several client ids per tenant sign-in ([ece119c](https://github.com/oxabl-project/oxabl-cache/commit/ece119cac15176d9c4f06d3bf48604521796afcd))
* **server:** sign people in by IdP group and serve the dashboard ([a860819](https://github.com/oxabl-project/oxabl-cache/commit/a860819909a8957cd2f7bd80bdd2c7200f545497))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))
* verify by sample, a failure log in status, and CLI secrets from the environment ([d4a2822](https://github.com/oxabl-project/oxabl-cache/commit/d4a2822c54fcfcada00956cb6d6a04ad58c6e5e2))
</details>

<details><summary>oxabl-cache-meta-sqlite: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-meta-sqlite-v0.3.0...oxabl-cache-meta-sqlite-v0.4.0) (2026-12-05)


### Features

* **admin:** create, list and revoke operator tokens ([85ba168](https://github.com/oxabl-project/oxabl-cache/commit/85ba1684b4daf2a6b7bbeaca761e565c41284372))
* **cache:** verify samples the cache without a key file ([90c9752](https://github.com/oxabl-project/oxabl-cache/commit/90c975205cd9ec528b12bee3b4c9d88b0a1cf6bf))
* **core:** delete caches and tenants with a tombstone and a batched, resumable teardown ([958a2ea](https://github.com/oxabl-project/oxabl-cache/commit/958a2ea07fa1606233016bb563b2f1c6ddf7480d))
* **core:** domain, use cases and ports with SQLite and filesystem adapters ([0da3948](https://github.com/oxabl-project/oxabl-cache/commit/0da3948ba2eb4098ca398f9e531e88fc1945f35e))
* **core:** operator tokens, tenant listings, first roster at epoch 1, reclaimable bytes without framing ([3af2fe9](https://github.com/oxabl-project/oxabl-cache/commit/3af2fe9ae24975033cfbf20cbcbd14d80aa55ef3))
* dashboard-first onboarding with sign-in, join requests and in-browser approval ([099b5b7](https://github.com/oxabl-project/oxabl-cache/commit/099b5b748863734ce1109b400ceacb00a7b70377))
* **desktop:** Oxabl Cache for the desktop, with team telemetry, invites and the keyring ([3791edd](https://github.com/oxabl-project/oxabl-cache/commit/3791edd046d4a7036564ad0438a7114761f19a87))
* **gc:** fence garbage-collection transactions by a leader epoch ([f6ee837](https://github.com/oxabl-project/oxabl-cache/commit/f6ee837797b9f897bae4b177c705d693e440717b))
* **meta-postgres:** Postgres metadata store, scoped advisory locks and GC leader election ([72a7297](https://github.com/oxabl-project/oxabl-cache/commit/72a7297ede504fad17d95b4a35c4aba105f0d650))
* **oidc:** ID-token exchange, issuer and policy routes, guarded issuer fetches, fake IdP tests ([03f588b](https://github.com/oxabl-project/oxabl-cache/commit/03f588be5ebbbe9fb487c2dc9a5527da18d9f677))
* **server:** an event sink fed by an outbox, through a shared egress guard ([ccccbcb](https://github.com/oxabl-project/oxabl-cache/commit/ccccbcb4754c767ae39456c8a39b31086758e667))
* **server:** customer webhooks per cache, on the event outbox ([6d75bc4](https://github.com/oxabl-project/oxabl-cache/commit/6d75bc48a2a103e685514a17296ca50c9782067b))
* **server:** GET /v1/me and a bounded sealed telemetry log per cache ([6738622](https://github.com/oxabl-project/oxabl-cache/commit/67386220ab17d908407bd7b6c1be79bae80c9ff8))
* **server:** join requests bound to the sign-in by its nonce ([c0d26f1](https://github.com/oxabl-project/oxabl-cache/commit/c0d26f192687b8e55a9fbaa0a49bc975ae2c739b))
* **server:** online SQLite backup and the SQLite to Postgres migration ([3ea2d76](https://github.com/oxabl-project/oxabl-cache/commit/3ea2d76d4b5af0cf7611b5f616f896425f6f8f1f))
* **server:** owner vault storage ([09f3a14](https://github.com/oxabl-project/oxabl-cache/commit/09f3a149b15ba1bfc9e0edd94beefc955a3cc55c))
* **server:** per-issuer audiences and a proven sign-in client id ([e4aa3a2](https://github.com/oxabl-project/oxabl-cache/commit/e4aa3a25facd863dd11525cc4336d5a2a0ab2b86))
* **server:** required claims on issuers and administrator invitations ([cc6db63](https://github.com/oxabl-project/oxabl-cache/commit/cc6db63dbf1b9f486951f26de7c9c25232bfa48b))
* **server:** run behind one published port with secrets from the environment ([a9372e1](https://github.com/oxabl-project/oxabl-cache/commit/a9372e16412f0185277d3cf7ef5fa0324b9a3081))
* **server:** scoped operator tokens, a tenant born with its first admin, the delete hold and the dispute route ([fc42d3f](https://github.com/oxabl-project/oxabl-cache/commit/fc42d3fc31e594f0ba676f90c883b5cd1f534241))
* **server:** several client ids per tenant sign-in ([ece119c](https://github.com/oxabl-project/oxabl-cache/commit/ece119cac15176d9c4f06d3bf48604521796afcd))
* **server:** sign people in by IdP group and serve the dashboard ([a860819](https://github.com/oxabl-project/oxabl-cache/commit/a860819909a8957cd2f7bd80bdd2c7200f545497))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))
* verify by sample, a failure log in status, and CLI secrets from the environment ([d4a2822](https://github.com/oxabl-project/oxabl-cache/commit/d4a2822c54fcfcada00956cb6d6a04ad58c6e5e2))
</details>

<details><summary>oxabl-cache-oidc: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-oidc-v0.3.0...oxabl-cache-oidc-v0.4.0) (2026-12-05)


### Features

* dashboard-first onboarding with sign-in, join requests and in-browser approval ([099b5b7](https://github.com/oxabl-project/oxabl-cache/commit/099b5b748863734ce1109b400ceacb00a7b70377))
* **oidc:** accept an ID token with several audiences when azp names the client ([4fd091a](https://github.com/oxabl-project/oxabl-cache/commit/4fd091a7ef4f929041a753dc45bcedd9b4cdd8d4))
* **oidc:** ID-token exchange, issuer and policy routes, guarded issuer fetches, fake IdP tests ([03f588b](https://github.com/oxabl-project/oxabl-cache/commit/03f588be5ebbbe9fb487c2dc9a5527da18d9f677))
* **server:** an event sink fed by an outbox, through a shared egress guard ([ccccbcb](https://github.com/oxabl-project/oxabl-cache/commit/ccccbcb4754c767ae39456c8a39b31086758e667))
* **server:** per-issuer audiences and a proven sign-in client id ([e4aa3a2](https://github.com/oxabl-project/oxabl-cache/commit/e4aa3a25facd863dd11525cc4336d5a2a0ab2b86))
* **server:** sign people in by IdP group and serve the dashboard ([a860819](https://github.com/oxabl-project/oxabl-cache/commit/a860819909a8957cd2f7bd80bdd2c7200f545497))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))
</details>

<details><summary>oxabl-cache-server: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-server-v0.3.0...oxabl-cache-server-v0.4.0) (2026-12-05)


###   BREAKING CHANGES

* **server:** the [dashboard] section of server.toml is removed and the server answers 404 under /app/. Delete the section. The full product runs the app next to the server; its sign-in redirect address is <app>/sign-in/callback.

### Features

* **admin:** create, list and revoke operator tokens ([85ba168](https://github.com/oxabl-project/oxabl-cache/commit/85ba1684b4daf2a6b7bbeaca761e565c41284372))
* **app:** operator console for hosted and self-hosted installs ([aaace1d](https://github.com/oxabl-project/oxabl-cache/commit/aaace1d84b59299f7873084e9c0e29fb6afa68f0))
* **cache:** verify samples the cache without a key file ([90c9752](https://github.com/oxabl-project/oxabl-cache/commit/90c975205cd9ec528b12bee3b4c9d88b0a1cf6bf))
* **core:** delete caches and tenants with a tombstone and a batched, resumable teardown ([958a2ea](https://github.com/oxabl-project/oxabl-cache/commit/958a2ea07fa1606233016bb563b2f1c6ddf7480d))
* **core:** reserve requires sha256 where the store verifies checksums ([ddec0e3](https://github.com/oxabl-project/oxabl-cache/commit/ddec0e36412d3dabc3a309e10a6a62f4e060d9cb))
* dashboard-first onboarding with sign-in, join requests and in-browser approval ([099b5b7](https://github.com/oxabl-project/oxabl-cache/commit/099b5b748863734ce1109b400ceacb00a7b70377))
* **desktop:** Oxabl Cache for the desktop, with team telemetry, invites and the keyring ([3791edd](https://github.com/oxabl-project/oxabl-cache/commit/3791edd046d4a7036564ad0438a7114761f19a87))
* **gc:** fence garbage-collection transactions by a leader epoch ([f6ee837](https://github.com/oxabl-project/oxabl-cache/commit/f6ee837797b9f897bae4b177c705d693e440717b))
* **http:** livez, readyz and the public health route ([f9ab514](https://github.com/oxabl-project/oxabl-cache/commit/f9ab514c0c2dd70406408d6b3bd0762d1c83e1cb))
* **http:** the dictionary route also locates the dictionary segment ([ee54ee0](https://github.com/oxabl-project/oxabl-cache/commit/ee54ee02037b0a2f230b28428f37cccde04d3ad2))
* **meta-postgres:** OIDC trust tables and the oidc scenarios on Postgres ([c221575](https://github.com/oxabl-project/oxabl-cache/commit/c2215757f67c7a724c789dc490129f2cdf55a86d))
* **meta-postgres:** Postgres metadata store, scoped advisory locks and GC leader election ([72a7297](https://github.com/oxabl-project/oxabl-cache/commit/72a7297ede504fad17d95b4a35c4aba105f0d650))
* **meta-postgres:** statement and idle-in-transaction timeouts as [metadata] keys ([5532e56](https://github.com/oxabl-project/oxabl-cache/commit/5532e56fc646ba10787bc97676a3a1581f848540))
* **oidc:** ID-token exchange, issuer and policy routes, guarded issuer fetches, fake IdP tests ([03f588b](https://github.com/oxabl-project/oxabl-cache/commit/03f588be5ebbbe9fb487c2dc9a5527da18d9f677))
* probes, migrate with packs, Kubernetes secret modes, store readiness and a grace floor ([5a578bb](https://github.com/oxabl-project/oxabl-cache/commit/5a578bb7bbcaff3884acaaa616126598ac989a2e))
* **server:** allow the dashboard's own fonts ([e232229](https://github.com/oxabl-project/oxabl-cache/commit/e232229b326f0af3ebad6399079c56470abc613e))
* **server:** an event sink fed by an outbox, through a shared egress guard ([ccccbcb](https://github.com/oxabl-project/oxabl-cache/commit/ccccbcb4754c767ae39456c8a39b31086758e667))
* **server:** customer webhooks per cache, on the event outbox ([6d75bc4](https://github.com/oxabl-project/oxabl-cache/commit/6d75bc48a2a103e685514a17296ca50c9782067b))
* **server:** GET /v1/me and a bounded sealed telemetry log per cache ([6738622](https://github.com/oxabl-project/oxabl-cache/commit/67386220ab17d908407bd7b6c1be79bae80c9ff8))
* **server:** HTTP surface, single-node binary and end-to-end tests ([936f07c](https://github.com/oxabl-project/oxabl-cache/commit/936f07c66a559cd2f0497303d4d2c9a7d39d6680))
* **server:** migrate takes two server configs and verifies and copies the packs before the metadata commits ([86fbb08](https://github.com/oxabl-project/oxabl-cache/commit/86fbb08421af869a742198ca8b5083a96f5de707))
* **server:** online SQLite backup and the SQLite to Postgres migration ([3ea2d76](https://github.com/oxabl-project/oxabl-cache/commit/3ea2d76d4b5af0cf7611b5f616f896425f6f8f1f))
* **server:** owner vault storage ([09f3a14](https://github.com/oxabl-project/oxabl-cache/commit/09f3a149b15ba1bfc9e0edd94beefc955a3cc55c))
* **server:** refuse a gc.grace that does not outlast server.url_lifetime ([c41b8c5](https://github.com/oxabl-project/oxabl-cache/commit/c41b8c509eab64f7a378b5d6081aed8dffd8a502))
* **server:** required claims on issuers and administrator invitations ([cc6db63](https://github.com/oxabl-project/oxabl-cache/commit/cc6db63dbf1b9f486951f26de7c9c25232bfa48b))
* **server:** run behind one published port with secrets from the environment ([a9372e1](https://github.com/oxabl-project/oxabl-cache/commit/a9372e16412f0185277d3cf7ef5fa0324b9a3081))
* **server:** scoped operator tokens, a tenant born with its first admin, the delete hold and the dispute route ([fc42d3f](https://github.com/oxabl-project/oxabl-cache/commit/fc42d3fc31e594f0ba676f90c883b5cd1f534241))
* **server:** several client ids per tenant sign-in ([ece119c](https://github.com/oxabl-project/oxabl-cache/commit/ece119cac15176d9c4f06d3bf48604521796afcd))
* **server:** sign people in by IdP group and serve the dashboard ([a860819](https://github.com/oxabl-project/oxabl-cache/commit/a860819909a8957cd2f7bd80bdd2c7200f545497))
* **server:** single-tenant mode with administrators named by the IdP ([5d12405](https://github.com/oxabl-project/oxabl-cache/commit/5d124052839ba792268f9ca1d14d0030ce2b960d))
* **server:** stop serving a dashboard under /app/ ([a0fcf93](https://github.com/oxabl-project/oxabl-cache/commit/a0fcf93bd194ea18a27243667fa162b1f8a376ac))
* **server:** store.kind = s3 behind its own config and store modules ([b971223](https://github.com/oxabl-project/oxabl-cache/commit/b971223ed26b7141f44169da64fdc63cd8a3557b))
* **server:** wildcard listeners need a public url; scrub and egress scenarios ([8ca515c](https://github.com/oxabl-project/oxabl-cache/commit/8ca515cd1aed0ef143dd5ddc46332f16742525bd))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))
* **store-fs:** readiness checks that the store root exists and is writable ([77833bb](https://github.com/oxabl-project/oxabl-cache/commit/77833bb3c103f31f23ffc70711912ca39e444aa8))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))
* verify by sample, a failure log in status, and CLI secrets from the environment ([d4a2822](https://github.com/oxabl-project/oxabl-cache/commit/d4a2822c54fcfcada00956cb6d6a04ad58c6e5e2))


### Bug Fixes

* fail closed where the CLIs reported success for nothing ([393c2b2](https://github.com/oxabl-project/oxabl-cache/commit/393c2b2f488d5a8c7197d42d958dae3f07a03379))
* **server:** a secret file the process's own group reads is not reported as readable by others ([685f9d2](https://github.com/oxabl-project/oxabl-cache/commit/685f9d2f96d979afd435df548b6a137a90508faf))
* **server:** a signed URL never lives shorter than its configured lifetime ([ebc6f5a](https://github.com/oxabl-project/oxabl-cache/commit/ebc6f5a81f45bc0b204e0164a5bc230c55ab3449))
* **server:** a signed URL never lives shorter than its configured lifetime ([8ad705c](https://github.com/oxabl-project/oxabl-cache/commit/8ad705c2c6b40212b0984cc101bdf4d26d75ccb7))
* **server:** scrubbing a cache that does not exist is refused instead of reporting it clean ([4464e31](https://github.com/oxabl-project/oxabl-cache/commit/4464e31ad849cf3a0a6436a4f2262851c1e1885b))
* **server:** warn for every secret file the server reads ([e16a30e](https://github.com/oxabl-project/oxabl-cache/commit/e16a30e2111f05b19dd3d99b9de3f25356eb7887))
* **server:** warn for every secret file the server reads, not only the URL key ([55a7d12](https://github.com/oxabl-project/oxabl-cache/commit/55a7d126e8adb29b4650ba18de510af1c45968e9))
</details>

<details><summary>oxabl-cache-store-fs: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-store-fs-v0.3.0...oxabl-cache-store-fs-v0.4.0) (2026-12-05)


### Features

* **core:** domain, use cases and ports with SQLite and filesystem adapters ([0da3948](https://github.com/oxabl-project/oxabl-cache/commit/0da3948ba2eb4098ca398f9e531e88fc1945f35e))
* **core:** object route checks and a typed error for a missing URL key ([35c46cc](https://github.com/oxabl-project/oxabl-cache/commit/35c46ccb1328264c99c6e123017d4fbe5a19c923))
* probes, migrate with packs, Kubernetes secret modes, store readiness and a grace floor ([5a578bb](https://github.com/oxabl-project/oxabl-cache/commit/5a578bb7bbcaff3884acaaa616126598ac989a2e))
* **server:** migrate takes two server configs and verifies and copies the packs before the metadata commits ([86fbb08](https://github.com/oxabl-project/oxabl-cache/commit/86fbb08421af869a742198ca8b5083a96f5de707))
* **store-fs:** readiness checks that the store root exists and is writable ([77833bb](https://github.com/oxabl-project/oxabl-cache/commit/77833bb3c103f31f23ffc70711912ca39e444aa8))


### Bug Fixes

* **store-fs:** derive the ETag from the object's content ([f519a95](https://github.com/oxabl-project/oxabl-cache/commit/f519a959bc095ccf5c48722cb948df96a65495c2))
* **store-fs:** derive the ETag from the object's content ([1406c38](https://github.com/oxabl-project/oxabl-cache/commit/1406c384d93d219fb4d9759eef711414ed30703b))
* **store-fs:** give every replace a new ETag without hashing a pack twice ([0d62b6f](https://github.com/oxabl-project/oxabl-cache/commit/0d62b6f64eb4ee639dd83a470b35b03d377a8a82))
* **store-fs:** give every replace a new ETag without hashing a pack twice ([0c0a9e8](https://github.com/oxabl-project/oxabl-cache/commit/0c0a9e890ea8e239ac6177fc628ce16fa4486edf))


### Reverts

* derive the store-fs ETag from the object's content ([25bc14c](https://github.com/oxabl-project/oxabl-cache/commit/25bc14ccc5f9341c35f5550c4398a488eae68bdc))
* derive the store-fs ETag from the object's content ([e69bce4](https://github.com/oxabl-project/oxabl-cache/commit/e69bce41354059556eb19149f5ff5f330bc351f3))
</details>

<details><summary>oxabl-cache-store-s3: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-store-s3-v0.3.0...oxabl-cache-store-s3-v0.4.0) (2026-12-05)


### Features

* probes, migrate with packs, Kubernetes secret modes, store readiness and a grace floor ([5a578bb](https://github.com/oxabl-project/oxabl-cache/commit/5a578bb7bbcaff3884acaaa616126598ac989a2e))
* **server:** migrate takes two server configs and verifies and copies the packs before the metadata commits ([86fbb08](https://github.com/oxabl-project/oxabl-cache/commit/86fbb08421af869a742198ca8b5083a96f5de707))
* **server:** run behind one published port with secrets from the environment ([a9372e1](https://github.com/oxabl-project/oxabl-cache/commit/a9372e16412f0185277d3cf7ef5fa0324b9a3081))
* **store-s3:** ObjectStore on the portable S3 subset with a startup probe ([560320b](https://github.com/oxabl-project/oxabl-cache/commit/560320bbbd05fb75bcc464454e402c179b1f92c4))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))
</details>

<details><summary>oxabl-cache-web-crypto: 0.4.0</summary>

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-web-crypto-v0.3.0...oxabl-cache-web-crypto-v0.4.0) (2026-12-05)


### Features

* **client:** per-issuer audiences and a vault that pins the client id ([3e2ddbe](https://github.com/oxabl-project/oxabl-cache/commit/3e2ddbe8470463848c6a349fb38b4b1e416f5ef8))
* **crypto:** owner vault, shared join approval and a WebAssembly build ([19b8593](https://github.com/oxabl-project/oxabl-cache/commit/19b85933f8d4de9539d9b2b8c0c73292ff5639a5))
* dashboard-first onboarding with sign-in, join requests and in-browser approval ([099b5b7](https://github.com/oxabl-project/oxabl-cache/commit/099b5b748863734ce1109b400ceacb00a7b70377))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))
</details>

---
This PR was generated with [Release Please](https://github.com/googleapis/release-please). See [documentation](https://github.com/googleapis/release-please#release-please).