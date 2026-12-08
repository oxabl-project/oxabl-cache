# Changelog

## [0.3.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-app-v0.2.0...oxabl-cache-app-v0.3.0) (2026-12-06)


### Features

* **app:** add two-factor sign-in (TOTP) for hosted accounts ([8cf5aff](https://github.com/oxabl-project/oxabl-cache/commit/8cf5affae28efdaabc27c3baf899a34700f180b4))
* **app:** billing writes need a recent re-authentication ([a11a7f3](https://github.com/oxabl-project/oxabl-cache/commit/a11a7f3b325374d62102a75700dda7c7c1ffdcff))
* **app:** page the organization audit log and the console's actions by id ([c80736a](https://github.com/oxabl-project/oxabl-cache/commit/c80736a68b02080e6bfec45e7a25ed4df30713ab))
* **app:** refuse organization names outside the tenant name rule ([bb63474](https://github.com/oxabl-project/oxabl-cache/commit/bb634744cede0d16a28ab0b4a51cd9b0398ac4f3))
* **app:** two-factor sign-in (TOTP) for hosted accounts ([47e4617](https://github.com/oxabl-project/oxabl-cache/commit/47e4617ac449e75147cfa782c7615943ccc17ac2))
* **deploy:** build the app on Laravel Cloud ([c4ba518](https://github.com/oxabl-project/oxabl-cache/commit/c4ba518128f00a4f8a3e180e04b90c769a219845))
* prepare the Laravel Cloud deploy and send a User-Agent from the client ([a68109c](https://github.com/oxabl-project/oxabl-cache/commit/a68109c8e00dd870dc3df15ad1bff7ff882bc498))
* strict tenant names, audit paging, and the Cloud database host fix ([7a5b312](https://github.com/oxabl-project/oxabl-cache/commit/7a5b312a912e63335d27777ee64852f9be35a47c))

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
