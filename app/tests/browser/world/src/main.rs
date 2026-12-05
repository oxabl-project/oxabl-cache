//! The fake identity provider of `tests/e2e`, its certificate authority and a DNS server that
//! names it, for the app's browser tests. It runs inside the tests' network namespace.
//!
//! Usage: `oxabl-cache-app-browser-world <directory> <name> <address>`. It writes the authority's
//! certificate and a certificate for `<name>` and `token.<name>` (the provider's second origin)
//! into `<directory>`, makes the DNS server answer `<name>` with `<address>`, and prints one JSON
//! line with what it started. Then it reads one
//! JSON command per line on stdin and answers each with one line:
//!
//! - `{"sign_in": {"client_id": "…", "nonce": "echo" | "wrong", "subject": "…", "issuer":
//!   "second"}}` signs the subject (`ada` when it is left out) in for that client, with the nonce
//!   the browser sent or with a forged one, at the second issuer when `issuer` is `second`.
//! - `{"proof": {"client_id": "…"}}` answers `{"id_token": "…"}`: a fresh ID token of the issuer
//!   for that client id, with a `jti` of its own, as a tenant admin's sign-in change needs.
//! - `{"clients": {"subject": "…", "clients": [{"id": "…", "code": true, "device": true,
//!   "secret": "…", "redirects": ["…"]}]}}` makes the third issuer (`/apps`, an issuer with one
//!   client per kind of app) serve both grants for that client list, signing the subject in at
//!   every client with the groups of the access policies. It replaces the issuer's earlier list.
//! - `{"client_requests": true}` lists the third issuer's authorization, device and token requests:
//!   the endpoint, the client id and whether a `client_secret` came.
//! - `{"authorizations": true}` lists the query strings of the authorization requests;
//!   `{"authorizations": "second"}` those of the second issuer.
//! - `{"member_token": {"client_id": "…", "subject": "…", "nonce": "…", "signer": "issuer" |
//!   "stranger"}}` answers `{"id_token": "…"}`: a person's ID token for that client id, with the
//!   groups of the access policies and the nonce when one is given. A stranger's key signs it under
//!   the issuer's key id when `signer` is `stranger`, as a forger would.
//! - `{"device": {"cache": "c_…"}}`, `{"join_nonce": {…}}`, `{"version_1_owner": {…}}`,
//!   `{"stranger_roster": {…}}`, `{"describe_roster": {…}}` and `{"high_water": {…}}`: see
//!   `owner.rs`.
//!
//! It stops when stdin closes.

use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use oxabl_cache_e2e::fake_dns::FakeDns;
use oxabl_cache_e2e::idp::ca::TestCa;
use oxabl_cache_e2e::idp::clients::{Client, Person};
use oxabl_cache_e2e::idp::code::CodeLogin;
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::idp::server::Idp;
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::random;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};

mod owner;

const ISSUER_PATH: &str = "/people";
/// A second issuer of the same provider, which a tenant may register besides its sign-in issuer.
const SECOND_ISSUER_PATH: &str = "/staff";
/// A third issuer, which needs one client per kind of app, as Auth0 does.
const CLIENTS_ISSUER_PATH: &str = "/apps";
const PEM_LINE_CHARS: usize = 64;

fn pem(label: &str, der: &[u8]) -> String {
    let encoded = STANDARD.encode(der);
    let lines: Vec<&str> = encoded
        .as_bytes()
        .chunks(PEM_LINE_CHARS)
        .map(|line| std::str::from_utf8(line).expect("base64 is ASCII"))
        .collect();
    format!("-----BEGIN {label}-----\n{}\n-----END {label}-----\n", lines.join("\n"))
}

fn write(directory: &Path, name: &str, contents: &str) -> PathBuf {
    let path = directory.join(name);
    std::fs::write(&path, contents).unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
    path
}

fn free_loopback_address() -> SocketAddr {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free loopback port")
}

/// The issuer path a command names: the second issuer's when it says `second`.
fn issuer_path(choice: &Value) -> &'static str {
    if choice.as_str() == Some("second") {
        SECOND_ISSUER_PATH
    } else {
        ISSUER_PATH
    }
}

/// Signs a person in, with the groups the browser tests' access policies name.
fn sign_in(idp: &Idp, keys: [&Arc<SigningKey>; 2], command: &Value) -> Value {
    let path = issuer_path(&command["issuer"]);
    let key = if path == SECOND_ISSUER_PATH { keys[1] } else { keys[0] };
    let Some(client_id) = command["client_id"].as_str() else {
        return json!({"error": "sign_in needs a client_id"});
    };
    let nonce_override = match command["nonce"].as_str() {
        Some("wrong") => Some("forged-nonce".to_owned()),
        Some("echo") | None => None,
        Some(other) => return json!({"error": format!("unknown nonce behaviour {other}")}),
    };
    let subject = command["subject"].as_str().unwrap_or("ada");
    idp.code(
        path,
        CodeLogin {
            client_id: client_id.to_owned(),
            key: Arc::clone(key),
            subject: subject.to_owned(),
            claims: json!({
                "preferred_username": subject,
                "email": "ada@example.com",
                "groups": ["/oxabl-readers", "/oxabl-admins"],
            }),
            nonce_override,
        },
    );
    json!({"ok": true})
}

/// Makes the third issuer serve the client list for one person.
fn clients(idp: &Idp, key: &Arc<SigningKey>, command: &Value) -> Value {
    let Some(subject) = command["subject"].as_str() else {
        return json!({"error": "clients needs a subject"});
    };
    let Some(list) = command["clients"].as_array() else {
        return json!({"error": "clients needs a client list"});
    };
    let mut registered = Vec::with_capacity(list.len());
    for client in list {
        let Some(id) = client["id"].as_str() else {
            return json!({"error": "a client needs an id"});
        };
        let redirects = client["redirects"]
            .as_array()
            .map(|redirects| redirects.iter().filter_map(Value::as_str).map(str::to_owned).collect())
            .unwrap_or_default();
        registered.push(Client {
            id: id.to_owned(),
            code: client["code"].as_bool().unwrap_or(false),
            device: client["device"].as_bool().unwrap_or(false),
            secret: client["secret"].as_str().map(str::to_owned),
            redirects,
        });
    }
    let person = Person {
        key: Arc::clone(key),
        subject: subject.to_owned(),
        claims: json!({
            "preferred_username": subject,
            "email": "ada@example.com",
            "groups": ["/oxabl-readers", "/oxabl-admins"],
        }),
        pairwise: false,
        project: None,
    };
    idp.clients(CLIENTS_ISSUER_PATH, person, registered);
    json!({"ok": true})
}

/// The third issuer's requests, without any secret.
fn client_requests(idp: &Idp) -> Value {
    let requests: Vec<Value> = idp
        .client_requests(CLIENTS_ISSUER_PATH)
        .into_iter()
        .map(|request| json!({"endpoint": request.endpoint, "client_id": request.client_id, "secret": request.secret}))
        .collect();
    json!({"client_requests": requests})
}

/// A fresh ID token of `issuer` for the client id, which `PUT /v1/tenant/sign-in` takes as proof.
fn proof(issuer: &str, key: &SigningKey, command: &Value) -> Value {
    let Some(client_id) = command["client_id"].as_str() else {
        return json!({"error": "proof needs a client_id"});
    };
    let mut claims = tokens::generic(issuer, client_id, "world-admin");
    claims["jti"] = json!(random::hex(16));
    json!({"id_token": tokens::sign(key, &claims)})
}

/// A person's ID token, as `oxabl-cache login` and `join` present it to the cache server.
fn member_token(issuer: &str, key: &SigningKey, stranger: &SigningKey, command: &Value) -> Value {
    let (Some(client_id), Some(subject)) = (command["client_id"].as_str(), command["subject"].as_str()) else {
        return json!({"error": "member_token needs a client_id and a subject"});
    };
    let mut claims = tokens::generic(issuer, client_id, subject);
    claims["jti"] = json!(random::hex(16));
    claims["preferred_username"] = json!(subject);
    claims["groups"] = json!(["/oxabl-readers"]);
    if let Some(nonce) = command["nonce"].as_str() {
        claims["nonce"] = json!(nonce);
    }
    let id_token = match command["signer"].as_str() {
        Some("stranger") => tokens::sign_as(stranger, &key.kid, &claims),
        _ => tokens::sign(key, &claims),
    };
    json!({"id_token": id_token})
}

fn answer_of(result: Result<Value, String>) -> Value {
    result.unwrap_or_else(|error| json!({"error": error}))
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let mut arguments = std::env::args().skip(1);
    let (Some(directory), Some(name), Some(address)) = (arguments.next(), arguments.next(), arguments.next()) else {
        eprintln!("usage: oxabl-cache-app-browser-world <directory> <name> <address>");
        std::process::exit(2);
    };
    let directory = PathBuf::from(directory);

    let ca = TestCa::new();
    let token_name = format!("token.{name}");
    let (certificates, key) = ca.issue(&[name.as_str(), token_name.as_str()]);
    let ca_file = write(&directory, "ca.pem", &ca.pem());
    let certificate_file = write(&directory, "idp.crt.pem", &pem("CERTIFICATE", &certificates[0]));
    let key_file = write(&directory, "idp.key.pem", &pem("PRIVATE KEY", key.secret_der()));

    let dns = FakeDns::start("127.0.0.1:0".parse().expect("an address")).await;
    dns.set(&name, &address);
    let idp_address = free_loopback_address();
    let idp = Idp::start(idp_address, &ca, &[name.as_str()]).await;
    let signing = Arc::new(SigningKey::generate(Alg::Es256, "people-1"));
    idp.publish(ISSUER_PATH, vec![Arc::clone(&signing)]);
    let second = Arc::new(SigningKey::generate(Alg::Es256, "staff-1"));
    idp.publish(SECOND_ISSUER_PATH, vec![Arc::clone(&second)]);
    let apps = Arc::new(SigningKey::generate(Alg::Es256, "apps-1"));
    idp.publish(CLIENTS_ISSUER_PATH, vec![Arc::clone(&apps)]);
    let stranger = SigningKey::generate(Alg::Es256, "stranger-1");

    let issuer = format!("https://{name}{ISSUER_PATH}");
    println!(
        "{}",
        json!({"ready": {
            "issuer": issuer,
            "second_issuer": format!("https://{name}{SECOND_ISSUER_PATH}"),
            "clients_issuer": format!("https://{name}{CLIENTS_ISSUER_PATH}"),
            "token_name": token_name,
            "dns": dns.addr.to_string(),
            "idp": idp_address.to_string(),
            "ca_file": ca_file,
            "certificate_file": certificate_file,
            "key_file": key_file,
        }})
    );

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let command: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        let answer = if command.get("sign_in").is_some() {
            sign_in(&idp, [&signing, &second], &command["sign_in"])
        } else if command.get("clients").is_some() {
            clients(&idp, &apps, &command["clients"])
        } else if command.get("client_requests").is_some() {
            client_requests(&idp)
        } else if command.get("proof").is_some() {
            proof(&issuer, &signing, &command["proof"])
        } else if command.get("authorizations").is_some() {
            json!({"authorizations": idp.authorizations(issuer_path(&command["authorizations"]))})
        } else if command.get("member_token").is_some() {
            member_token(&issuer, &signing, &stranger, &command["member_token"])
        } else if command.get("join_nonce").is_some() {
            answer_of(owner::join_nonce(&command["join_nonce"]))
        } else if command.get("device").is_some() {
            answer_of(owner::device(&command["device"]))
        } else if command.get("version_1_owner").is_some() {
            answer_of(owner::version_1_owner(&command["version_1_owner"]))
        } else if command.get("stranger_roster").is_some() {
            answer_of(owner::stranger_roster(&command["stranger_roster"]))
        } else if command.get("describe_roster").is_some() {
            answer_of(owner::describe_roster(&command["describe_roster"]))
        } else if command.get("high_water").is_some() {
            answer_of(owner::high_water(&command["high_water"]))
        } else {
            json!({"error": format!("unknown command {line}")})
        };
        println!("{answer}");
    }
}
