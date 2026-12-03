# Changelog

## [0.2.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-app-v0.1.0...oxabl-cache-app-v0.2.0) (2026-12-03)


### Features

* **app:** add a Laravel for Rust web app starter ([08a78c1](https://github.com/oxabl-project/oxabl-cache/commit/08a78c1b372d01d6f0073dec492f39b429b2978e))
* **app:** add the typed cache server client, cache.toml and AppMode ([a9af56c](https://github.com/oxabl-project/oxabl-cache/commit/a9af56cec241d5f17b9c3dd9befdcbfc85f19bfe))
* **app:** give build files their own policy and check the worker bundle ([e75de4b](https://github.com/oxabl-project/oxabl-cache/commit/e75de4b3c4d76d57f5c4b97438c4938dc1ea6271))
* **app:** lock pages down with a strict CSP and run the owner worker ([e1f5e4a](https://github.com/oxabl-project/oxabl-cache/commit/e1f5e4afe0d7802e9570fb3d75dfc1d572fdb1ac))
* **app:** reach each issuer's own token endpoint and key set from the settings page ([fdf57ca](https://github.com/oxabl-project/oxabl-cache/commit/fdf57cafee75891dffc1a6133058397ff7708768))
* **app:** serve GET /v1/me and a caches page from the core ([6605e82](https://github.com/oxabl-project/oxabl-cache/commit/6605e82846f69e0a29997c53c7092121cad9917d))
* **app:** sign members in through the tenant's identity provider ([20bef29](https://github.com/oxabl-project/oxabl-cache/commit/20bef29e4bcd951829a00f25e7cc06a91a62ad67))
* **app:** sign-in settings page, with a proven sign-in pair ([b81d9a4](https://github.com/oxabl-project/oxabl-cache/commit/b81d9a41d8b1e6e776dc169e0c0f8ac8cfd8c767))
* **app:** the cache page ([d07ff62](https://github.com/oxabl-project/oxabl-cache/commit/d07ff62db20a88029f4c8e5360cd3763e64cba21))
* **app:** the owner key in the browser: vault, approvals, re-pin ([ece6c64](https://github.com/oxabl-project/oxabl-cache/commit/ece6c64a195efc47a47bf7c86516b579b992e308))
* **app:** theme the chrome with the oxabl.org look ([1a4ef42](https://github.com/oxabl-project/oxabl-cache/commit/1a4ef422b7004b7c43eb4bb1e89bbcf666446ae4))
* **app:** withhold the server's client id from cache.toml while the vault's pin differs ([42fe980](https://github.com/oxabl-project/oxabl-cache/commit/42fe9801e85d190bf899fef9da13d70768690e17))
* **deploy:** add the app's container image ([bc2b917](https://github.com/oxabl-project/oxabl-cache/commit/bc2b917d54b6f68f744888c4ccda292ce7471119))
* the full product's web app and the server additions for hosting ([e05391c](https://github.com/oxabl-project/oxabl-cache/commit/e05391ce9f0afb060314fba5c694789d48c608d5))


### Bug Fixes

* **app:** build each checkout into its own target, and count passphrase words with hyphens ([e076b2b](https://github.com/oxabl-project/oxabl-cache/commit/e076b2b3f73b7f164525585a9377ba69b26ff114))
* **app:** check extra connect origins and tighten the spike's worker ([ae430b4](https://github.com/oxabl-project/oxabl-cache/commit/ae430b478c67f6964e2ca9e958bf2c223d9dbe60))
* **app:** let vp dev load under the page policy ([ff9f53e](https://github.com/oxabl-project/oxabl-cache/commit/ff9f53e09133bc184c9c33988cbc71c301d911d4))
* **app:** listen on the platform's PORT without a launcher ([28d3599](https://github.com/oxabl-project/oxabl-cache/commit/28d359920a5471732728802416be53f3bb6a2fde))
