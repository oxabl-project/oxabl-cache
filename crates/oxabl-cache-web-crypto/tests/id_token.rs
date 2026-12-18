//! The browser build verifies sign-in tokens in pure Rust. The tokens are the ones the crypto
//! crate's golden test verifies natively, signed by OpenSSL with throwaway keys.

use oxabl_cache_crypto::id_token::{KeySet, verify};

const JWKS: &[u8] = include_bytes!("../../oxabl-cache-crypto/tests/behaviour/fixtures/jwks.json");
const ES256_TOKEN: &str =
    include_str!("../../oxabl-cache-crypto/tests/behaviour/fixtures/es256.jwt");
const RS256_TOKEN: &str =
    include_str!("../../oxabl-cache-crypto/tests/behaviour/fixtures/rs256.jwt");

const ISSUER: &str = "https://login.example.test/tenant-a/v2.0";
const AUDIENCE: &str = "oxabl-cache:golden";
const NOW: i64 = 1_800_000_060;

fn signed_in(token: &str) -> Result<String, &'static str> {
    let keys = KeySet::parse(JWKS).expect("key set");
    verify(token.trim(), &keys, ISSUER, AUDIENCE, NOW, 3600).map(|signed| signed.subject)
}

#[test]
fn es256_and_rs256_tokens_signed_by_openssl_verify() {
    assert_eq!(signed_in(ES256_TOKEN), Ok("person-1".to_owned()));
    assert_eq!(signed_in(RS256_TOKEN), Ok("person-1".to_owned()));
}

#[test]
fn a_token_with_a_flipped_signature_bit_is_refused() {
    for token in [ES256_TOKEN, RS256_TOKEN] {
        let mut bytes = token.trim().as_bytes().to_vec();
        let at = bytes.len() - 3;
        bytes[at] = if bytes[at] == b'A' { b'B' } else { b'A' };
        let flipped = String::from_utf8(bytes).expect("ascii");
        assert_eq!(signed_in(&flipped), Err("no key of the issuer signed it"));
    }
}
