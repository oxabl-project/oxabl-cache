//! The event sink hears of every new tenant administrator, by each route that binds one, and of
//! every join request, once each, signed, and never with a token, an ID token or an invitation.

use crate::join::{DEVICE, Joining, nonce};
use crate::support::{ADDRESSES, Env, key, proof};
use oxabl_cache_e2e::idp::ca::TestCa;
use oxabl_cache_e2e::idp::keys::Alg;
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::netns;
use oxabl_cache_e2e::receiver::Receiver;
use oxabl_cache_e2e::workdir::TestDir;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

const RECEIVER: &str = "10.99.0.20";
const SECRET: &str = "e2e-sink-secret-5d1c7e9a3b0f2468ace13579bdf02468";
const PEOPLE: &str = "https://idp.test/people";
const DELIVERY: Duration = Duration::from_secs(45);
const QUIET: Duration = Duration::from_secs(7);

/// The test's addresses: the provider's, the decoys' and the receiver's.
fn addresses() -> Vec<&'static str> {
    ADDRESSES.iter().copied().chain([RECEIVER]).collect()
}

/// A receiver and the `[notify]` section that points the server at it, the secret in a file.
struct Sink {
    receiver: Receiver,
    section: String,
    _dir: TestDir,
}

impl Sink {
    fn start() -> Self {
        let ca = TestCa::new();
        let dir = TestDir::new("sink").expect("sink dir");
        let ca_file = dir.path().join("ca.pem");
        std::fs::write(&ca_file, ca.pem()).expect("CA file");
        let secret_file = dir.path().join("notify.secret");
        std::fs::write(&secret_file, format!("{SECRET}\n")).expect("secret file");
        std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(0o600))
            .expect("mode");
        let receiver = Receiver::start(
            format!("{RECEIVER}:443").parse().expect("address"),
            &ca,
            &[RECEIVER],
        );
        let section = format!(
            "\n[notify]\nurl = \"https://{RECEIVER}/hooks/cache\"\nsecret_file = \"{}\"\n\
             allowed_private_ranges = [\"{RECEIVER}/32\"]\nextra_ca_file = \"{}\"\n",
            secret_file.display(),
            ca_file.display()
        );
        Self {
            receiver,
            section,
            _dir: dir,
        }
    }

    /// The accepted events of `kind`, once every delivery so far was checked to be signed.
    fn accepted_of(&self, kind: &str) -> Vec<Value> {
        for delivery in self.receiver.deliveries() {
            assert!(delivery.signed_by(SECRET), "every delivery is signed");
        }
        self.receiver.accepted_of(kind)
    }

    /// Every body the receiver got.
    fn bodies(&self) -> String {
        self.receiver
            .deliveries()
            .iter()
            .map(|delivery| String::from_utf8_lossy(&delivery.body).into_owned())
            .collect()
    }
}

/// The secret part of a credential (`ox?_<id>_<secret>`) or the signature of an ID token.
fn tail(secret: &str) -> &str {
    let separator = if secret.contains('.') { '.' } else { '_' };
    secret.rsplit(separator).next().expect("secret part")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_route_that_binds_an_administrator_raises_one_admin_bound_event() {
    if !netns::enter(&addresses()) {
        return;
    }
    let sink = Sink::start();
    let env = Env::with_environment(
        &sink.section,
        &[(
            "OXABL_CACHED_SERVER_ADMIN_ON_PUBLIC".to_owned(),
            "true".to_owned(),
        )],
    )
    .await;
    let signing = key(Alg::Es256, "people-1");
    env.idp.publish("/people", vec![signing.clone()]);
    let made = env
        .server
        .operator(
            "POST",
            "/admin/v1/operator-tokens",
            Some(&json!({"name": "app", "scopes": ["tenants:read", "tenants:write"]})),
        )
        .await;
    assert_eq!(made.status, 201, "{}", made.body);
    let app = made.json()["token"].as_str().expect("token").to_owned();
    let app_id = made.json()["id"].clone();
    let unscoped_id = env
        .server
        .operator("GET", "/admin/v1/operator-tokens", None)
        .await
        .json()["operator_tokens"]
        .as_array()
        .expect("tokens")
        .iter()
        .find(|token| token["scopes"].is_null())
        .expect("the unscoped token")["id"]
        .clone();

    let good = proof(&signing, PEOPLE, "0oa-globex");
    let creation = json!({
        "name": "globex", "rate": 40, "burst": 80,
        "admin": {"issuer": PEOPLE, "client_id": "0oa-globex", "id_token": good},
    });
    let created = env
        .server
        .api(&app, "POST", "/admin/v1/tenants", Some(&creation))
        .await;
    assert_eq!(created.status, 201, "{}", created.body);
    let globex = created.json()["id"].clone();
    let retried = env
        .server
        .api(&app, "POST", "/admin/v1/tenants", Some(&creation))
        .await;
    assert_eq!(
        retried.status, 200,
        "a retry binds nobody: {}",
        retried.body
    );

    let acme = env.tenant.id.clone();
    let admins = format!("/admin/v1/tenants/{acme}/admins");
    let by_proof = json!({"issuer": PEOPLE, "client_id": "0oa-acme",
                          "id_token": proof(&signing, PEOPLE, "0oa-acme")});
    let bound = env.server.operator("POST", &admins, Some(&by_proof)).await;
    assert_eq!(bound.status, 201, "{}", bound.body);
    let again = json!({"issuer": PEOPLE, "client_id": "0oa-acme",
                       "id_token": proof(&signing, PEOPLE, "0oa-acme")});
    let again = env.server.operator("POST", &admins, Some(&again)).await;
    assert_eq!(again.status, 200, "the same subject again: {}", again.body);
    let by_subject = env
        .server
        .operator(
            "POST",
            &admins,
            Some(&json!({"issuer": PEOPLE, "subject": "second-person"})),
        )
        .await;
    assert_eq!(by_subject.status, 201, "{}", by_subject.body);

    let invited = env
        .admin("POST", "/v1/tenant/admin-invites", Some(&json!({})))
        .await;
    assert_eq!(invited.status, 201, "{}", invited.body);
    let invite = invited.json()["invite"]
        .as_str()
        .expect("invite")
        .to_owned();
    let mut claims = tokens::generic(PEOPLE, "0oa-acme", "nora");
    claims["jti"] = json!(oxabl_cache_e2e::random::hex(16));
    let nora_token = tokens::sign(&signing, &claims);
    let redeemed = env
        .server
        .api(
            "",
            "POST",
            "/v1/auth/admin-invite",
            Some(&json!({"tenant": acme, "invite": invite, "id_token": nora_token})),
        )
        .await;
    assert_eq!(redeemed.status, 201, "{}", redeemed.body);
    let nora = redeemed.json()["principal"].clone();

    let user = env
        .admin(
            "POST",
            "/v1/tenant/users",
            Some(&json!({"issuer": PEOPLE, "subject": "hank", "label": "hank"})),
        )
        .await;
    assert_eq!(user.status, 201, "{}", user.body);
    let hank = user.json()["id"].clone();
    for _ in 0..2 {
        let promoted = env
            .admin(
                "PUT",
                "/v1/tenant/grants",
                Some(&json!({"principal": hank, "cache": null, "scopes": ["tenant:admin"]})),
            )
            .await;
        assert_eq!(promoted.status, 204, "{}", promoted.body);
    }

    assert!(
        sink.receiver
            .settle(DELIVERY, |r| r.accepted_of("admin.bound").len() >= 5)
            .await,
        "five bindings arrive: {:?}",
        sink.receiver.accepted()
    );
    tokio::time::sleep(QUIET).await;
    let events = sink.accepted_of("admin.bound");
    let data: Vec<Value> = events.iter().map(|event| event["data"].clone()).collect();
    assert_eq!(data.len(), 5, "one event per new administrator: {data:#?}");
    let by = |via: &str| -> Vec<Value> {
        data.iter()
            .filter(|data| data["via"] == via)
            .cloned()
            .collect()
    };
    assert_eq!(
        by("tenant_creation"),
        vec![
            json!({"tenant": globex, "principal": by("tenant_creation")[0]["principal"],
                    "via": "tenant_creation", "operator": app_id})
        ]
    );
    let operator = by("operator");
    for principal in [&bound.json()["id"], &by_subject.json()["id"]] {
        let wanted = json!({"tenant": acme, "principal": principal, "via": "operator",
                            "operator": unscoped_id});
        assert!(operator.contains(&wanted), "{wanted} in {operator:?}");
    }
    assert_eq!(
        operator.len(),
        2,
        "none for the repeated subject: {operator:?}"
    );
    let invite_events = by("invite");
    assert_eq!(invite_events.len(), 1);
    assert_eq!(invite_events[0]["tenant"], acme.as_str());
    assert_eq!(invite_events[0]["principal"], nora);
    assert_eq!(invite_events[0]["invite"], invited.json()["id"]);
    assert!(
        invite_events[0]["invited_by"]
            .as_str()
            .is_some_and(|by| by.starts_with("p_"))
    );
    let promotion = by("promotion");
    assert_eq!(promotion.len(), 1, "a repeated grant is no promotion");
    assert_eq!(promotion[0]["principal"], hank);
    for event in &events {
        assert_eq!(event["tenant"], event["data"]["tenant"]);
    }

    let bodies = sink.bodies();
    for (what, secret) in [
        ("the app's token", app.as_str()),
        ("the operator token", env.server.operator.as_str()),
        ("the tenant admin token", env.tenant.admin.as_str()),
        ("an ID token", good.as_str()),
        ("an ID token", nora_token.as_str()),
        ("the invitation", invite.as_str()),
        ("the signing secret", SECRET),
    ] {
        assert!(!bodies.contains(tail(secret)), "{what} reached a payload");
    }
    assert!(
        !env.server.log().contains(SECRET),
        "the secret reached the log"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_join_request_raises_one_event_and_a_refused_one_none() {
    if !netns::enter(&addresses()) {
        return;
    }
    let sink = Sink::start();
    let world = Joining::on(Env::with(&sink.section).await).await;
    let env = &world.env;
    let cache = env.tenant.cache.clone();
    let session = world.session("alice").await;
    let unbound = world.id_token("alice", Some(&nonce(&cache, "oxabl-cache-member-other")));
    let refused = world.file(&session, DEVICE, &unbound).await;
    assert_eq!(refused.status, 400, "{}", refused.body);
    let bound = world.id_token("alice", Some(&nonce(&cache, DEVICE)));
    let filed = world.file(&session, DEVICE, &bound).await;
    assert_eq!(filed.status, 201, "{}", filed.body);
    let id = filed.json()["id"].clone();

    assert!(
        sink.receiver
            .settle(DELIVERY, |r| !r
                .accepted_of("join_request.created")
                .is_empty())
            .await,
        "the request arrives"
    );
    tokio::time::sleep(QUIET).await;
    let events = sink.accepted_of("join_request.created");
    assert_eq!(
        events.len(),
        1,
        "the refused request raised nothing: {events:?}"
    );
    let principal = events[0]["data"]["principal"].clone();
    assert!(principal.as_str().is_some_and(|p| p.starts_with("p_")));
    assert_eq!(
        events[0]["data"],
        json!({"tenant": env.tenant.id, "cache": cache, "request": id, "principal": principal})
    );
    let bodies = sink.bodies();
    for secret in [&bound, &unbound, &session] {
        assert!(!bodies.contains(tail(secret)), "a token reached a payload");
    }
    assert!(
        !bodies.contains(DEVICE),
        "the descriptor is not a notice's business"
    );
}
