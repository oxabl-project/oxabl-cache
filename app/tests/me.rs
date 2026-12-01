mod support;

use laravel::testing::prelude::*;

#[laravel::test]
async fn a_reader_sees_the_caches_it_may_read(app: Application) {
    let tenant = support::tenant(&app).await;

    app.get("/v1/me")
        .token(&tenant.reader)
        .await
        .assert_ok()
        .assert_json_path("tenant_admin", json!(false))
        .assert_json_count_at("caches", 1)
        .assert_json_path("caches.0.id", json!(tenant.cache))
        .assert_json_path("caches.0.display_name", json!("erp"))
        .assert_json_path("caches.0.scopes", json!(["read"]))
        .assert_json_path("caches.0.quota.hard_bytes", json!(1u64 << 30));
}

#[laravel::test]
async fn a_tenant_admin_sees_every_cache_without_scopes_on_it(app: Application) {
    let tenant = support::tenant(&app).await;

    app.get("/v1/me")
        .token(&tenant.admin)
        .await
        .assert_ok()
        .assert_json_path("tenant_admin", json!(true))
        .assert_json_path("caches.0.scopes", json!([]));
}

#[laravel::test]
async fn a_request_without_a_token_gets_the_protocol_envelope(app: Application) {
    app.get("/v1/me")
        .json(json!({}))
        .await
        .assert_status(401)
        .assert_json_path("error.code", json!("unauthenticated"))
        .assert_json_path("error.retryable", json!(false));
}

#[laravel::test]
async fn an_unknown_token_gets_the_protocol_envelope(app: Application) {
    support::tenant(&app).await;

    app.get("/v1/me")
        .token("oxc_not-a-token")
        .await
        .assert_status(401)
        .assert_json_path("error.code", json!("unauthenticated"));
}
