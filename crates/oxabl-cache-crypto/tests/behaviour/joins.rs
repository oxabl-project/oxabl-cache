//! Join approval decides each request on its own proof, and never admits an owner or CI key.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::{Signer, SigningKey};
use oxabl_cache_crypto::Identity;
use oxabl_cache_crypto::id_token::KeySet;
use oxabl_cache_crypto::join::{
    ApprovalRule, JoinDecision, JoinRequest, JoinScope, join_nonce, plan_admissions,
};
use oxabl_cache_format::{CacheId, Role};
use serde_json::json;

use crate::support::world::member;

const ISSUER: &str = "https://sso.example.test";
const TENANT: &str = "t_aaaaaaaaaaaaaaaaaaaaaaaaaa";
const NOW: i64 = 1_800_000_000;
const CACHE: CacheId = CacheId([9; 16]);

fn idp() -> (SigningKey, KeySet) {
    let key = SigningKey::from_bytes(&[11; 32]);
    let x = URL_SAFE_NO_PAD.encode(key.verifying_key().as_bytes());
    let jwks = json!({"keys": [{"kty": "OKP", "crv": "Ed25519", "x": x}]}).to_string();
    (key, KeySet::parse(jwks.as_bytes()).expect("key set"))
}

fn request(id: &str, label: &str, device: &Identity, key: &SigningKey) -> JoinRequest {
    let descriptor = device.descriptor_string().expect("descriptor");
    let claims = json!({
        "iss": ISSUER, "sub": id, "aud": format!("oxabl-cache:{TENANT}"), "iat": NOW,
        "nonce": join_nonce(&CACHE, &descriptor), "groups": ["/staff"],
    });
    let signed = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(json!({"alg": "EdDSA"}).to_string()),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    );
    let signature = URL_SAFE_NO_PAD.encode(key.sign(signed.as_bytes()).to_bytes());
    JoinRequest {
        id: id.to_owned(),
        label: label.to_owned(),
        descriptor,
        id_token: format!("{signed}.{signature}"),
    }
}

fn staff(role: Role) -> Vec<ApprovalRule> {
    vec![ApprovalRule {
        claim: "groups".to_owned(),
        value: "/staff".to_owned(),
        role,
    }]
}

#[test]
fn a_rule_or_a_choice_for_owner_or_ci_admits_no_one() {
    let (key, keys) = idp();
    let owner = Identity::generate().expect("identity");
    let members = vec![member("owner", Role::Owner, &owner)];
    let device = Identity::generate().expect("identity");
    let requests = [request("j_1", "dave", &device, &key)];
    let scope = JoinScope {
        keys: &keys,
        issuer: ISSUER,
        tenant: TENANT,
        cache: &CACHE,
        now: NOW,
    };
    for role in [Role::Owner, Role::Ci] {
        let by_rule = plan_admissions(&members, &requests, scope, &staff(role), &[]);
        assert_eq!(
            by_rule.outcomes[0].decision,
            JoinDecision::Waiting,
            "{role:?}"
        );
        assert!(by_rule.added.is_empty());
        let by_choice =
            plan_admissions(&members, &requests, scope, &[], &[("j_1".to_owned(), role)]);
        assert_eq!(
            by_choice.outcomes[0].decision,
            JoinDecision::Waiting,
            "{role:?}"
        );
        assert!(by_choice.added.is_empty());
    }
}

#[test]
fn a_device_already_in_the_roster_or_asked_twice_is_added_once() {
    let (key, keys) = idp();
    let owner = Identity::generate().expect("identity");
    let known = Identity::generate().expect("identity");
    let members = vec![
        member("owner", Role::Owner, &owner),
        member("dave", Role::Reader, &known),
    ];
    let fresh = Identity::generate().expect("identity");
    let requests = [
        request("j_known", "dave-laptop", &known, &key),
        request("j_a", "erin", &fresh, &key),
        request("j_b", "erin", &fresh, &key),
        request(
            "j_label",
            "dave",
            &Identity::generate().expect("identity"),
            &key,
        ),
        request(
            "j_same",
            "erin",
            &Identity::generate().expect("identity"),
            &key,
        ),
    ];
    let scope = JoinScope {
        keys: &keys,
        issuer: ISSUER,
        tenant: TENANT,
        cache: &CACHE,
        now: NOW,
    };
    let plan = plan_admissions(&members, &requests, scope, &staff(Role::Reader), &[]);
    let decisions: Vec<&JoinDecision> = plan.outcomes.iter().map(|o| &o.decision).collect();
    assert_eq!(
        decisions,
        [
            &JoinDecision::Approved {
                label: "dave".to_owned(),
                role: Role::Reader
            },
            &JoinDecision::Approved {
                label: "erin".to_owned(),
                role: Role::Reader
            },
            &JoinDecision::Rejected("the device asked twice"),
            &JoinDecision::Approved {
                label: "dave-2".to_owned(),
                role: Role::Reader
            },
            &JoinDecision::Approved {
                label: "erin-2".to_owned(),
                role: Role::Reader
            },
        ]
    );
    let added: Vec<&str> = plan.added.iter().map(|m| m.label.as_str()).collect();
    assert_eq!(added, ["erin", "dave-2", "erin-2"]);
}
