# Changelog

## [0.6.1](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-client-v0.6.0...oxabl-cache-client-v0.6.1) (2026-12-18)

## [0.6.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-client-v0.5.0...oxabl-cache-client-v0.6.0) (2026-12-18)


### Features

* a caches limit follows its tenants quota, and a tenant admin sees every cache ([2c3b668](https://github.com/oxabl-project/oxabl-cache/commit/2c3b6683408ad401648fe8d7ae8d531d931dee98))
* **client:** a format version for .oxabl/cache.toml ([51a35d8](https://github.com/oxabl-project/oxabl-cache/commit/51a35d846be1397b34b94da538d63cd4d92a745e))
* **cli:** log in and out with --server and --tenant when no cache.toml pins a cache ([c11597c](https://github.com/oxabl-project/oxabl-cache/commit/c11597cf523e2c0908aef65c4e000f1ca5614992))
* **format:** move the cache.toml parser and format table into oxabl-cache-format ([7299b36](https://github.com/oxabl-project/oxabl-cache/commit/7299b368a6add37ab6a6d0aa60afce71428c29a4))
* **server:** let a cache without its own limit follow its tenant's quota ([5388c49](https://github.com/oxabl-project/oxabl-cache/commit/5388c49fa31204bac346f6f12656564f724db120))
* versioned cache.toml, login without a repository, sessions bound to their server ([2c8975f](https://github.com/oxabl-project/oxabl-cache/commit/2c8975f63936b451c9b25486f0876b6b8bae6c61))


### Bug Fixes

* **client:** name a session file after a hash of its server ([06a3ba6](https://github.com/oxabl-project/oxabl-cache/commit/06a3ba62f37638baa7a04f1504309fd73bdce8b7))
* **client:** send a stored session only to the server it was opened at ([c01f613](https://github.com/oxabl-project/oxabl-cache/commit/c01f6134ab4b366d72d01a0d28ac21161e4df884))


### Dependencies

* The following workspace dependencies were updated
  * dependencies
    * oxabl-cache-crypto bumped from 0.4.0 to 0.5.0
    * oxabl-cache-format bumped from 0.4.0 to 0.5.0

## [0.5.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-client-v0.4.0...oxabl-cache-client-v0.5.0) (2026-12-06)


### Features

* **client:** send a descriptive User-Agent on every request ([cca899c](https://github.com/oxabl-project/oxabl-cache/commit/cca899c142ee0566fd7ec9e83c60b7a30e63b6ba))
* prepare the Laravel Cloud deploy and send a User-Agent from the client ([a68109c](https://github.com/oxabl-project/oxabl-cache/commit/a68109c8e00dd870dc3df15ad1bff7ff882bc498))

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

## [0.3.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-client-v0.2.1...oxabl-cache-client-v0.3.0) (2026-11-11)


### Features

* **cli:** onboard a CI system in one command and manage tenant tokens ([1bdcfa4](https://github.com/oxabl-project/oxabl-cache/commit/1bdcfa4589bf7df685820e475e835e05c697d807))
* **cli:** onboard a CI system in one command and manage tenant tokens ([7936a6b](https://github.com/oxabl-project/oxabl-cache/commit/7936a6b222ceafeedddb081f47ca033fdbd5cc83))
* **desktop:** join with an access token when the organisation has no sign-in ([71c997d](https://github.com/oxabl-project/oxabl-cache/commit/71c997d79f9abcc92139fc88c928c76d1cfee21a))
* **desktop:** Oxabl Cache for the desktop, with team telemetry, invites and the keyring ([3791edd](https://github.com/oxabl-project/oxabl-cache/commit/3791edd046d4a7036564ad0438a7114761f19a87))


### Dependencies

* The following workspace dependencies were updated
  * dependencies
    * oxabl-cache-crypto bumped from 0.2.0 to 0.3.0
    * oxabl-cache-format bumped from 0.2.0 to 0.3.0

## [0.2.1](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-client-v0.2.0...oxabl-cache-client-v0.2.1) (2026-11-10)


### Bug Fixes

* **client:** a slow reader never loses fetch outcomes ([4aec1f0](https://github.com/oxabl-project/oxabl-cache/commit/4aec1f074a734fb0518734f888cd2a143799d4aa))
* **client:** deliver exactly one outcome per fetch request ([fb84160](https://github.com/oxabl-project/oxabl-cache/commit/fb841608918bc69b11aa955694226458e68cbe56))
* **server:** a signed URL never lives shorter than its configured lifetime ([ebc6f5a](https://github.com/oxabl-project/oxabl-cache/commit/ebc6f5a81f45bc0b204e0164a5bc230c55ab3449))
* **server:** a signed URL never lives shorter than its configured lifetime ([8ad705c](https://github.com/oxabl-project/oxabl-cache/commit/8ad705c2c6b40212b0984cc101bdf4d26d75ccb7))

## [0.2.0](https://github.com/oxabl-project/oxabl-cache/compare/oxabl-cache-client-v0.1.0...oxabl-cache-client-v0.2.0) (2026-11-04)


### Features

* **cache:** verify samples the cache without a key file ([90c9752](https://github.com/oxabl-project/oxabl-cache/commit/90c975205cd9ec528b12bee3b4c9d88b0a1cf6bf))
* **client:** a bounded failure log that status shows ([dd39662](https://github.com/oxabl-project/oxabl-cache/commit/dd39662b8768334a77ed513d911491261d26d3c6))
* **client:** fetch, store, roster and credentials behind the public client API ([b341bf1](https://github.com/oxabl-project/oxabl-cache/commit/b341bf13df205e9234543824a1c052e401fc9bb3))
* **client:** owner, login, identity, status and dictionary APIs for the member command line ([f1c3d5c](https://github.com/oxabl-project/oxabl-cache/commit/f1c3d5c1f1029ab8c13dd3ab70c4a3f155bd994b))
* **cli:** the oxabl-cache member command line ([4ef2af4](https://github.com/oxabl-project/oxabl-cache/commit/4ef2af452bb42f3069529472eec75c39ad7f2fa0))
* probes, migrate with packs, Kubernetes secret modes, store readiness and a grace floor ([5a578bb](https://github.com/oxabl-project/oxabl-cache/commit/5a578bb7bbcaff3884acaaa616126598ac989a2e))
* **server:** refuse a gc.grace that does not outlast server.url_lifetime ([c41b8c5](https://github.com/oxabl-project/oxabl-cache/commit/c41b8c509eab64f7a378b5d6081aed8dffd8a502))
* verify by sample, a failure log in status, and CLI secrets from the environment ([d4a2822](https://github.com/oxabl-project/oxabl-cache/commit/d4a2822c54fcfcada00956cb6d6a04ad58c6e5e2))


### Dependencies

* The following workspace dependencies were updated
  * dependencies
    * oxabl-cache-crypto bumped from 0.1.0 to 0.2.0
    * oxabl-cache-format bumped from 0.1.0 to 0.2.0
