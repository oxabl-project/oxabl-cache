//! The audience across the CLI: people sign in, join and are approved with a client id that
//! is not `oxabl-cache:<tenant>` (an identity provider that generates GUID client ids), and the
//! owner re-pins when the tenant changes it.
//!
//! The tests that set a client id on the server need the server's per-issuer audiences (a
//! `PUT /v1/tenant/sign-in` that takes `client_id` and a proving `id_token`).

use std::fs;

use oxabl_cache_e2e::idp::device::Device;
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::netns;
use serde_json::{Value, json};

use crate::approve::{ADDRESS, Joining, PREFIX, open_vault, stored_vault};
use crate::support::person::Person;

const GUID: &str = "3f2c1d4e-8a7b-4c6d-9e0f-1a2b3c4d5e6f";
const NEXT_GUID: &str = "7b1e9a20-55c3-4d8e-a1f4-0c9d8e7f6a5b";

impl Joining {
    /// Rewrites the `[login]` table of `.oxabl/cache.toml`: the issuer and, when given, the
    /// client id.
    fn pin(&self, client_id: Option<&str>) {
        let file = self.world.repo.path().join(".oxabl/cache.toml");
        let text = fs::read_to_string(&file).expect("cache.toml");
        let head = text.split("\n[login]").next().expect("head").to_owned();
        let client = client_id.map_or_else(String::new, |id| format!("client_id = \"{id}\"\n"));
        self.world.write_repo_file(&format!(
            "{head}\n[login]\nissuer = \"{}\"\n{client}",
            self.issuer
        ));
    }

    /// The tenant sets `client_id` as the client id of its sign-in at the issuer, with a
    /// token that proves it, and people's tokens carry it from now on.
    async fn set_client_id(&mut self, client_id: &str) {
        let mut claims = tokens::generic(&self.issuer, client_id, &format!("proof-{client_id}"));
        claims["iat"] = json!(tokens::now());
        let set = self
            .world
            .server
            .api(
                &self.world.tenant_admin,
                "PUT",
                "/v1/tenant/sign-in",
                Some(&json!({
                    "issuer": self.issuer,
                    "client_id": client_id,
                    "id_token": tokens::sign(&self.key, &claims),
                })),
            )
            .await;
        assert_eq!(set.status, 204, "{}", set.body);
        self.client_id = Some(client_id.to_owned());
    }

    fn approve(&self) -> crate::support::cli::Output {
        self.owner.cli(&[
            "approve",
            "--admit",
            "groups=/oxabl-readers",
            "--ca-file",
            &self.ca_file,
        ])
    }

    async fn pending(&self) -> usize {
        let listed = self
            .world
            .server
            .api(
                &self.owner.token,
                "GET",
                &format!("/v1/caches/{}/join-requests", self.cache),
                None,
            )
            .await;
        listed.json()["requests"]
            .as_array()
            .expect("requests")
            .len()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_vault_pins_the_client_id_of_cache_toml_and_a_new_run_re_pins_it() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    env.pin(Some(GUID));
    let first = env.owner.cli(&["owner", "vault"]).ok().json();
    assert_eq!(first["client_id"], GUID);
    assert_eq!(first["issuer"], env.issuer);
    let words = first["passphrase"].as_str().expect("passphrase").to_owned();
    let (_, sealed) = stored_vault(&env).await;
    let document = open_vault(&sealed, &words).expect("opens");
    assert_eq!(document["version"], 2);
    assert_eq!(document["client_id"], GUID);

    env.pin(Some(NEXT_GUID));
    let second = env.owner.cli(&["owner", "vault"]).ok().json();
    let (version, sealed) = stored_vault(&env).await;
    assert_eq!(version, 2);
    let document =
        open_vault(&sealed, second["passphrase"].as_str().expect("passphrase")).expect("opens");
    assert_eq!(
        document["client_id"], NEXT_GUID,
        "re-sealed from cache.toml"
    );
    assert_eq!(document["issuer"], env.issuer);
    assert!(
        open_vault(&sealed, &words).is_none(),
        "the old passphrase is dead"
    );

    env.pin(None);
    let third = env.owner.cli(&["owner", "vault"]).ok().json();
    assert_eq!(
        third["client_id"],
        format!("oxabl-cache:{}", env.world.tenant),
        "no client id in cache.toml means the tenant's default"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_id_that_cannot_be_pinned_is_refused_at_once() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    for bad in ["has space", "", &"a".repeat(257)] {
        env.pin(Some(bad));
        let refused = env.owner.cli(&["owner", "vault"]).exits(2);
        assert!(
            refused.stderr.contains("client_id"),
            "{bad:?}: {}",
            refused.stderr
        );
    }
    let got = env
        .world
        .server
        .api(
            &env.owner.token,
            "GET",
            &format!("/v1/caches/{}/vault", env.cache),
            None,
        )
        .await;
    assert_eq!(got.status, 404, "nothing was stored");
}

/// Needs the server's per-issuer audiences.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn people_sign_in_and_join_with_a_guid_client_id_and_the_owner_approves_them() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let mut env = Joining::start().await;
    env.set_client_id(GUID).await;
    env.pin(Some(GUID));

    let user = env
        .world
        .server
        .api(
            &env.world.tenant_admin,
            "POST",
            "/v1/tenant/users",
            Some(&json!({"issuer": env.issuer, "subject": "alice", "label": "alice"})),
        )
        .await;
    assert_eq!(user.status, 201, "{}", user.body);
    env._idp.device(
        PREFIX,
        Device {
            client_id: GUID.to_owned(),
            key: env.key.clone(),
            subject: "alice".to_owned(),
            audience: Some(GUID.to_owned()),
            pending_polls: 0,
            slow_down: false,
            deny: false,
        },
    );
    let mut alice = Person::new("alice");
    alice.use_repo(env.world.repo.path());
    alice
        .cli(&["identity", "new", "--file", &alice.identity_arg()])
        .ok();
    for pin in [None, Some(GUID)] {
        env.pin(pin);
        let logged_in = alice.cli(&["login", "--ca-file", &env.ca_file]).ok().json();
        assert_eq!(logged_in["logged_in"], true, "{logged_in}");
    }
    let asked = env._idp.device_requests(PREFIX);
    assert_eq!(asked.len(), 2);
    assert!(
        asked
            .iter()
            .all(|request| request.contains(&format!("client_id={GUID}"))),
        "pinned in cache.toml or named by the server for the same issuer, the client id is the same: {asked:?}"
    );

    env._idp.code(PREFIX, env.code_login("dave", None));
    let mut dave = Person::new("dave");
    dave.use_repo(env.world.repo.path());
    let browser = env.browser(dave.file("").as_path());
    let joined = dave
        .cli_with(
            &["join", "--ca-file", &env.ca_file],
            &[("BROWSER", &browser)],
        )
        .ok()
        .json();
    assert!(
        joined["request"]
            .as_str()
            .expect("request")
            .starts_with("j_")
    );
    let authorizations = env._idp.authorizations(PREFIX);
    assert!(
        authorizations[0].contains(&format!("client_id={GUID}")),
        "{}",
        authorizations[0]
    );

    let pass = env.approve().ok().json();
    assert_eq!(pass["requests"][0]["decision"], "approved", "{pass}");
    let status = dave.cli(&["status"]).ok().json();
    assert_eq!(status["principal"]["role"], "reader", "{status}");
}

/// Needs the server's per-issuer audiences.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_the_client_id_changes_approve_refuses_until_the_owner_re_pins_from_cache_toml() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let mut env = Joining::start().await;
    env.set_client_id(GUID).await;
    env.pin(Some(GUID));
    let (_alice, filed) = env.join("alice", "/oxabl-readers").await;
    assert_eq!(filed.status, 201, "{}", filed.body);
    let first = env.owner.cli(&["owner", "vault"]).ok().json();
    assert_eq!(first["client_id"], GUID);

    env.set_client_id(NEXT_GUID).await;
    let (bob, filed) = env.join("bob", "/oxabl-readers").await;
    assert_eq!(filed.status, 201, "{}", filed.body);
    assert_eq!(env.pending().await, 2);

    let refused = env.approve().exits(1);
    assert!(
        refused.stderr.contains(NEXT_GUID)
            && refused.stderr.contains("owner vault")
            && refused.stderr.contains("cache.toml"),
        "the owner is told to re-pin: {}",
        refused.stderr
    );
    assert_eq!(env.pending().await, 2, "nothing was decided");

    env.pin(Some(NEXT_GUID));
    let second = env.owner.cli(&["owner", "vault"]).ok().json();
    assert_eq!(second["client_id"], NEXT_GUID);
    let pass = env.approve().ok().json();
    let decisions: Vec<(String, String)> = pass["requests"]
        .as_array()
        .expect("requests")
        .iter()
        .map(|r: &Value| {
            (
                r["label"].as_str().expect("label").to_owned(),
                r["decision"].as_str().expect("decision").to_owned(),
            )
        })
        .collect();
    assert!(
        decisions.contains(&("bob".to_owned(), "approved".to_owned()))
            && decisions.contains(&("alice".to_owned(), "rejected".to_owned())),
        "bob signed in with the new client id; alice's token has the old one: {decisions:?}"
    );
    let status = bob.cli(&["status"]).ok().json();
    assert_eq!(status["principal"]["role"], "reader", "{status}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn approve_refuses_while_cache_toml_pins_a_client_id_the_server_does_not_name() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let set = env
        .world
        .server
        .api(
            &env.world.tenant_admin,
            "PUT",
            "/v1/tenant/sign-in",
            Some(&json!({"issuer": env.issuer})),
        )
        .await;
    assert_eq!(set.status, 204, "{}", set.body);
    env.pin(Some(GUID));
    let (_alice, filed) = env.join("alice", "/oxabl-readers").await;
    assert_eq!(filed.status, 201, "{}", filed.body);

    let refused = env.approve().exits(1);
    assert!(
        refused.stderr.contains("owner vault") && refused.stderr.contains(GUID),
        "{}",
        refused.stderr
    );
    assert_eq!(env.pending().await, 1, "nothing was decided");

    env.pin(None);
    env.owner.cli(&["owner", "vault"]).ok();
    let pass = env.approve().ok().json();
    assert_eq!(pass["requests"][0]["decision"], "approved", "{pass}");
}
