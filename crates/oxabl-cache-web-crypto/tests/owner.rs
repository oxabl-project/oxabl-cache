//! The dashboard's owner operations, through the same Rust API the WebAssembly bindings call:
//! a vault opens only with its passphrase, and approval admits only what it verified itself.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::{Signer, SigningKey};
use getrandom::SysRng;
use getrandom::rand_core::UnwrapErr;
use oxabl_cache_crypto::join::join_nonce;
use oxabl_cache_crypto::vault::{PASSPHRASE_WORDS, VaultContents, generate_passphrase, seal_vault};
use oxabl_cache_crypto::{ExposeSecret, Identity, MemberEntry, RosterDraft, SecretString};
use oxabl_cache_format::{CacheId, Role, TenantId};
use oxabl_cache_web_crypto::Vault;
use serde_json::{Value, json};

const ISSUER: &str = "https://sso.example.test/realms/dev";
const PASSPHRASE: &str = "correct-horse-battery-staple-violin-plaza";
const NOW: i64 = 1_800_000_000;

struct World {
    tenant: TenantId,
    cache: CacheId,
    owner: Identity,
    roster: Vec<u8>,
    idp: SigningKey,
}

fn random_key() -> SigningKey {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).expect("random");
    SigningKey::from_bytes(&seed)
}

impl World {
    fn new() -> World {
        let owner = Identity::generate().expect("identity");
        let cache = CacheId([3; 16]);
        let entry = MemberEntry::from_descriptor(
            "owner",
            Role::Owner,
            &owner.descriptor().expect("descriptor"),
        )
        .expect("member");
        let roster = RosterDraft::genesis(cache, vec![entry])
            .expect("draft")
            .sign(&[&owner])
            .expect("signed");
        World {
            tenant: TenantId([5; 16]),
            cache,
            owner,
            roster,
            idp: random_key(),
        }
    }

    fn sealed(&self, issuer: Option<&str>) -> Vec<u8> {
        let contents = VaultContents {
            identity: Identity::parse(self.owner.to_secret_string().expect("text").expose_secret())
                .expect("copy"),
            tenant: self.tenant,
            cache: self.cache,
            owner_keys: vec![self.owner.signing_public()],
            high_water: 0,
            issuer: issuer.map(str::to_owned),
            client_id: format!("oxabl-cache:{}", self.tenant.to_text()),
        };
        seal_vault(&contents, &SecretString::from(PASSPHRASE.to_owned())).expect("sealed")
    }

    fn vault(&self) -> Vault {
        Vault::open(&self.sealed(Some(ISSUER)), PASSPHRASE.to_owned()).expect("opens")
    }

    fn jwks(&self) -> Vec<u8> {
        let x = URL_SAFE_NO_PAD.encode(self.idp.verifying_key().as_bytes());
        json!({"keys": [{"kty": "OKP", "crv": "Ed25519", "x": x, "kid": "k1", "alg": "EdDSA"}]})
            .to_string()
            .into_bytes()
    }

    fn token(&self, key: &SigningKey, claims: Value) -> String {
        let header = URL_SAFE_NO_PAD.encode(json!({"alg": "EdDSA", "kid": "k1"}).to_string());
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
        let signed = format!("{header}.{payload}");
        let signature = URL_SAFE_NO_PAD.encode(key.sign(signed.as_bytes()).to_bytes());
        format!("{signed}.{signature}")
    }

    fn claims(&self, nonce: &str, group: &str) -> Value {
        json!({
            "iss": ISSUER,
            "sub": "person-1",
            "aud": format!("oxabl-cache:{}", self.tenant.to_text()),
            "iat": NOW - 60,
            "exp": NOW + 240,
            "nonce": nonce,
            "groups": [group],
        })
    }

    /// A request from a new device whose sign-in binds it, by `key` with `claims` changed by
    /// `edit`.
    fn request(
        &self,
        id: &str,
        label: &str,
        key: &SigningKey,
        edit: impl FnOnce(&mut Value),
    ) -> Value {
        let device = Identity::generate().expect("device");
        let descriptor = device.descriptor_string().expect("descriptor");
        let mut claims = self.claims(&join_nonce(&self.cache, &descriptor), "/readers");
        edit(&mut claims);
        json!({"id": id, "label": label, "descriptor": descriptor,
               "id_token": self.token(key, claims), "created_at": NOW - 60})
    }
}

fn rule(role: &str) -> String {
    json!([{"claim": "groups", "value": "/readers", "role": role}]).to_string()
}

fn decisions(outcomes: &str) -> Vec<(String, String, Option<String>)> {
    let list: Value = serde_json::from_str(outcomes).expect("json");
    list.as_array()
        .expect("list")
        .iter()
        .map(|o| {
            (
                o["id"].as_str().expect("id").to_owned(),
                o["decision"].as_str().expect("decision").to_owned(),
                o["reason"].as_str().map(str::to_owned),
            )
        })
        .collect()
}

#[test]
fn a_vault_opens_only_with_its_passphrase_and_its_summary_holds_no_secret() {
    let world = World::new();
    let sealed = world.sealed(Some(ISSUER));
    let wrong = Vault::open(
        &sealed,
        "correct-horse-battery-staple-violin-plazas".to_owned(),
    );
    assert!(wrong.is_err(), "a wrong passphrase opens nothing");
    let mut tampered = sealed.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 1;
    assert!(
        Vault::open(&tampered, PASSPHRASE.to_owned()).is_err(),
        "an altered vault opens nothing"
    );

    let vault = Vault::open(&sealed, PASSPHRASE.to_owned()).expect("opens");
    let summary = vault.summary();
    let secret = world.owner.to_secret_string().expect("text");
    assert!(!summary.contains(secret.expose_secret()), "{summary}");
    assert!(!summary.contains(PASSPHRASE), "{summary}");
    let summary: Value = serde_json::from_str(&summary).expect("json");
    assert_eq!(summary["cache"], world.cache.to_text());
    assert_eq!(summary["issuer"], ISSUER);
    assert_eq!(
        summary["client_id"],
        format!("oxabl-cache:{}", world.tenant.to_text())
    );
    assert_eq!(summary["high_water"], 0);
}

#[test]
fn a_verified_device_in_the_group_is_added_in_one_signed_roster() {
    let world = World::new();
    let mut vault = world.vault();
    let requests = json!([
        world.request("j_1", "dave", &world.idp, |_| {}),
        world.request("j_2", "erin", &world.idp, |c| c["groups"] =
            json!(["/other"])),
    ])
    .to_string();
    let approval = vault
        .approve(
            &world.roster,
            &world.jwks(),
            &requests,
            &rule("reader"),
            "[]",
            NOW,
        )
        .expect("approves");
    let outcomes = decisions(&approval.outcomes);
    assert_eq!(outcomes[0].1, "approved", "{outcomes:?}");
    assert_eq!(
        outcomes[1].1, "waiting",
        "no rule admits erin: {outcomes:?}"
    );
    assert_eq!(approval.version, Some(2));
    let roster = approval.roster.expect("a new roster");
    let described: Value =
        serde_json::from_str(&vault.verify_roster(&roster).expect("verifies")).expect("json");
    assert_eq!(described["version"], 2);
    let members: Vec<(&str, &str)> = described["members"]
        .as_array()
        .expect("members")
        .iter()
        .map(|m| {
            (
                m["label"].as_str().expect("label"),
                m["role"].as_str().expect("role"),
            )
        })
        .collect();
    assert_eq!(members, vec![("owner", "owner"), ("dave", "reader")]);

    let resealed = vault.advance(2).expect("advances");
    let reopened = Vault::open(&resealed, PASSPHRASE.to_owned()).expect("same passphrase");
    assert!(
        reopened.verify_roster(&world.roster).is_err(),
        "a roster older than the high-water mark is refused"
    );
    assert!(
        vault.advance(1).is_err(),
        "the high-water mark never goes down"
    );
}

#[test]
fn the_owner_chooses_a_role_for_a_verified_device_but_never_owner_or_ci() {
    let world = World::new();
    let vault = world.vault();
    let requests =
        json!([world.request("j_1", "dave", &world.idp, |c| c["groups"] = json!([]))]).to_string();
    let chosen = json!([{"id": "j_1", "role": "developer"}]).to_string();
    let approval = vault
        .approve(&world.roster, &world.jwks(), &requests, "[]", &chosen, NOW)
        .expect("approves");
    let outcome: Value = serde_json::from_str(&approval.outcomes).expect("json");
    assert_eq!(outcome[0]["decision"], "approved");
    assert_eq!(outcome[0]["role"], "developer");
    for role in ["owner", "ci"] {
        let chosen = json!([{"id": "j_1", "role": role}]).to_string();
        let refused = vault.approve(&world.roster, &world.jwks(), &requests, "[]", &chosen, NOW);
        assert!(
            refused.is_err(),
            "{role} is never given to a joining device"
        );
        assert!(
            vault
                .approve(
                    &world.roster,
                    &world.jwks(),
                    &requests,
                    &rule(role),
                    "[]",
                    NOW
                )
                .is_err()
        );
    }
}

#[test]
fn requests_whose_proof_fails_are_rejected_and_add_no_one() {
    let world = World::new();
    let vault = world.vault();
    let forger = random_key();
    let other_device = Identity::generate()
        .expect("device")
        .descriptor_string()
        .expect("d");
    let requests = json!([
        world.request("j_key", "a", &forger, |_| {}),
        world.request("j_nonce", "b", &world.idp, |c| {
            c["nonce"] = json!(join_nonce(&world.cache, &other_device));
        }),
        world.request("j_iss", "c", &world.idp, |c| c["iss"] =
            json!("https://evil.example.test")),
        world.request("j_aud", "d", &world.idp, |c| c["aud"] =
            json!("oxabl-cache:t_other")),
        world.request("j_old", "e", &world.idp, |c| c["iat"] =
            json!(NOW - 15 * 24 * 3600)),
        world.request("j_cache", "f", &world.idp, |c| {
            c["nonce"] = json!(join_nonce(&CacheId([4; 16]), "x"));
        }),
    ])
    .to_string();
    let approval = vault
        .approve(
            &world.roster,
            &world.jwks(),
            &requests,
            &rule("reader"),
            "[]",
            NOW,
        )
        .expect("runs");
    for (id, decision, reason) in decisions(&approval.outcomes) {
        assert_eq!(decision, "rejected", "{id}: {reason:?}");
    }
    assert!(approval.roster.is_none(), "nothing is signed");
}

#[test]
fn a_roster_not_signed_by_a_pinned_owner_is_refused() {
    let world = World::new();
    let vault = world.vault();
    let stranger = Identity::generate().expect("identity");
    let entry = MemberEntry::from_descriptor(
        "owner",
        Role::Owner,
        &stranger.descriptor().expect("descriptor"),
    )
    .expect("member");
    let forged = RosterDraft::genesis(world.cache, vec![entry])
        .expect("draft")
        .sign(&[&stranger])
        .expect("signed");
    assert!(vault.verify_roster(&forged).is_err());
    let requests = json!([world.request("j_1", "dave", &world.idp, |_| {})]).to_string();
    assert!(
        vault
            .approve(
                &forged,
                &world.jwks(),
                &requests,
                &rule("reader"),
                "[]",
                NOW
            )
            .is_err(),
        "approval refuses to build on a roster it cannot verify"
    );
}

#[test]
fn a_vault_without_a_pinned_issuer_approves_nothing() {
    let world = World::new();
    let vault = Vault::open(&world.sealed(None), PASSPHRASE.to_owned()).expect("opens");
    let requests = json!([world.request("j_1", "dave", &world.idp, |_| {})]).to_string();
    assert!(
        vault
            .approve(
                &world.roster,
                &world.jwks(),
                &requests,
                &rule("reader"),
                "[]",
                NOW
            )
            .is_err()
    );
}

#[test]
fn a_generated_passphrase_is_six_words_of_the_list() {
    let first = generate_passphrase().expect("passphrase");
    let second = generate_passphrase().expect("passphrase");
    let words: Vec<&str> = first.expose_secret().split('-').collect();
    assert_eq!(words.len(), PASSPHRASE_WORDS);
    assert!(
        words
            .iter()
            .all(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_lowercase())),
        "{words:?}"
    );
    assert_ne!(first.expose_secret(), second.expose_secret());
}

/// Signs `claims` with `alg` under a fresh key of that family, and returns the token and the
/// key set that holds the public key.
fn signed_with(alg: &str, claims: &Value) -> (String, Vec<u8>) {
    let header = URL_SAFE_NO_PAD.encode(json!({"alg": alg, "kid": "k1"}).to_string());
    let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
    let signed = format!("{header}.{payload}");
    let (signature, jwk) = match alg {
        "ES256" => {
            use p256::ecdsa::signature::Signer as _;
            use p256::elliptic_curve::Generate as _;
            let key = p256::ecdsa::SigningKey::generate_from_rng(&mut UnwrapErr(SysRng));
            let signature: p256::ecdsa::Signature = key.sign(signed.as_bytes());
            let point = key.verifying_key().to_sec1_point(false);
            let jwk = json!({"kty": "EC", "crv": "P-256", "kid": "k1",
                "x": URL_SAFE_NO_PAD.encode(point.x().expect("x")),
                "y": URL_SAFE_NO_PAD.encode(point.y().expect("y"))});
            (signature.to_bytes().to_vec(), jwk)
        }
        _ => {
            use rsa::signature::{SignatureEncoding, Signer as _};
            use rsa::traits::PublicKeyParts;
            let key = rsa::PrivateKey::new(&mut SysRng, 2048).expect("rsa key");
            let signer = rsa::pkcs1v15::SigningKey::<rsa::sha2::Sha256>::new(key.clone());
            let signature = signer.sign(signed.as_bytes()).to_vec();
            let jwk = json!({"kty": "RSA", "kid": "k1",
                "n": URL_SAFE_NO_PAD.encode(key.n().to_be_bytes_trimmed_vartime()),
                "e": URL_SAFE_NO_PAD.encode(key.e().to_be_bytes_trimmed_vartime())});
            (signature, jwk)
        }
    };
    let token = format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature));
    (token, json!({"keys": [jwk]}).to_string().into_bytes())
}

#[test]
fn rs256_and_es256_sign_ins_verify_in_the_browser_build_and_a_flipped_bit_does_not() {
    let world = World::new();
    let vault = world.vault();
    for alg in ["RS256", "ES256"] {
        let request = |id: &str, label: &str, flip: bool| {
            let device = Identity::generate().expect("device");
            let descriptor = device.descriptor_string().expect("descriptor");
            let claims = world.claims(&join_nonce(&world.cache, &descriptor), "/readers");
            let (token, jwks) = signed_with(alg, &claims);
            let mut token = token.into_bytes();
            if flip {
                let last = token.len() - 2;
                token[last] = if token[last] == b'A' { b'B' } else { b'A' };
            }
            let token = String::from_utf8(token).expect("ascii");
            (
                json!({"id": id, "label": label, "descriptor": descriptor, "id_token": token}),
                jwks,
            )
        };
        let (good, jwks) = request("j_good", "dave", false);
        let (flipped, flipped_jwks) = request("j_flip", "erin", true);
        let keys: Value = serde_json::from_slice(&jwks).expect("json");
        let other: Value = serde_json::from_slice(&flipped_jwks).expect("json");
        let mut both = keys["keys"].as_array().expect("keys").clone();
        let mut second = other["keys"][0].clone();
        second["kid"] = json!("k1");
        both.push(second);
        let requests = json!([good, flipped]).to_string();
        // The two keys share a kid, so each token is checked against both.
        let jwks = json!({"keys": both}).to_string().into_bytes();
        let approval = vault
            .approve(&world.roster, &jwks, &requests, &rule("reader"), "[]", NOW)
            .expect("runs");
        let outcomes = decisions(&approval.outcomes);
        assert_eq!(outcomes[0].1, "approved", "{alg}: {outcomes:?}");
        assert_eq!(outcomes[1].1, "rejected", "{alg}: {outcomes:?}");
    }
}

fn sealed_document(world: &World, edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let secret = world.owner.to_secret_string().expect("text");
    let mut document = json!({
        "identity": secret.expose_secret(), "version": 1, "tenant": world.tenant.to_text(),
        "cache": world.cache.to_text(), "high_water": 0, "issuer": ISSUER,
        "owner_keys": [world.owner.signing_public().iter().map(|b| format!("{b:02x}")).collect::<String>()],
    });
    edit(&mut document);
    let mut recipient = age::scrypt::Recipient::new(SecretString::from(PASSPHRASE.to_owned()));
    recipient.set_work_factor(10);
    age::encrypt(&recipient, document.to_string().as_bytes()).expect("sealed")
}

#[test]
fn a_vault_document_this_version_does_not_know_opens_nothing() {
    let world = World::new();
    let open = |sealed: Vec<u8>| Vault::open(&sealed, PASSPHRASE.to_owned()).is_ok();
    assert!(
        open(sealed_document(&world, |_| {})),
        "the well-formed document opens"
    );
    assert!(!open(sealed_document(&world, |d| d["version"] = json!(3))));
    assert!(!open(sealed_document(&world, |d| d["version"] = json!(2))));
    assert!(!open(
        sealed_document(&world, |d| d["issuer"] = json!("http://sso.example.test"))
    ));
    assert!(!open(
        sealed_document(&world, |d| d["owner_keys"] = json!([]))
    ));
    assert!(!open(
        sealed_document(&world, |d| d["owner_keys"] = json!(["zz"]))
    ));
}

#[test]
fn a_new_owner_opens_its_vault_and_its_first_roster_verifies() {
    let world = World::new();
    let created = oxabl_cache_web_crypto::create_owner(
        &world.tenant.to_text(),
        &world.cache.to_text(),
        ISSUER,
        "founder",
        None,
    )
    .expect("created");
    let vault = Vault::open(&created.vault, created.passphrase.clone()).expect("opens");
    let summary: Value = serde_json::from_str(&vault.summary()).expect("json");
    assert_eq!(summary["signing_key"], created.signing_key);
    assert_eq!(summary["owner_keys"], json!([created.signing_key]));
    assert_eq!(summary["high_water"], 1);
    let roster: Value =
        serde_json::from_str(&vault.verify_roster(&created.roster).expect("verifies"))
            .expect("json");
    assert_eq!(roster["members"][0]["role"], "owner");
    assert_eq!(roster["members"][0]["label"], "founder");
    assert!(Vault::open(&created.vault, PASSPHRASE.to_owned()).is_err());
}

const GUID: &str = "3f2c1d4e-8a7b-4c6d-9e0f-1a2b3c4d5e6f";
const OTHER_GUID: &str = "7b1e9a20-55c3-4d8e-a1f4-0c9d8e7f6a5b";

fn first_decision(vault: &Vault, world: &World, audience: &str) -> (String, Option<String>) {
    let requests =
        json!([world.request("j_1", "dave", &world.idp, |c| c["aud"] = json!(audience))])
            .to_string();
    let approval = vault
        .approve(
            &world.roster,
            &world.jwks(),
            &requests,
            &rule("reader"),
            "[]",
            NOW,
        )
        .expect("runs");
    let (_, decision, reason) = decisions(&approval.outcomes).remove(0);
    (decision, reason)
}

#[test]
fn a_version_1_vault_approves_the_default_audience_and_refuses_a_guid() {
    let world = World::new();
    let sealed = sealed_document(&world, |d| d["version"] = json!(1));
    let vault = Vault::open(&sealed, PASSPHRASE.to_owned()).expect("a version 1 vault opens");
    let default = format!("oxabl-cache:{}", world.tenant.to_text());
    let summary: Value = serde_json::from_str(&vault.summary()).expect("json");
    assert_eq!(summary["client_id"], default);
    assert_eq!(first_decision(&vault, &world, &default).0, "approved");
    assert_eq!(first_decision(&vault, &world, GUID).0, "rejected");
}

#[test]
fn a_repinned_vault_approves_the_new_client_id_and_keeps_its_owner_keys_and_high_water_mark() {
    let world = World::new();
    let mut vault = world.vault();
    vault.advance(1).expect("advances");
    let default = format!("oxabl-cache:{}", world.tenant.to_text());
    assert_eq!(first_decision(&vault, &world, GUID).0, "rejected");

    let sealed = vault.repin(&format!("{ISSUER}/"), GUID).expect("repins");
    let reopened = Vault::open(&sealed, PASSPHRASE.to_owned()).expect("same passphrase");
    for open in [&vault, &reopened] {
        let summary: Value = serde_json::from_str(&open.summary()).expect("json");
        assert_eq!(summary["client_id"], GUID);
        assert_eq!(summary["issuer"], ISSUER, "a trailing slash is dropped");
        assert_eq!(summary["high_water"], 1);
        assert_eq!(
            summary["owner_keys"],
            json!([hex(&world.owner.signing_public())])
        );
        assert_eq!(summary["signing_key"], hex(&world.owner.signing_public()));
        assert_eq!(first_decision(open, &world, GUID).0, "approved");
        assert_eq!(first_decision(open, &world, OTHER_GUID).0, "rejected");
        assert_eq!(first_decision(open, &world, &default).0, "rejected");
    }
    assert!(
        reopened.verify_roster(&world.roster).is_ok(),
        "the owner keys still pin the roster"
    );
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn a_repin_with_a_bad_issuer_or_client_id_changes_nothing() {
    let world = World::new();
    let mut vault = world.vault();
    let default = format!("oxabl-cache:{}", world.tenant.to_text());
    let long = "a".repeat(257);
    let attempts = [
        ("http://sso.example.test", GUID),
        ("sso.example.test", GUID),
        ("https://", GUID),
        (ISSUER, ""),
        (ISSUER, "has space"),
        (ISSUER, "new\nline"),
        (ISSUER, long.as_str()),
    ];
    for (issuer, client_id) in attempts {
        assert!(
            vault.repin(issuer, client_id).is_err(),
            "{issuer} {client_id:?}"
        );
    }
    let summary: Value = serde_json::from_str(&vault.summary()).expect("json");
    assert_eq!(summary["client_id"], default);
    assert_eq!(summary["issuer"], ISSUER);
}

#[test]
fn a_new_owner_can_pin_a_client_id_from_the_start() {
    let world = World::new();
    let created = oxabl_cache_web_crypto::create_owner(
        &world.tenant.to_text(),
        &world.cache.to_text(),
        ISSUER,
        "founder",
        Some(GUID),
    )
    .expect("created");
    let vault = Vault::open(&created.vault, created.passphrase.clone()).expect("opens");
    let summary: Value = serde_json::from_str(&vault.summary()).expect("json");
    assert_eq!(summary["client_id"], GUID);
    assert!(
        oxabl_cache_web_crypto::create_owner(
            &world.tenant.to_text(),
            &world.cache.to_text(),
            ISSUER,
            "founder",
            Some("has space"),
        )
        .is_err()
    );
}
