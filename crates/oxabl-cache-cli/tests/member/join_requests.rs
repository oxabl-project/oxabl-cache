//! `join-requests list`: the owner sees who asked to join, without anything the server has
//! not verified being shown as fact.

use oxabl_cache_e2e::netns;

use crate::approve::{ADDRESS, Joining};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owner_lists_requests_by_state_and_no_id_token_is_printed() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let none = env.owner.cli(&["join-requests", "list"]).ok().json();
    assert_eq!(none["requests"].as_array().expect("requests").len(), 0);

    for (name, group) in [
        ("alice", "/oxabl-readers"),
        ("bob", "/oxabl-readers"),
        ("carol", "/staff"),
    ] {
        let (_, filed) = env.join(name, group).await;
        assert_eq!(filed.status, 201, "{}", filed.body);
        // `created_at` is in whole seconds: one second apart, the order is the filing order.
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    }
    let pending = env.owner.cli(&["join-requests", "list"]).ok();
    assert!(
        !pending.stdout.contains("eyJ"),
        "an unverified ID token is not printed: {}",
        pending.stdout
    );
    let pending = pending.json();
    let labels: Vec<&str> = pending["requests"]
        .as_array()
        .expect("requests")
        .iter()
        .map(|request| request["label"].as_str().expect("label"))
        .collect();
    assert_eq!(labels, ["alice", "bob", "carol"], "oldest first: {pending}");
    let first = &pending["requests"][0];
    assert!(
        first["id"].as_str().expect("id").starts_with("j_"),
        "{first}"
    );
    assert_eq!(first["state"], "pending");
    assert!(first["descriptor"].as_str().is_some_and(|d| !d.is_empty()));
    assert!(first.get("id_token").is_none(), "{first}");
    let text = env.owner.text(&["join-requests", "list"]).ok();
    assert!(
        text.stdout.contains("alice") && text.stdout.contains("pending"),
        "{}",
        text.stdout
    );

    env.owner
        .cli(&[
            "approve",
            "--admit",
            "groups=/oxabl-readers",
            "--ca-file",
            &env.ca_file,
        ])
        .ok();
    let still = env.owner.cli(&["join-requests", "list"]).ok().json();
    assert_eq!(still["requests"].as_array().expect("requests").len(), 1);
    assert_eq!(still["requests"][0]["label"], "carol");
    let approved = env
        .owner
        .cli(&["join-requests", "list", "--state", "approved"])
        .ok()
        .json();
    let labels: Vec<&str> = approved["requests"]
        .as_array()
        .expect("requests")
        .iter()
        .map(|request| request["label"].as_str().expect("label"))
        .collect();
    assert_eq!(labels, ["alice", "bob"], "{approved}");
    assert!(approved["requests"][0]["decided_at"].is_i64(), "{approved}");
    let rejected = env
        .owner
        .cli(&["join-requests", "list", "--state", "rejected"])
        .ok()
        .json();
    assert_eq!(rejected["requests"].as_array().expect("requests").len(), 0);
    env.owner
        .cli(&["join-requests", "list", "--state", "unknown"])
        .exits(2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_without_cache_admin_is_refused() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let (_, filed) = env.join("alice", "/oxabl-readers").await;
    assert_eq!(filed.status, 201, "{}", filed.body);
    let member = env.reader().await;
    let refused = member.cli(&["join-requests", "list"]).exits(1);
    assert!(refused.stderr.contains("cache:admin"), "{}", refused.stderr);
    assert!(!refused.stdout.contains("alice"), "{}", refused.stdout);
}
