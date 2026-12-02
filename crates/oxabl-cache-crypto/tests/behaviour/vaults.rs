//! The owner vault pins the audience join requests must carry: a version 1 vault means
//! `oxabl-cache:<tenant>`, a version 2 vault its own client id, and nothing else is accepted.

use age::secrecy::{ExposeSecret, SecretString};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::{Signer, SigningKey};
use oxabl_cache_crypto::id_token::KeySet;
use oxabl_cache_crypto::join::{
    ApprovalRule, JoinDecision, JoinRequest, JoinScope, join_nonce, plan_admissions,
};
use oxabl_cache_crypto::vault::{VaultContents, open_vault, seal_vault};
use oxabl_cache_crypto::{Error, Identity};
use oxabl_cache_format::{CacheId, Role, TenantId};
use serde_json::{Value, json};

use crate::support::world::member;

const ISSUER: &str = "https://login.example.test/tenant-a/v2.0";
const PASSPHRASE: &str = "correct-horse-battery-staple-violin-plaza";
const NOW: i64 = 1_800_000_000;
const CACHE: CacheId = CacheId([9; 16]);
const TENANT: TenantId = TenantId([5; 16]);
const GUID: &str = "3f2c1d4e-8a7b-4c6d-9e0f-1a2b3c4d5e6f";
const OTHER_GUID: &str = "7b1e9a20-55c3-4d8e-a1f4-0c9d8e7f6a5b";

fn default_audience() -> String {
    format!("oxabl-cache:{}", TENANT.to_text())
}

fn passphrase() -> SecretString {
    SecretString::from(PASSPHRASE.to_owned())
}

fn contents(client_id: &str) -> VaultContents {
    let identity = Identity::generate().expect("identity");
    VaultContents {
        owner_keys: vec![identity.signing_public()],
        identity,
        tenant: TENANT,
        cache: CACHE,
        high_water: 3,
        issuer: Some(ISSUER.to_owned()),
        client_id: client_id.to_owned(),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A vault document as an owner of an older or newer build would have sealed it.
fn sealed_document(version: u64, edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let identity = Identity::generate().expect("identity");
    let secret = identity.to_secret_string().expect("text");
    let mut document = json!({
        "identity": secret.expose_secret(), "version": version, "tenant": TENANT.to_text(),
        "cache": CACHE.to_text(), "high_water": 3, "issuer": ISSUER,
        "owner_keys": [hex(&identity.signing_public())],
    });
    if version == 2 {
        document["client_id"] = json!(GUID);
    }
    edit(&mut document);
    let mut recipient = age::scrypt::Recipient::new(passphrase());
    recipient.set_work_factor(10);
    age::encrypt(&recipient, document.to_string().as_bytes()).expect("sealed")
}

fn open(sealed: &[u8]) -> Result<VaultContents, Error> {
    open_vault(sealed, &passphrase())
}

fn idp() -> (SigningKey, KeySet) {
    let key = SigningKey::from_bytes(&[11; 32]);
    let x = URL_SAFE_NO_PAD.encode(key.verifying_key().as_bytes());
    let jwks = json!({"keys": [{"kty": "OKP", "crv": "Ed25519", "x": x}]}).to_string();
    (key, KeySet::parse(jwks.as_bytes()).expect("key set"))
}

fn request(audience: &str, key: &SigningKey) -> JoinRequest {
    let device = Identity::generate().expect("identity");
    let descriptor = device.descriptor_string().expect("descriptor");
    let claims = json!({
        "iss": ISSUER, "sub": "person", "aud": audience, "iat": NOW,
        "nonce": join_nonce(&CACHE, &descriptor), "groups": ["/staff"],
    });
    let signed = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(json!({"alg": "EdDSA"}).to_string()),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    );
    let signature = URL_SAFE_NO_PAD.encode(key.sign(signed.as_bytes()).to_bytes());
    JoinRequest {
        id: "j_1".to_owned(),
        label: "dave".to_owned(),
        descriptor,
        id_token: format!("{signed}.{signature}"),
    }
}

/// What an owner holding `vault` decides about a request whose token carries `audience`.
fn decision(vault: &VaultContents, audience: &str) -> JoinDecision {
    let (key, keys) = idp();
    let owner = Identity::generate().expect("identity");
    let members = vec![member("owner", Role::Owner, &owner)];
    let scope = JoinScope {
        keys: &keys,
        issuer: vault.issuer.as_deref().expect("issuer"),
        audience: &vault.client_id,
        cache: &CACHE,
        now: NOW,
    };
    let rules = [ApprovalRule {
        claim: "groups".to_owned(),
        value: "/staff".to_owned(),
        role: Role::Reader,
    }];
    let plan = plan_admissions(&members, &[request(audience, &key)], scope, &rules, &[]);
    plan.outcomes[0].decision.clone()
}

fn approved(decision: &JoinDecision) -> bool {
    matches!(decision, JoinDecision::Approved { .. })
}

#[test]
fn a_version_1_vault_means_the_tenants_default_audience() {
    let vault = open(&sealed_document(1, |_| {})).expect("a version 1 vault opens");
    assert_eq!(vault.client_id, default_audience());
    assert!(approved(&decision(&vault, &default_audience())));
    assert_eq!(
        decision(&vault, GUID),
        JoinDecision::Rejected("another audience"),
        "a GUID audience is not what a version 1 vault pinned"
    );
}

#[test]
fn a_version_2_vault_approves_its_pinned_client_id_and_no_other() {
    let vault = open(&sealed_document(2, |_| {})).expect("a version 2 vault opens");
    assert_eq!(vault.client_id, GUID);
    assert!(approved(&decision(&vault, GUID)));
    assert_eq!(
        decision(&vault, OTHER_GUID),
        JoinDecision::Rejected("another audience")
    );
    assert_eq!(
        decision(&vault, &default_audience()),
        JoinDecision::Rejected("another audience"),
        "the pinned client id replaces the default"
    );
}

#[test]
fn sealing_writes_version_2_with_the_client_id_and_it_survives_a_round_trip() {
    let sealed = seal_vault(&contents(GUID), &passphrase()).expect("sealed");
    let unlock = age::scrypt::Identity::new(passphrase());
    let plain = age::decrypt(&unlock, &sealed).expect("age file");
    let document: Value = serde_json::from_slice(&plain).expect("json");
    assert_eq!(document["version"], 2);
    assert_eq!(document["client_id"], GUID);
    let reopened = open(&sealed).expect("opens");
    assert_eq!(reopened.client_id, GUID);
    assert_eq!(reopened.issuer.as_deref(), Some(ISSUER));
    assert_eq!(reopened.high_water, 3);
}

#[test]
fn a_tampered_version_2_vault_opens_nothing() {
    let sealed = seal_vault(&contents(GUID), &passphrase()).expect("sealed");
    for index in [sealed.len() / 2, sealed.len() - 1] {
        let mut altered = sealed.clone();
        altered[index] ^= 1;
        assert!(open(&altered).is_err(), "a flipped byte at {index}");
    }
    assert!(
        open(&sealed[..sealed.len() - 1]).is_err(),
        "a truncated file"
    );
}

#[test]
fn a_version_2_document_without_a_valid_client_id_opens_nothing() {
    assert!(
        open(&sealed_document(2, |_| {})).is_ok(),
        "the control opens"
    );
    let bad = [
        json!(null),
        json!(""),
        json!("a\nb"),
        json!("a b"),
        json!("a".repeat(257)),
        json!(42),
    ];
    for client_id in bad {
        let sealed = sealed_document(2, |d| d["client_id"] = client_id.clone());
        assert!(open(&sealed).is_err(), "{client_id}");
    }
    let sealed = sealed_document(2, |d| {
        d.as_object_mut().expect("object").remove("client_id");
    });
    assert!(open(&sealed).is_err(), "a missing client id");
}

#[test]
fn a_version_1_document_that_names_a_client_id_or_a_later_version_opens_nothing() {
    assert!(open(&sealed_document(1, |d| d["client_id"] = json!(GUID))).is_err());
    assert!(open(&sealed_document(3, |_| {})).is_err());
    assert!(open(&sealed_document(0, |_| {})).is_err());
}

#[test]
fn a_vault_with_an_unprintable_client_id_is_not_sealed() {
    for bad in ["", "has space", "new\nline", &"a".repeat(257)] {
        assert!(
            seal_vault(&contents(bad), &passphrase()).is_err(),
            "{bad:?}"
        );
    }
}
