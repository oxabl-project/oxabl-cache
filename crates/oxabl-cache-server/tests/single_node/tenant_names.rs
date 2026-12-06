//! The name of a new tenant is strict; the name of an existing one is never checked.

use crate::support::cli::run;
use crate::support::fixture::World;
use crate::support::server::{Options, Server};
use crate::support::statements;
use serde_json::json;
use std::fs::{self, File};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_oxabl-cache-server");
const OLD_NAME: &str = "Müller (Zürich) / old";

fn single(name: &str) -> Options {
    Options {
        extra: Box::leak(format!("\n[tenancy]\nmode = \"single\"\nname = \"{name}\"\n").into()),
        ..Options::default()
    }
}

#[test]
fn a_refused_name_is_a_400_that_states_the_rule_and_creates_nothing() {
    let server = Server::start("tenant-names-refused", Options::default());
    let too_long = "a".repeat(65);
    let admin = json!({"issuer": "https://idp.example", "client_id": "c", "id_token": "t"});
    for name in [
        "",
        too_long.as_str(),
        " Acme",
        "Acme ",
        "Acme  Inc",
        ".acme",
        "Acme\tInc",
        "Acme\u{0}",
        "Müller GmbH",
        "Acme (Canada)",
        "acme/ci",
        "<b>",
    ] {
        for body in [json!({"name": name}), json!({"name": name, "admin": admin})] {
            let refused = server.admin_call("POST", "/admin/v1/tenants", Some(&body));
            assert_eq!(refused.status, 400, "{name:?}: {:?}", refused.json());
            assert_eq!(refused.error_code(), "bad_request");
            let message = refused.json()["error"]["message"].to_string();
            assert!(
                message.contains("1 to 64 characters") && message.contains("letter or a digit"),
                "{name:?}: the message states the rule: {message}"
            );
        }
    }
    let listed = server.admin_call("GET", "/admin/v1/tenants", None).json();
    assert_eq!(
        listed["tenants"],
        json!([]),
        "a refused name creates nothing"
    );

    for name in ["Acme Inc.", "Smith & Sons, Ltd.", "O'Brien-Lee", "acme_ci"] {
        let created = server.admin_call("POST", "/admin/v1/tenants", Some(&json!({"name": name})));
        assert_eq!(created.status, 201, "{name:?}: {:?}", created.json());
        assert_eq!(created.json()["name"], name);
    }
}

#[test]
fn a_name_that_differs_only_in_ascii_case_is_a_conflict() {
    let server = Server::start("tenant-names-case", Options::default());
    server.create_tenant("Acme Inc", json!({}));
    for name in ["acme inc", "ACME INC", "aCME iNC"] {
        let taken = server.admin_call("POST", "/admin/v1/tenants", Some(&json!({"name": name})));
        assert_eq!(taken.status, 409, "{name:?}");
        assert_eq!(taken.error_code(), "conflict");
        assert_eq!(taken.json()["error"]["reason"], "exists");
    }
    let same = server.admin_call(
        "POST",
        "/admin/v1/tenants",
        Some(&json!({"name": "Acme Inc"})),
    );
    assert_eq!(same.status, 200, "the identical request is still a 200");
    let listed = server.admin_call("GET", "/admin/v1/tenants", None).json();
    assert_eq!(listed["tenants"].as_array().expect("tenants").len(), 1);
}

#[test]
fn a_tenant_with_a_name_the_rule_refuses_still_lists_reads_and_serves_across_a_restart() {
    let mut world = World::start("tenant-names-old", Options::default());
    statements::execute(
        &world.server,
        &format!("UPDATE tenants SET name = '{OLD_NAME}'"),
    );
    let check = |world: &World| {
        let listed = world
            .server
            .admin_call("GET", "/admin/v1/tenants", None)
            .json();
        assert_eq!(listed["tenants"][0]["name"], OLD_NAME);
        let read =
            world
                .server
                .admin_call("GET", &format!("/admin/v1/tenants/{}", world.tenant), None);
        assert_eq!(read.status, 200);
        assert_eq!(read.json()["name"], OLD_NAME);
        let caches = world.admin.json("GET", "/v1/tenant/caches", None);
        assert_eq!(caches.status, 200, "{:?}", caches.json());
        let info = world
            .reader
            .json("GET", &format!("/v1/caches/{}", world.cache), None);
        assert_eq!(info.status, 200, "{:?}", info.json());
    };
    check(&world);
    world.server.restart();
    world.reconnect();
    check(&world);
    let again = world.server.admin_call(
        "POST",
        "/admin/v1/tenants",
        Some(&json!({"name": "another one"})),
    );
    assert_eq!(again.status, 201, "new tenants keep working next to it");
}

#[test]
fn a_single_tenant_name_the_rule_refuses_stops_init_and_start_only_when_they_would_create_it() {
    let base = "[server]\nlisten = \"127.0.0.1:0\"\n[metadata]\nurl = \"sqlite://{dir}/meta.db\"\n\
                [store]\nkind = \"fs\"\nroot = \"{dir}/objects\"\n[keys]\nurl_key_file = \"{dir}/url.key\"\n";
    let refused = run(
        "tenant-names-single-init",
        &format!("{base}[tenancy]\nmode = \"single\"\nname = \"Bad/Name\"\n"),
        &["init"],
        &[],
    );
    assert!(!refused.status.success(), "init creates the tenant");
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("1 to 64 characters"), "{stderr}");

    let mut server = Server::start("tenant-names-single", single("legacy"));
    server.stop();
    statements::execute(&server, &format!("UPDATE tenants SET name = '{OLD_NAME}'"));
    let config = server.dir.join("server.toml");
    let text = fs::read_to_string(&config).expect("config");
    fs::write(&config, text.replace("legacy", OLD_NAME)).expect("config");
    server.restart();
    let listed = server.admin_call("GET", "/admin/v1/tenants", None).json();
    assert_eq!(
        listed["tenants"].as_array().expect("tenants").len(),
        1,
        "the stored name is adopted, not checked and not created again: {listed}"
    );
    assert_eq!(listed["tenants"][0]["name"], OLD_NAME);
    server.stop();

    let text = fs::read_to_string(&config).expect("config");
    fs::write(&config, text.replace(OLD_NAME, "Other/Bad")).expect("config");
    let stderr_path = server.dir.join("refused-start.log");
    let mut child = Command::new(BIN)
        .arg("-c")
        .arg(&config)
        .arg("serve")
        .stdout(Stdio::null())
        .stderr(File::create(&stderr_path).expect("log"))
        .spawn()
        .expect("spawn");
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait") {
            break Some(status);
        }
        if started.elapsed() > Duration::from_secs(20) {
            child.kill().expect("kill");
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let stderr = fs::read_to_string(&stderr_path).expect("log");
    assert!(
        status.is_some_and(|status| !status.success()),
        "a start that would create the tenant is refused: {stderr}"
    );
    assert!(stderr.contains("1 to 64 characters"), "{stderr}");
}
