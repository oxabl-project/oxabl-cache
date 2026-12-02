//! A deployment started without `init`: `keygen` makes the claim key for the environment,
//! and `operator-token create` stores the first scoped operator token.

use crate::support::cli::run;
use crate::support::http::Response;
use crate::support::server::{Options, Server, call};
use serde_json::json;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const BIN: &str = env!("CARGO_BIN_EXE_oxabl-cache-server");
const DAY_SECS: i64 = 24 * 60 * 60;

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn status(response: &Response) -> (u16, String) {
    let code = if response.status >= 400 {
        response.error_code()
    } else {
        String::new()
    };
    (response.status, code)
}

#[test]
fn keygen_prints_a_fresh_claim_key_and_needs_no_configuration() {
    let keys: Vec<String> = (0..2)
        .map(|_| {
            let output = Command::new(BIN)
                .args(["--config", "/nonexistent/server.toml", "keygen"])
                .output()
                .expect("keygen");
            assert!(output.status.success(), "{}", stderr(&output));
            assert!(output.stderr.is_empty(), "{}", stderr(&output));
            String::from_utf8(output.stdout).expect("utf8")
        })
        .collect();
    for key in &keys {
        let line = key.strip_suffix('\n').expect("one line");
        assert_eq!(line.len(), 64, "{key}");
        assert!(
            line.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "64 lowercase hex characters: {key}"
        );
    }
    assert_ne!(keys[0], keys[1], "each run makes a new key");
}

#[test]
fn a_scoped_operator_token_bootstraps_a_deployment_without_init() {
    let server = Server::start(
        "bootstrap-no-init",
        Options {
            claim_key: true,
            secrets_from_env: true,
            env: vec![("OXABL_CACHED_SERVER_ADMIN_ON_PUBLIC", "true".to_owned())],
            instead_of_init: Some(vec![
                "operator-token",
                "create",
                "--scopes",
                "tenants:read,tenants:write,health",
                "--expires",
                "30d",
                "--name",
                "app",
            ]),
            ..Options::default()
        },
    );
    let app = server.operator.clone();
    assert!(app.starts_with("oxo_"), "{app}");
    let on_public = |method: &str, path: &str, body: Option<&serde_json::Value>| {
        call(&server.public, &app, method, path, body)
    };
    assert_eq!(status(&on_public("GET", "/admin/v1/tenants", None)).0, 200);
    assert_eq!(status(&on_public("GET", "/admin/v1/health", None)).0, 200);
    assert_eq!(
        status(&on_public(
            "POST",
            "/admin/v1/operator-tokens",
            Some(&json!({"name": "more", "scopes": ["tenants:read"]}))
        )),
        (403, "forbidden".to_owned()),
        "the token holds only the scopes it was made with"
    );
    let secret = app.rsplit('_').next().expect("secret");
    assert!(
        !server.stderr().contains(secret),
        "the token's secret is not in the server's log"
    );

    let another = server.cli(&[
        "operator-token",
        "create",
        "--scopes",
        "tokens",
        "--name",
        "rotation",
    ]);
    assert!(another.status.success(), "{}", stderr(&another));
    let rotation = String::from_utf8(another.stdout.clone())
        .expect("utf8")
        .trim()
        .to_owned();
    assert!(
        !stderr(&another).contains(rotation.rsplit('_').next().expect("secret")),
        "the command prints the token on stdout only"
    );
    let listed = call(
        &server.public,
        &rotation,
        "GET",
        "/admin/v1/operator-tokens",
        None,
    );
    assert_eq!(listed.status, 200);
    let tokens = listed.json()["operator_tokens"].clone();
    let made = tokens
        .as_array()
        .expect("tokens")
        .iter()
        .find(|token| token["name"] == "app")
        .expect("the first token")
        .clone();
    assert_eq!(
        made["scopes"],
        json!(["tenants:read", "tenants:write", "health"])
    );
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time")
        .as_secs();
    let expires = made["expires_at"].as_i64().expect("expiry");
    let in_thirty_days = i64::try_from(now).expect("now") + 30 * DAY_SECS;
    assert!(
        (expires - in_thirty_days).abs() < 600,
        "expires in 30 days: {expires}"
    );
    assert_eq!(
        tokens.as_array().expect("tokens").len(),
        2,
        "no unscoped token was made"
    );
}

#[test]
fn operator_token_create_needs_known_scopes_and_a_lifetime_the_server_takes() {
    let base = "[server]\nlisten = \"127.0.0.1:0\"\n[metadata]\nurl = \"sqlite://{dir}/meta.db\"\n\
                [store]\nkind = \"fs\"\nroot = \"{dir}/objects\"\n[keys]\nurl_key_file = \"{dir}/url.key\"\n";
    let unscoped = run("token-no-scopes", base, &["operator-token", "create"], &[]);
    assert_eq!(unscoped.status.code(), Some(2));
    assert!(
        stderr(&unscoped).contains("--scopes"),
        "{}",
        stderr(&unscoped)
    );
    for (name, args, needle) in [
        (
            "token-unknown-scope",
            vec!["operator-token", "create", "--scopes", "tenants:read,root"],
            "unknown operator scope",
        ),
        (
            "token-zero-lifetime",
            vec![
                "operator-token",
                "create",
                "--scopes",
                "health",
                "--expires",
                "0s",
            ],
            "lifetime",
        ),
        (
            "token-bad-lifetime",
            vec![
                "operator-token",
                "create",
                "--scopes",
                "health",
                "--expires",
                "soon",
            ],
            "soon",
        ),
    ] {
        let output = run(name, base, &args, &[]);
        assert_eq!(output.status.code(), Some(1), "{name}");
        assert!(output.stdout.is_empty(), "{name}: nothing printed");
        assert!(
            stderr(&output).contains(needle),
            "{name}: {}",
            stderr(&output)
        );
    }
}
