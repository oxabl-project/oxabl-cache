# Changelog

## [0.4.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-desktop-v0.3.0...oxabl-cache-desktop-v0.4.0) (2026-12-18)


### Features

* **format:** move the cache.toml parser and format table into oxabl-cache-format ([7299b36](https://github.com/oxabl-project/oxabl-cache/commit/7299b368a6add37ab6a6d0aa60afce71428c29a4))
* versioned cache.toml, login without a repository, sessions bound to their server ([2c8975f](https://github.com/oxabl-project/oxabl-cache/commit/2c8975f63936b451c9b25486f0876b6b8bae6c61))


### Bug Fixes

* **client:** name a session file after a hash of its server ([06a3ba6](https://github.com/oxabl-project/oxabl-cache/commit/06a3ba62f37638baa7a04f1504309fd73bdce8b7))
* **client:** send a stored session only to the server it was opened at ([c01f613](https://github.com/oxabl-project/oxabl-cache/commit/c01f6134ab4b366d72d01a0d28ac21161e4df884))
* **deps:** move the cryptography crates off the RUSTSEC advisories ([a1c8e66](https://github.com/oxabl-project/oxabl-cache/commit/a1c8e66177db8774ff3dc3db8a7fb7ddb0597b68))
* **deps:** move the cryptography crates off the RUSTSEC advisories ([2adb11c](https://github.com/oxabl-project/oxabl-cache/commit/2adb11c9a18c660b6d7973f135dfb1e6ab6f01c0))

## [0.3.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-desktop-v0.2.0...oxabl-cache-desktop-v0.3.0) (2026-12-06)


### Features

* **client:** send a descriptive User-Agent on every request ([cca899c](https://github.com/oxabl-project/oxabl-cache/commit/cca899c142ee0566fd7ec9e83c60b7a30e63b6ba))
* prepare the Laravel Cloud deploy and send a User-Agent from the client ([a68109c](https://github.com/oxabl-project/oxabl-cache/commit/a68109c8e00dd870dc3df15ad1bff7ff882bc498))

## [0.2.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-desktop-v0.1.0...oxabl-cache-desktop-v0.2.0) (2026-12-05)


### Features

* **app:** accounts, organizations and the identity provider wizard for the hosted service ([cbcf0fe](https://github.com/oxabl-project/oxabl-cache/commit/cbcf0fe6ef97be52c9bc5e1043c676a93d210619))
* **cli:** `approve` verifies join requests and admits devices by group ([01dd101](https://github.com/oxabl-project/oxabl-cache/commit/01dd1018597c2f8d43eac201847e52a280a3273b))
* **client:** several client ids per tenant sign-in in the client, the CLI and the desktop app ([2a1caef](https://github.com/oxabl-project/oxabl-cache/commit/2a1caef772f238a1bdd4e88efbc5f425d6ce2b35))
* dashboard-first onboarding with sign-in, join requests and in-browser approval ([099b5b7](https://github.com/oxabl-project/oxabl-cache/commit/099b5b748863734ce1109b400ceacb00a7b70377))
* **oidc:** accept an ID token with several audiences when azp names the client ([4fd091a](https://github.com/oxabl-project/oxabl-cache/commit/4fd091a7ef4f929041a753dc45bcedd9b4cdd8d4))
* several client ids per tenant sign-in, for any OpenID Connect provider ([3d5178f](https://github.com/oxabl-project/oxabl-cache/commit/3d5178f81b073607ac91a6eacc6a50c68b0a6308))

## 0.1.0 (2026-11-11)


### Features

* **desktop:** a small window onto your organisation's caches ([ad28af0](https://github.com/oxabl-project/oxabl-cache/commit/ad28af0a17496de84399cc6100318b8827a001df))
* **desktop:** a waiting computer sees the cache's size, and a live smoke test ([d8a5cde](https://github.com/oxabl-project/oxabl-cache/commit/d8a5cde3159c957f515ce5fb0343131a3a138d11))
* **desktop:** join with an access token when the organisation has no sign-in ([71c997d](https://github.com/oxabl-project/oxabl-cache/commit/71c997d79f9abcc92139fc88c928c76d1cfee21a))
* **desktop:** one window per person, a fast first frame and a portable Linux build ([e8d703e](https://github.com/oxabl-project/oxabl-cache/commit/e8d703e74aafb3465ffdeec96adf23537e3d72b3))
* **desktop:** Oxabl Cache for the desktop, with team telemetry, invites and the keyring ([3791edd](https://github.com/oxabl-project/oxabl-cache/commit/3791edd046d4a7036564ad0438a7114761f19a87))
