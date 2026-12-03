//! `tenant issuer list|add|remove`: the tenant administrator registers the issuers whose ID
//! tokens the server accepts, and a shared issuer needs a required claim.

use oxabl_cache_e2e::netns;
use serde_json::{Value, json};

use crate::approve::{ADDRESS, Joining, PREFIX};

const SHARED: &str = "https://10.99.0.10/shared";
const SHARED_CONFIG: &str = "shared_issuers = [\"https://10.99.0.10/shared\"]";

fn issuers(listed: &Value) -> Vec<(String, Value)> {
    listed["issuers"]
        .as_array()
        .expect("issuers")
        .iter()
        .map(|issuer| {
            (
                issuer["issuer"].as_str().expect("issuer").to_owned(),
                issuer["required_claim"].clone(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_administrator_lists_the_issuers_and_a_member_is_refused() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let admin = env.admin();

    let listed = admin.cli(&["tenant", "issuer", "list"]).ok().json();
    assert_eq!(
        issuers(&listed),
        [(env.issuer.clone(), Value::Null)],
        "the registered issuer, without a required claim"
    );
    let audiences = &listed["issuers"][0]["audiences"];
    assert!(
        audiences
            .as_array()
            .expect("audiences")
            .iter()
            .any(|a| *a == format!("oxabl-cache:{}", env.world.tenant)),
        "{listed}"
    );
    let text = admin.text(&["tenant", "issuer", "list"]).ok();
    assert!(text.stdout.contains(&env.issuer), "{}", text.stdout);
    assert!(
        text.stdout.contains("required claim  none"),
        "{}",
        text.stdout
    );

    let member = env.reader().await;
    let refused = member.cli(&["tenant", "issuer", "list"]).exits(1);
    assert!(
        refused.stderr.contains("tenant:admin"),
        "a member is told what is missing: {}",
        refused.stderr
    );
    let added = member
        .cli(&["tenant", "issuer", "add", &env.issuer])
        .exits(1);
    assert!(added.stderr.contains("tenant:admin"), "{}", added.stderr);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_issuer_is_refused_without_a_required_claim_and_accepted_with_one() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start_with(SHARED_CONFIG).await;
    env._idp.publish("/shared", vec![env.key.clone()]);
    let admin = env.admin();

    let bare = admin
        .cli(&["tenant", "issuer", "add", SHARED, "--id-claim", "sub"])
        .exits(1);
    assert!(
        bare.stderr.contains("shared issuer") && bare.stderr.contains("--required-claim"),
        "the refusal names the flag: {}",
        bare.stderr
    );
    let listed = admin.cli(&["tenant", "issuer", "list"]).ok().json();
    assert!(
        issuers(&listed).iter().all(|(issuer, _)| issuer != SHARED),
        "nothing was registered: {listed}"
    );

    let malformed = admin
        .cli(&[
            "tenant",
            "issuer",
            "add",
            SHARED,
            "--id-claim",
            "sub",
            "--required-claim",
            "hd",
        ])
        .exits(2);
    assert!(
        malformed.stderr.contains("<claim>=<value>"),
        "{}",
        malformed.stderr
    );

    let args = [
        "tenant",
        "issuer",
        "add",
        SHARED,
        "--id-claim",
        "sub",
        "--required-claim",
        "hd=acme.example",
    ];
    let added = admin.cli(&args).ok();
    assert!(
        !added.everything().contains("acme.example"),
        "the value is never shown: {}",
        added.everything()
    );
    let added = added.json();
    assert_eq!(added["created"], true, "{added}");
    assert_eq!(added["required_claim"]["claim"], "hd", "{added}");
    assert_eq!(admin.cli(&args).ok().json()["created"], false, "{added}");
    let other = admin
        .cli(&[
            "tenant",
            "issuer",
            "add",
            SHARED,
            "--id-claim",
            "sub",
            "--required-claim",
            "hd=globex.example",
        ])
        .exits(1);
    assert!(other.stderr.contains("409"), "{}", other.stderr);

    let dummy = admin.secret_file("proof", "not.checked.before-the-claim-rule");
    let cleared = admin
        .cli(&[
            "tenant",
            "sign-in",
            "set",
            "--issuer",
            SHARED,
            "--client-id",
            "client-x",
            "--id-token-file",
            &dummy.display().to_string(),
            "--no-required-claim",
        ])
        .exits(1);
    assert!(
        cleared.stderr.contains("shared issuer") && cleared.stderr.contains("--required-claim"),
        "clearing a shared issuer's claim names the flag too: {}",
        cleared.stderr
    );
    let listed = admin.cli(&["tenant", "issuer", "list"]).ok().json();
    assert_eq!(
        issuers(&listed)
            .iter()
            .find(|(issuer, _)| issuer == SHARED)
            .map(|(_, claim)| claim.clone()),
        Some(json!({"claim": "hd"})),
        "the claim is still there: {listed}"
    );

    let text = admin.text(&["tenant", "issuer", "list"]).ok();
    assert!(
        text.stdout.contains("required claim  hd"),
        "{}",
        text.stdout
    );
    assert!(!text.stdout.contains("acme.example"), "{}", text.stdout);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_issuer_is_removed_by_name_and_a_member_cannot_remove_it() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let admin = env.admin();
    let member = env.reader().await;

    let refused = member
        .cli(&["tenant", "issuer", "remove", &env.issuer])
        .exits(1);
    assert!(
        refused.stderr.contains("tenant:admin"),
        "{}",
        refused.stderr
    );
    let listed = admin.cli(&["tenant", "issuer", "list"]).ok().json();
    assert_eq!(issuers(&listed).len(), 1, "the member removed nothing");

    let removed = admin
        .cli(&["tenant", "issuer", "remove", &env.issuer])
        .ok()
        .json();
    assert_eq!(removed["removed"], env.issuer);
    let listed = admin.cli(&["tenant", "issuer", "list"]).ok().json();
    assert!(issuers(&listed).is_empty(), "{listed}");
    let unknown = admin
        .cli(&[
            "tenant",
            "issuer",
            "remove",
            &format!("https://10.99.0.10{PREFIX}-none"),
        ])
        .exits(1);
    assert!(unknown.stderr.contains("refused"), "{}", unknown.stderr);
}
