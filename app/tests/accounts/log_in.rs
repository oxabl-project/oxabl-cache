//! Log-in and log-out, the session they leave, CSRF on every account form, and the throttles.

use std::net::{IpAddr, Ipv4Addr};

use app::models::User;
use laravel::http::client::{self};
use laravel::mail;
use laravel::testing::prelude::*;
use serde_json::Value;

use crate::support::{PASSWORD, account, hosted, session_id};

const EMAIL: &str = "ada@example.test";
const MEMBER_TOKEN: &str = "oxs_member_session_in_the_browser";
/// An organization's public id, for its cache session in the browser session.
const ORG: &str = "o_0463bctw7qh3sd4vszjadgbdg3";

#[laravel::test(app = hosted)]
async fn a_wrong_password_and_an_unknown_email_get_the_same_answer(app: Application) {
    account(EMAIL).await;

    let wrong = app
        .post("/log-in")
        .form([("email", EMAIL), ("password", "not it at all")])
        .await;
    let unknown = app
        .post("/log-in")
        .form([("email", "nobody@example.test"), ("password", PASSWORD)])
        .await;

    for response in [&wrong, &unknown] {
        response.assert_guest().assert_invalid(&["email"]);
    }
    assert_eq!(wrong.session("errors"), unknown.session("errors"));
}

#[laravel::test(app = hosted)]
async fn log_in_gives_the_session_a_new_id(app: Application) {
    account(EMAIL).await;
    let guest = app.get("/log-in").await;

    let logged_in = app
        .post("/log-in")
        .with_cookies_from(&guest)
        .form([("email", EMAIL), ("password", PASSWORD)])
        .await;

    logged_in.assert_redirect_to("/account").assert_authenticated();
    assert_ne!(session_id(&app, &guest), session_id(&app, &logged_in));
}

#[laravel::test(app = hosted)]
async fn sign_up_gives_the_session_a_new_id(app: Application) {
    let _mail = mail::fake();
    let guest = app.get("/sign-up").await;

    let signed_up = app
        .post("/sign-up")
        .with_cookies_from(&guest)
        .form([
            ("name", "Ada"),
            ("email", EMAIL),
            ("password", PASSWORD),
            ("password_confirmation", PASSWORD),
        ])
        .await;

    signed_up.assert_authenticated();
    assert_ne!(session_id(&app, &guest), session_id(&app, &signed_up));
}

/// In the hosted service each organization's cache session is kept apart, by its public id.
fn member_session() -> Value {
    json!({"org_members": {ORG: {
        "token": MEMBER_TOKEN,
        "tenant": "t_0463bctw7qh3sd4vszjadgbdg3",
        "tenant_in_address": "t_0463bctw7qh3sd4vszjadgbdg3",
        "expires_at": laravel::now().timestamp().as_second() + 3600,
    }}})
}

#[laravel::test(app = hosted)]
async fn one_browser_session_holds_an_account_and_a_cache_session(app: Application) {
    account(EMAIL).await;

    let logged_in = app
        .post("/log-in")
        .with_session(member_session())
        .form([("email", EMAIL), ("password", PASSWORD)])
        .await;

    logged_in
        .assert_authenticated()
        .assert_session_present(&format!("org_members.{ORG}"));
}

#[laravel::test(app = hosted)]
async fn log_out_ends_the_account_and_the_cache_session_in_it(app: Application) {
    let http = client::fake()
        .with("http://cache.test/v1/auth/session", client::response().status(204))
        .prevent_stray_requests();
    account(EMAIL).await;
    let logged_in = app
        .post("/log-in")
        .with_session(member_session())
        .form([("email", EMAIL), ("password", PASSWORD)])
        .await;

    let logged_out = app.post("/log-out").with_cookies_from(&logged_in).await;

    logged_out
        .assert_redirect_to("/log-in")
        .assert_guest()
        .assert_session_missing("org_members");
    assert_ne!(session_id(&app, &logged_in), session_id(&app, &logged_out));
    http.assert_sent(|request| {
        request.method() == "DELETE"
            && request.url() == "http://cache.test/v1/auth/session"
            && request.has_header("authorization", &format!("Bearer {MEMBER_TOKEN}"))
    });
    app.get("/account")
        .with_cookies_from(&logged_out)
        .await
        .assert_redirect_to("/log-in");
    app.get(format!("/orgs/{ORG}/caches"))
        .with_cookies_from(&logged_out)
        .await
        .assert_redirect_to("/log-in");
}

#[laravel::test(app = hosted)]
async fn a_form_from_another_site_is_refused(app: Application) {
    let user = account(EMAIL).await;
    let forms: [(&str, &str); 18] = [
        ("POST", "/sign-up"),
        ("POST", "/log-in"),
        ("POST", "/forgot-password"),
        ("POST", "/reset-password"),
        ("POST", "/log-out"),
        ("POST", "/verify-email"),
        ("POST", "/confirm-password"),
        ("POST", "/confirm-password/github"),
        ("POST", "/account/providers/github"),
        ("PUT", "/account"),
        ("PUT", "/account/password"),
        ("DELETE", "/account/providers/github"),
        ("POST", "/two-factor-challenge"),
        ("POST", "/confirm-password/two-factor"),
        ("POST", "/account/two-factor"),
        ("POST", "/account/two-factor/confirmation"),
        ("POST", "/account/two-factor/recovery-codes"),
        ("DELETE", "/account/two-factor"),
    ];

    for (method, path) in forms {
        let request = match method {
            "POST" => app.post(path),
            "PUT" => app.put(path),
            _ => app.delete(path),
        };
        request
            .acting_as(&user)
            .header("sec-fetch-site", "cross-site")
            .form([
                ("name", "Mallory"),
                ("email", "mallory@example.test"),
                ("password", "a password of mallory"),
                ("password_confirmation", "a password of mallory"),
                ("current_password", PASSWORD),
            ])
            .await
            .assert_status(419);
    }
    let unchanged = User::find_or_fail(user.id).await.expect("the account");
    assert_eq!(unchanged.name, user.name);
    assert_eq!(User::query().count().await.expect("a count"), 1);
}

const ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));
const OTHER_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 11));

#[laravel::test(app = hosted)]
async fn log_in_attempts_are_limited_for_each_address(app: Application) {
    account(EMAIL).await;
    let attempt = |ip: IpAddr| {
        app.post("/log-in")
            .with_ip(ip)
            .form([("email", EMAIL), ("password", "a wrong password")])
    };
    for _ in 0..5 {
        attempt(ADDRESS).await.assert_invalid(&["email"]);
    }

    let refused = attempt(ADDRESS).await;
    refused
        .assert_status(429)
        .assert_inertia()
        .component("Error")
        .equals("error.status", 429);
    refused.assert_nothing_reported();
    attempt(OTHER_ADDRESS).await.assert_invalid(&["email"]);
    app.post("/sign-up")
        .with_ip(ADDRESS)
        .form([("name", "Ada")])
        .await
        .assert_invalid(&["email"]);
}

#[laravel::test(app = hosted)]
async fn sign_up_reset_requests_and_new_links_are_limited_too(app: Application) {
    let _mail = mail::fake();
    let unverified = laravel::model::create!(User::factory().unverified() { email: "grace@example.test" })
        .await
        .expect("an account");
    for (path, acting) in [
        ("/sign-up", false),
        ("/forgot-password", false),
        ("/verify-email", true),
    ] {
        for attempt in 0..6 {
            let request = app.post(path).with_ip(ADDRESS).form([("email", "not an email")]);
            let request = if acting {
                request.acting_as(&unverified)
            } else {
                request
            };
            let response = request.await;
            if attempt < 5 {
                assert_ne!(response.status(), 429, "{path} attempt {attempt}");
            } else {
                response.assert_status(429);
            }
        }
    }
}
