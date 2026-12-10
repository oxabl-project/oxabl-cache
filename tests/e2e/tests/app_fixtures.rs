//! Two tests of the app's typed client against a real `oxabl-cache-server`.
//!
//! The recorder writes the answers the client is tested with (`app/tests/fixtures/server/`). It
//! records only when `OXABL_APP_FIXTURES_DIR` names the output directory: run
//! `app/scripts/record-server-fixtures.sh`, or `app/scripts/check-server-fixtures.sh` to compare a
//! new recording with the committed one.
//!
//! The full-stack test starts the same world and runs the app's own test binary
//! (`OXABL_APP_FULL_STACK_BIN`, `app/tests/full_stack.rs`) against it: run
//! `app/scripts/full-stack.sh`.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use oxabl_cache_e2e::cache_server::{CacheServer, Metadata, Tenant};
use oxabl_cache_e2e::fake_dns::FakeDns;
use oxabl_cache_e2e::idp::ca::TestCa;
use oxabl_cache_e2e::idp::code::CodeLogin;
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::idp::server::Idp;
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::netns;
use oxabl_cache_e2e::random;
use oxabl_cache_e2e::receiver::Receiver;
use oxabl_cache_e2e::workdir::TestDir;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

const OUTPUT: &str = "OXABL_APP_FIXTURES_DIR";
const PUBLIC: &str = "10.99.0.10";
/// The address of the hosted app's event hook, which the full-stack server's `[notify]` names.
const APP_HOOK: &str = "10.99.0.20";
/// The `[notify]` secret of the full-stack server, which the app holds as `CACHE_EVENTS_SECRET`.
const NOTIFY_SECRET: &str = "full-stack-notify-secret-7c1e9a3b5d0f2468ace1";
/// How long the event sink may take to post an event: the GC leader posts every 5 s.
const DELIVERY: Duration = Duration::from_secs(45);
const ISSUER: &str = "https://idp.test/people";
const STAFF_ISSUER: &str = "https://idp.test/staff";
/// The client id of the tenant's registration at the issuer, shaped as many providers make them.
const CLIENT_ID: &str = "7d1c3f0a-58b2-4e6d-9a41-2f5e8c9b0d17";
/// A client id another tenant holds.
const HELD_CLIENT_ID: &str = "c0ffee00-1d2e-4f3a-8b5c-6d7e8f9a0b1c";
/// The client id of an organization's registration, which the hosted wizard proves for a new tenant.
const WIZARD_CLIENT_ID: &str = "3b9e1f7a-0c2d-4e8f-9a1b-5c6d7e8f9a0b";
/// The device and loopback flows' own client ids of the wizard's tenant, which wait for the first
/// administrator's first `login` and `join` with them.
const WIZARD_DEVICE_CLIENT_ID: &str = "8f2c6d1e-3a4b-4c5d-9e6f-7a8b9c0d1e2f";
const WIZARD_LOOPBACK_CLIENT_ID: &str = "5e4d3c2b-1a09-4f8e-8d7c-6b5a49382716";
/// An installed-app client secret, shaped so that no scanner takes it for a real one.
const FLOW_CLIENT_SECRET: &str = "fake-device-client-secret-of-the-recording";
/// Organizations' public ids, the names of the tenants the hosted service creates.
const ORGANIZATION: &str = "o_0123456789abcdefghjkmnpqrs";
const OTHER_ORGANIZATION: &str = "o_srqpnmkjhgfedcba9876543210";
/// The scopes of the hosted app's operator token: tenant creation with `admin`, reading the tenants
/// to find the one an earlier request made, suspending and deleting a deleted organization's
/// tenant, the daily usage read, and the operator console's health page.
const APP_OPERATOR_SCOPES: [&str; 5] = [
    "tenants:read",
    "tenants:write",
    "tenants:delete",
    "usage",
    "health",
];
const DESCRIPTOR: &str = "oxabl-cache-member-1qwertyuiopasdfghjklzxcvbnm0123456789";
const BINARY: &str = "application/vnd.oxabl-cache.v1";
/// Stands for a session secret in a recording, so no file holds a credential.
const SESSION_PLACEHOLDER: &str = "oxs_recorded_session_placeholder";
const ID_TOKEN_PLACEHOLDER: &str = "recorded.id-token.placeholder";

struct Recorder {
    server: CacheServer,
    tenant: Tenant,
    /// The hosted app's scoped operator token, which works on the public listener.
    app_operator: String,
    /// An operator token that lacks `tenants:read`, as a misconfigured app would hold.
    unread_operator: String,
    http: reqwest::Client,
    output: PathBuf,
}

enum Body {
    None,
    Json(Value),
    Binary(Vec<u8>, String),
}

struct Answer {
    status: u16,
    body: Vec<u8>,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("a JSON answer")
    }
}

impl Recorder {
    /// Sends one call and returns the answer with its recording.
    async fn send(
        &self,
        token: Option<&str>,
        method: &str,
        path: &str,
        body: Body,
    ) -> (Answer, Value) {
        self.send_to(&self.server.public, token, method, path, body)
            .await
    }

    /// Sends one call to `listener` and returns the answer with its recording.
    async fn send_to(
        &self,
        listener: &str,
        token: Option<&str>,
        method: &str,
        path: &str,
        body: Body,
    ) -> (Answer, Value) {
        let mut request = self.http.request(
            reqwest::Method::from_bytes(method.as_bytes()).expect("method"),
            format!("http://{listener}{path}"),
        );
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        request = match body {
            Body::None => request.header("accept", "application/json"),
            Body::Json(value) => request
                .header("content-type", "application/json")
                .body(value.to_string()),
            Body::Binary(bytes, if_match) => request
                .header("content-type", BINARY)
                .header("if-match", if_match)
                .body(bytes),
        };
        let response = request.send().await.expect("request");
        let status = response.status().as_u16();
        let mut headers = Map::new();
        for name in ["content-type", "etag"] {
            if let Some(value) = response.headers().get(name) {
                headers.insert(name.into(), json!(value.to_str().expect("ascii header")));
            }
        }
        let bytes = response.bytes().await.expect("body").to_vec();
        let content_type = headers
            .get("content-type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let mut fixture =
            json!({"method": method, "path": path, "status": status, "headers": headers});
        if content_type.starts_with("application/json") {
            fixture["body"] = redacted(serde_json::from_slice(&bytes).expect("a JSON body"));
        } else if !bytes.is_empty() {
            fixture["body_base64"] = json!(STANDARD.encode(&bytes));
        }
        (
            Answer {
                status,
                body: bytes,
            },
            fixture,
        )
    }

    /// Sends one call, checks its status and writes it to `<name>.json`.
    async fn expect(
        &self,
        status: u16,
        name: &str,
        token: Option<&str>,
        method: &str,
        path: &str,
        body: Body,
    ) -> Answer {
        let (answer, fixture) = self.send(token, method, path, body).await;
        self.write(status, name, answer, &fixture)
    }

    /// Records one call on the operator listener with the unscoped operator token, for an answer
    /// the app's scoped token gets only later, such as a delete after the 30-day hold.
    async fn expect_unscoped(&self, status: u16, name: &str, method: &str, path: &str) -> Answer {
        let (answer, fixture) = self
            .send_to(
                &self.server.admin,
                Some(&self.server.operator),
                method,
                path,
                Body::None,
            )
            .await;
        self.write(status, name, answer, &fixture)
    }

    /// Checks the answer's status and writes its recording to `<name>.json`.
    fn write(&self, status: u16, name: &str, answer: Answer, fixture: &Value) -> Answer {
        assert_eq!(
            answer.status,
            status,
            "{name}: {}",
            String::from_utf8_lossy(&answer.body)
        );
        let text = serde_json::to_string_pretty(fixture).expect("fixture") + "\n";
        std::fs::write(self.output.join(format!("{name}.json")), text).expect("write fixture");
        answer
    }

    /// Sends one call of the set-up, which is not recorded, and checks its status.
    async fn setup(
        &self,
        status: u16,
        token: Option<&str>,
        method: &str,
        path: &str,
        body: Body,
    ) -> Answer {
        let (answer, _) = self.send(token, method, path, body).await;
        assert_eq!(
            answer.status,
            status,
            "{method} {path}: {}",
            String::from_utf8_lossy(&answer.body)
        );
        answer
    }

    fn admin(&self) -> Option<&str> {
        Some(&self.tenant.admin)
    }

    fn app_operator(&self) -> Option<&str> {
        Some(&self.app_operator)
    }

    fn unread_operator(&self) -> Option<&str> {
        Some(&self.unread_operator)
    }
}

/// Session secrets and ID tokens become placeholders; everything else stays as the server said it.
fn redacted(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        if object.get("token").is_some_and(Value::is_string) {
            object.insert("token".into(), json!(SESSION_PLACEHOLDER));
        }
        if object.get("id_token").is_some_and(Value::is_string) {
            object.insert("id_token".into(), json!(ID_TOKEN_PLACEHOLDER));
        }
        for member in object.values_mut() {
            *member = redacted(member.take());
        }
    } else if let Some(items) = value.as_array_mut() {
        for item in items {
            *item = redacted(item.take());
        }
    }
    value
}

fn id_token(signing: &SigningKey, tenant: &Tenant, subject: &str, nonce: Option<&str>) -> String {
    person_token(signing, &tenant.audience(), subject, nonce)
}

/// The ID token `oxabl-cache join` gets: for the tenant's loopback client id, which is the
/// sign-in's `CLIENT_ID` here, with the join nonce.
fn join_token(signing: &SigningKey, subject: &str, nonce: &str) -> String {
    person_token(signing, CLIENT_ID, subject, Some(nonce))
}

fn person_token(
    signing: &SigningKey,
    audience: &str,
    subject: &str,
    nonce: Option<&str>,
) -> String {
    let mut claims = tokens::generic(ISSUER, audience, subject);
    let object = claims.as_object_mut().expect("object");
    object.insert("groups".into(), json!(["/oxabl-readers"]));
    object.insert("preferred_username".into(), json!(subject));
    if let Some(nonce) = nonce {
        object.insert("nonce".into(), json!(nonce));
    }
    tokens::sign(signing, &claims)
}

/// A fresh ID token of the issuer for `client_id`, with a `jti` of its own: the proof a sign-in
/// change needs.
fn proof(signing: &SigningKey, client_id: &str) -> String {
    let mut claims = tokens::generic(ISSUER, client_id, "admin-person");
    claims["jti"] = json!(random::hex(16));
    claims["name"] = json!("Admin Person");
    claims["email"] = json!("admin@example.com");
    tokens::sign(signing, &claims)
}

/// The sign-in settings' flow client calls, as the wizard's tenant's first administrator makes them
/// with a cache session: the browser cannot prove a device or loopback id, so it names them pending.
async fn record_flow_clients(r: &Recorder, signing: &SigningKey, tenant: &str) {
    let exchange = json!({"tenant": tenant, "id_token": proof(signing, WIZARD_CLIENT_ID)});
    let session = r
        .setup(200, None, "POST", "/v1/auth/oidc", Body::Json(exchange))
        .await;
    let session = session.json()["token"]
        .as_str()
        .expect("session")
        .to_owned();
    let admin = Some(session.as_str());
    let device = "/v1/tenant/sign-in/clients/device";
    let loopback = "/v1/tenant/sign-in/clients/loopback";
    let named = json!({"client_id": WIZARD_DEVICE_CLIENT_ID, "client_secret": FLOW_CLIENT_SECRET});
    r.expect(
        202,
        "sign_in_client_set.202",
        admin,
        "PUT",
        device,
        Body::Json(named.clone()),
    )
    .await;
    r.expect(
        204,
        "sign_in_client_set.204",
        admin,
        "PUT",
        device,
        Body::Json(named),
    )
    .await;
    let held = json!({"client_id": HELD_CLIENT_ID});
    r.expect(
        409,
        "sign_in_client_set.409",
        admin,
        "PUT",
        loopback,
        Body::Json(held),
    )
    .await;
    let bad = json!({"client_id": "not a client id"});
    r.expect(
        400,
        "sign_in_client_set.400",
        admin,
        "PUT",
        loopback,
        Body::Json(bad),
    )
    .await;
    let named = json!({"client_id": WIZARD_LOOPBACK_CLIENT_ID});
    r.setup(202, admin, "PUT", loopback, Body::Json(named))
        .await;
    r.expect(
        200,
        "sign_in_flows.200",
        admin,
        "GET",
        "/v1/tenant/sign-in",
        Body::None,
    )
    .await;
    r.expect(
        200,
        "login_config_flows.200",
        None,
        "GET",
        &format!("/v1/auth/login-config?tenant={tenant}"),
        Body::None,
    )
    .await;
    r.expect(
        204,
        "sign_in_client_clear.204",
        admin,
        "DELETE",
        loopback,
        Body::None,
    )
    .await;
}

/// `POST /admin/v1/tenants` as the hosted wizard sends it: the organization's public id as the
/// name, the proof of the pair, and no limits.
fn tenant_body(name: &str, issuer: &str, client_id: &str, id_token: &str) -> Body {
    Body::Json(json!({
        "name": name,
        "admin": {"issuer": issuer, "client_id": client_id, "id_token": id_token},
    }))
}

fn sign_in_body(issuer: &str, client_id: &str, id_token: &str) -> Body {
    Body::Json(json!({"issuer": issuer, "client_id": client_id, "id_token": id_token}))
}

/// Ids spell their 16 bytes as one big-endian number in lowercase Crockford base32.
fn id_bytes(id: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"0123456789abcdefghjkmnpqrstvwxyz";
    let body = id.split_once('_').expect("an id").1;
    let bits: Vec<u8> = body
        .bytes()
        .flat_map(|c| {
            let value = ALPHABET.iter().position(|a| *a == c).expect("base32");
            (0..5).rev().map(move |shift| ((value >> shift) & 1) as u8)
        })
        .collect();
    bits[bits.len() % 8..]
        .chunks(8)
        .map(|byte| byte.iter().fold(0u8, |acc, bit| (acc << 1) | bit))
        .collect()
}

fn join_nonce(cache: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"oxabl-cache v1 join");
    hasher.update(&id_bytes(cache));
    hasher.update(DESCRIPTOR.as_bytes());
    hasher.finalize().to_hex().to_string()
}

/// The first `OXRS` roster of `cache`, with the owner as its one member, signed by the owner.
fn first_roster(cache: &str, owner: &SigningKey) -> Vec<u8> {
    let key = owner.public_bytes();
    let mut bytes = b"OXRS".to_vec();
    bytes.extend([1, 0]);
    bytes.extend(id_bytes(cache));
    bytes.extend(1u64.to_be_bytes());
    bytes.extend(1u32.to_be_bytes());
    bytes.extend(1u16.to_be_bytes());
    bytes.extend(5u16.to_be_bytes());
    bytes.extend(b"owner");
    bytes.extend([0, 1]);
    bytes.extend(&key);
    bytes.push(0);
    let keyring = b"opaque age file";
    bytes.extend((keyring.len() as u32).to_be_bytes());
    bytes.extend(keyring);
    let mut message = b"oxabl-cache v1 roster".to_vec();
    message.extend(&bytes);
    bytes.push(1);
    bytes.extend(&key);
    bytes.extend(owner.sign(&message));
    bytes
}

/// `YYYY-MM` of a Unix time in UTC, the month the server's usage route takes.
fn month_of(unix_seconds: u64) -> String {
    // Days to a civil date, after Howard Hinnant's `civil_from_days`.
    let days = (unix_seconds / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The world: a fake DNS, the identity provider, a server with a tenant and the app's operator
/// tokens. With `sink`, the server's `[notify]` section names an HTTPS receiver on [`APP_HOOK`],
/// which stands at the app's address and keeps each request as the server sent it.
async fn start(
    output: PathBuf,
    ca_dir: &Path,
    sink: bool,
) -> (Recorder, FakeDns, Idp, Option<Receiver>) {
    let ca = TestCa::new();
    let ca_file = ca_dir.join("ca.pem");
    std::fs::write(&ca_file, ca.pem()).expect("ca file");
    let dns = FakeDns::start("127.0.0.1:0".parse().expect("addr")).await;
    dns.set("idp.test", PUBLIC);
    let idp = Idp::start(
        format!("{PUBLIC}:443").parse().expect("addr"),
        &ca,
        &["idp.test"],
    )
    .await;
    let receiver = sink.then(|| {
        Receiver::start(
            format!("{APP_HOOK}:443").parse().expect("addr"),
            &ca,
            &[APP_HOOK],
        )
    });
    let notify = if sink {
        let secret_file = ca_dir.join("notify.secret");
        std::fs::write(&secret_file, format!("{NOTIFY_SECRET}\n")).expect("secret file");
        format!(
            "\n[notify]\nurl = \"https://{APP_HOOK}/hooks/cache\"\nsecret_file = \"{}\"\n\
             allowed_private_ranges = [\"{APP_HOOK}/32\"]\nextra_ca_file = \"{}\"\n",
            secret_file.display(),
            ca_file.display()
        )
    } else {
        String::new()
    };
    // The second issuer is shared, so tenant creation on it needs a required claim. The hosted
    // app calls the operator API on the public listener, as it does in production.
    let server = CacheServer::start_with(
        Metadata::Sqlite,
        &format!(
            "allowed_private_ranges = [\"{PUBLIC}/32\"]\ndns_servers = [\"{}\"]\nextra_ca_file = \"{}\"\n\
             shared_issuers = [\"{STAFF_ISSUER}\"]\n{notify}",
            dns.addr,
            ca_file.display()
        ),
        &[(
            "OXABL_CACHED_SERVER_ADMIN_ON_PUBLIC".to_owned(),
            "true".to_owned(),
        )],
    )
    .await;
    let tenant = server.tenant("acme").await;
    let made = server
        .operator(
            "POST",
            "/admin/v1/operator-tokens",
            Some(&json!({"name": "app", "scopes": APP_OPERATOR_SCOPES})),
        )
        .await;
    assert_eq!(made.status, 201, "the app's operator token: {}", made.body);
    let app_operator = made.json()["token"].as_str().expect("token").to_owned();
    let made = server
        .operator(
            "POST",
            "/admin/v1/operator-tokens",
            Some(&json!({"name": "app-without-read", "scopes": ["tenants:write"]})),
        )
        .await;
    assert_eq!(
        made.status, 201,
        "the write-only operator token: {}",
        made.body
    );
    let unread_operator = made.json()["token"].as_str().expect("token").to_owned();
    let http = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("client");
    (
        Recorder {
            server,
            tenant,
            app_operator,
            unread_operator,
            http,
            output,
        },
        dns,
        idp,
        receiver,
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn record_the_answers_the_app_client_is_tested_with() {
    let Some(output) = std::env::var_os(OUTPUT).map(PathBuf::from) else {
        return;
    };
    if !netns::enter(&[PUBLIC]) {
        return;
    }
    std::fs::create_dir_all(&output).expect("output directory");
    // Every time the server writes into an answer is at or after this second. The app's tests move
    // those times by the age of the recording, so a replay gives the same result on any day.
    let recorded_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a clock after 1970")
        .as_secs();
    let ca_dir = TestDir::new("ca").expect("ca dir");
    let (r, _dns, idp, _) = start(output, ca_dir.path(), false).await;
    let tenant = r.tenant.id.clone();
    let cache = r.tenant.cache.clone();
    let signing = Arc::new(SigningKey::generate(Alg::Es256, "people-1"));
    idp.publish("/people", vec![signing.clone()]);
    // A code grant puts a token endpoint in the discovery document, so login-config names its origin.
    idp.code(
        "/people",
        CodeLogin {
            client_id: CLIENT_ID.into(),
            key: signing.clone(),
            subject: "alice".into(),
            claims: json!({}),
            nonce_override: None,
        },
    );
    let owner = SigningKey::generate(Alg::EdDsa, "owner");

    let login_config = format!("/v1/auth/login-config?tenant={tenant}");
    r.expect(
        404,
        "login_config.404",
        None,
        "GET",
        &login_config,
        Body::None,
    )
    .await;
    let issuer = json!({"issuer": ISSUER, "shape": "custom", "id_claims": ["sub"]});
    r.setup(
        201,
        r.admin(),
        "POST",
        "/v1/tenant/oidc/issuers",
        Body::Json(issuer),
    )
    .await;
    // A second issuer with an organization restriction and no code grant, so the issuers list
    // holds a required claim and a null token endpoint origin next to the sign-in issuer's.
    idp.publish(
        "/staff",
        vec![Arc::new(SigningKey::generate(Alg::Es256, "staff-1"))],
    );
    let restricted = json!({
        "issuer": STAFF_ISSUER, "shape": "custom", "id_claims": ["sub"],
        "required_claim": {"claim": "hd", "value": "example.org"},
    });
    r.setup(
        201,
        r.admin(),
        "POST",
        "/v1/tenant/oidc/issuers",
        Body::Json(restricted),
    )
    .await;
    let readers = json!({
        "name": "readers", "issuer": ISSUER, "claim": "groups", "value": "/oxabl-readers",
        "grants": [{"cache": cache, "scopes": ["read"]}],
    });
    let policies = "/v1/tenant/access-policies";
    r.expect(
        201,
        "access_policy_create.201",
        r.admin(),
        "POST",
        policies,
        Body::Json(readers.clone()),
    )
    .await;
    r.expect(
        200,
        "access_policy_create.200",
        r.admin(),
        "POST",
        policies,
        Body::Json(readers.clone()),
    )
    .await;
    let mut other = readers.clone();
    other["value"] = json!("/someone-else");
    r.expect(
        409,
        "access_policy_create.409",
        r.admin(),
        "POST",
        policies,
        Body::Json(other),
    )
    .await;
    r.expect(
        200,
        "access_policies.200",
        r.admin(),
        "GET",
        policies,
        Body::None,
    )
    .await;
    let workload = json!({
        "name": "ci", "issuer": ISSUER, "claims": {"sub": "ci-runner"},
        "grants": [{"cache": cache, "scopes": ["read", "write:trusted"]}],
    });
    r.setup(
        201,
        r.admin(),
        "POST",
        "/v1/tenant/oidc/policies",
        Body::Json(workload),
    )
    .await;

    let owner_scopes =
        json!({"name": "owner", "scopes": ["read", "cache:admin"], "caches": [cache]});
    let owner_token = r
        .setup(
            201,
            r.admin(),
            "POST",
            "/v1/tenant/tokens",
            Body::Json(owner_scopes),
        )
        .await;
    let owner_token = owner_token.json()["token"]
        .as_str()
        .expect("token")
        .to_owned();
    let cache_admin = Some(owner_token.as_str());
    let sign_in = "/v1/tenant/sign-in";
    r.expect(404, "sign_in.404", r.admin(), "GET", sign_in, Body::None)
        .await;
    r.expect(
        204,
        "sign_in_set.204",
        r.admin(),
        "PUT",
        sign_in,
        sign_in_body(ISSUER, CLIENT_ID, &proof(&signing, CLIENT_ID)),
    )
    .await;
    let unregistered = "https://idp.test/unregistered";
    r.expect(
        400,
        "sign_in_set.400",
        r.admin(),
        "PUT",
        sign_in,
        sign_in_body(unregistered, CLIENT_ID, &proof(&signing, CLIENT_ID)),
    )
    .await;
    let stranger = SigningKey::generate(Alg::Es256, "people-1");
    r.expect(
        403,
        "sign_in_set.403",
        r.admin(),
        "PUT",
        sign_in,
        sign_in_body(ISSUER, CLIENT_ID, &proof(&stranger, CLIENT_ID)),
    )
    .await;
    let other = r.server.tenant("globex").await;
    let issuer = json!({"issuer": ISSUER, "shape": "custom", "id_claims": ["sub"]});
    r.setup(
        201,
        Some(&other.admin),
        "POST",
        "/v1/tenant/oidc/issuers",
        Body::Json(issuer),
    )
    .await;
    r.setup(
        204,
        Some(&other.admin),
        "PUT",
        sign_in,
        sign_in_body(ISSUER, HELD_CLIENT_ID, &proof(&signing, HELD_CLIENT_ID)),
    )
    .await;
    r.expect(
        409,
        "sign_in_set.409",
        r.admin(),
        "PUT",
        sign_in,
        sign_in_body(ISSUER, HELD_CLIENT_ID, &proof(&signing, HELD_CLIENT_ID)),
    )
    .await;
    r.expect(200, "sign_in.200", r.admin(), "GET", sign_in, Body::None)
        .await;

    // The hosted wizard's tenant creation, with the app's scoped operator token.
    let tenants = "/admin/v1/tenants";
    let wizard_proof = proof(&signing, WIZARD_CLIENT_ID);
    let created = tenant_body(ORGANIZATION, ISSUER, WIZARD_CLIENT_ID, &wizard_proof);
    let created = r
        .expect(
            201,
            "tenant_create.201",
            r.app_operator(),
            "POST",
            tenants,
            created,
        )
        .await;
    let created_tenant = created.json()["id"].as_str().expect("an id").to_owned();
    let again = tenant_body(ORGANIZATION, ISSUER, WIZARD_CLIENT_ID, &wizard_proof);
    r.expect(
        200,
        "tenant_create.200",
        r.app_operator(),
        "POST",
        tenants,
        again,
    )
    .await;
    let reused = tenant_body(OTHER_ORGANIZATION, ISSUER, WIZARD_CLIENT_ID, &wizard_proof);
    r.expect(
        403,
        "tenant_create.403",
        r.app_operator(),
        "POST",
        tenants,
        reused,
    )
    .await;
    let taken = tenant_body(
        ORGANIZATION,
        ISSUER,
        WIZARD_CLIENT_ID,
        &proof(&signing, WIZARD_CLIENT_ID),
    );
    r.expect(
        409,
        "tenant_create_exists.409",
        r.app_operator(),
        "POST",
        tenants,
        taken,
    )
    .await;
    record_flow_clients(&r, &signing, &created_tenant).await;
    // Reading the tenants, to find the one an earlier request made.
    let listed = r
        .expect(
            200,
            "tenants_list.200",
            r.app_operator(),
            "GET",
            tenants,
            Body::None,
        )
        .await;
    let wizard_tenant = listed.json()["tenants"]
        .as_array()
        .and_then(|all| all.iter().find(|tenant| tenant["name"] == ORGANIZATION))
        .map(|tenant| tenant["id"].as_str().expect("an id").to_owned())
        .expect("the wizard's tenant is listed");
    r.expect(
        403,
        "tenants_list.403",
        r.unread_operator(),
        "GET",
        tenants,
        Body::None,
    )
    .await;
    // Deleting an organization suspends its tenant; the scoped token's delete waits 30 days.
    let status = format!("{tenants}/{wizard_tenant}");
    r.expect(
        200,
        "tenant_suspend.200",
        r.app_operator(),
        "PATCH",
        &status,
        Body::Json(json!({"status": "suspended"})),
    )
    .await;
    r.expect(
        200,
        "tenants_list_suspended.200",
        r.app_operator(),
        "GET",
        tenants,
        Body::None,
    )
    .await;
    r.expect(
        200,
        "tenant_suspended.200",
        r.app_operator(),
        "GET",
        &status,
        Body::None,
    )
    .await;
    r.expect(
        409,
        "tenant_delete_hold.409",
        r.app_operator(),
        "DELETE",
        &status,
        Body::None,
    )
    .await;
    // Billing resumes a tenant it suspended, and sets the limits of the organization's plan (after
    // the read of the active tenant, whose recording has no limits).
    r.expect(
        200,
        "tenant_resume.200",
        r.app_operator(),
        "PATCH",
        &status,
        Body::Json(json!({"status": "active"})),
    )
    .await;
    r.expect(
        200,
        "tenant_active.200",
        r.app_operator(),
        "GET",
        &status,
        Body::None,
    )
    .await;
    r.expect(
        200,
        "tenant_quota.200",
        r.app_operator(),
        "PUT",
        &format!("{status}/quota"),
        Body::Json(json!({
            "hard_bytes": 53_687_091_200_u64,
            "egress_bytes": 536_870_912_000_u64,
            "rate": 50,
            "burst": 100,
        })),
    )
    .await;
    // A tenant past the hold is deleted (202), and is gone afterwards (404).
    let doomed = r
        .server
        .operator("POST", tenants, Some(&json!({"name": "doomed"})))
        .await;
    assert_eq!(doomed.status, 201, "the doomed tenant: {}", doomed.body);
    let doomed = format!("{tenants}/{}", doomed.json()["id"].as_str().expect("an id"));
    r.expect_unscoped(202, "tenant_delete.202", "DELETE", &doomed)
        .await;
    r.expect(
        404,
        "tenant_delete.404",
        r.app_operator(),
        "DELETE",
        &doomed,
        Body::None,
    )
    .await;
    r.expect(
        404,
        "tenant.404",
        r.app_operator(),
        "GET",
        &doomed,
        Body::None,
    )
    .await;
    let held = tenant_body(
        OTHER_ORGANIZATION,
        ISSUER,
        HELD_CLIENT_ID,
        &proof(&signing, HELD_CLIENT_ID),
    );
    r.expect(
        409,
        "tenant_create.409",
        r.app_operator(),
        "POST",
        tenants,
        held,
    )
    .await;
    let shared = tenant_body(
        OTHER_ORGANIZATION,
        STAFF_ISSUER,
        WIZARD_CLIENT_ID,
        &proof(&signing, WIZARD_CLIENT_ID),
    );
    r.expect(
        400,
        "tenant_create.400",
        r.app_operator(),
        "POST",
        tenants,
        shared,
    )
    .await;
    r.expect(
        200,
        "login_config.200",
        None,
        "GET",
        &login_config,
        Body::None,
    )
    .await;

    let exchange = |subject: &str| json!({"tenant": tenant, "id_token": id_token(&signing, &r.tenant, subject, None)});
    let alice = r
        .expect(
            200,
            "exchange.200",
            None,
            "POST",
            "/v1/auth/oidc",
            Body::Json(exchange("alice")),
        )
        .await;
    let alice = alice.json()["token"].as_str().expect("session").to_owned();
    let forged =
        json!({"tenant": tenant, "id_token": id_token(&stranger, &r.tenant, "mallory", None)});
    r.expect(
        401,
        "exchange.401",
        None,
        "POST",
        "/v1/auth/oidc",
        Body::Json(forged),
    )
    .await;

    let me = r
        .expect(200, "me.200", Some(&alice), "GET", "/v1/me", Body::None)
        .await;
    let principal = me.json()["principal"]
        .as_str()
        .expect("principal")
        .to_owned();
    let grant =
        json!({"principal": principal, "cache": cache, "scopes": ["read", "write:personal"]});
    r.setup(
        204,
        r.admin(),
        "PUT",
        "/v1/tenant/grants",
        Body::Json(grant),
    )
    .await;
    r.expect(
        403,
        "tenant_caches.403",
        Some(&alice),
        "GET",
        "/v1/tenant/caches",
        Body::None,
    )
    .await;
    r.expect(
        200,
        "tenant_caches.200",
        r.admin(),
        "GET",
        "/v1/tenant/caches",
        Body::None,
    )
    .await;
    r.expect(
        200,
        "cache.200",
        cache_admin,
        "GET",
        &format!("/v1/caches/{cache}"),
        Body::None,
    )
    .await;
    let unknown = "c_00000000000000000000000000";
    r.expect(
        404,
        "cache.404",
        cache_admin,
        "GET",
        &format!("/v1/caches/{unknown}"),
        Body::None,
    )
    .await;
    let owner_keys = format!("/v1/tenant/caches/{cache}/owner-keys");
    let keys = json!({"owner_keys": [hex(&owner.public_bytes()), "07".repeat(32)]});
    r.setup(204, r.admin(), "PUT", &owner_keys, Body::Json(keys))
        .await;
    r.expect(
        200,
        "owner_keys.200",
        r.admin(),
        "GET",
        &owner_keys,
        Body::None,
    )
    .await;
    for list in ["tokens", "users", "grants", "oidc/issuers", "oidc/policies"] {
        let name = format!("tenant_{}.200", list.replace("oidc/", "oidc_"));
        r.expect(
            200,
            &name,
            r.admin(),
            "GET",
            &format!("/v1/tenant/{list}"),
            Body::None,
        )
        .await;
    }

    let vault = format!("/v1/caches/{cache}/vault");
    let sealed = STANDARD.encode(b"age-encryption.org/v1\n-> scrypt recorded placeholder\n");
    r.expect(404, "vault.404", cache_admin, "GET", &vault, Body::None)
        .await;
    let first = json!({"version": 1, "vault": sealed});
    r.expect(
        200,
        "vault_put.200",
        cache_admin,
        "PUT",
        &vault,
        Body::Json(first.clone()),
    )
    .await;
    r.expect(
        409,
        "vault_put.409",
        cache_admin,
        "PUT",
        &vault,
        Body::Json(first),
    )
    .await;
    r.expect(200, "vault.200", cache_admin, "GET", &vault, Body::None)
        .await;

    let bob = r
        .setup(
            200,
            None,
            "POST",
            "/v1/auth/oidc",
            Body::Json(exchange("bob")),
        )
        .await;
    let bob = bob.json()["token"].as_str().expect("session").to_owned();
    let joins = format!("/v1/caches/{cache}/join-requests");
    let filed = json!({"descriptor": DESCRIPTOR, "id_token": join_token(&signing, "bob", &join_nonce(&cache))});
    let filed = r
        .setup(201, Some(&bob), "POST", &joins, Body::Json(filed))
        .await;
    let id = filed.json()["id"]
        .as_str()
        .expect("join request id")
        .to_owned();
    r.expect(
        403,
        "join_requests.403",
        Some(&bob),
        "GET",
        &joins,
        Body::None,
    )
    .await;
    r.expect(
        200,
        "join_requests.200",
        cache_admin,
        "GET",
        &joins,
        Body::None,
    )
    .await;
    let state = format!("{joins}/{id}/state");
    let approve = json!({"state": "approved"});
    r.expect(
        204,
        "join_decide.204",
        cache_admin,
        "POST",
        &state,
        Body::Json(approve.clone()),
    )
    .await;
    r.expect(
        409,
        "join_decide.409",
        cache_admin,
        "POST",
        &state,
        Body::Json(approve),
    )
    .await;

    let roster = format!("/v1/caches/{cache}/roster");
    let bytes = first_roster(&cache, &owner);
    r.expect(404, "roster.404", cache_admin, "GET", &roster, Body::None)
        .await;
    r.expect(
        204,
        "roster_put.204",
        cache_admin,
        "PUT",
        &roster,
        Body::Binary(bytes.clone(), "\"v0\"".into()),
    )
    .await;
    r.expect(
        412,
        "roster_put.412",
        cache_admin,
        "PUT",
        &roster,
        Body::Binary(bytes, "\"v0\"".into()),
    )
    .await;
    let unsigned = b"OXRS".to_vec();
    r.expect(
        400,
        "roster_put.400",
        cache_admin,
        "PUT",
        &roster,
        Body::Binary(unsigned, "\"v1\"".into()),
    )
    .await;
    r.expect(200, "roster.200", cache_admin, "GET", &roster, Body::None)
        .await;

    r.expect(
        204,
        "access_policy_delete.204",
        r.admin(),
        "DELETE",
        policies,
        Body::Json(json!({"name": "readers"})),
    )
    .await;
    r.expect(
        204,
        "sign_in_clear.204",
        r.admin(),
        "DELETE",
        sign_in,
        Body::None,
    )
    .await;
    r.expect(
        204,
        "sign_out.204",
        Some(&alice),
        "DELETE",
        "/v1/auth/session",
        Body::None,
    )
    .await;
    r.expect(401, "me.401", Some(&alice), "GET", "/v1/me", Body::None)
        .await;

    // The hosted service's daily usage read, after a call the server counts as a request.
    let sample = format!("/v1/caches/{cache}/sample?namespace=trusted&n=1");
    r.setup(200, cache_admin, "GET", &sample, Body::None).await;
    let usage = format!("/admin/v1/usage?month={}", month_of(recorded_at));
    let read = r
        .expect(
            200,
            "usage.200",
            r.app_operator(),
            "GET",
            &usage,
            Body::None,
        )
        .await;
    assert!(
        read.json()["usage"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["tenant"] == tenant.as_str())),
        "the usage names the tenant: {}",
        String::from_utf8_lossy(&read.body)
    );
    r.expect(
        403,
        "usage.403",
        r.unread_operator(),
        "GET",
        &usage,
        Body::None,
    )
    .await;

    // The operator console's health page: the server reports its stores once it has started.
    let health = "/admin/v1/health";
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while r
        .send(r.app_operator(), "GET", health, Body::None)
        .await
        .0
        .status
        != 200
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the health report answers 200 once the server has started"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    r.expect(
        200,
        "health.200",
        r.app_operator(),
        "GET",
        health,
        Body::None,
    )
    .await;
    r.expect(
        403,
        "health.403",
        r.unread_operator(),
        "GET",
        health,
        Body::None,
    )
    .await;

    // A tenant admin creates a second cache and grants a person the owner's scopes on it, as the
    // caches page does. Last, so that no list recorded above holds the second cache.
    let new_cache = "/v1/tenant/caches";
    let second = json!({"display_name": "second", "owner_keys": ["07".repeat(32)]});
    r.expect(
        403,
        "cache_create.403",
        cache_admin,
        "POST",
        new_cache,
        Body::Json(second.clone()),
    )
    .await;
    let created = r
        .expect(
            201,
            "cache_create.201",
            r.admin(),
            "POST",
            new_cache,
            Body::Json(second),
        )
        .await;
    let second_id = created.json()["id"]
        .as_str()
        .expect("the new cache's id")
        .to_owned();
    let same_name = json!({"display_name": "second", "owner_keys": ["08".repeat(32)]});
    r.expect(
        409,
        "cache_create.409",
        r.admin(),
        "POST",
        new_cache,
        Body::Json(same_name),
    )
    .await;
    let owner_grant = json!({
        "principal": principal, "cache": second_id,
        "scopes": ["read", "write:personal", "cache:admin"],
    });
    r.expect(
        204,
        "grant_put.204",
        r.admin(),
        "PUT",
        "/v1/tenant/grants",
        Body::Json(owner_grant),
    )
    .await;

    // The tenant gets a hard quota, and its admin, who holds no grant on the cache, reads the
    // cache and sets and clears its own limit, as the cache page does. Last, so that every cache
    // recorded above has the quota it was created with.
    r.setup(
        200,
        r.app_operator(),
        "PUT",
        &format!("/admin/v1/tenants/{tenant}/quota"),
        Body::Json(json!({"hard_bytes": 53_687_091_200_u64, "rate": 50, "burst": 200})),
    )
    .await;
    r.expect(
        200,
        "cache_tenant_admin.200",
        r.admin(),
        "GET",
        &format!("/v1/caches/{cache}"),
        Body::None,
    )
    .await;
    let quota = format!("/v1/tenant/caches/{cache}/quota");
    r.expect(
        200,
        "cache_quota.200",
        r.admin(),
        "PUT",
        &quota,
        Body::Json(json!({"hard_bytes": 10_737_418_240_u64})),
    )
    .await;
    r.expect(
        400,
        "cache_quota.400",
        r.admin(),
        "PUT",
        &quota,
        Body::Json(json!({"hard_bytes": 107_374_182_400_u64})),
    )
    .await;
    r.expect(
        403,
        "cache_quota.403",
        cache_admin,
        "PUT",
        &quota,
        Body::Json(json!({"hard_bytes": 10_737_418_240_u64})),
    )
    .await;
    r.expect(
        200,
        "cache_quota_clear.200",
        r.admin(),
        "PUT",
        &quota,
        Body::Json(json!({"hard_bytes": null})),
    )
    .await;

    let context = json!({
        "tenant": tenant, "cache": cache, "issuer": ISSUER, "client_id": CLIENT_ID, "join_request": id,
        "organization": ORGANIZATION, "wizard_client_id": WIZARD_CLIENT_ID,
        "recorded_at": recorded_at,
    });
    let text = serde_json::to_string_pretty(&context).expect("context") + "\n";
    std::fs::write(r.output.join("context.json"), text).expect("write context");
}

const FULL_STACK_BIN: &str = "OXABL_APP_FULL_STACK_BIN";
const FULL_STACK_REPORT: &str = "OXABL_APP_FULL_STACK_REPORT";

/// Starts the world, prepares a tenant the way the app's sign-in needs it, and runs the app's
/// `full_stack` test binary against it. It writes the binary's output to
/// `OXABL_APP_FULL_STACK_REPORT`, so the caller can tell that the test ran and not only that this
/// one returned.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_the_apps_client_against_a_real_server() {
    let Some(binary) = std::env::var_os(FULL_STACK_BIN).map(PathBuf::from) else {
        return;
    };
    let report = std::env::var_os(FULL_STACK_REPORT)
        .map(PathBuf::from)
        .expect("OXABL_APP_FULL_STACK_REPORT names the file for the app test's output");
    if !netns::enter(&[PUBLIC, APP_HOOK]) {
        return;
    }
    let work = TestDir::new("full-stack").expect("work dir");
    let (r, _dns, idp, receiver) = start(work.path().to_path_buf(), work.path(), true).await;
    let receiver = receiver.expect("the app's hook");
    let tenant = r.tenant.id.clone();
    let cache = r.tenant.cache.clone();
    let signing = Arc::new(SigningKey::generate(Alg::Es256, "people-1"));
    idp.publish("/people", vec![signing.clone()]);
    idp.code(
        "/people",
        CodeLogin {
            client_id: CLIENT_ID.into(),
            key: signing.clone(),
            subject: "alice".into(),
            claims: json!({}),
            nonce_override: None,
        },
    );
    let owner = SigningKey::generate(Alg::EdDsa, "owner");

    let issuer = json!({"issuer": ISSUER, "shape": "custom", "id_claims": ["sub"]});
    r.setup(
        201,
        r.admin(),
        "POST",
        "/v1/tenant/oidc/issuers",
        Body::Json(issuer),
    )
    .await;
    let readers = json!({
        "name": "readers", "issuer": ISSUER, "claim": "groups", "value": "/oxabl-readers",
        "grants": [{"cache": cache, "scopes": ["read"]}],
    });
    r.setup(
        201,
        r.admin(),
        "POST",
        "/v1/tenant/access-policies",
        Body::Json(readers),
    )
    .await;
    let workload = json!({
        "name": "ci", "issuer": ISSUER, "claims": {"sub": "ci-runner"},
        "grants": [{"cache": cache, "scopes": ["read", "write:trusted"]}],
    });
    r.setup(
        201,
        r.admin(),
        "POST",
        "/v1/tenant/oidc/policies",
        Body::Json(workload),
    )
    .await;
    let owner_scopes =
        json!({"name": "owner", "scopes": ["read", "cache:admin"], "caches": [cache]});
    let owner_token = r
        .setup(
            201,
            r.admin(),
            "POST",
            "/v1/tenant/tokens",
            Body::Json(owner_scopes),
        )
        .await;
    let owner_token = owner_token.json()["token"]
        .as_str()
        .expect("token")
        .to_owned();
    r.setup(
        204,
        r.admin(),
        "PUT",
        "/v1/tenant/sign-in",
        sign_in_body(ISSUER, CLIENT_ID, &proof(&signing, CLIENT_ID)),
    )
    .await;

    // Bob files a join request, as `oxabl-cache join` does; the app's test decides it.
    let exchange = |subject: &str| json!({"tenant": tenant, "id_token": id_token(&signing, &r.tenant, subject, None)});
    let bob = r
        .setup(
            200,
            None,
            "POST",
            "/v1/auth/oidc",
            Body::Json(exchange("bob")),
        )
        .await;
    let bob = bob.json()["token"].as_str().expect("session").to_owned();
    // A grant made directly, so the tenant's grant list has an entry to read.
    let me = r.setup(200, Some(&bob), "GET", "/v1/me", Body::None).await;
    let grant = json!({
        "principal": me.json()["principal"], "cache": cache, "scopes": ["read", "write:personal"],
    });
    r.setup(
        204,
        r.admin(),
        "PUT",
        "/v1/tenant/grants",
        Body::Json(grant),
    )
    .await;
    let join_id_token = join_token(&signing, "bob", &join_nonce(&cache));
    let filed = json!({"descriptor": DESCRIPTOR, "id_token": join_id_token});
    let joins = format!("/v1/caches/{cache}/join-requests");
    let filed = r
        .setup(201, Some(&bob), "POST", &joins, Body::Json(filed))
        .await;
    let request = filed.json()["id"].clone();
    // The event sink posts the join request to the app's address; the app's test gets that
    // request whole, and checks the signature with the secret.
    let carries_the_request = |receiver: &Receiver| {
        receiver.deliveries().into_iter().find(|delivery| {
            delivery.events().iter().any(|event| {
                event["kind"] == "join_request.created" && event["data"]["request"] == request
            })
        })
    };
    assert!(
        receiver
            .settle(DELIVERY, |receiver| carries_the_request(receiver).is_some())
            .await,
        "the server posts the join request to the app's hook"
    );
    let delivery = carries_the_request(&receiver).expect("the delivery");
    assert!(
        delivery.signed_by(NOTIFY_SECRET),
        "the server signs the batch"
    );
    let event_delivery = json!({
        "timestamp": delivery.header("oxabl-cache-timestamp").expect("a timestamp"),
        "signature": delivery.header("oxabl-cache-signature").expect("a signature"),
        "body": String::from_utf8(delivery.body.clone()).expect("a UTF-8 body"),
    });
    // A call the server counts as a request, so the tenant has usage to read.
    let sample = format!("/v1/caches/{cache}/sample?namespace=trusted&n=1");
    r.setup(200, Some(&owner_token), "GET", &sample, Body::None)
        .await;

    let context = json!({
        "server": format!("http://{}", r.server.public),
        "tenant": tenant,
        "cache": cache,
        "issuer": ISSUER,
        "client_id": CLIENT_ID,
        "alice_id_token": id_token(&signing, &r.tenant, "alice", None),
        "tenant_admin_token": r.tenant.admin,
        "cache_admin_token": owner_token,
        "sign_in_proofs": [proof(&signing, CLIENT_ID), proof(&signing, CLIENT_ID)],
        "owner_key": hex(&owner.public_bytes()),
        "first_roster_base64": STANDARD.encode(first_roster(&cache, &owner)),
        "join_request": filed.json()["id"],
        "join_label": "bob",
        "app_operator_token": r.app_operator,
        "organization": ORGANIZATION,
        "wizard_client_id": WIZARD_CLIENT_ID,
        "wizard_proof": proof(&signing, WIZARD_CLIENT_ID),
        "notify_secret": NOTIFY_SECRET,
        "event_delivery": event_delivery,
        "join_descriptor": DESCRIPTOR,
        "join_id_token": join_id_token,
    });
    let context_file = work.path().join("context.json");
    std::fs::write(&context_file, context.to_string()).expect("write the context");

    let output = Command::new(&binary)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app"))
        .args([
            "--ignored",
            "--exact",
            "the_apps_calls_work_against_a_real_server",
            "the_servers_events_become_notices",
        ])
        // The namespace holds no database server; the app's tests then use SQLite in memory.
        .env_remove("DB_CONNECTION")
        .env_remove("DATABASE_URL")
        .env("OXABL_FULL_STACK_CONTEXT", &context_file)
        .output()
        .expect("run the app's full-stack test");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.status.success(),
        "the app's full-stack test failed:\n{text}"
    );
    // The log mailer wrote each notice to the app's log; the log names no secret.
    assert!(
        text.contains("Someone asked to join cache"),
        "the notices are in the app's log:\n{text}"
    );
    let id_token_signature = join_id_token.rsplit('.').next().expect("a signature");
    for (what, secret) in [
        ("the notify secret", NOTIFY_SECRET),
        ("the join request's ID token", id_token_signature),
        ("the descriptor", DESCRIPTOR),
    ] {
        assert!(secret.len() >= 20, "{what} is long enough to mean a leak");
        assert!(
            !text.contains(secret),
            "{what} is in the app's log:\n{text}"
        );
    }
    std::fs::write(report, text).expect("write the report");
}
