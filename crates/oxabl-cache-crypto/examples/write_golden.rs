//! Writes the golden files `tests/behaviour/fixtures` holds: a signed roster whose keyring is
//! age-encrypted to a fixed owner, CI and developer identity, a passphrase-protected identity file
//! and an owner vault. The identities derive from fixed seeds (`golden.rs` repeats the
//! derivation), so only the age encryption and the root key are random; `expected.txt` records
//! what a reader must find.
//!
//! `cargo run -p oxabl-cache-crypto --example write_golden -- <directory>`

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use oxabl_cache_crypto::identity_file::protect_with_work_factor;
use oxabl_cache_crypto::vault::{VaultContents, seal_vault};
use oxabl_cache_crypto::{
    Identity, MemberEntry, RosterDraft, RosterPins, SecretString, VerifiedRoster,
};
use oxabl_cache_format::bech32::{self, IDENTITY_HRP};
use oxabl_cache_format::{CacheId, Role, TenantId};

const PASSPHRASE: &str = "golden-fixture-passphrase-not-a-secret";
const CACHE: CacheId = CacheId([7; 16]);
const TENANT: TenantId = TenantId([5; 16]);
const ISSUER: &str = "https://login.example.test/tenant-a/v2.0";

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

fn member(label: &str, role: Role, identity: &Identity) -> MemberEntry {
    MemberEntry::from_descriptor(label, role, &identity.descriptor().expect("descriptor"))
        .expect("member")
}

fn main() {
    let dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .expect("usage: write_golden <directory>"),
    );
    fs::create_dir_all(&dir).expect("create directory");
    let owner = identity(0x10);
    let ci = identity(0x40);
    let dev = identity(0x70);

    let draft = RosterDraft::genesis(
        CACHE,
        vec![
            member("owner", Role::Owner, &owner),
            member("ci", Role::Ci, &ci),
            member("dev", Role::Developer, &dev),
        ],
    )
    .expect("draft");
    let roster = draft.sign(&[&owner]).expect("sign");
    let pins = RosterPins {
        cache_id: CACHE,
        owner_keys: vec![owner.signing_public()],
        min_version: 1,
    };
    let root = VerifiedRoster::verify(&roster, &pins, 0)
        .expect("verify")
        .unwrap_root_key(&owner)
        .expect("root key");

    let passphrase = SecretString::from(PASSPHRASE.to_owned());
    let identity_file = protect_with_work_factor(&dev, &passphrase, 10).expect("protect");
    let vault = seal_vault(
        &VaultContents {
            owner_keys: vec![owner.signing_public()],
            identity: identity(0x10),
            tenant: TENANT,
            cache: CACHE,
            high_water: 3,
            issuer: Some(ISSUER.to_owned()),
            client_id: "oxabl-cache:golden".to_owned(),
        },
        &passphrase,
    )
    .expect("seal vault");

    let mut expected = String::new();
    writeln!(expected, "passphrase={PASSPHRASE}").expect("write");
    writeln!(expected, "issuer={ISSUER}").expect("write");
    writeln!(
        expected,
        "owner_signing_public={}",
        hex(&owner.signing_public())
    )
    .expect("write");
    writeln!(expected, "ci_recipient={}", ci.recipient()).expect("write");
    writeln!(expected, "dev_recipient={}", dev.recipient()).expect("write");
    writeln!(
        expected,
        "root_lookup_id={}",
        hex(&root.lookup_key().lookup_id(&[1u8; 32]).0)
    )
    .expect("write");

    fs::write(dir.join("roster.oxrs"), roster).expect("write");
    fs::write(dir.join("identity.age"), identity_file).expect("write");
    fs::write(dir.join("vault.age"), vault).expect("write");
    fs::write(dir.join("expected.txt"), expected).expect("write");
}
