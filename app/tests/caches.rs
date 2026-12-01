mod support;

use laravel::testing::prelude::*;

#[laravel::test]
async fn a_guest_gets_the_sign_in_form(app: Application) {
    app.get("/caches")
        .await
        .assert_ok()
        .assert_inertia()
        .component("Caches")
        .equals("me", json!(null));
}

#[laravel::test]
async fn a_member_signs_in_with_a_token_and_sees_its_caches(app: Application) {
    let tenant = support::tenant(&app).await;

    let signed_in = app.post("/session").form([("token", tenant.reader.as_str())]).await;
    signed_in.assert_redirect_to("/caches");

    app.get("/caches")
        .with_cookies_from(&signed_in)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Caches")
        .equals("me.caches.0.id", tenant.cache.as_str())
        .equals("me.caches.0.display_name", "erp")
        .equals("me.caches.0.scopes", json!(["read"]));
}

#[laravel::test]
async fn an_unknown_token_is_refused_on_the_form(app: Application) {
    support::tenant(&app).await;

    app.post("/session")
        .from("/caches")
        .form([("token", "oxc_not-a-token")])
        .await
        .assert_redirect_back_with_errors(&["token"])
        .assert_session_missing("oxabl_token");
}

#[laravel::test]
async fn signing_out_forgets_the_token(app: Application) {
    let tenant = support::tenant(&app).await;
    let signed_in = app.post("/session").form([("token", tenant.reader.as_str())]).await;

    let signed_out = app.delete("/session").with_cookies_from(&signed_in).await;
    signed_out.assert_redirect_to("/caches");

    app.get("/caches")
        .with_cookies_from(&signed_out)
        .await
        .assert_inertia()
        .equals("me", json!(null));
}

#[laravel::test]
async fn a_tenant_admin_sees_the_cache_without_holding_a_scope_on_it(app: Application) {
    let tenant = support::tenant(&app).await;
    let signed_in = app.post("/session").form([("token", tenant.admin.as_str())]).await;

    app.get("/caches")
        .with_cookies_from(&signed_in)
        .await
        .assert_inertia()
        .equals("me.tenant_admin", true)
        .equals("me.caches.0.scopes", json!([]));
}
