# oxabl-cache-crypto

Client-side cryptography for the oxabl-cache remote compile cache: key hierarchy, lookup ids, seal and open, signatures and the member roster. The server never links this crate.

Part of [oxabl-cache](https://github.com/oxabl-project/oxabl-cache), a zero-knowledge remote compile cache for [oxabl](https://github.com/oxabl-project/oxabl). Licensed under MIT.

## Features

- `seal` (default): records, segments, dictionaries and telemetry, with aws-lc-rs and zstd. Native targets only.
- `portable`: used when `seal` is off. Identities, rosters, join checks and the owner vault in pure Rust, so the crate builds for `wasm32-unknown-unknown`; ID token signatures use the RustCrypto `rsa` and `p256` crates instead of aws-lc-rs.

## Third-party data

`src/eff_large_wordlist.txt` is the EFF long word list for passphrases, by the Electronic Frontier Foundation, under the Creative Commons Attribution 3.0 United States license (<https://www.eff.org/dice>).
