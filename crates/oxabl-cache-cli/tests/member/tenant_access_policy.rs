//! `tenant access-policy list|add|remove`: which claim value signs a person in.

use oxabl_cache_e2e::netns;
use serde_json::Value;

use crate::approve::{ADDRESS, Joining};

fn names(listed: &Value) -> Vec<String> {
    let mut names: Vec<String> = listed["policies"]
        .as_array()
        .expect("policies")
        .iter()
        .map(|policy| policy["name"].as_str().expect("name").to_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_administrator_lists_adds_and_removes_policies_and_the_value_is_never_shown() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let admin = env.admin();

    let listed = admin.cli(&["tenant", "access-policy", "list"]).ok().json();
    assert_eq!(names(&listed), ["readers", "staff"], "{listed}");
    let readers = &listed["policies"]
        .as_array()
        .expect("policies")
        .iter()
        .find(|p| p["name"] == "readers")
        .expect("readers")
        .clone();
    assert_eq!(readers["claim"], "groups");
    assert_eq!(readers["grants"][0]["cache"], env.cache);
    assert_eq!(readers["grants"][0]["scopes"][0], "read");

    let add = [
        "tenant",
        "access-policy",
        "add",
        "contractors",
        "--issuer",
        &env.issuer,
        "--claim",
        "groups=/secret-contractors",
        "--scopes",
        "read,write:personal",
    ];
    let added = admin.cli(&add).ok();
    assert!(
        !added.everything().contains("secret-contractors"),
        "{}",
        added.everything()
    );
    assert_eq!(added.json()["created"], true);
    assert_eq!(admin.cli(&add).ok().json()["created"], false, "identical");
    let changed = admin
        .cli(&[
            "tenant",
            "access-policy",
            "add",
            "contractors",
            "--issuer",
            &env.issuer,
            "--claim",
            "groups=/another-group",
            "--scopes",
            "read",
        ])
        .exits(1);
    assert!(changed.stderr.contains("409"), "{}", changed.stderr);

    let text = admin.text(&["tenant", "access-policy", "list"]).ok();
    assert!(text.stdout.contains("contractors"), "{}", text.stdout);
    assert!(
        !text.stdout.contains("secret-contractors"),
        "{}",
        text.stdout
    );
    let listed = admin.cli(&["tenant", "access-policy", "list"]).ok().json();
    let contractors = listed["policies"]
        .as_array()
        .expect("policies")
        .iter()
        .find(|p| p["name"] == "contractors")
        .expect("contractors")
        .clone();
    assert_eq!(
        contractors["grants"][0]["cache"], env.cache,
        "the repository's cache is the default"
    );

    let removed = admin
        .cli(&["tenant", "access-policy", "remove", "contractors"])
        .ok()
        .json();
    assert_eq!(removed["removed"], "contractors");
    let listed = admin.cli(&["tenant", "access-policy", "list"]).ok().json();
    assert_eq!(names(&listed), ["readers", "staff"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_policy_that_the_server_refuses_or_cannot_be_placed_is_refused() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let admin = env.admin();

    let escalation = admin
        .cli(&[
            "tenant",
            "access-policy",
            "add",
            "root",
            "--issuer",
            &env.issuer,
            "--claim",
            "groups=/everyone",
            "--scopes",
            "cache:admin",
        ])
        .exits(1);
    assert!(escalation.stderr.contains("400"), "{}", escalation.stderr);
    let no_issuer = admin
        .cli(&[
            "tenant",
            "access-policy",
            "add",
            "nobody",
            "--claim",
            "groups=/x",
            "--scopes",
            "read",
        ])
        .exits(2);
    assert!(
        no_issuer.stderr.contains("--issuer"),
        "the tenant has no sign-in to default to: {}",
        no_issuer.stderr
    );
    let malformed = admin
        .cli(&[
            "tenant",
            "access-policy",
            "add",
            "nobody",
            "--issuer",
            &env.issuer,
            "--claim",
            "groups",
            "--scopes",
            "read",
        ])
        .exits(2);
    assert!(
        malformed.stderr.contains("<claim>=<value>"),
        "{}",
        malformed.stderr
    );
    let listed = admin.cli(&["tenant", "access-policy", "list"]).ok().json();
    assert_eq!(names(&listed), ["readers", "staff"], "nothing was created");

    let member = env.reader().await;
    for args in [
        &["tenant", "access-policy", "list"][..],
        &["tenant", "access-policy", "remove", "readers"][..],
    ] {
        let refused = member.cli(args).exits(1);
        assert!(
            refused.stderr.contains("tenant:admin"),
            "{}",
            refused.stderr
        );
    }
    let listed = admin.cli(&["tenant", "access-policy", "list"]).ok().json();
    assert_eq!(
        names(&listed),
        ["readers", "staff"],
        "the member removed nothing"
    );
}
