//! The pure Rust ID token check, the one the browser build runs (`portable` without `seal`).
//! It compiles out when `seal` is on, which feature unification turns on for any test that
//! builds beside the client, so run it alone:
//! `cargo test -p oxabl-cache-crypto --no-default-features --features portable --test portable_tokens`
//! (`scripts/check-portable-verify.sh`). The tokens are the golden ones of `behaviour/golden.rs`.
#![cfg(not(feature = "seal"))]

use oxabl_cache_crypto::id_token::{KeySet, verify};

const JWKS: &[u8] = include_bytes!("behaviour/fixtures/jwks.json");
const JWKS_RSA_2047: &[u8] = include_bytes!("behaviour/fixtures/jwks_rsa2047.json");
const ES256_TOKEN: &str = include_str!("behaviour/fixtures/es256.jwt");
const RS256_TOKEN: &str = include_str!("behaviour/fixtures/rs256.jwt");
const RS256_2047_TOKEN: &str = include_str!("behaviour/fixtures/rs256_2047.jwt");

const ISSUER: &str = "https://login.example.test/tenant-a/v2.0";
const AUDIENCE: &str = "oxabl-cache:golden";
const NOW: i64 = 1_800_000_060;

fn signed_in(jwks: &[u8], token: &str) -> Result<String, &'static str> {
    let keys = KeySet::parse(jwks).expect("key set");
    verify(token.trim(), &keys, ISSUER, AUDIENCE, NOW, 3600).map(|signed| signed.subject)
}

#[test]
fn es256_and_rs256_tokens_signed_by_openssl_verify() {
    assert_eq!(signed_in(JWKS, ES256_TOKEN), Ok("person-1".to_owned()));
    assert_eq!(signed_in(JWKS, RS256_TOKEN), Ok("person-1".to_owned()));
}

#[test]
fn a_token_with_a_flipped_signature_bit_is_refused() {
    for token in [ES256_TOKEN, RS256_TOKEN] {
        let mut bytes = token.trim().as_bytes().to_vec();
        let at = bytes.len() - 3;
        bytes[at] = if bytes[at] == b'A' { b'B' } else { b'A' };
        let flipped = String::from_utf8(bytes).expect("ascii");
        assert_eq!(
            signed_in(JWKS, &flipped),
            Err("no key of the issuer signed it")
        );
    }
}

#[test]
fn a_2047_bit_rsa_key_is_refused_though_its_signature_is_valid() {
    assert_eq!(
        signed_in(JWKS_RSA_2047, RS256_2047_TOKEN),
        Err("no key of the issuer signed it")
    );
}
