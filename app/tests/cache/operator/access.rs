//! Who reaches the console: nobody when it is off; hosted, an account with the operator role, a
//! verified email and two-factor sign-in, and a write only after a recent re-authentication with
//! the second factor; self-hosted, a member whom the server reports as an admin of
//! `OPERATOR_TENANT`, which the app cannot start without.

use app::models::User;
use laravel::model::update;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

use super::{
    admin_server, admin_server_with, console_paths, hosted_console, hosted_without_console, operator, recorded_tenant,
    self_hosted_console, self_hosted_without_console,
};
use crate::hosted::{OPERATOR_TOKEN, account, confirmed};
use crate::pages::{ISSUED_TOKEN, id_token, member_session, serve};
use crate::recorded::{Recorded, context};

const MEMBER_TOKEN: &str = "oxs_member_session_of_the_console";

async fn send(app: &Application, method: &str, path: &str, user: Option<&User>) -> TestResponse {
    let request = match method {
        "GET" => app.get(path),
        "POST" => app.post(path),
        "PUT" => app.put(path),
        _ => app.delete(path),
    }
    .form([
        ("status", "suspended"),
        ("reason", "a test"),
        ("rate", "1"),
        ("burst", "1"),
    ]);
    match user {
        Some(user) => request.acting_as(user).with_session(confirmed(user)).await,
        None => request.await,
    }
}

#[laravel::test(app = hosted_without_console)]
async fn the_console_off_is_the_404_page_on_every_path_in_the_hosted_service(app: Application) {
    let http = serve(&[]);
    let user = operator("op@example.test").await;

    for (method, path) in console_paths() {
        send(&app, method, &path, Some(&user)).await.assert_status(404);
        send(&app, method, &path, None).await.assert_status(404);
    }
    http.assert_nothing_sent();
}

#[laravel::test(app = self_hosted_without_console)]
async fn the_console_off_is_the_404_page_on_every_path_self_hosted(app: Application) {
    let http = serve(&[]);

    for (method, path) in console_paths() {
        let request = match method {
            "GET" => app.get(&path),
            "POST" => app.post(&path),
            "PUT" => app.put(&path),
            _ => app.delete(&path),
        };
        request
            .with_session(member_session(MEMBER_TOKEN))
            .await
            .assert_status(404);
    }
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted_console)]
async fn a_guest_logs_in_and_an_account_without_the_role_gets_403(app: Application) {
    let http = serve(&[]);
    let person = account("someone@example.test").await;

    app.get("/console").await.assert_redirect_to("/log-in");
    for (method, path) in console_paths() {
        send(&app, method, &path, Some(&person)).await.assert_status(403);
    }
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted_console)]
async fn an_operator_whose_email_is_not_verified_gets_403(app: Application) {
    let http = serve(&[]);
    let user = operator("op@example.test").await;
    update!(User::query().filter(User::id.eq(user.id)) {
        email_verified_at: None::<laravel::time::Timestamp>,
    })
    .await
    .expect("unverified");
    let user = User::find(user.id).await.expect("a query").expect("the account");

    app.get("/console").acting_as(&user).await.assert_status(403);
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted_console)]
async fn an_operator_without_two_factor_sign_in_gets_403_with_the_way_to_set_it_up(app: Application) {
    let http = serve(&[]);
    let user = operator("op@example.test").await;
    update!(User::query().filter(User::id.eq(user.id)) {
        two_factor_enabled_at: None::<laravel::time::Timestamp>,
    })
    .await
    .expect("two-factor sign-in off");
    let user = User::find_or_fail(user.id).await.expect("the account");

    for (method, path) in console_paths() {
        send(&app, method, &path, Some(&user)).await.assert_status(403);
    }
    app.get("/console")
        .acting_as(&user)
        .await
        .assert_status(403)
        .assert_inertia()
        .component("Error")
        .equals("error.status", 403)
        .equals(
            "error.message",
            "Set up two-factor sign-in first: the operator console needs it on your account.",
        )
        .equals("error.link.href", "/account/two-factor");
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted_console)]
async fn an_operator_reads_the_console(app: Application) {
    let http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;

    app.get("/console")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("ConsoleTenants")
        .equals("tenants.status", "ready");
    app.get(format!("/console/tenants/{}", recorded_tenant()))
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("ConsoleTenant");
    app.get("/console/health")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("ConsoleHealth");
    assert!(!http.sent().is_empty());
}

#[laravel::test(app = hosted_console)]
async fn an_operator_without_a_recent_reauthentication_cannot_write(app: Application) {
    let http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let tenant = recorded_tenant();
    let page = format!("/console/tenants/{tenant}");

    let suspend = app
        .post(format!("{page}/status"))
        .acting_as(&user)
        .form([("status", "suspended"), ("reason", "abuse report")])
        .await;
    suspend.assert_redirect_to("/confirm-password");
    app.put(format!("{page}/quota"))
        .acting_as(&user)
        .form([("rate", "1"), ("burst", "1"), ("reason", "abuse report")])
        .await
        .assert_redirect_to("/confirm-password");
    app.delete(format!("{page}/overrides/status"))
        .acting_as(&user)
        .form([("reason", "abuse report")])
        .await
        .assert_redirect_to("/confirm-password");
    let stale = serde_json::json!({"account_confirmed": {
        "user_id": user.id,
        "at": laravel::now().timestamp().as_second() - 11 * 60,
    }});
    app.post(format!("{page}/status"))
        .acting_as(&user)
        .with_session(stale)
        .form([("status", "suspended"), ("reason", "abuse report")])
        .await
        .assert_redirect_to("/confirm-password");

    http.assert_nothing_sent();
    assert!(super::console_audit().await.is_empty());
    // A confirmation without the second factor does not count for an operator.
    let password_only = serde_json::json!({"account_confirmed": {
        "user_id": user.id,
        "at": laravel::now().timestamp().as_second(),
    }});
    app.post(format!("{page}/status"))
        .acting_as(&user)
        .with_session(password_only)
        .form([("status", "suspended"), ("reason", "abuse report")])
        .await
        .assert_redirect_to("/confirm-password");
    http.assert_nothing_sent();

    // After the password and the code the person comes back to the tenant's page.
    let password = app
        .post("/confirm-password")
        .acting_as(&user)
        .with_cookies_from(&suspend)
        .form([("password", "password")])
        .await;
    password.assert_redirect_to("/confirm-password/two-factor");
    app.post("/confirm-password/two-factor")
        .acting_as(&user)
        .with_cookies_from(&password)
        .form([("code", crate::two_factor::code_now(crate::two_factor::SECRET))])
        .await
        .assert_redirect_to(&page);
}

/// `me.200` for a member of `tenant`, an admin there or not.
fn me(tenant: &str, admin: bool) -> Recorded {
    let tenant = tenant.to_owned();
    Recorded::load("me.200").with_body(move |body| {
        body["tenant"] = serde_json::json!(tenant);
        body["tenant_admin"] = serde_json::json!(admin);
    })
}

fn by_member(request: &laravel::http::client::Request) -> bool {
    request.has_header("authorization", &format!("Bearer {MEMBER_TOKEN}"))
}

#[laravel::test(app = self_hosted_console)]
async fn a_self_hosted_guest_goes_to_the_operator_tenants_sign_in(app: Application) {
    let http = serve(&[]);

    app.get("/console")
        .await
        .assert_redirect_to(format!("/sign-in?tenant={}", context().tenant));
    http.assert_nothing_sent();
}

#[laravel::test(app = self_hosted_console)]
async fn a_member_who_is_not_the_operator_tenants_admin_gets_403(app: Application) {
    let http = serve(&[me(context().tenant.as_str(), false)]);

    for (method, path) in console_paths() {
        let request = match method {
            "GET" => app.get(&path),
            "POST" => app.post(&path),
            "PUT" => app.put(&path),
            _ => app.delete(&path),
        };
        request
            .with_session(member_session(MEMBER_TOKEN))
            .form([
                ("status", "suspended"),
                ("reason", "a test"),
                ("rate", "1"),
                ("burst", "1"),
            ])
            .await
            .assert_status(if path.contains("/overrides/") { 404 } else { 403 });
    }
    // Each request asked the server who the member is, with the member's own token.
    http.assert_sent(|request| request.url().ends_with("/v1/me") && by_member(request));
    assert!(http.sent().iter().all(|request| request.url().ends_with("/v1/me")));
}

#[laravel::test(app = self_hosted_console)]
async fn a_member_of_another_tenant_gets_403_even_as_its_admin(app: Application) {
    let other = "t_0000000000000000000000000a";
    let http = serve(&[me(other, true)]);
    let session = serde_json::json!({"member": {
        "token": MEMBER_TOKEN,
        "tenant": other,
        "tenant_in_address": other,
        "expires_at": laravel::now().timestamp().as_second() + 3600,
    }});

    app.get("/console").with_session(session).await.assert_status(403);
    http.assert_nothing_sent();
}

#[laravel::test(app = self_hosted_console)]
async fn the_server_decides_a_session_that_claims_the_operator_tenant(app: Application) {
    // The session names the operator tenant, but the server says the token is another tenant's.
    let http = serve(&[me("t_0000000000000000000000000a", true)]);

    app.get("/console")
        .with_session(member_session(MEMBER_TOKEN))
        .await
        .assert_status(403);
    http.assert_sent_count(1);
}

#[laravel::test(app = self_hosted_console)]
async fn the_operator_tenants_admin_uses_the_console(app: Application) {
    let http = admin_server_with(Some(me(context().tenant.as_str(), true)), "tenant_active.200");
    let session = member_session(MEMBER_TOKEN);

    for page in ["/console", "/console/health"] {
        app.get(page).with_session(session.clone()).await.assert_ok();
    }
    app.get(format!("/console/tenants/{}", recorded_tenant()))
        .with_session(session.clone())
        .await
        .assert_ok()
        .assert_inertia()
        .component("ConsoleTenant")
        .equals("hosted", false)
        .equals("billing", serde_json::json!(null));
    // A write needs no other confirmation than the member's sign-in.
    app.post(format!("/console/tenants/{}/status", recorded_tenant()))
        .with_session(session)
        .form([("status", "suspended"), ("reason", "abuse report")])
        .await
        .assert_redirect_to(format!("/console/tenants/{}", recorded_tenant()));
    let principal = Recorded::load("me.200").body.expect("a body")["principal"]
        .as_str()
        .expect("a principal")
        .to_owned();
    let audit = super::console_audit().await;
    assert_eq!(audit.len(), 1);
    assert_eq!((audit[0].actor.as_str(), audit[0].actor_id), (principal.as_str(), None));
    assert_eq!(audit[0].organization, None);
    http.assert_sent(|request| request.url().ends_with("/v1/me") && by_member(request));
    http.assert_sent(|request| request.url().contains("/admin/v1/") && super::by_operator(request));
}

/// The member's session as it was `minutes` ago at sign-in.
fn member_session_signed_in(minutes: i64) -> serde_json::Value {
    let mut session = member_session(MEMBER_TOKEN);
    session["member"]["signed_in_at"] = serde_json::json!(laravel::now().timestamp().as_second() - minutes * 60);
    session
}

async fn suspend(app: &Application, session: serde_json::Value) -> TestResponse {
    app.post(format!("/console/tenants/{}/status", recorded_tenant()))
        .with_session(session)
        .form([("status", "suspended"), ("reason", "abuse report")])
        .await
}

#[laravel::test(app = self_hosted_console)]
async fn a_self_hosted_write_needs_a_sign_in_from_the_last_ten_minutes(app: Application) {
    let http = admin_server_with(Some(me(context().tenant.as_str(), true)), "tenant_active.200");
    let sign_in = format!("/sign-in?tenant={}&reason=reauthenticate", context().tenant);
    let mut unknown_age = member_session(MEMBER_TOKEN);
    unknown_age["member"]
        .as_object_mut()
        .expect("a session")
        .remove("signed_in_at");

    for stale in [member_session_signed_in(11), unknown_age] {
        suspend(&app, stale).await.assert_redirect_to(&sign_in);
    }
    let page = format!("/console/tenants/{}", recorded_tenant());
    app.put(format!("{page}/quota"))
        .with_session(member_session_signed_in(11))
        .form([("rate", "1"), ("burst", "1"), ("reason", "abuse report")])
        .await
        .assert_redirect_to(&sign_in);
    assert!(super::admin_writes(&http).is_empty(), "a stale session sent a write");
    assert!(super::console_audit().await.is_empty());
    // Reading needs no fresh sign-in.
    app.get(&page)
        .with_session(member_session_signed_in(11))
        .await
        .assert_ok();

    suspend(&app, member_session_signed_in(9))
        .await
        .assert_redirect_to(&page);
    assert_eq!(super::admin_writes(&http).len(), 1);
    assert_eq!(super::console_audit().await.len(), 1);
}

#[laravel::test(app = self_hosted_console)]
async fn after_signing_in_again_the_person_comes_back_to_the_tenants_page(app: Application) {
    let login = Recorded::load("login_config.200");
    let http = admin_server_with(Some(me(context().tenant.as_str(), true)), "tenant_active.200")
        .with(&login.url(), login.response())
        .with(
            &Recorded::load("exchange.200").url(),
            Recorded::load("exchange.200").response(),
        );
    let page = format!("/console/tenants/{}", recorded_tenant());

    let refused = suspend(&app, member_session_signed_in(11)).await;
    refused.assert_redirect_to(format!("/sign-in?tenant={}&reason=reauthenticate", context().tenant));
    app.get(format!("/sign-in?tenant={}&reason=reauthenticate", context().tenant))
        .with_cookies_from(&refused)
        .await
        .assert_ok()
        .assert_inertia()
        .component("SignIn")
        .equals("reason", "reauthenticate");
    let started = app
        .post("/sign-in/start")
        .with_cookies_from(&refused)
        .json(serde_json::json!({"tenant": context().tenant}))
        .await;
    let nonce = started.json()["nonce"].as_str().expect("a nonce").to_owned();
    let state = started.json()["state"].as_str().expect("a state").to_owned();
    let finished = app
        .post("/sign-in/callback")
        .with_cookies_from(&started)
        .json(serde_json::json!({"state": state, "id_token": id_token(&nonce)}))
        .await;

    finished
        .assert_ok()
        .assert_exact_json(serde_json::json!({"location": page}));
    assert!(super::admin_writes(&http).is_empty());
    app.post(format!("{page}/status"))
        .with_cookies_from(&finished)
        .form([("status", "suspended"), ("reason", "abuse report")])
        .await
        .assert_redirect_to(&page);
    assert_eq!(super::admin_writes(&http).len(), 1);
    http.assert_sent(|request| {
        request.url().ends_with("/v1/me") && request.has_header("authorization", &format!("Bearer {ISSUED_TOKEN}"))
    });
}

#[test]
fn a_self_hosted_console_without_operator_tenant_does_not_start() {
    let refused = app::testing::configure()
        .with_env("HOSTED", "false")
        .with_env("OPERATOR_CONSOLE", "true")
        .with_env("OPERATOR_TENANT", "")
        .with_env("OXABL_OPERATOR_TOKEN", OPERATOR_TOKEN)
        .try_create()
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();

    assert!(refused.contains("OPERATOR_TENANT"), "{refused}");
    assert!(
        !refused.contains(crate::hosted::OPERATOR_SECRET),
        "no token in the error"
    );
    for (hosted, console) in [("true", "true"), ("false", "false")] {
        let started = app::testing::configure()
            .with_env("HOSTED", hosted)
            .with_env("OPERATOR_CONSOLE", console)
            .with_env("OPERATOR_TENANT", "")
            .try_create();
        assert!(
            started.is_ok(),
            "HOSTED={hosted} OPERATOR_CONSOLE={console} needs no OPERATOR_TENANT"
        );
    }
    let malformed = app::testing::configure()
        .with_env("HOSTED", "false")
        .with_env("OPERATOR_CONSOLE", "true")
        .with_env("OPERATOR_TENANT", "acme")
        .try_create()
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(malformed.contains("OPERATOR_TENANT"), "{malformed}");
}
