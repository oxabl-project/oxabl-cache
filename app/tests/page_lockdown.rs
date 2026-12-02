use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use laravel::testing::prelude::*;

const STATIC_POLICY: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'";

struct TestRoot(PathBuf);

impl TestRoot {
    fn with_files(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let path = std::env::temp_dir().join(format!(
            "oxabl-app-csp-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        for (name, contents) in files {
            let file = path.join(name);
            std::fs::create_dir_all(file.parent().expect("a test file has a parent"))
                .expect("the test directory is created");
            std::fs::write(file, contents).expect("the test file is written");
        }

        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn app_at(root: &TestRoot, environment: &str) -> Application {
    app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("APP_ENV", environment)
        .with_env("APP_BASE_PATH", root.path().to_string_lossy())
        .with_env(
            "DATABASE_URL",
            format!("sqlite://{}?mode=rwc", root.path().join("app.sqlite").display()),
        )
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/lockdown-probe", || async { "ok" });
            });
        })
        .create()
}

fn nonce_in(body: &str) -> &str {
    let (_, rest) = body.split_once(" nonce=\"").expect("a tag in the page carries a nonce");
    rest.split_once('"').expect("the nonce attribute ends").0
}

fn directive<'a>(policy: &'a str, name: &str) -> &'a str {
    let prefix = format!("{name} ");
    policy
        .split("; ")
        .find_map(|part| part.strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("the policy has {name}: {policy}"))
}

fn nonce_in_policy(policy: &str) -> &str {
    let script = directive(policy, "script-src");
    let rest = script
        .strip_prefix("'nonce-")
        .expect("script-src starts with the request nonce");
    rest.split_once('\'').expect("the nonce ends").0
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
async fn build_files_have_a_fixed_policy_without_a_nonce() {
    let root = TestRoot::with_files(&[("public/build/assets/probe.js", "export {};\n")]);
    let app = app_at(&root, "production");

    let response = app.get("/build/assets/probe.js").await;
    response
        .assert_ok()
        .assert_header("content-security-policy", STATIC_POLICY);

    let policy = response
        .header("content-security-policy")
        .expect("the static file carries its policy");
    assert!(!policy.contains("nonce-"), "{policy}");
    assert!(!policy.contains("require-trusted-types-for"), "{policy}");
}

#[laravel::test]
async fn development_pages_allow_the_vite_dev_server() {
    for environment in ["local", "development"] {
        for (hot, http, websocket) in [
            (
                "http://localhost:5173\n",
                "http://localhost:5173",
                "ws://localhost:5173",
            ),
            (
                "https://localhost:5173\n",
                "https://localhost:5173",
                "wss://localhost:5173",
            ),
        ] {
            let root = TestRoot::with_files(&[("public/hot", hot)]);
            let app = app_at(&root, environment);

            let response = app.get("/lockdown-probe").await;
            response.assert_ok();
            let policy = response
                .header("content-security-policy")
                .expect("the page carries its policy");

            assert!(
                directive(policy, "script-src").starts_with("'nonce-")
                    && directive(policy, "script-src")
                        .ends_with(&format!("'strict-dynamic' 'wasm-unsafe-eval' {http}")),
                "{environment}: {policy}"
            );
            assert_eq!(
                directive(policy, "connect-src"),
                format!("'self' {http} {websocket}"),
                "{environment}: {policy}"
            );
            assert_eq!(
                directive(policy, "style-src"),
                "'self' 'unsafe-inline'",
                "{environment}: {policy}"
            );
            assert_eq!(
                directive(policy, "font-src"),
                format!("'self' {http}"),
                "{environment}: {policy}"
            );
        }
    }
}

#[laravel::test]
async fn production_never_allows_the_vite_dev_server() {
    let root = TestRoot::with_files(&[("public/hot", "http://localhost:5173\n")]);
    let app = app_at(&root, "production");

    let response = app.get("/lockdown-probe").await;
    response.assert_ok();
    let policy = response
        .header("content-security-policy")
        .expect("the page carries its policy");

    assert!(!policy.contains("localhost:5173"), "{policy}");
    assert!(!policy.contains("http://"), "{policy}");
    assert!(!policy.contains("ws://"), "{policy}");
    assert!(!policy.contains("wss://"), "{policy}");
    for name in ["script-src", "connect-src", "style-src", "font-src"] {
        let value = directive(policy, name);
        assert!(!value.contains("localhost:5173"), "{name}: {value}");
        assert!(!value.contains("http://"), "{name}: {value}");
    }
    assert_eq!(directive(policy, "connect-src"), "'self'", "{policy}");
    assert!(directive(policy, "style-src").starts_with("'self' 'nonce-"), "{policy}");
    assert_eq!(directive(policy, "font-src"), "'self'", "{policy}");
    assert!(!policy.contains("style-src-elem"), "{policy}");
    assert!(!policy.contains("'unsafe-inline'"), "{policy}");

    let nonce = nonce_in_policy(policy);
    assert_eq!(
        policy,
        format!(
            "default-src 'none'; \
             script-src 'nonce-{nonce}' 'strict-dynamic' 'wasm-unsafe-eval'; \
             style-src 'self' 'nonce-{nonce}'; \
             img-src 'self' data:; \
             font-src 'self'; \
             connect-src 'self'; \
             worker-src 'self'; \
             frame-ancestors 'none'; \
             base-uri 'none'; \
             form-action 'self'; \
             require-trusted-types-for 'script'; \
             trusted-types oxabl-worker"
        ),
        "the production policy stays byte for byte"
    );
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
