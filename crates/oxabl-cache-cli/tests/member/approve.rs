//! `approve`: an owner's client verifies join requests against the pinned issuer by itself and
//! adds the devices a rule admits, in one roster version.

use std::fs;
use std::sync::Arc;

use oxabl_cache_e2e::cache_server::Reply;
use oxabl_cache_e2e::idp::ca::TestCa;
use oxabl_cache_e2e::idp::code::CodeLogin;
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::idp::server::Idp;
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::netns;
use oxabl_cache_e2e::workdir::TestDir;
use serde_json::{Value, json};

use crate::support::person::Person;
use crate::support::world::World;

pub(crate) const ADDRESS: &str = "10.99.0.10";
pub(crate) const PREFIX: &str = "/people";

/// The documented join nonce: hex BLAKE3 of the domain, the cache id's 16 bytes and the
/// descriptor. Ids spell their bytes as one big-endian number in lowercase Crockford base32.
pub(crate) fn join_nonce(cache: &str, descriptor: &str) -> String {
    const ALPHABET: &[u8] = b"0123456789abcdefghjkmnpqrstvwxyz";
    let bits: Vec<u8> = cache
        .strip_prefix("c_")
        .expect("a cache id")
        .bytes()
        .flat_map(|c| {
            let value = ALPHABET.iter().position(|a| *a == c).expect("base32");
            (0..5).rev().map(move |shift| ((value >> shift) & 1) as u8)
        })
        .collect();
    let bytes: Vec<u8> = bits[bits.len() % 8..]
        .chunks(8)
        .map(|byte| byte.iter().fold(0u8, |acc, bit| (acc << 1) | bit))
        .collect();
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"oxabl-cache v1 join");
    hasher.update(&bytes);
    hasher.update(descriptor.as_bytes());
    hasher.finalize().to_hex().to_string()
}

pub(crate) struct Joining {
    pub(crate) world: World,
    pub(crate) key: Arc<SigningKey>,
    pub(crate) ca_file: String,
    pub(crate) issuer: String,
    pub(crate) cache: String,
    pub(crate) owner: Person,
    /// The audience of the tokens people sign in with; `oxabl-cache:<tenant>` when `None`.
    pub(crate) client_id: Option<String>,
    _ca_dir: TestDir,
    pub(crate) _idp: Idp,
}

impl Joining {
    pub(crate) async fn start() -> Self {
        Self::start_with("").await
    }

    /// [`Joining::start`] on a server whose `[oidc]` section also holds `extra`.
    pub(crate) async fn start_with(extra: &str) -> Self {
        let ca = TestCa::new();
        let ca_dir = TestDir::new("ca").expect("ca directory");
        let ca_path = ca_dir.path().join("ca.pem");
        fs::write(&ca_path, ca.pem()).expect("ca file");
        let idp = Idp::start(
            format!("{ADDRESS}:443").parse().expect("address"),
            &ca,
            &[ADDRESS],
        )
        .await;
        let key = Arc::new(SigningKey::generate(Alg::Es256, "k1"));
        idp.publish(PREFIX, vec![key.clone()]);
        let world = World::start_with(&format!(
            "allowed_private_ranges = [\"{ADDRESS}/32\"]\nextra_ca_file = \"{}\"\n{extra}\n",
            ca_path.display()
        ))
        .await;
        let issuer = format!("https://{ADDRESS}{PREFIX}");
        let mut owner = Person::new("owner");
        owner.use_repo(world.repo.path());
        let made = owner
            .cli(&["identity", "new", "--file", &owner.identity_arg()])
            .ok()
            .json();
        let cache = world
            .create_cache("codebase", made["signing_key_hex"].as_str().expect("key"))
            .await;
        owner.use_token(&world.token("owner", &["read", "cache:admin"], &cache).await);
        let init = owner
            .cli(&[
                "init",
                "--server",
                &world.url(),
                "--tenant",
                &world.tenant,
                "--cache",
                &cache,
                "--label",
                "owner",
            ])
            .ok()
            .json();
        world.write_repo_file(&format!(
            "{}\n[login]\nissuer = \"{issuer}\"\n",
            init["cache_toml"].as_str().expect("cache.toml")
        ));
        let admin = |method: &'static str, path: &'static str, body: Value| {
            let (server, token) = (&world.server, world.tenant_admin.clone());
            async move { server.api(&token, method, path, Some(&body)).await }
        };
        let registered = admin(
            "POST",
            "/v1/tenant/oidc/issuers",
            json!({"issuer": issuer, "shape": "custom", "id_claims": ["sub"]}),
        )
        .await;
        assert_eq!(registered.status, 201, "{}", registered.body);
        for (name, group) in [("readers", "/oxabl-readers"), ("staff", "/staff")] {
            let made = admin(
                "POST",
                "/v1/tenant/access-policies",
                json!({
                    "name": name, "issuer": issuer, "claim": "groups", "value": group,
                    "grants": [{"cache": cache, "scopes": ["read"]}],
                }),
            )
            .await;
            assert_eq!(made.status, 201, "{}", made.body);
        }
        Self {
            world,
            key,
            ca_file: ca_path.display().to_string(),
            issuer,
            cache,
            owner,
            client_id: None,
            _ca_dir: ca_dir,
            _idp: idp,
        }
    }

    /// The audience people's ID tokens carry.
    pub(crate) fn audience(&self) -> String {
        self.client_id
            .clone()
            .unwrap_or_else(|| format!("oxabl-cache:{}", self.world.tenant))
    }

    pub(crate) fn id_token(&self, subject: &str, group: &str, nonce: Option<&str>) -> String {
        let mut claims = tokens::generic(&self.issuer, &self.audience(), subject);
        let object = claims.as_object_mut().expect("object");
        object.insert("groups".into(), json!([group]));
        object.insert("preferred_username".into(), json!(subject));
        if let Some(nonce) = nonce {
            object.insert("nonce".into(), json!(nonce));
        }
        tokens::sign(&self.key, &claims)
    }

    /// A person with an identity file who signs in and files a join request for it.
    pub(crate) async fn join(&self, name: &str, group: &str) -> (Person, Reply) {
        let mut person = Person::new(name);
        person.use_repo(self.world.repo.path());
        let made = person
            .cli(&["identity", "new", "--file", &person.identity_arg()])
            .ok()
            .json();
        let descriptor = made["descriptor"].as_str().expect("descriptor").to_owned();
        let session = self
            .world
            .server
            .api(
                "",
                "POST",
                "/v1/auth/oidc",
                Some(&json!({"tenant": self.world.tenant, "id_token": self.id_token(name, group, None)})),
            )
            .await;
        assert_eq!(session.status, 200, "{}", session.body);
        let session = session.json()["token"].as_str().expect("token").to_owned();
        person.use_token(&session);
        let nonce = join_nonce(&self.cache, &descriptor);
        let filed = self
            .world
            .server
            .api(
                &session,
                "POST",
                &format!("/v1/caches/{}/join-requests", self.cache),
                Some(&json!({
                    "descriptor": descriptor,
                    "id_token": self.id_token(name, group, Some(&nonce)),
                })),
            )
            .await;
        (person, filed)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owner_admits_the_group_in_one_roster_and_leaves_the_rest_waiting() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let (alice, filed) = env.join("alice", "/oxabl-readers").await;
    assert_eq!(filed.status, 201, "{}", filed.body);
    let (bob, filed) = env.join("bob", "/oxabl-readers").await;
    assert_eq!(filed.status, 201, "{}", filed.body);
    let (_carol, filed) = env.join("carol", "/staff").await;
    assert_eq!(filed.status, 201, "{}", filed.body);
    env.alice_cannot_read_yet(&alice);

    let pass = env
        .owner
        .cli(&[
            "approve",
            "--admit",
            "groups=/oxabl-readers",
            "--ca-file",
            &env.ca_file,
        ])
        .ok()
        .json();
    let mut decisions: Vec<(String, String)> = pass["requests"]
        .as_array()
        .expect("requests")
        .iter()
        .map(|r| {
            (
                r["label"].as_str().expect("label").to_owned(),
                r["decision"].as_str().expect("decision").to_owned(),
            )
        })
        .collect();
    decisions.sort();
    assert_eq!(
        decisions,
        [
            ("alice".to_owned(), "approved".to_owned()),
            ("bob".to_owned(), "approved".to_owned()),
            ("carol".to_owned(), "waiting".to_owned()),
        ]
    );
    assert_eq!(
        pass["roster_version"], 2,
        "both devices joined in one version"
    );

    for person in [&alice, &bob] {
        let status = person.cli(&["status"]).ok().json();
        assert_eq!(status["principal"]["role"], "reader", "{status}");
    }
    let again = env
        .owner
        .cli(&[
            "approve",
            "--admit",
            "groups=/oxabl-readers",
            "--ca-file",
            &env.ca_file,
        ])
        .ok()
        .json();
    assert_eq!(
        again["requests"].as_array().expect("requests").len(),
        1,
        "only carol waits"
    );
    assert_eq!(again["roster_version"], Value::Null);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn approval_needs_the_pinned_issuer_and_its_keys() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let (_alice, filed) = env.join("alice", "/oxabl-readers").await;
    assert_eq!(filed.status, 201, "{}", filed.body);

    let file = env.world.repo.path().join(".oxabl/cache.toml");
    let pinned = fs::read_to_string(&file).expect("cache.toml");
    let elsewhere = pinned.replace(&env.issuer, "https://10.99.0.10/elsewhere");
    env.world.write_repo_file(&elsewhere);
    let pass = env
        .owner
        .cli(&[
            "approve",
            "--admit",
            "groups=/oxabl-readers",
            "--ca-file",
            &env.ca_file,
        ])
        .exits(2);
    assert!(pass.stderr.contains("issuer"), "{}", pass.stderr);

    env.world.write_repo_file(&pinned);
    env._idp.publish(
        PREFIX,
        vec![Arc::new(SigningKey::generate(Alg::Es256, "k1"))],
    );
    let pass = env
        .owner
        .cli(&[
            "approve",
            "--admit",
            "groups=/oxabl-readers",
            "--ca-file",
            &env.ca_file,
        ])
        .ok()
        .json();
    assert_eq!(pass["requests"][0]["decision"], "rejected", "{pass}");
    assert_eq!(pass["roster_version"], Value::Null, "no device joined");
}

impl Joining {
    fn alice_cannot_read_yet(&self, alice: &Person) {
        let status = alice.cli(&["status"]).exits(1);
        assert!(
            status.stdout.contains("not in the roster")
                || status.stderr.contains("not in the roster"),
            "{}{}",
            status.stdout,
            status.stderr
        );
    }
}

impl Joining {
    /// A browser for the CLI: follows the sign-in page's redirects to the loopback callback.
    pub(crate) fn browser(&self, dir: &std::path::Path) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("browser.sh");
        fs::write(
            &path,
            format!(
                "#!/bin/sh\nexec curl -s -L --max-redirs 3 --cacert '{}' -o /dev/null \"$1\"\n",
                self.ca_file
            ),
        )
        .expect("browser script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("mode");
        path.display().to_string()
    }

    pub(crate) fn code_login(&self, subject: &str, nonce_override: Option<&str>) -> CodeLogin {
        CodeLogin {
            client_id: self.audience(),
            key: self.key.clone(),
            subject: subject.to_owned(),
            claims: json!({"groups": ["/oxabl-readers"], "preferred_username": subject}),
            nonce_override: nonce_override.map(str::to_owned),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_joins_from_the_command_line_and_reads_once_approved() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    env._idp.code(PREFIX, env.code_login("dave", None));
    let mut dave = Person::new("dave");
    dave.use_repo(env.world.repo.path());
    let browser = env.browser(dave.file("").as_path());

    let joined = dave
        .cli_with(
            &["join", "--ca-file", &env.ca_file],
            &[("BROWSER", &browser)],
        )
        .ok();
    assert!(
        joined
            .stderr
            .contains("Sign in at: https://10.99.0.10/people/authorize?"),
        "{}",
        joined.stderr
    );
    let joined = joined.json();
    assert!(
        joined["request"]
            .as_str()
            .expect("request")
            .starts_with("j_")
    );
    assert_eq!(joined["identity_created"], true);
    let asked = env._idp.authorizations(PREFIX);
    assert_eq!(asked.len(), 1);
    assert!(
        asked[0].contains("code_challenge_method=S256") && asked[0].contains("nonce="),
        "{}",
        asked[0]
    );

    let pass = env
        .owner
        .cli(&[
            "approve",
            "--admit",
            "groups=/oxabl-readers",
            "--ca-file",
            &env.ca_file,
        ])
        .ok()
        .json();
    assert_eq!(pass["requests"][0]["decision"], "approved", "{pass}");
    let status = dave.cli(&["status"]).ok().json();
    assert_eq!(status["principal"]["role"], "reader", "{status}");
    assert_eq!(status["principal"]["label"], "dave");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_that_does_not_carry_the_device_nonce_files_nothing() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    env._idp
        .code(PREFIX, env.code_login("erin", Some("not-this-device")));
    let mut erin = Person::new("erin");
    erin.use_repo(env.world.repo.path());
    let browser = env.browser(erin.file("").as_path());
    let refused = erin
        .cli_with(
            &["join", "--ca-file", &env.ca_file],
            &[("BROWSER", &browser)],
        )
        .exits(1);
    assert!(
        refused
            .stderr
            .contains("does not carry this sign-in's nonce"),
        "{}",
        refused.stderr
    );
    let pending = env
        .world
        .server
        .api(
            &env.owner.token,
            "GET",
            &format!("/v1/caches/{}/join-requests", env.cache),
            None,
        )
        .await;
    assert_eq!(pending.json()["requests"], json!([]), "nothing was filed");
}

/// The owner vault on the server: its version and the age file it holds.
pub(crate) async fn stored_vault(env: &Joining) -> (u64, Vec<u8>) {
    use base64::Engine;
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
    assert_eq!(got.status, 200, "{}", got.body);
    let body = got.json();
    let sealed = base64::engine::general_purpose::STANDARD
        .decode(body["vault"].as_str().expect("vault"))
        .expect("base64");
    (body["version"].as_u64().expect("version"), sealed)
}

pub(crate) fn open_vault(sealed: &[u8], passphrase: &str) -> Option<Value> {
    let identity =
        age::scrypt::Identity::new(age::secrecy::SecretString::from(passphrase.to_owned()));
    let plain = age::decrypt(&identity, sealed).ok()?;
    serde_json::from_slice(&plain).ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owner_keeps_their_key_in_a_vault_only_its_passphrase_opens() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let first = env.owner.cli(&["owner", "vault"]).ok().json();
    let passphrase = first["passphrase"].as_str().expect("passphrase").to_owned();
    let words: Vec<&str> = passphrase.split('-').collect();
    assert_eq!(words.len(), 6, "{passphrase}");
    assert_eq!(first["version"], 1);

    let (version, sealed) = stored_vault(&env).await;
    assert_eq!(version, 1);
    assert!(sealed.starts_with(b"age-encryption.org/v1\n"));
    let text = String::from_utf8_lossy(&sealed);
    assert!(
        !text.contains(&passphrase),
        "the passphrase is not in the vault"
    );
    let document = open_vault(&sealed, &passphrase).expect("the printed passphrase opens it");
    assert_eq!(document["cache"], env.cache);
    assert_eq!(document["tenant"], env.world.tenant);
    assert_eq!(document["issuer"], env.issuer);
    assert_eq!(document["version"], 2);
    assert_eq!(
        document["client_id"],
        format!("oxabl-cache:{}", env.world.tenant),
        "a repository without a client id pins the tenant's default"
    );
    assert_eq!(document["high_water"], 1);
    assert_eq!(document["owner_keys"].as_array().expect("pins").len(), 1);
    assert!(!document["identity"].as_str().expect("identity").is_empty());

    let second = env.owner.cli(&["owner", "vault"]).ok().json();
    assert_eq!(second["version"], 2);
    let (version, sealed) = stored_vault(&env).await;
    assert_eq!(version, 2);
    assert!(
        open_vault(&sealed, &passphrase).is_none(),
        "the earlier passphrase no longer opens it"
    );
    assert!(open_vault(&sealed, second["passphrase"].as_str().expect("passphrase")).is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owner_vault_needs_the_pinned_issuer() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let pinned = fs::read_to_string(env.world.repo.path().join(".oxabl/cache.toml")).expect("toml");
    let without = pinned.split("\n[login]").next().expect("head").to_owned();
    env.world.write_repo_file(&format!("{without}\n"));
    let refused = env.owner.cli(&["owner", "vault"]).exits(2);
    assert!(
        refused.stderr.contains("[login] issuer"),
        "{}",
        refused.stderr
    );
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
