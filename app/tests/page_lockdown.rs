use laravel::testing::prelude::*;

fn nonce_in(body: &str) -> &str {
    let (_, rest) = body.split_once(" nonce=\"").expect("a tag in the page carries a nonce");
    rest.split_once('"').expect("the nonce attribute ends").0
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
