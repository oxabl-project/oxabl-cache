//! The dispute route: an operator with `audiences:write` takes an (issuer, client id) pair
//! away from a suspended tenant that holds it, with or without the reservation.

use crate::support::{ADDRESSES, Env, conflict_reason, key, proof};
use oxabl_cache_e2e::cache_server::{Reply, Tenant};
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::netns;
use serde_json::json;
use std::sync::Arc;

const PEOPLE: &str = "https://idp.test/people";
const CLIENT_ID: &str = "0oa-disputed";

async fn scoped(env: &Env, scopes: &[&str]) -> String {
    let created = env
        .server
        .operator(
            "POST",
            "/admin/v1/operator-tokens",
            Some(&json!({"name": "disputes", "scopes": scopes})),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.body);
    created.json()["token"].as_str().expect("token").to_owned()
}

async fn release(env: &Env, token: &str, tenant: &str, skip_reservation: bool) -> Reply {
    env.server
        .operator_as(
            token,
            "POST",
            "/admin/v1/audiences/release",
            Some(&json!({
                "tenant": tenant, "issuer": PEOPLE, "audience": CLIENT_ID,
                "skip_reservation": skip_reservation,
            })),
        )
        .await
}

/// Registers the people issuer for `tenant` and makes (issuer, `CLIENT_ID`) its sign-in.
async fn hold(env: &Env, tenant: &Tenant, signing: &Arc<SigningKey>) -> Reply {
    let registered = env
        .server
        .api(
            &tenant.admin,
            "POST",
            "/v1/tenant/oidc/issuers",
            Some(&json!({"issuer": PEOPLE, "shape": "custom", "id_claims": ["sub"]})),
        )
        .await;
    assert!(
        registered.status == 201 || registered.status == 200,
        "{}",
        registered.body
    );
    env.set_sign_in(
        &tenant.admin,
        PEOPLE,
        CLIENT_ID,
        &proof(signing, PEOPLE, CLIENT_ID),
    )
    .await
}

async fn suspend(env: &Env, tenant: &Tenant) {
    let path = format!("/admin/v1/tenants/{}", tenant.id);
    let done = env
        .server
        .operator("PATCH", &path, Some(&json!({"status": "suspended"})))
        .await;
    assert_eq!(done.status, 200, "{}", done.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pair_of_a_suspended_squatter_is_released_and_free_at_once() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let signing = key(Alg::Es256, "people-1");
    env.idp.publish("/people", vec![signing.clone()]);
    let squatter = &env.tenant;
    let owner = env.server.tenant("rightful").await;
    assert_eq!(hold(&env, squatter, &signing).await.status, 204);

    let app = scoped(
        &env,
        &[
            "tenants:read",
            "tenants:write",
            "tenants:delete",
            "usage",
            "health",
        ],
    )
    .await;
    let refused = release(&env, &app, &squatter.id, true).await;
    assert_eq!(
        refused.status, 403,
        "without audiences:write: {}",
        refused.body
    );
    let disputes = scoped(&env, &["audiences:write"]).await;
    let misnamed = release(&env, &disputes, &owner.id, true).await;
    assert_eq!(misnamed.status, 409, "{}", misnamed.body);
    assert_eq!(conflict_reason(&misnamed), "holder_mismatch");
    let active = release(&env, &disputes, &squatter.id, true).await;
    assert_eq!(active.status, 409, "{}", active.body);
    assert_eq!(conflict_reason(&active), "holder_active");
    assert_eq!(
        hold(&env, &owner, &signing).await.status,
        409,
        "the pair is still held"
    );

    suspend(&env, squatter).await;
    let released = release(&env, &disputes, &squatter.id, true).await;
    assert_eq!(released.status, 204, "{}", released.body);
    let taken = hold(&env, &owner, &signing).await;
    assert_eq!(
        taken.status, 204,
        "with skip_reservation the pair is free at once: {}",
        taken.body
    );
    let again = release(&env, &disputes, &squatter.id, true).await;
    assert_eq!(
        again.status, 409,
        "the squatter holds it no more: {}",
        again.body
    );
    assert_eq!(conflict_reason(&again), "holder_mismatch");
    let log = env.server.log();
    let audit = log
        .lines()
        .find(|line| line.contains("\"audience_released\""))
        .expect("the release is in the log");
    assert!(
        audit.contains(&squatter.id)
            && audit.contains(CLIENT_ID)
            && audit.contains("\"skip_reservation\":true"),
        "{audit}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_released_pair_stays_reserved_for_every_tenant_without_skip_reservation() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let signing = key(Alg::Es256, "people-1");
    env.idp.publish("/people", vec![signing.clone()]);
    let squatter = &env.tenant;
    let owner = env.server.tenant("rightful").await;
    assert_eq!(hold(&env, squatter, &signing).await.status, 204);
    suspend(&env, squatter).await;
    let disputes = scoped(&env, &["audiences:write"]).await;
    let released = release(&env, &disputes, &squatter.id, false).await;
    assert_eq!(released.status, 204, "{}", released.body);

    let reserved = hold(&env, &owner, &signing).await;
    assert_eq!(reserved.status, 409, "{}", reserved.body);
    assert_eq!(conflict_reason(&reserved), "audience_held");
    let path = format!("/admin/v1/tenants/{}", squatter.id);
    let resumed = env
        .server
        .operator("PATCH", &path, Some(&json!({"status": "active"})))
        .await;
    assert_eq!(resumed.status, 200, "{}", resumed.body);
    let route = format!("/v1/auth/login-config?tenant={}", squatter.id);
    assert_eq!(
        env.server.api("", "GET", &route, None).await.status,
        404,
        "the squatter's sign-in on the pair is cleared"
    );
    let back = hold(&env, squatter, &signing).await;
    assert_eq!(
        back.status, 409,
        "the squatter cannot take the pair back: {}",
        back.body
    );
}
