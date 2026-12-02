//! Signing out: the server revokes the session and the app forgets it.

use laravel::testing::prelude::*;

use crate::pages::{answer, member_session, refusal};
use crate::recorded::{Recorded, context};

const TOKEN: &str = "oxs_member_session_to_end";

#[laravel::test]
async fn sign_out_revokes_the_session_and_returns_to_sign_in(app: Application) {
    let revoke = Recorded::load("sign_out.204");
    let http = crate::pages::serve(std::slice::from_ref(&revoke));
    let tenant = context().tenant;

    let signed_out = app
        .delete("/session")
        .with_session(member_session(TOKEN))
        .header("x-inertia", "true")
        .header("x-inertia-version", crate::pages::inertia_version(&app).await)
        .await;

    signed_out
        .assert_status(409)
        .assert_header(
            "x-inertia-location",
            &format!("/sign-in?tenant={tenant}&reason=signedout"),
        )
        .assert_session_missing("member");
    http.assert_sent(|request| {
        revoke.matches(request) && request.has_header("authorization", &format!("Bearer {TOKEN}"))
    });
    app.get("/caches")
        .with_cookies_from(&signed_out)
        .await
        .assert_redirect_to("/sign-in");
}

#[laravel::test]
async fn the_page_after_sign_out_clears_the_browsers_history(app: Application) {
    let _http = crate::pages::serve(&[Recorded::load("sign_out.204"), Recorded::load("login_config.200")]);
    let signed_out = app.delete("/session").with_session(member_session(TOKEN)).await;

    let next = app
        .get(format!("/sign-in?tenant={}&reason=signedout", context().tenant))
        .with_cookies_from(&signed_out)
        .await;

    next.assert_ok()
        .assert_see("\"clearHistory\":true")
        .assert_see("\"encryptHistory\":true");
}

#[laravel::test]
async fn a_server_that_cannot_revoke_still_leaves_the_member_signed_out(app: Application) {
    let _http = answer("/v1/auth/session", refusal(503, "unavailable"));

    app.delete("/session")
        .with_session(member_session(TOKEN))
        .await
        .assert_redirect_contains("reason=signedout")
        .assert_session_missing("member");
}
