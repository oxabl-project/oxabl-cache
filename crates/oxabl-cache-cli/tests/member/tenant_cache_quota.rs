//! `tenant cache quota show|set|clear`: a cache follows its tenant's hard quota until the tenant
//! administrator gives it one of its own, at most the tenant's.

use oxabl_cache_e2e::netns;
use serde_json::json;

use crate::approve::{ADDRESS, Joining};

const TENANT_QUOTA: u64 = 50 << 30;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_administrator_sets_and_clears_a_caches_own_quota_and_a_member_is_refused() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let set = env
        .world
        .server
        .operator(
            "PUT",
            &format!("/admin/v1/tenants/{}/quota", env.world.tenant),
            Some(&json!({"hard_bytes": TENANT_QUOTA, "rate": 50, "burst": 200})),
        )
        .await;
    assert_eq!(set.status, 200, "{}", set.body);
    let admin = env.admin();

    let shown = admin.cli(&["tenant", "cache", "quota", "show"]).ok().json();
    assert_eq!(
        (&shown["id"], &shown["hard_bytes"], &shown["own_hard_bytes"]),
        (&json!(env.cache), &json!(TENANT_QUOTA), &json!(null)),
        "the repository's cache follows the tenant"
    );
    let text = admin.text(&["tenant", "cache", "quota", "show"]).ok();
    assert!(
        text.stdout.contains("follows the tenant's"),
        "{}",
        text.stdout
    );

    let own = admin
        .cli(&["tenant", "cache", "quota", "set", "10GiB"])
        .ok()
        .json();
    assert_eq!(
        (&own["hard_bytes"], &own["own_hard_bytes"]),
        (&json!(10_u64 << 30), &json!(10_u64 << 30))
    );
    let above = admin
        .cli(&["tenant", "cache", "quota", "set", "51GiB"])
        .exits(1);
    assert!(
        above.stderr.contains(&TENANT_QUOTA.to_string()),
        "the refusal names the tenant's quota: {}",
        above.stderr
    );
    let bad = admin
        .cli(&["tenant", "cache", "quota", "set", "10GB"])
        .exits(2);
    assert!(bad.stderr.contains("GiB"), "{}", bad.stderr);
    let zero = admin
        .cli(&["tenant", "cache", "quota", "set", "0GiB"])
        .exits(2);
    assert!(
        zero.stderr.contains("more than 0"),
        "an own quota of 0 would refuse every write: {}",
        zero.stderr
    );
    let kept = admin.cli(&["tenant", "cache", "quota", "show"]).ok().json();
    assert_eq!(
        kept["own_hard_bytes"],
        json!(10_u64 << 30),
        "0 changed nothing"
    );

    let cleared = admin
        .cli(&["tenant", "cache", "quota", "clear", "--cache", &env.cache])
        .ok()
        .json();
    assert_eq!(
        (&cleared["hard_bytes"], &cleared["own_hard_bytes"]),
        (&json!(TENANT_QUOTA), &json!(null)),
        "a cleared cache follows the tenant again"
    );

    let member = env.reader().await;
    let refused = member
        .cli(&["tenant", "cache", "quota", "set", "1GiB"])
        .exits(1);
    assert!(
        refused.stderr.contains("tenant:admin"),
        "{}",
        refused.stderr
    );
}
