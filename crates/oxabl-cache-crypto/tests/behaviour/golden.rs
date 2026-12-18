//! Files that an earlier release wrote must still open. The fixtures come from
//! `examples/write_golden.rs`, run against a release before the cryptography dependencies moved:
//! the keyring (age to X25519 recipients), the Ed25519 roster signature, the passphrase-protected
//! identity file and the owner vault (age with a scrypt recipient).
//!
//! The ES256 and RS256 sign-in tokens were signed by OpenSSL, not by this repository's code, with
//! throwaway keys.

use oxabl_cache_crypto::id_token::{KeySet, verify};
use oxabl_cache_crypto::identity_file::{WORK_FACTOR, unprotect};
use oxabl_cache_crypto::vault::open_vault;
use oxabl_cache_crypto::{Error, Identity, RosterPins, SecretString, VerifiedRoster};
use oxabl_cache_format::bech32::{self, IDENTITY_HRP};
use oxabl_cache_format::{CacheId, Role, TenantId};

const ROSTER: &[u8] = include_bytes!("fixtures/roster.oxrs");
const IDENTITY_FILE: &[u8] = include_bytes!("fixtures/identity.age");
const VAULT: &[u8] = include_bytes!("fixtures/vault.age");
const JWKS: &[u8] = include_bytes!("fixtures/jwks.json");
const ES256_TOKEN: &str = include_str!("fixtures/es256.jwt");
const RS256_TOKEN: &str = include_str!("fixtures/rs256.jwt");
const EXPECTED: &str = include_str!("fixtures/expected.txt");

const CACHE: CacheId = CacheId([7; 16]);

fn expected(name: &str) -> &'static str {
    EXPECTED
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        .unwrap_or_else(|| panic!("expected.txt has no {name}"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn identity(seed: u8) -> Identity {
    let mut payload = vec![1u8];
    payload.extend((0..32).map(|i| seed.wrapping_add(i)));
    payload.extend((0..32).map(|i| seed.wrapping_mul(3).wrapping_add(i)));
    let text = bech32::encode(IDENTITY_HRP, &payload).expect("encode");
    Identity::parse(&text.to_ascii_uppercase()).expect("identity")
}

fn passphrase() -> SecretString {
    SecretString::from(expected("passphrase").to_owned())
}

fn pins(owner: &Identity) -> RosterPins {
    RosterPins {
        cache_id: CACHE,
        owner_keys: vec![owner.signing_public()],
        min_version: 1,
    }
}

#[test]
fn identities_derive_the_public_keys_the_fixtures_were_written_for() {
    assert_eq!(
        hex(&identity(0x10).signing_public()),
        expected("owner_signing_public")
    );
    assert_eq!(identity(0x40).recipient(), expected("ci_recipient"));
    assert_eq!(identity(0x70).recipient(), expected("dev_recipient"));
}

#[test]
fn a_roster_signed_by_an_earlier_release_verifies_and_every_member_unwraps_its_root_key() {
    let owner = identity(0x10);
    let roster = VerifiedRoster::verify(ROSTER, &pins(&owner), 0).expect("signature verifies");
    assert_eq!((roster.version(), roster.epoch()), (1, 1));
    let labels: Vec<_> = roster
        .members()
        .iter()
        .map(|m| (m.label.as_str(), m.role))
        .collect();
    assert_eq!(
        labels,
        [
            ("owner", Role::Owner),
            ("ci", Role::Ci),
            ("dev", Role::Developer)
        ]
    );
    for who in [identity(0x10), identity(0x40), identity(0x70)] {
        let root = roster.unwrap_root_key(&who).expect("keyring opens");
        assert_eq!(
            hex(&root.lookup_key().lookup_id(&[1u8; 32]).0),
            expected("root_lookup_id")
        );
    }
}

#[test]
fn a_roster_with_a_flipped_signature_byte_is_refused() {
    let owner = identity(0x10);
    let mut tampered = ROSTER.to_vec();
    let last = tampered.len() - 1;
    tampered[last] ^= 1;
    assert!(VerifiedRoster::verify(&tampered, &pins(&owner), 0).is_err());
}

#[test]
fn an_identity_file_from_an_earlier_release_unlocks_to_the_same_identity() {
    let unlocked = unprotect(IDENTITY_FILE, &passphrase()).expect("unlock");
    let dev = identity(0x70);
    assert_eq!(unlocked.recipient(), dev.recipient());
    assert_eq!(unlocked.signing_public(), dev.signing_public());
    let wrong = SecretString::from("not the passphrase".to_owned());
    assert!(matches!(
        unprotect(IDENTITY_FILE, &wrong),
        Err(Error::Identity(_))
    ));
}

#[test]
fn a_vault_from_an_earlier_release_opens_with_everything_it_pinned() {
    let owner = identity(0x10);
    let vault = open_vault(VAULT, &passphrase()).expect("open");
    assert_eq!(vault.identity.recipient(), owner.recipient());
    assert_eq!(vault.identity.signing_public(), owner.signing_public());
    assert_eq!(vault.tenant, TenantId([5; 16]));
    assert_eq!(vault.cache, CACHE);
    assert_eq!(vault.owner_keys, [owner.signing_public()]);
    assert_eq!(vault.high_water, 3);
    assert_eq!(vault.issuer.as_deref(), Some(expected("issuer")));
    assert_eq!(vault.client_id, "oxabl-cache:golden");
    assert_eq!(WORK_FACTOR, 18);
}

const TOKEN_ISSUER: &str = "https://login.example.test/tenant-a/v2.0";
const TOKEN_AUDIENCE: &str = "oxabl-cache:golden";
const TOKEN_NOW: i64 = 1_800_000_060;

fn signed_in(token: &str) -> Result<(), &'static str> {
    let keys = KeySet::parse(JWKS).expect("key set");
    let signed = verify(
        token.trim(),
        &keys,
        TOKEN_ISSUER,
        TOKEN_AUDIENCE,
        TOKEN_NOW,
        3600,
    )?;
    assert_eq!(signed.subject, "person-1");
    assert!(signed.holds("groups", "/readers"));
    Ok(())
}

#[test]
fn es256_and_rs256_tokens_signed_by_openssl_verify() {
    assert_eq!(signed_in(ES256_TOKEN), Ok(()));
    assert_eq!(signed_in(RS256_TOKEN), Ok(()));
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
