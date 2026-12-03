//! `tenant users|grants|policies`: the administrator reads what the tenant holds.

use oxabl_cache_e2e::netns;
use serde_json::json;

use crate::approve::{ADDRESS, Joining};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_administrator_reads_users_grants_and_workload_policies() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let admin = env.admin();
    let (_alice, filed) = env.join("alice", "/oxabl-readers").await;
    assert_eq!(filed.status, 201, "{}", filed.body);

    let registered = env
        .world
        .server
        .api(
            &env.world.tenant_admin,
            "POST",
            "/v1/tenant/users",
            Some(&json!({"issuer": env.issuer, "subject": "dana", "label": "dana"})),
        )
        .await;
    assert_eq!(registered.status, 201, "{}", registered.body);
    let principal = registered.json()["id"].as_str().expect("id").to_owned();
    let granted = env
        .world
        .server
        .api(
            &env.world.tenant_admin,
            "PUT",
            "/v1/tenant/grants",
            Some(&json!({"principal": principal, "cache": env.cache, "scopes": ["read"]})),
        )
        .await;
    assert_eq!(granted.status, 204, "{}", granted.body);
    let policy = env
        .world
        .server
        .api(
            &env.world.tenant_admin,
            "POST",
            "/v1/tenant/oidc/policies",
            Some(&json!({
                "name": "ci-main", "issuer": env.issuer,
                "claims": {"sub": "secret-ci-subject"},
                "grants": [{"cache": env.cache, "scopes": ["read", "write:trusted"]}],
            })),
        )
        .await;
    assert_eq!(policy.status, 201, "{}", policy.body);

    let users = admin.cli(&["tenant", "users"]).ok().json();
    let labels: Vec<&str> = users["users"]
        .as_array()
        .expect("users")
        .iter()
        .map(|user| user["label"].as_str().expect("label"))
        .collect();
    assert!(
        labels.contains(&"dana") && labels.contains(&"alice"),
        "{users}"
    );
    let text = admin.text(&["tenant", "users"]).ok();
    assert!(text.stdout.contains("dana"), "{}", text.stdout);

    let grants = admin.cli(&["tenant", "grants"]).ok().json();
    let found = grants["grants"]
        .as_array()
        .expect("grants")
        .iter()
        .any(|grant| {
            grant["principal"] == principal
                && grant["cache"] == env.cache
                && grant["scopes"] == json!(["read"])
        });
    assert!(found, "{grants}");
    let text = admin.text(&["tenant", "grants"]).ok();
    assert!(
        text.stdout.contains(&format!("{}: read", env.cache)),
        "{}",
        text.stdout
    );

    let policies = admin.cli(&["tenant", "policies"]).ok();
    assert!(
        !policies.everything().contains("secret-ci-subject"),
        "the server never shows a claim value: {}",
        policies.everything()
    );
    let policies = policies.json();
    assert_eq!(policies["policies"][0]["name"], "ci-main", "{policies}");
    assert_eq!(policies["policies"][0]["claims"], json!(["sub"]));
    let text = admin.text(&["tenant", "policies"]).ok();
    assert!(text.stdout.contains("ci-main"), "{}", text.stdout);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_reads_none_of_it() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let member = env.reader().await;
    for command in ["users", "grants", "policies"] {
        let refused = member.cli(&["tenant", command]).exits(1);
        assert!(
            refused.stderr.contains("tenant:admin"),
            "{command}: {}",
            refused.stderr
        );
        assert_eq!(refused.stdout, "", "{command} printed nothing");
    }
}
