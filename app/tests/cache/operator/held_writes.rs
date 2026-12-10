//! A console write sent without a recent re-authentication is held while the operator confirms,
//! and the tenant's page sends it again once after the password and the code: the operator never
//! types the limits twice. The held write stays with the account that sent it.

use app::models::User;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

use super::{admin_server, admin_writes, hosted_console, operator, recorded_tenant};
use crate::hosted::{handed, view};

const HELD_WRITE: &str = "account_confirm_held_write";
const QUOTA: [(&str, &str); 5] = [
    ("hard_bytes", "21474836480"),
    ("egress_bytes", ""),
    ("rate", "50"),
    ("burst", "100"),
    ("reason", "a larger customer"),
];

/// The password, then the code, on the session `after` left; the last answer.
async fn confirm(app: &Application, user: &User, after: &TestResponse) -> TestResponse {
    let password = app
        .post("/confirm-password")
        .acting_as(user)
        .with_cookies_from(after)
        .form([("password", "password")])
        .await;
    password.assert_redirect_to("/confirm-password/two-factor");
    app.post("/confirm-password/two-factor")
        .acting_as(user)
        .with_cookies_from(&password)
        .form([("code", crate::two_factor::code_now(crate::two_factor::SECRET))])
        .await
}

fn form_of(data: &Value) -> Vec<(String, String)> {
    data.as_object()
        .expect("the held write's fields")
        .iter()
        .map(|(name, value)| (name.clone(), value.as_str().unwrap_or_default().to_owned()))
        .collect()
}

#[laravel::test(app = hosted_console)]
async fn new_limits_sent_with_a_stale_confirmation_are_set_after_the_password_and_the_code(app: Application) {
    let http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let tenant = recorded_tenant();
    let page = format!("/console/tenants/{tenant}");
    let stale = serde_json::json!({"account_confirmed": {
        "user_id": user.id,
        "at": laravel::now().timestamp().as_second() - 11 * 60,
        "second_factor": true,
    }});

    let refused = app
        .put(format!("{page}/quota"))
        .acting_as(&user)
        .with_session(stale)
        .form(
            QUOTA
                .iter()
                .copied()
                .chain([("_token", "a-form-token-the-write-carried")])
                .collect::<Vec<_>>(),
        )
        .await;
    refused.assert_redirect_to("/confirm-password");
    http.assert_nothing_sent();
    let held = refused.session(HELD_WRITE).expect("the write is held");
    assert_eq!(held["data"]["hard_bytes"], "21474836480");
    assert!(
        held["data"].get("_token").is_none(),
        "the CSRF token is not part of the write"
    );

    confirm(&app, &user, &refused).await.assert_redirect_to(&page);
    let shown = view(&app, &user, &page, &refused).await;
    let write = handed(&shown);
    assert_eq!(write["method"], "put", "{write}");
    assert_eq!(write["url"], format!("{page}/quota"));
    assert_eq!(write["data"]["hard_bytes"], "21474836480");
    assert_eq!(write["data"]["reason"], "a larger customer");
    assert_eq!(write["retype"], serde_json::json!([]));

    // The page sends it again, as the browser does.
    app.put(write["url"].as_str().expect("the write's address"))
        .acting_as(&user)
        .with_cookies_from(&shown)
        .form(form_of(&write["data"]))
        .await
        .assert_redirect_to(&page);
    assert_eq!(
        admin_writes(&http),
        [(
            "PUT".to_owned(),
            format!("/admin/v1/tenants/{tenant}/quota"),
            serde_json::json!({"hard_bytes": 21_474_836_480_u64, "egress_bytes": null, "rate": 50, "burst": 100}),
        )]
    );

    // It is handed over once.
    let again = view(&app, &user, &page, &shown).await;
    assert_eq!(handed(&again), Value::Null, "a held write was handed over twice");
}

#[laravel::test(app = hosted_console)]
async fn another_accounts_confirmation_does_not_bring_back_the_write(app: Application) {
    let http = admin_server("tenant_active.200");
    let sender = operator("op@example.test").await;
    let other = operator("other-op@example.test").await;
    let page = format!("/console/tenants/{}", recorded_tenant());

    let refused = app.put(format!("{page}/quota")).acting_as(&sender).form(QUOTA).await;
    refused.assert_redirect_to("/confirm-password");
    assert!(refused.session(HELD_WRITE).is_some(), "the write is held");

    let confirmed = confirm(&app, &other, &refused).await;
    confirmed.assert_redirect_to(&page);
    confirmed.assert_session_missing(HELD_WRITE);
    assert_eq!(handed(&view(&app, &other, &page, &confirmed).await), Value::Null);
    assert!(admin_writes(&http).is_empty());
}

#[laravel::test(app = hosted_console)]
async fn a_held_write_is_handed_only_to_its_own_page_right_after_the_confirmation(app: Application) {
    let http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let page = format!("/console/tenants/{}", recorded_tenant());

    let refused = app.put(format!("{page}/quota")).acting_as(&user).form(QUOTA).await;
    // Before the confirmation, the page is not handed the write.
    let early = view(&app, &user, &page, &refused).await;
    assert_eq!(handed(&early), Value::Null);
    let confirmed = confirm(&app, &user, &early).await;
    confirmed.assert_redirect_to(&page);

    // Another page first: the write is dropped, not kept for later.
    let elsewhere = view(&app, &user, "/console", &confirmed).await;
    assert_eq!(handed(&elsewhere), Value::Null);
    assert_eq!(handed(&view(&app, &user, &page, &elsewhere).await), Value::Null);
    assert!(admin_writes(&http).is_empty());
}
