//! `tenant sign-in show|set|clear`: changing the pair people sign in with needs a fresh ID
//! token for the new pair as proof, from a file or from a device sign-in.

use std::sync::Arc;

use oxabl_cache_e2e::idp::device::Device;
use oxabl_cache_e2e::netns;
use serde_json::{Value, json};

use crate::approve::{ADDRESS, Joining, PREFIX};

const GUID: &str = "3f2c1d4e-8a7b-4c6d-9e0f-1a2b3c4d5e6f";
const NEXT_GUID: &str = "7b1e9a20-55c3-4d8e-a1f4-0c9d8e7f6a5b";

fn shown(admin: &crate::support::person::Person) -> Value {
    admin.cli(&["tenant", "sign-in", "show"]).ok().json()
}

/// The flow clients of a sign-in whose flows have no client id of their own.
fn flows(client_id: &str) -> Value {
    let flow = json!({"client_id": client_id, "state": "active", "pending_until": null, "secret_set": false});
    json!({"device": flow, "loopback": flow})
}

fn required_claim(admin: &crate::support::person::Person, issuer: &str) -> Value {
    let listed = admin.cli(&["tenant", "issuer", "list"]).ok().json();
    listed["issuers"]
        .as_array()
        .expect("issuers")
        .iter()
        .find(|found| found["issuer"] == issuer)
        .expect("the issuer")["required_claim"]
        .clone()
}

fn device(env: &Joining, client_id: &str, audience: &str) {
    env._idp.device(
        PREFIX,
        Device {
            client_id: client_id.to_owned(),
            key: Arc::clone(&env.key),
            subject: "admin".to_owned(),
            audience: Some(audience.to_owned()),
            pending_polls: 0,
            slow_down: false,
            deny: false,
        },
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_proof_from_a_file_sets_the_pair_and_one_that_does_not_match_changes_nothing() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let admin = env.admin();
    assert_eq!(shown(&admin), json!({"issuer": null, "client_id": null}));
    let text = admin.text(&["tenant", "sign-in", "show"]).ok();
    assert!(text.stdout.contains("no sign-in"), "{}", text.stdout);

    let set = |name: &str, token: &str| {
        let file = admin.secret_file(name, token);
        admin.cli(&[
            "tenant",
            "sign-in",
            "set",
            "--issuer",
            &env.issuer,
            "--client-id",
            GUID,
            "--id-token-file",
            &file.display().to_string(),
        ])
    };
    for (name, token, why) in [
        (
            "other-audience",
            env.proof(NEXT_GUID, 0, json!({})),
            "another client id",
        ),
        (
            "old",
            env.proof(GUID, 11 * 60, json!({})),
            "a token 11 minutes old",
        ),
    ] {
        let refused = set(name, &token).exits(1);
        assert!(
            refused.stderr.contains("403") && refused.stderr.contains("exactly the client id"),
            "{why}: the refusal names the rules of a proof: {}",
            refused.stderr
        );
        assert_eq!(
            shown(&admin)["client_id"],
            Value::Null,
            "{why} sets nothing"
        );
    }
    let missing = admin
        .cli(&[
            "tenant",
            "sign-in",
            "set",
            "--issuer",
            &env.issuer,
            "--client-id",
            GUID,
            "--id-token-file",
            &admin.file("no-such-file").display().to_string(),
        ])
        .exits(2);
    assert!(
        missing.stderr.contains("no-such-file"),
        "{}",
        missing.stderr
    );

    let good = env.proof(GUID, 0, json!({}));
    let done = set("good", &good).ok().json();
    assert_eq!(done["client_id"], GUID, "{done}");
    assert_eq!(
        shown(&admin),
        json!({"issuer": env.issuer, "client_id": GUID, "required_claim": null, "clients": flows(GUID)})
    );
    let public = env
        .world
        .server
        .api(
            "",
            "GET",
            &format!("/v1/auth/login-config?tenant={}", env.world.tenant),
            None,
        )
        .await;
    assert_eq!(public.json()["client_id"], GUID, "{}", public.body);

    let reused = set("reused", &good).exits(1);
    assert!(
        reused.stderr.contains("403"),
        "a proof is used once: {}",
        reused.stderr
    );

    let member = env.reader().await;
    for args in [
        &["tenant", "sign-in", "show"][..],
        &["tenant", "sign-in", "clear"][..],
    ] {
        let refused = member.cli(args).exits(1);
        assert!(
            refused.stderr.contains("tenant:admin"),
            "{}",
            refused.stderr
        );
    }
    assert_eq!(
        shown(&admin)["client_id"],
        GUID,
        "the member cleared nothing"
    );

    admin.cli(&["tenant", "sign-in", "clear"]).ok();
    assert_eq!(shown(&admin)["client_id"], Value::Null);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_sign_in_at_the_new_pair_is_the_proof_when_no_file_is_given() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let admin = env.admin();

    device(&env, GUID, GUID);
    let set = admin
        .cli(&[
            "tenant",
            "sign-in",
            "set",
            "--issuer",
            &env.issuer,
            "--client-id",
            GUID,
            "--ca-file",
            &env.ca_file,
        ])
        .ok();
    assert!(
        set.stderr.contains("WDJB-MJHT"),
        "the code is shown on stderr: {}",
        set.stderr
    );
    assert_eq!(shown(&admin)["client_id"], GUID);
    let asked = env._idp.device_requests(PREFIX);
    assert!(
        asked[0].contains(&format!("client_id={GUID}")),
        "the sign-in is at the new pair: {asked:?}"
    );

    device(&env, NEXT_GUID, "someone-else");
    let wrong = admin
        .cli(&[
            "tenant",
            "sign-in",
            "set",
            "--client-id",
            NEXT_GUID,
            "--ca-file",
            &env.ca_file,
        ])
        .exits(1);
    assert!(
        wrong.stderr.contains("audience"),
        "a token for another audience never leaves the process: {}",
        wrong.stderr
    );
    assert_eq!(
        shown(&admin),
        json!({"issuer": env.issuer, "client_id": GUID, "required_claim": null, "clients": flows(GUID)}),
        "the issuer defaulted to the current sign-in's and nothing changed"
    );

    device(&env, NEXT_GUID, NEXT_GUID);
    admin
        .cli(&[
            "tenant",
            "sign-in",
            "set",
            "--client-id",
            NEXT_GUID,
            "--ca-file",
            &env.ca_file,
        ])
        .ok();
    assert_eq!(shown(&admin)["client_id"], NEXT_GUID);

    let no_issuer = {
        admin.cli(&["tenant", "sign-in", "clear"]).ok();
        admin
            .cli(&["tenant", "sign-in", "set", "--client-id", GUID])
            .exits(2)
    };
    assert!(
        no_issuer.stderr.contains("--issuer"),
        "{}",
        no_issuer.stderr
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_required_claim_is_kept_set_or_cleared_and_the_proof_carries_what_results() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let admin = env.admin();
    let acme = json!({"hd": "acme.example"});
    let run = |client_id: &str, token: String, flags: &[&str]| {
        let file = admin.secret_file(&format!("proof-{client_id}"), &token);
        let mut args = vec![
            "tenant",
            "sign-in",
            "set",
            "--issuer",
            &env.issuer,
            "--client-id",
            client_id,
            "--id-token-file",
        ];
        let path = file.display().to_string();
        args.push(&path);
        args.extend_from_slice(flags);
        admin.cli(&args)
    };

    let bare = run(
        GUID,
        env.proof(GUID, 0, json!({})),
        &["--required-claim", "hd=acme.example"],
    )
    .exits(1);
    assert!(bare.stderr.contains("403"), "{}", bare.stderr);
    assert_eq!(
        required_claim(&admin, &env.issuer),
        Value::Null,
        "nothing was set"
    );
    run(
        GUID,
        env.proof(GUID, 0, acme.clone()),
        &["--required-claim", "hd=acme.example"],
    )
    .ok();
    assert_eq!(required_claim(&admin, &env.issuer), json!({"claim": "hd"}));
    assert_eq!(
        shown(&admin)["required_claim"],
        json!({"claim": "hd"}),
        "sign-in show names the claim"
    );
    let text = admin.text(&["tenant", "sign-in", "show"]).ok();
    assert!(
        text.stdout.contains("required claim  hd") && !text.stdout.contains("acme.example"),
        "the claim is named and its value never shown: {}",
        text.stdout
    );

    let lacking = run("client-two", env.proof("client-two", 0, json!({})), &[]).exits(1);
    assert!(
        lacking.stderr.contains("403"),
        "without a flag the stored claim stays: {}",
        lacking.stderr
    );
    assert_eq!(shown(&admin)["client_id"], GUID);
    run("client-two", env.proof("client-two", 0, acme), &[]).ok();
    assert_eq!(shown(&admin)["client_id"], "client-two");
    assert_eq!(
        required_claim(&admin, &env.issuer),
        json!({"claim": "hd"}),
        "kept"
    );

    run(
        "client-three",
        env.proof("client-three", 0, json!({})),
        &["--no-required-claim"],
    )
    .ok();
    assert_eq!(required_claim(&admin, &env.issuer), Value::Null, "cleared");
    assert_eq!(
        shown(&admin)["required_claim"],
        Value::Null,
        "sign-in show agrees"
    );
    let text = admin.text(&["tenant", "sign-in", "show"]).ok();
    assert!(
        text.stdout.contains("required claim  none"),
        "{}",
        text.stdout
    );

    let both = run(
        "client-four",
        env.proof("client-four", 0, json!({})),
        &["--required-claim", "hd=acme.example", "--no-required-claim"],
    )
    .exits(2);
    assert!(
        both.stderr.contains("--no-required-claim"),
        "{}",
        both.stderr
    );
}
