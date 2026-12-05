//! Joining a cache with nothing but the window: paste the invite, approve the sign-in, send the
//! request to an owner.

use std::fs;
use std::sync::Arc;

use oxabl_cache_client::{
    Invite, Role, SecretString, SignInFlow, open_identity_file, stored_passphrase,
};
use oxabl_cache_e2e::idp::ca::TestCa;
use oxabl_cache_e2e::idp::clients::{Client, Person as SignedIn};
use oxabl_cache_e2e::idp::device::Device;
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::idp::server::Idp;
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::netns;
use oxabl_cache_e2e::secret_service::SecretService;
use serde_json::json;

use crate::support::window::Window;
use crate::support::world::{CLIENT_ID, ISSUER_PREFIX, Org, Person};

const ADDRESS: &str = "10.99.0.10";

#[test]
fn a_person_joins_with_an_invite_a_sign_in_and_an_owner_adding_them() {
    let service = (!netns::inside()).then(|| SecretService::start().expect("a secret service"));
    let environment = service
        .as_ref()
        .map(SecretService::environment)
        .unwrap_or_default();
    if !netns::enter_with(&[ADDRESS], &environment) {
        return;
    }
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let ca = TestCa::new();
    let person = Person::new("person");
    let ca_path = person.dir.path().join("ca.pem");
    fs::write(&ca_path, ca.pem()).expect("ca");
    let issuer = format!("https://{ADDRESS}{ISSUER_PREFIX}");
    let (org, _idp) = runtime.block_on(async {
        let idp = Idp::start(
            format!("{ADDRESS}:443").parse().expect("address"),
            &ca,
            &[ADDRESS],
        )
        .await;
        let key = Arc::new(SigningKey::generate(Alg::Es256, "k1"));
        idp.publish(ISSUER_PREFIX, vec![key.clone()]);
        let org = Org::start(
            &format!(
                "allowed_private_ranges = [\"{ADDRESS}/32\"]\nextra_ca_file = \"{}\"\n",
                ca_path.display()
            ),
            &issuer,
        )
        .await;
        // The tenant has no sign-in pair, so its issuer accepts only the tenant's own audience.
        idp.device(
            ISSUER_PREFIX,
            Device {
                client_id: CLIENT_ID.to_owned(),
                key,
                subject: "alice".to_owned(),
                audience: Some(format!("oxabl-cache:{}", org.tenant)),
                pending_polls: 2,
                slow_down: false,
                deny: false,
            },
        );
        (org, idp)
    });
    let cache = runtime.block_on(org.cache("ERP codebase"));
    runtime.block_on(org.person_signs_in_with("alice", &cache.id));
    let mut paths = person.paths.clone();
    paths.ca_file = Some(ca_path);

    let mut window = Window::open(&paths);
    window.wait_for("Your team's build cache");
    window.press("join");
    assert!(window.shows("Join a cache"));

    window
        .clipboard
        .set_text(&format!("  {}\n", cache.invite.to_text()));
    window.press("paste-invite");
    window.wait_until("the invite's preview", |w| {
        w.text_of("invite-name").as_deref() == Some("ERP codebase")
    });
    window.press("continue");

    window.wait_until("a sign-in code", |w| w.has("sign-in-code-text"));
    let code = window.text_of("sign-in-code-text").expect("code");
    window.press("copy-code");
    assert_eq!(window.copied().as_deref(), Some(code.as_str()));

    window.wait_for("Ask to be added");
    window.wait_until("the request to send", |w| w.has("request-text"));
    window.press("copy-request");
    let request = window.copied().expect("the request is on the clipboard");
    assert!(
        request.starts_with("oxabl-cache member add oxabl-cache-member-1"),
        "{request}"
    );
    assert!(request.ends_with("--role developer"), "{request}");

    window.press("copy-passphrase");
    let passphrase = window.copied().expect("the passphrase is on the clipboard");
    assert!(passphrase.len() >= 24, "a long random passphrase");
    assert!(
        open_identity_file(
            &paths.identity_file,
            &SecretString::from(passphrase.clone())
        )
        .is_ok(),
        "the copied passphrase unlocks the identity file"
    );
    assert_eq!(
        stored_passphrase(&paths.identity_file)
            .map(|p| oxabl_cache_client::ExposeSecret::expose_secret(&p).to_owned()),
        Some(passphrase),
        "and it is in the keyring"
    );
    assert!(window.shows("Waiting for an owner"));

    let words: Vec<&str> = request.split_whitespace().collect();
    runtime.block_on(org.add_member(&cache, words[3], words[5], Role::Developer));

    window.wait_for("You're in");
    window.press("done");
    window.wait_until("the joined cache with its numbers", |w| {
        w.shows("ERP codebase") && w.texts().iter().any(|t| t.ends_with(" ms"))
    });
    assert!(window.shows("1 cache"), "{:?}", window.texts());
    let settings = fs::read_to_string(&paths.config_file).expect("settings");
    assert!(
        settings.contains(&cache.invite.to_text()),
        "the join is remembered"
    );
}

#[test]
fn a_damaged_invite_is_refused_with_a_reason_and_nothing_is_remembered() {
    let person = Person::new("person");
    let mut window = Window::open(&person.paths);
    window.wait_for("Your team's build cache");
    window.press("join");
    window.paste_into("invite-field", "oxc-invite:eyJ2IjoxfQ");
    window.press("continue");
    assert!(
        window.shows("isn't a complete invite"),
        "{:?}",
        window.texts()
    );
    window.clipboard.set_text("hello");
    window.press("paste-invite");
    assert!(
        window.shows("doesn't hold an invite"),
        "{:?}",
        window.texts()
    );
    window.key(rune::Key::Escape);
    window.wait_for("Your team's build cache");
    assert!(!person.paths.config_file.exists());
}

const DEVICE_CLIENT: &str = "oxabl-desktop-device";
const LOOPBACK_CLIENT: &str = "oxabl-desktop-loopback";
const DEVICE_SECRET: &str = "fake-device-client-secret-of-the-desktop-tests";

fn client(id: &str, code: bool, device: bool, secret: Option<&str>) -> Client {
    Client {
        id: id.to_owned(),
        code,
        device,
        secret: secret.map(str::to_owned),
        redirects: Vec::new(),
    }
}

#[test]
fn an_invite_with_flow_client_ids_signs_in_with_the_device_client_and_its_secret() {
    let service = (!netns::inside()).then(|| SecretService::start().expect("a secret service"));
    let environment = service
        .as_ref()
        .map(SecretService::environment)
        .unwrap_or_default();
    if !netns::enter_with(&[ADDRESS], &environment) {
        return;
    }
    assert!(DEVICE_SECRET.len() >= 20 && DEVICE_SECRET.contains('-'));
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let ca = TestCa::new();
    let person = Person::new("person");
    let ca_path = person.dir.path().join("ca.pem");
    fs::write(&ca_path, ca.pem()).expect("ca");
    let issuer = format!("https://{ADDRESS}{ISSUER_PREFIX}");
    let (org, idp, cache) = runtime.block_on(async {
        let idp = Idp::start(
            format!("{ADDRESS}:443").parse().expect("address"),
            &ca,
            &[ADDRESS],
        )
        .await;
        let key = Arc::new(SigningKey::generate(Alg::Es256, "k1"));
        idp.publish(ISSUER_PREFIX, vec![key.clone()]);
        let org = Org::start(
            &format!(
                "allowed_private_ranges = [\"{ADDRESS}/32\"]\nextra_ca_file = \"{}\"\n",
                ca_path.display()
            ),
            &issuer,
        )
        .await;
        let cache = org.cache("ERP codebase").await;
        org.person_signs_in_with("alice", &cache.id).await;
        let proof = |audience: &str| {
            let mut claims = tokens::generic(&issuer, audience, "alice");
            claims["jti"] = json!(oxabl_cache_e2e::random::hex(16));
            tokens::sign(&key, &claims)
        };
        for (path, body) in [
            (
                "/v1/tenant/sign-in",
                json!({"issuer": issuer, "client_id": CLIENT_ID, "id_token": proof(CLIENT_ID)}),
            ),
            (
                "/v1/tenant/sign-in/clients/device",
                json!({"client_id": DEVICE_CLIENT, "id_token": proof(DEVICE_CLIENT), "client_secret": DEVICE_SECRET}),
            ),
        ] {
            let reply = org.server.api(&org.admin, "PUT", path, Some(&body)).await;
            assert_eq!(reply.status, 204, "{path}: {}", reply.body);
        }
        idp.clients(
            ISSUER_PREFIX,
            SignedIn {
                key,
                subject: "alice".to_owned(),
                claims: json!({}),
                pairwise: false,
                project: None,
            },
            vec![
                client(CLIENT_ID, true, false, None),
                client(DEVICE_CLIENT, false, true, Some(DEVICE_SECRET)),
                client(LOOPBACK_CLIENT, true, false, None),
            ],
        );
        (org, idp, cache)
    });
    let invite = cache
        .invite
        .clone()
        .with_flow_clients(Some(DEVICE_CLIENT), Some(LOOPBACK_CLIENT))
        .expect("an invite with flow client ids");
    let mut paths = person.paths.clone();
    paths.ca_file = Some(ca_path);

    let mut window = Window::open(&paths);
    window.wait_for("Your team's build cache");
    window.press("join");
    window.clipboard.set_text(&invite.to_text());
    window.press("paste-invite");
    window.wait_until("the invite's preview", |w| {
        w.text_of("invite-name").as_deref() == Some("ERP codebase")
    });
    window.press("continue");
    window.wait_until("a sign-in code", |w| w.has("sign-in-code-text"));
    window.wait_for("Ask to be added");

    let requests = idp.client_requests(ISSUER_PREFIX);
    let asked: Vec<_> = requests
        .iter()
        .map(|r| (r.endpoint, r.client_id.as_deref(), r.secret))
        .collect();
    assert_eq!(
        asked.first(),
        Some(&("device", Some(DEVICE_CLIENT), false)),
        "the device sign-in asks as the device client, without the secret: {requests:?}"
    );
    assert!(
        requests
            .iter()
            .filter(|r| r.endpoint == "token")
            .all(|r| r.client_id.as_deref() == Some(DEVICE_CLIENT) && r.secret),
        "every poll carries the secret that login-config hands out: {requests:?}"
    );
    assert!(
        requests
            .iter()
            .filter(|r| r.endpoint != "token")
            .all(|r| !r.text.contains(DEVICE_SECRET)),
        "{requests:?}"
    );

    let desktop = format!(" (desktop; +https://github.com/oxabl-project/oxabl-cache)");
    let seen = idp.seen();
    for endpoint in ["/device", "/token", "/.well-known/openid-configuration"] {
        let own: Vec<_> = seen
            .iter()
            .filter(|r| r.path.ends_with(endpoint) && r.user_agent.is_some())
            .collect();
        assert!(!own.is_empty(), "the app asked {endpoint}: {seen:?}");
        assert!(
            own.iter().all(|r| {
                let agent = r.user_agent.as_deref().unwrap_or_default();
                agent.starts_with("oxabl-cache/") && agent.ends_with(&desktop)
            }),
            "{endpoint}: {own:?}"
        );
    }

    window.wait_until("the request to send", |w| w.has("request-text"));
    window.press("copy-request");
    let request = window.copied().expect("the request is on the clipboard");
    let words: Vec<&str> = request.split_whitespace().collect();
    runtime.block_on(org.add_member(&cache, words[3], words[5], Role::Developer));
    window.wait_for("You're in");

    let settings = fs::read_to_string(&paths.config_file).expect("settings");
    let kept = settings
        .split('"')
        .find(|part| part.starts_with("oxc-invite:"))
        .expect("the invite is remembered");
    let reopened = Invite::parse(kept).expect("the remembered invite opens");
    assert_eq!(reopened, invite, "the flow client ids round-trip");
    assert_eq!(
        reopened.flow_client_id(SignInFlow::Loopback),
        Some(LOOPBACK_CLIENT),
        "a browser join of this invite signs in as the loopback client"
    );
    for (path, bytes) in files_under(person.dir.path()) {
        assert!(
            !bytes
                .windows(DEVICE_SECRET.len())
                .any(|w| w == DEVICE_SECRET.as_bytes()),
            "the secret is on disk in {path}"
        );
    }
}

fn files_under(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_under(&path));
        } else if let Ok(bytes) = fs::read(&path) {
            found.push((path.display().to_string(), bytes));
        }
    }
    found
}
