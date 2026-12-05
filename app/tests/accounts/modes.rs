//! The account routes exist only in the hosted service.

use laravel::testing::prelude::*;
use serde_json::Value;

use crate::support::{hosted, self_hosted};

const PATHS: [&str; 21] = [
    "/sign-up",
    "/log-in",
    "/log-out",
    "/forgot-password",
    "/reset-password",
    "/reset-password/a-token",
    "/verify-email",
    "/verify-email/1/a-hash",
    "/account",
    "/account/password",
    "/account/providers/github",
    "/confirm-password",
    "/confirm-password/github",
    "/confirm-password/two-factor",
    "/two-factor-challenge",
    "/account/two-factor",
    "/account/two-factor/qr.svg",
    "/account/two-factor/confirmation",
    "/account/two-factor/recovery-codes",
    "/auth/github/redirect",
    "/auth/github/callback",
];

#[laravel::test(app = self_hosted)]
async fn self_hosted_every_account_path_is_the_404_fallback(app: Application) {
    for path in PATHS {
        app.get(path).await.assert_status(404);
        app.post(path).await.assert_status(404);
        app.put(path).await.assert_status(404);
        app.delete(path).await.assert_status(404);
    }
}

#[laravel::test(app = self_hosted)]
async fn self_hosted_the_home_page_offers_nothing(app: Application) {
    app.get("/")
        .await
        .assert_ok()
        .assert_inertia()
        .component("Welcome")
        .missing("hosted")
        .missing("account")
        .missing("logged_in");
}

#[laravel::test(app = hosted)]
async fn hosted_the_home_page_offers_sign_up_and_log_in_to_a_guest(app: Application) {
    app.get("/")
        .await
        .assert_ok()
        .assert_inertia()
        .component("Welcome")
        .equals("hosted", true)
        .equals("account", Value::Null)
        .equals("logged_in", false);
}

#[laravel::test(app = hosted)]
async fn hosted_the_account_pages_are_there(app: Application) {
    for (path, component) in [
        ("/sign-up", "SignUp"),
        ("/log-in", "LogIn"),
        ("/forgot-password", "ForgotPassword"),
        ("/reset-password", "ResetPassword"),
    ] {
        app.get(path).await.assert_ok().assert_inertia().component(component);
    }
    app.get("/account").await.assert_redirect_to("/log-in");
}

#[laravel::test(app = hosted)]
async fn only_the_providers_with_a_client_id_and_secret_are_offered(app: Application) {
    app.get("/log-in").await.assert_inertia().equals(
        "providers",
        json!([{"id": "google", "label": "Google"}, {"id": "github", "label": "GitHub"}]),
    );
    app.get("/auth/microsoft/redirect").await.assert_status(404);
    app.get("/auth/gitlab/redirect").await.assert_status(404);
}
