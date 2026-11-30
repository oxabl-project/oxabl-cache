//! The web dashboard is served under `/app/` with a locked-down policy on every answer.

use crate::support::cli::run;
use crate::support::http::request;
use crate::support::server::{Options, Server};
use std::fs;
use std::path::{Path, PathBuf};

const POLICY: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; \
    style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self' https://sso.example.com; \
    worker-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'; \
    require-trusted-types-for 'script'";

const BASE: &str = "[server]
listen = \"127.0.0.1:0\"
[metadata]
url = \"sqlite://{dir}/meta.db\"
[store]
kind = \"fs\"
root = \"{dir}/objects\"
[keys]
url_key_file = \"{dir}/url.key\"
";

fn site(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-site-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for (path, body) in files {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().expect("parent")).expect("site dir");
        fs::write(file, body).expect("site file");
    }
    dir
}

fn extra(dir: &Path) -> &'static str {
    let text = format!(
        "[dashboard]\ndir = \"{}\"\nconnect_src = [\"https://sso.example.com\"]\n",
        dir.display()
    );
    Box::leak(text.into_boxed_str())
}

#[test]
fn the_dashboard_files_are_served_under_app_with_the_policy() {
    let dir = site(
        "dashboard-serve",
        &[
            ("index.html", "<!doctype html><title>home</title>"),
            (
                "callback/index.html",
                "<!doctype html><title>callback</title>",
            ),
            ("_astro/app.abc123.js", "export {};"),
        ],
    );
    let server = Server::start(
        "dashboard-serve",
        Options {
            extra: extra(&dir),
            ..Options::default()
        },
    );
    let public = &server.public;

    let home = request(public, "GET", "/app/", &[], b"");
    assert_eq!(home.status, 200);
    assert_eq!(home.body, b"<!doctype html><title>home</title>");
    assert_eq!(
        home.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(home.header("cache-control"), Some("no-cache"));
    for answer in [
        &home,
        &request(public, "GET", "/app/_astro/app.abc123.js", &[], b""),
        &request(public, "GET", "/app/missing", &[], b""),
        &request(public, "GET", "/app/callback", &[], b""),
    ] {
        assert_eq!(answer.header("content-security-policy"), Some(POLICY));
        assert_eq!(answer.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(answer.header("referrer-policy"), Some("no-referrer"));
        assert_eq!(
            answer.header("cross-origin-opener-policy"),
            Some("same-origin")
        );
    }
    let script = request(public, "GET", "/app/_astro/app.abc123.js", &[], b"");
    assert_eq!(script.status, 200);
    assert_eq!(
        script.header("content-type"),
        Some("text/javascript; charset=utf-8")
    );
    assert_eq!(
        script.header("cache-control"),
        Some("public, max-age=31536000, immutable"),
        "hashed assets are cached for good"
    );
    let callback = request(public, "GET", "/app/callback", &[], b"");
    assert_eq!(callback.status, 308);
    assert_eq!(callback.header("location"), Some("/app/callback/"));
    let callback = request(public, "GET", "/app/callback/", &[], b"");
    assert_eq!(callback.body, b"<!doctype html><title>callback</title>");
    let root = request(public, "GET", "/app", &[], b"");
    assert_eq!((root.status, root.header("location")), (308, Some("/app/")));
    assert_eq!(request(public, "GET", "/app/missing", &[], b"").status, 404);
    for path in [
        "/app/../server.toml",
        "/app/%2e%2e/server.toml",
        "/app/..%2fserver.toml",
    ] {
        let answer = request(public, "GET", path, &[], b"");
        assert!(
            answer.status >= 400 && !String::from_utf8_lossy(&answer.body).contains("[server]"),
            "{path} reads nothing outside the dashboard"
        );
    }
}

#[test]
fn without_a_dashboard_app_is_not_found() {
    let server = Server::start("dashboard-none", Options::default());
    assert_eq!(
        request(&server.public, "GET", "/app/", &[], b"").status,
        404
    );
}

#[test]
fn a_dashboard_the_server_cannot_serve_safely_stops_the_start() {
    let cases = [
        ("no-index", vec![("about.html", "x")], "", "index.html"),
        (
            "unknown-type",
            vec![("index.html", "x"), ("tool.exe", "x")],
            "",
            "unknown type",
        ),
        (
            "bad-origin",
            vec![("index.html", "x")],
            "http://sso.example.com/path",
            "https origins",
        ),
    ];
    for (name, files, origin, expected) in cases {
        let dir = site(&format!("dashboard-{name}"), &files);
        let text = format!(
            "[dashboard]\ndir = \"{}\"\nconnect_src = [{}]\n",
            dir.display(),
            if origin.is_empty() {
                String::new()
            } else {
                format!("\"{origin}\"")
            }
        );
        let output = run(
            &format!("dashboard-{name}-run"),
            &format!("{BASE}{text}"),
            &["init"],
            &[],
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{name}: the server starts");
        assert!(stderr.contains(expected), "{name}: {stderr}");
    }
}
