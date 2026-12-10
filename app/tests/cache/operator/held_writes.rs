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

/// The view of `page` that follows `after`, with the headers of a request that is not a page view.
async fn quiet_view(
    app: &Application,
    user: &User,
    page: &str,
    after: &TestResponse,
    headers: &[(&str, &str)],
) -> TestResponse {
    let mut request = app.get(page).acting_as(user).with_cookies_from(after);
    for (name, value) in headers {
        request = request.header(name, value);
    }

    request.await
}

#[laravel::test(app = hosted_console)]
async fn a_view_of_another_page_after_the_confirmation_drops_the_write(app: Application) {
    let http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let page = format!("/console/tenants/{}", recorded_tenant());

    let refused = app.put(format!("{page}/quota")).acting_as(&user).form(QUOTA).await;
    let confirmed = confirm(&app, &user, &refused).await;
    confirmed.assert_redirect_to(&page);

    let elsewhere = view(&app, &user, "/console", &confirmed).await;
    assert_eq!(handed(&elsewhere), Value::Null);
    elsewhere.assert_session_missing(HELD_WRITE);
    assert_eq!(handed(&view(&app, &user, &page, &elsewhere).await), Value::Null);
    assert!(admin_writes(&http).is_empty());
}

#[laravel::test(app = hosted_console)]
async fn a_view_of_a_page_before_the_confirmation_ends_drops_the_write(app: Application) {
    let http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let page = format!("/console/tenants/{}", recorded_tenant());

    let refused = app.put(format!("{page}/quota")).acting_as(&user).form(QUOTA).await;
    assert!(refused.session(HELD_WRITE).is_some(), "the write is held");
    // The person leaves the confirmation for the tenant's own page, and confirms later for another reason.
    let left = view(&app, &user, &page, &refused).await;
    assert_eq!(handed(&left), Value::Null);
    left.assert_session_missing(HELD_WRITE);

    let later = confirm(&app, &user, &left).await;
    later.assert_redirect_to(&page);
    assert_eq!(handed(&view(&app, &user, &page, &later).await), Value::Null);
    assert!(admin_writes(&http).is_empty());
}

#[laravel::test(app = hosted_console)]
async fn the_confirmation_pages_keep_the_write(app: Application) {
    let _http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let page = format!("/console/tenants/{}", recorded_tenant());

    let refused = app.put(format!("{page}/quota")).acting_as(&user).form(QUOTA).await;
    let asked = view(&app, &user, "/confirm-password", &refused).await;
    asked.assert_ok();
    let password = app
        .post("/confirm-password")
        .acting_as(&user)
        .with_cookies_from(&asked)
        .form([("password", "password")])
        .await;
    password.assert_redirect_to("/confirm-password/two-factor");
    let second = view(&app, &user, "/confirm-password/two-factor", &password).await;
    second.assert_ok();
    let confirmed = app
        .post("/confirm-password/two-factor")
        .acting_as(&user)
        .with_cookies_from(&second)
        .form([("code", crate::two_factor::code_now(crate::two_factor::SECRET))])
        .await;
    confirmed.assert_redirect_to(&page);

    let shown = view(&app, &user, &page, &confirmed).await;
    assert_eq!(handed(&shown)["url"], format!("{page}/quota"));
}

#[laravel::test(app = hosted_console)]
async fn only_a_providers_own_return_counts_as_a_confirmation_page(app: Application) {
    let _http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let page = format!("/console/tenants/{}", recorded_tenant());

    let refused = app.put(format!("{page}/quota")).acting_as(&user).form(QUOTA).await;
    let deeper = view(&app, &user, "/auth/github/extra/callback", &refused).await;
    let asked = view(&app, &user, "/confirm-password", &deeper).await;
    asked.assert_ok();
    let password = app
        .post("/confirm-password")
        .acting_as(&user)
        .with_cookies_from(&asked)
        .form([("password", "password")])
        .await;
    let second = view(&app, &user, "/confirm-password/two-factor", &password).await;
    let confirmed = app
        .post("/confirm-password/two-factor")
        .acting_as(&user)
        .with_cookies_from(&second)
        .form([("code", crate::two_factor::code_now(crate::two_factor::SECRET))])
        .await;

    let shown = view(&app, &user, &page, &confirmed).await;
    assert_eq!(
        handed(&shown),
        Value::Null,
        "a view of a deeper /auth/…/callback path kept the write"
    );
}

#[laravel::test(app = hosted_console)]
async fn a_prefetch_and_a_partial_reload_do_not_take_the_write(app: Application) {
    let _http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let page = format!("/console/tenants/{}", recorded_tenant());

    let refused = app.put(format!("{page}/quota")).acting_as(&user).form(QUOTA).await;
    let confirmed = confirm(&app, &user, &refused).await;
    confirmed.assert_redirect_to(&page);

    let prefetched = quiet_view(
        &app,
        &user,
        &page,
        &confirmed,
        &[("accept", "text/html"), ("purpose", "prefetch")],
    )
    .await;
    assert_eq!(handed(&prefetched), Value::Null);
    let version = crate::pages::inertia_version(&app).await;
    let partial = quiet_view(
        &app,
        &user,
        &page,
        &prefetched,
        &[
            ("x-inertia", "true"),
            ("x-inertia-version", version.as_str()),
            ("x-inertia-partial-component", "ConsoleTenant"),
            ("x-inertia-partial-data", "tenant"),
        ],
    )
    .await;
    assert_eq!(handed(&partial), Value::Null);

    let shown = view(&app, &user, &page, &partial).await;
    assert_eq!(
        handed(&shown)["url"],
        format!("{page}/quota"),
        "a quiet view took the write"
    );
}

#[laravel::test(app = hosted_console)]
async fn a_write_larger_than_the_cap_is_not_held_by_its_fields_its_names_or_its_address(app: Application) {
    let http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let page = format!("/console/tenants/{}", recorded_tenant());
    let long = "x".repeat(5 * 1024);

    let fields = QUOTA.iter().copied().filter(|(name, _)| *name != "reason");
    let by_fields = app
        .put(format!("{page}/quota"))
        .acting_as(&user)
        .form(fields.clone().chain([("reason", long.as_str())]).collect::<Vec<_>>())
        .await;
    by_fields.assert_redirect_to("/confirm-password");
    by_fields.assert_session_missing(HELD_WRITE);

    // Each name is stripped and named, so the names alone fill the hold.
    let names: Vec<String> = (0..400).map(|index| format!("extra_secret_{index}")).collect();
    let by_names = app
        .put(format!("{page}/quota"))
        .acting_as(&user)
        .form(
            fields
                .clone()
                .chain(names.iter().map(|name| (name.as_str(), "a-value")))
                .collect::<Vec<_>>(),
        )
        .await;
    by_names.assert_redirect_to("/confirm-password");
    by_names.assert_session_missing(HELD_WRITE);

    let by_address = app
        .put(format!("{page}/quota?note={long}"))
        .acting_as(&user)
        .form(QUOTA)
        .await;
    by_address.assert_redirect_to("/confirm-password");
    by_address.assert_session_missing(HELD_WRITE);

    // A write inside the cap is held.
    let small = app.put(format!("{page}/quota")).acting_as(&user).form(QUOTA).await;
    assert!(small.session(HELD_WRITE).is_some(), "a small write is held");
    assert!(admin_writes(&http).is_empty());
}

#[laravel::test(app = hosted_console)]
async fn a_new_write_replaces_the_held_one_even_when_it_cannot_be_held(app: Application) {
    let _http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let page = format!("/console/tenants/{}", recorded_tenant());

    let first = app.put(format!("{page}/quota")).acting_as(&user).form(QUOTA).await;
    assert_eq!(first.session(HELD_WRITE).expect("held")["url"], format!("{page}/quota"));

    let second = app
        .post(format!("{page}/status"))
        .acting_as(&user)
        .with_cookies_from(&first)
        .form([("status", "suspended"), ("reason", "abuse report")])
        .await;
    assert_eq!(
        second.session(HELD_WRITE).expect("replaced")["url"],
        format!("{page}/status")
    );

    let too_large = app
        .put(format!("{page}/quota"))
        .acting_as(&user)
        .with_cookies_from(&second)
        .form([("reason", "x".repeat(5 * 1024))])
        .await;
    too_large.assert_redirect_to("/confirm-password");
    too_large.assert_session_missing(HELD_WRITE);
}

#[laravel::test(app = hosted_console)]
async fn a_secret_inside_an_array_of_objects_is_never_held(app: Application) {
    let _http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let page = format!("/console/tenants/{}", recorded_tenant());
    let secret = "an-array-borne-client-secret-0001";

    let refused = app
        .put(format!("{page}/quota"))
        .acting_as(&user)
        .json(serde_json::json!({
            "hard_bytes": "21474836480",
            "clients": [{"client_id": "device", "client_secret": secret}, {"client_id": "loopback", "nested": [{"password": secret}]}],
        }))
        .await;
    refused.assert_redirect_to("/confirm-password");
    let held = refused.session(HELD_WRITE).expect("the write is held");
    assert!(secret.len() >= 20);
    assert!(
        !held.to_string().contains(secret),
        "the session holds the secret: {held}"
    );
    assert_eq!(held["data"]["clients"][0]["client_id"], "device");
    assert_eq!(
        held["retype"],
        serde_json::json!(["clients.0.client_secret", "clients.1.nested.0.password"])
    );
}

#[laravel::test(app = hosted_console)]
async fn a_held_write_sent_again_without_the_form_token_is_refused(app: Application) {
    let http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let page = format!("/console/tenants/{}", recorded_tenant());

    let refused = app.put(format!("{page}/quota")).acting_as(&user).form(QUOTA).await;
    let confirmed = confirm(&app, &user, &refused).await;
    let shown = view(&app, &user, &page, &confirmed).await;
    let write = handed(&shown);

    // A request from another site carries no token the session accepts.
    app.put(write["url"].as_str().expect("the write's address"))
        .acting_as(&user)
        .with_cookies_from(&shown)
        .header("sec-fetch-site", "cross-site")
        .form(form_of(&write["data"]))
        .await
        .assert_status(419);
    assert!(
        admin_writes(&http).is_empty(),
        "a write without the token reached the server"
    );

    // The same replay from the page itself goes through.
    app.put(write["url"].as_str().expect("the write's address"))
        .acting_as(&user)
        .with_cookies_from(&shown)
        .form(form_of(&write["data"]))
        .await
        .assert_redirect_to(&page);
    assert_eq!(admin_writes(&http).len(), 1);
}
