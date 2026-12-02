//! A platform that publishes one port: the operator API and `/metrics` on the public
//! listener (`admin_on_public`), and the port from `PORT`.

use crate::support::cli::run;
use crate::support::http::{Response, request};
use crate::support::server::{Options, Server, call};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_oxabl-cache-server");
const METRICS_TOKEN: &str = "metrics-token-0123456789abcdef0123456789";

/// What a call shows, the token it sends, its path and the status and code it gets.
type Case<'a> = (&'a str, Option<&'a str>, &'a str, (u16, &'a str));
type Env<'a> = Vec<(&'a str, &'a str)>;

fn on_public() -> Vec<(&'static str, String)> {
    vec![("OXABL_CACHED_SERVER_ADMIN_ON_PUBLIC", "true".to_owned())]
}

fn scoped(server: &Server, scopes: &[&str]) -> String {
    let created = server.admin_call(
        "POST",
        "/admin/v1/operator-tokens",
        Some(&json!({"name": "app", "scopes": scopes})),
    );
    assert_eq!(created.status, 201, "{}", body(&created));
    created.json()["token"].as_str().expect("token").to_owned()
}

fn body(response: &Response) -> String {
    String::from_utf8_lossy(&response.body).into_owned()
}

fn public(server: &Server, token: Option<&str>, method: &str, path: &str) -> Response {
    match token {
        Some(token) => call(&server.public, token, method, path, None),
        None => request(&server.public, method, path, &[], b""),
    }
}

fn outcome(response: &Response) -> (u16, String) {
    let code = if response.status >= 400 {
        response.error_code()
    } else {
        String::new()
    };
    (response.status, code)
}

#[test]
fn the_operator_api_and_metrics_stay_off_the_public_listener_by_default() {
    let server = Server::start("public-admin-off", Options::default());
    let app = scoped(&server, &["tenants:read"]);
    for token in [Some(app.as_str()), Some(server.operator.as_str()), None] {
        let answer = public(&server, token, "GET", "/admin/v1/tenants");
        assert_eq!(outcome(&answer), (404, "not_found".to_owned()));
    }
    let metrics = request(&server.public, "GET", "/metrics", &[], b"");
    assert_eq!(metrics.status, 404, "no /metrics on the public listener");
}

#[test]
fn on_the_public_listener_only_a_scoped_operator_token_is_routed() {
    let server = Server::start(
        "public-admin-on",
        Options {
            env: on_public(),
            ..Options::default()
        },
    );
    let app = scoped(&server, &["tenants:read"]);
    let unscoped = server.operator.clone();
    let last = if app.ends_with('a') { 'b' } else { 'a' };
    let forged = format!("{}{last}", &app[..app.len() - 1]);
    let cases: [Case; 8] = [
        ("a scoped token", Some(&app), "/admin/v1/tenants", (200, "")),
        (
            "a scoped token on a route it lacks the scope of",
            Some(&app),
            "/admin/v1/usage?month=2000-01",
            (403, "forbidden"),
        ),
        (
            "a scoped token on an unknown route is routed",
            Some(&app),
            "/admin/v1/nowhere",
            (404, "not_found"),
        ),
        (
            "no token",
            None,
            "/admin/v1/tenants",
            (401, "unauthenticated"),
        ),
        (
            "no token, before routing",
            None,
            "/admin/v1/nowhere",
            (401, "unauthenticated"),
        ),
        (
            "a token that does not authenticate",
            Some(&forged),
            "/admin/v1/tenants",
            (401, "unauthenticated"),
        ),
        (
            "the unscoped token",
            Some(&unscoped),
            "/admin/v1/tenants",
            (403, "forbidden"),
        ),
        (
            "the unscoped token, before routing",
            Some(&unscoped),
            "/admin/v1/nowhere",
            (403, "forbidden"),
        ),
    ];
    for (what, token, path, expected) in cases {
        let answer = public(&server, token, "GET", path);
        assert_eq!(
            outcome(&answer),
            (expected.0, expected.1.to_owned()),
            "{what}: {}",
            body(&answer)
        );
    }
    let private = server.admin_call("GET", "/admin/v1/tenants", None);
    assert_eq!(
        private.status, 200,
        "the unscoped token keeps the admin listener"
    );

    let page = server.metrics_text();
    for (reason, count) in [("unauthenticated", 3), ("unscoped", 2), ("scope", 1)] {
        let series = format!(
            "oxabl_cache_operator_refused_total{{listener=\"public\",reason=\"{reason}\"}} {count}"
        );
        assert!(page.contains(&series), "{series} in {page}");
    }
    let stderr = server.stderr();
    let refusals = stderr
        .lines()
        .filter(|line| line.contains("\"event\":\"operator_refused\""))
        .count();
    assert_eq!(refusals, 6, "each refusal is logged once: {stderr}");
    for token in [&app, &unscoped, &forged] {
        let secret = token.rsplit('_').next().expect("secret part");
        assert!(!stderr.contains(secret), "a token's secret reached the log");
    }
}

#[test]
fn a_bucket_bounds_the_refused_attempts_on_the_public_operator_api() {
    let server = Server::start(
        "public-admin-bucket",
        Options {
            env: on_public(),
            ..Options::default()
        },
    );
    let mut refused = 0;
    let limited = loop {
        let answer = public(&server, None, "GET", "/admin/v1/tenants");
        if answer.status == 429 {
            break answer;
        }
        assert_eq!(answer.status, 401);
        refused += 1;
        assert!(refused <= 40, "the bucket never runs out");
    };
    assert!(
        refused >= 20,
        "the burst absorbs 20 refusals first: {refused}"
    );
    assert_eq!(limited.error_code(), "rate_limited");
    assert!(limited.header("retry-after").is_some());
    assert_eq!(
        public(&server, None, "GET", "/v1/health").status,
        204,
        "the public API is not limited by the operator bucket"
    );
    assert_eq!(
        server.admin_call("GET", "/admin/v1/tenants", None).status,
        200,
        "the admin listener is not limited by it either"
    );
    assert!(
        server.metrics_text().contains("reason=\"rate_limited\""),
        "a limited attempt is counted"
    );
}

#[test]
fn metrics_on_the_public_listener_need_their_token() {
    let mut env = on_public();
    env.push((
        "OXABL_CACHED_SERVER_METRICS_TOKEN_ENV",
        "OXT_METRICS".to_owned(),
    ));
    env.push(("OXT_METRICS", METRICS_TOKEN.to_owned()));
    let server = Server::start(
        "public-metrics",
        Options {
            env,
            ..Options::default()
        },
    );
    let app = scoped(&server, &["tenants:read", "health", "usage"]);
    for (what, token) in [
        ("no token", None),
        (
            "another token",
            Some("metrics-token-0123456789abcdef012345678X"),
        ),
        ("an operator token", Some(app.as_str())),
    ] {
        let answer = public(&server, token, "GET", "/metrics");
        assert_eq!(
            outcome(&answer),
            (401, "unauthenticated".to_owned()),
            "{what}"
        );
    }
    let page = public(&server, Some(METRICS_TOKEN), "GET", "/metrics");
    assert_eq!(page.status, 200);
    let text = body(&page);
    assert!(
        text.contains("reason=\"metrics_token\"")
            && text.contains("oxabl_cache_http_requests_total"),
        "{text}"
    );
    assert!(!server.stderr().contains(METRICS_TOKEN));
}

#[test]
fn the_metrics_token_needs_the_switch_a_long_value_and_a_name_outside_the_overlay() {
    let base = "[server]\nlisten = \"127.0.0.1:0\"\n[metadata]\nurl = \"sqlite://{dir}/meta.db\"\n\
                [store]\nkind = \"fs\"\nroot = \"{dir}/objects\"\n[keys]\nurl_key_file = \"{dir}/url.key\"\n";
    let cases: [(&str, Env, &str); 3] = [
        (
            "metrics-no-switch",
            vec![
                ("OXABL_CACHED_SERVER_METRICS_TOKEN_ENV", "OXT_METRICS"),
                ("OXT_METRICS", METRICS_TOKEN),
            ],
            "admin_on_public",
        ),
        (
            "metrics-short",
            vec![
                ("OXABL_CACHED_SERVER_ADMIN_ON_PUBLIC", "true"),
                ("OXABL_CACHED_SERVER_METRICS_TOKEN_ENV", "OXT_METRICS"),
                ("OXT_METRICS", "short-metrics-token"),
            ],
            "at least 32",
        ),
        (
            "metrics-overlay-name",
            vec![
                ("OXABL_CACHED_SERVER_ADMIN_ON_PUBLIC", "true"),
                (
                    "OXABL_CACHED_SERVER_METRICS_TOKEN_ENV",
                    "OXABL_CACHED_SERVER_PUBLIC_URL",
                ),
                ("OXABL_CACHED_SERVER_PUBLIC_URL", METRICS_TOKEN),
            ],
            "starts with OXABL_CACHED_",
        ),
    ];
    for (name, env, needle) in cases {
        let output = run(name, base, &["check-store"], &env);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{name}: accepted");
        assert!(stderr.contains(needle), "{name}: {stderr}");
        assert!(!stderr.contains("short-metrics-token"), "{name}: {stderr}");
    }
}

/// Kills the process when the test ends, also when it fails.
struct Running(std::process::Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs `init` once on the configuration in `dir`.
fn init(dir: &Path) {
    let output = Command::new(BIN)
        .arg("-c")
        .arg(dir.join("server.toml"))
        .arg("init")
        .env("PORT", "0")
        .output()
        .expect("init");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Starts `serve` on the configuration in `dir` with `env`, checks that `/v1/health`
/// answers over IPv6 and IPv4, and returns the ready line; or the stderr of a process
/// that exits without one.
fn serve(dir: &Path, env: &[(&str, &str)]) -> Result<Value, String> {
    let stderr_path = dir.join("stderr.log");
    let mut child = Command::new(BIN)
        .arg("-c")
        .arg(dir.join("server.toml"))
        .arg("serve")
        .env_remove("PORT")
        .envs(env.iter().copied())
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(&stderr_path).expect("stderr file"))
        .spawn()
        .expect("spawn");
    let stdout = child.stdout.take().expect("stdout");
    let mut running = Running(child);
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut lines = BufReader::new(stdout).lines();
        let _ = sender.send(lines.next());
        for _ in lines {}
    });
    let Ok(Some(Ok(line))) = receiver.recv_timeout(Duration::from_secs(20)) else {
        let _ = running.0.wait();
        return Err(std::fs::read_to_string(&stderr_path).unwrap_or_default());
    };
    let ready: Value = serde_json::from_str(&line).expect("ready line");
    let listen = ready["ready"]["listen"]
        .as_str()
        .expect("listen")
        .to_owned();
    let port = listen.rsplit(':').next().expect("port").to_owned();
    let health =
        |host: &str| request(&format!("{host}:{port}"), "GET", "/v1/health", &[], b"").status;
    assert_eq!(health("[::1]"), 204, "reached over IPv6");
    assert_eq!(health("127.0.0.1"), 204, "reached over IPv4");
    Ok(ready["ready"].clone())
}

fn platform_dir(name: &str, listen: &str) -> std::path::PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let root = dir.display();
    std::fs::write(
        dir.join("server.toml"),
        format!(
            "[server]\n{listen}public_url = \"https://cache.example\"\n\
             admin_listen = \"127.0.0.1:0\"\nmetrics_listen = \"127.0.0.1:0\"\n\
             [tls]\nterminated_upstream = true\n\
             [metadata]\nurl = \"sqlite://{root}/meta.db\"\n\
             [store]\nkind = \"fs\"\nroot = \"{root}/objects\"\n\
             [keys]\nurl_key_file = \"{root}/url.key\"\n"
        ),
    )
    .expect("config");
    dir
}

#[test]
fn without_server_listen_the_server_serves_every_address_on_port() {
    let dir = platform_dir("port-env", "");
    init(&dir);
    let ready = serve(&dir, &[("PORT", "0")]).expect("serves on PORT");
    let listen = ready["listen"].as_str().expect("listen");
    assert!(listen.starts_with("[::]:"), "{listen}");

    let unset = serve(&dir, &[]).expect_err("no listen and no PORT");
    assert!(unset.contains("PORT"), "{unset}");
    let bad = serve(&dir, &[("PORT", "eighty")]).expect_err("PORT is a number");
    assert!(bad.contains("PORT `eighty`"), "{bad}");

    let named = platform_dir("port-ignored", "listen = \"[::]:0\"\n");
    init(&named);
    let ready = serve(&named, &[("PORT", "1")]).expect("serves on server.listen");
    assert!(
        !ready["listen"].as_str().expect("listen").ends_with(":1"),
        "server.listen wins over PORT"
    );
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&named);
}
