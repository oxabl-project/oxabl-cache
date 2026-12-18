# Changelog

## [0.5.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-crypto-v0.4.0...oxabl-cache-crypto-v0.5.0) (2026-12-18)


### Features

* **format:** move the cache.toml parser and format table into oxabl-cache-format ([7299b36](https://github.com/oxabl-project/oxabl-cache/commit/7299b368a6add37ab6a6d0aa60afce71428c29a4))
* versioned cache.toml, login without a repository, sessions bound to their server ([2c8975f](https://github.com/oxabl-project/oxabl-cache/commit/2c8975f63936b451c9b25486f0876b6b8bae6c61))


### Bug Fixes

* **deps:** move the cryptography crates off the RUSTSEC advisories ([a1c8e66](https://github.com/oxabl-project/oxabl-cache/commit/a1c8e66177db8774ff3dc3db8a7fb7ddb0597b68))
* **deps:** move the cryptography crates off the RUSTSEC advisories ([2adb11c](https://github.com/oxabl-project/oxabl-cache/commit/2adb11c9a18c660b6d7973f135dfb1e6ab6f01c0))


### Dependencies

* The following workspace dependencies were updated
  * dependencies
    * oxabl-cache-format bumped from 0.4.0 to 0.5.0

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

## [0.3.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-crypto-v0.2.0...oxabl-cache-crypto-v0.3.0) (2026-11-11)


### Features

* **crypto:** sealed telemetry reports under the epoch's telemetry key ([cf60350](https://github.com/oxabl-project/oxabl-cache/commit/cf60350e11856f716b62b11ca31e4800ea58deff))
* **desktop:** Oxabl Cache for the desktop, with team telemetry, invites and the keyring ([3791edd](https://github.com/oxabl-project/oxabl-cache/commit/3791edd046d4a7036564ad0438a7114761f19a87))


### Dependencies

* The following workspace dependencies were updated
  * dependencies
    * oxabl-cache-format bumped from 0.2.0 to 0.3.0

## [0.2.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-crypto-v0.1.0...oxabl-cache-crypto-v0.2.0) (2026-11-04)


### Features

* **crypto:** key hierarchy, sealed segments and records, trust tiers, roster and identities ([b7049b4](https://github.com/oxabl-project/oxabl-cache/commit/b7049b4213b2dce5b03bc504e8a5b0b05c49c9ad))


### Dependencies

* The following workspace dependencies were updated
  * dependencies
    * oxabl-cache-format bumped from 0.1.0 to 0.2.0
