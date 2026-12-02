use laravel::testing::prelude::*;

fn nonce_in(body: &str) -> &str {
    let (_, rest) = body.split_once(" nonce=\"").expect("a tag in the page carries a nonce");
    rest.split_once('"').expect("the nonce attribute ends").0
}

fn app_with_extra_connect_src(value: &'static str) -> Application {
    app::testing::configure()
        .with_env("CACHE_EXTRA_CONNECT_SRC", value)
        .create()
}

fn app_with_valid_extra_connect_src() -> Application {
    app_with_extra_connect_src("https://a.example https://b.example:8443/")
}

fn app_with_invalid_extra_connect_src() -> Application {
    app_with_extra_connect_src("https://a.example; script-src * * 'unsafe-inline' http://a.example")
}

#[laravel::test]
async fn a_page_is_locked_down_with_the_nonce_of_its_request(app: Application) {
    let response = app.get("/caches").await;
    let body = response.text();
    let nonce = nonce_in(&body);

    response
        .assert_ok()
        .assert_header_contains(
            "content-security-policy",
            &format!("script-src 'nonce-{nonce}' 'strict-dynamic' 'wasm-unsafe-eval'"),
        )
        .assert_header_contains(
            "content-security-policy",
            "require-trusted-types-for 'script'; trusted-types oxabl-worker",
        )
        .assert_header("cross-origin-opener-policy", "same-origin")
        .assert_header("referrer-policy", "no-referrer");

    let other = app.get("/caches").await;
    let other_body = other.text();
    assert_ne!(nonce_in(&other_body), nonce);
}

#[laravel::test]
async fn an_error_page_is_locked_down_too(app: Application) {
    app.get("/nothing-here")
        .await
        .assert_not_found()
        .assert_header_present("content-security-policy")
        .assert_header("referrer-policy", "no-referrer");
}

#[laravel::test(app = app_with_valid_extra_connect_src)]
async fn valid_extra_connect_origins_are_added_to_connect_src(app: Application) {
    app.get("/caches").await.assert_ok().assert_header_contains(
        "content-security-policy",
        "connect-src 'self' https://a.example https://b.example:8443;",
    );
}

#[laravel::test(app = app_with_invalid_extra_connect_src)]
async fn invalid_extra_connect_origins_are_left_out_of_connect_src(app: Application) {
    let response = app.get("/caches").await;
    response.assert_ok();
    let policy = response
        .header("content-security-policy")
        .expect("the page carries a content security policy");

    assert!(policy.contains("connect-src 'self';"), "{policy}");
    for forbidden in ["a.example", "script-src *", "'unsafe-inline'", "http://a.example"] {
        assert!(!policy.contains(forbidden), "{forbidden} reached the policy: {policy}");
    }
}
