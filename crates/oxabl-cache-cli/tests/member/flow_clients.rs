//! Several client ids per tenant sign-in, as the command line uses them: `login` signs in as the
//! device flow's client, `join` as the loopback flow's, each chosen in a documented order; a
//! flow's secret comes only from the server and goes only to the issuer's token endpoint; the
//! owner's checks use the loopback client id; the tenant administrator sets and clears a flow's
//! client.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use oxabl_cache_client::{Invite, SignInFlow};
use oxabl_cache_e2e::idp::ca::TestCa;
use oxabl_cache_e2e::idp::clients::{Client, ClientRequest, Person as SignedIn};
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::idp::server::Idp;
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::netns;
use oxabl_cache_e2e::workdir::TestDir;
use serde_json::{Value, json};

use crate::approve::open_vault;
use crate::support::cli::Output;
use crate::support::older_server::{Canned, OlderServer};
use crate::support::person::Person;
use crate::support::scenario::Owned;
use crate::support::world::World;

const ADDRESS: &str = "10.99.0.10";
const PREFIX: &str = "/people";
const BROWSER: &str = "0oa-acme-dashboard";
const DEVICE: &str = "0oa-acme-cli";
const LOOPBACK: &str = "0oa-acme-desktop";
const ARGUMENT: &str = "0oa-acme-argument";
const FILE_CLIENT: &str = "0oa-acme-file-client";
const FILE_DEVICE: &str = "0oa-acme-file-device";
const FILE_LOOPBACK: &str = "0oa-acme-file-loopback";
const ADMIN: &str = "admin-person";
const DEVICE_SECRET: &str = "fake-device-client-secret-of-the-cli-tests";
const LOOPBACK_SECRET: &str = "fake-loopback-client-secret-of-the-cli-tests";
const STALE: &str = "the pin may be stale";

/// A tenant whose people sign in at the fake issuer with the browser client `BROWSER`, an
/// issuer with a client for each id the tests use, a cache with its owner, and a person who
/// signs in from the command line.
struct Flows {
    world: World,
    idp: Idp,
    key: Arc<SigningKey>,
    ca_file: String,
    issuer: String,
    cache: String,
    /// `.oxabl/cache.toml` without its `[login]` table.
    pins: String,
    owner: Person,
    person: Person,
    _ca_dir: TestDir,
}

fn client(id: &str, code: bool, device: bool, secret: Option<&str>) -> Client {
    Client {
        id: id.to_owned(),
        code,
        device,
        secret: secret.map(str::to_owned),
        redirects: Vec::new(),
    }
}

impl Flows {
    async fn start() -> Self {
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
            "allowed_private_ranges = [\"{ADDRESS}/32\"]\nextra_ca_file = \"{}\"\n",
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
        let pins = init["cache_toml"].as_str().expect("cache.toml").to_owned();
        let mut person = Person::new("dev");
        person.use_repo(world.repo.path());
        let flows = Self {
            world,
            idp,
            key,
            ca_file: ca_path.display().to_string(),
            issuer,
            cache,
            pins,
            owner,
            person,
            _ca_dir: ca_dir,
        };
        flows.tenant_signs_in_at_the_issuer().await;
        flows.serve_clients();
        flows.write_login("");
        flows
    }

    async fn admin_api(&self, method: &str, path: &str, body: Value) -> Value {
        let reply = self
            .world
            .server
            .api(&self.world.tenant_admin, method, path, Some(&body))
            .await;
        assert!(reply.status < 300, "{method} {path}: {}", reply.body);
        if reply.body.is_empty() {
            Value::Null
        } else {
            reply.json()
        }
    }

    /// The issuer, a policy that lets its staff read the cache, the sign-in pair, and `ADMIN`
    /// as the tenant's administrator.
    async fn tenant_signs_in_at_the_issuer(&self) {
        self.admin_api(
            "POST",
            "/v1/tenant/oidc/issuers",
            json!({"issuer": self.issuer, "shape": "custom", "id_claims": ["sub"]}),
        )
        .await;
        self.admin_api(
            "POST",
            "/v1/tenant/access-policies",
            json!({
                "name": "staff", "issuer": self.issuer, "claim": "groups", "value": "/staff",
                "grants": [{"cache": self.cache, "scopes": ["read"]}],
            }),
        )
        .await;
        self.admin_api(
            "PUT",
            "/v1/tenant/sign-in",
            json!({"issuer": self.issuer, "client_id": BROWSER, "id_token": self.id_token(BROWSER)}),
        )
        .await;
        let bound = self
            .world
            .server
            .operator(
                "POST",
                &format!("/admin/v1/tenants/{}/admins", self.world.tenant),
                Some(&json!({"issuer": self.issuer, "subject": ADMIN})),
            )
            .await;
        assert_eq!(bound.status, 201, "{}", bound.body);
    }

    /// A fresh ID token of `ADMIN` for `audience`, as a proof or an exchange takes it.
    fn id_token(&self, audience: &str) -> String {
        let mut claims = tokens::generic(&self.issuer, audience, ADMIN);
        let object = claims.as_object_mut().expect("object");
        object.insert("jti".into(), json!(oxabl_cache_e2e::random::hex(16)));
        object.insert("groups".into(), json!(["/staff"]));
        tokens::sign(&self.key, &claims)
    }

    /// The issuer signs `ADMIN` in at every client the tests name; the device and loopback
    /// clients need their secrets.
    fn serve_clients(&self) {
        self.serve(None, json!({}));
    }

    /// [`Self::serve_clients`], minting as Zitadel does for one project (every client id and
    /// the project id in `aud`, the client in `azp`), then applying `changes` to every token.
    fn serve_project(&self, changes: Value) {
        self.serve(Some("project-acme"), changes);
    }

    fn serve(&self, project: Option<&str>, changes: Value) {
        let default = format!("oxabl-cache:{}", self.world.tenant);
        let mut clients = vec![
            client(BROWSER, true, false, None),
            client(DEVICE, false, true, Some(DEVICE_SECRET)),
            client(LOOPBACK, true, false, Some(LOOPBACK_SECRET)),
        ];
        for id in [
            ARGUMENT,
            FILE_CLIENT,
            FILE_DEVICE,
            FILE_LOOPBACK,
            default.as_str(),
        ] {
            clients.push(client(id, true, true, None));
        }
        let mut claims = json!({"groups": ["/staff"], "preferred_username": ADMIN});
        let object = claims.as_object_mut().expect("object");
        object.extend(changes.as_object().expect("object").clone());
        self.idp.clients(
            PREFIX,
            SignedIn {
                key: self.key.clone(),
                subject: ADMIN.to_owned(),
                claims,
                pairwise: false,
                project: project.map(str::to_owned),
            },
            clients,
        );
    }

    /// Proves `id` as the own client id of `flow` at once, with its secret.
    async fn set_flow(&self, flow: &str, id: &str, secret: &str) {
        self.admin_api(
            "PUT",
            &format!("/v1/tenant/sign-in/clients/{flow}"),
            json!({"client_id": id, "id_token": self.id_token(id), "client_secret": secret}),
        )
        .await;
    }

    /// Commits `.oxabl/cache.toml` with a `[login]` table of the issuer and `keys`.
    fn write_login(&self, keys: &str) {
        self.world.write_repo_file(&format!(
            "{}\n[login]\nissuer = \"{}\"\n{keys}",
            self.pins, self.issuer
        ));
    }

    fn browser(&self) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = self.person.file("browser.sh");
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

    fn login(&self, extra: &[&str], env: &[(&str, &str)]) -> Output {
        let mut args = vec!["login", "--ca-file", &self.ca_file];
        args.extend_from_slice(extra);
        self.person.cli_with(&args, env)
    }

    fn join(&self, extra: &[&str], env: &[(&str, &str)]) -> Output {
        let browser = self.browser();
        let mut args = vec!["join", "--ca-file", &self.ca_file];
        args.extend_from_slice(extra);
        let mut env = env.to_vec();
        env.push(("BROWSER", &browser));
        self.person.cli_with(&args, &env)
    }

    /// The exchanges the server has logged.
    fn exchanges(&self) -> usize {
        self.world.server.log().matches("/v1/auth/oidc").count()
    }

    fn requests(&self) -> Vec<ClientRequest> {
        self.idp.client_requests(PREFIX)
    }

    /// The client id of the last request to `endpoint`.
    fn last_client(&self, endpoint: &str) -> Option<String> {
        self.requests()
            .into_iter()
            .rev()
            .find(|request| request.endpoint == endpoint)
            .and_then(|request| request.client_id)
    }

    /// An older release in front of the server: `login-config` answers without `clients`.
    fn older_server(&self) -> OlderServer {
        OlderServer::start(
            &self.world.server.public,
            vec![Canned {
                method: "GET",
                path: "/v1/auth/login-config".to_owned(),
                status: 200,
                body: json!({
                    "tenant": self.world.tenant, "issuer": self.issuer, "client_id": BROWSER,
                    "scopes": ["openid", "profile", "email"],
                })
                .to_string(),
            }],
        )
    }
}

/// Every file under `dir`, read whole.
fn files_under(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_under(&path));
        } else if let Ok(bytes) = fs::read(&path) {
            found.push((path.display().to_string(), bytes));
        }
    }
    found
}

fn holds(bytes: &[u8], secret: &str) -> bool {
    bytes.windows(secret.len()).any(|w| w == secret.as_bytes())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn login_picks_the_device_client_id_in_the_documented_order_and_says_when_a_pin_may_be_stale()
{
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Flows::start().await;
    env.set_flow("device", DEVICE, DEVICE_SECRET).await;
    let both = format!("client_id = \"{FILE_CLIENT}\"\ndevice_client_id = \"{FILE_DEVICE}\"\n");

    env.write_login(&both);
    let argued = env.login(&["--client-id", ARGUMENT], &[]);
    assert_eq!(
        env.last_client("device").as_deref(),
        Some(ARGUMENT),
        "1. the command's --client-id: {argued}"
    );

    let filed = env.login(&[], &[]);
    assert_eq!(
        env.last_client("device").as_deref(),
        Some(FILE_DEVICE),
        "2. the file's device_client_id before its client_id: {filed}"
    );
    assert!(
        filed.stderr.contains(STALE)
            && filed.stderr.contains(FILE_DEVICE)
            && filed.stderr.contains(DEVICE),
        "a pin that differs from the server's device client may be stale: {filed}"
    );

    env.write_login(&format!("client_id = \"{FILE_CLIENT}\"\n"));
    let older_file = env.login(&[], &[]);
    assert_eq!(
        env.last_client("device").as_deref(),
        Some(FILE_CLIENT),
        "3. a file of an older release, with client_id only, still parses and pins every flow: {older_file}"
    );
    assert!(older_file.stderr.contains(STALE), "{older_file}");

    env.write_login("");
    let served = env.login(&[], &[]).ok();
    assert_eq!(
        env.last_client("device").as_deref(),
        Some(DEVICE),
        "4. the device client the server names for the pinned issuer"
    );
    assert!(!served.stderr.contains(STALE), "{served}");
    assert_eq!(served.json()["logged_in"], true);

    let older = env.older_server();
    let fallback = env.login(&[], &[("OXABL_CACHE_SERVER", &older.url())]);
    assert_eq!(
        env.last_client("device").as_deref(),
        Some(BROWSER),
        "5. a server without `clients` names one client id for every flow: {fallback}"
    );

    let silent = OlderServer::start(
        &env.world.server.public,
        vec![Canned {
            method: "GET",
            path: "/v1/auth/login-config".to_owned(),
            status: 404,
            body: "{}".to_owned(),
        }],
    );
    let defaulted = env.login(&[], &[("OXABL_CACHE_SERVER", &silent.url())]);
    assert_eq!(
        env.last_client("device"),
        Some(format!("oxabl-cache:{}", env.world.tenant)),
        "6. the tenant's own audience: {defaulted}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn join_picks_the_loopback_client_id_in_the_documented_order() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Flows::start().await;
    env.set_flow("loopback", LOOPBACK, LOOPBACK_SECRET).await;
    let both = format!("client_id = \"{FILE_CLIENT}\"\nloopback_client_id = \"{FILE_LOOPBACK}\"\n");

    env.write_login(&both);
    let argued = env.join(&["--client-id", ARGUMENT], &[]);
    assert_eq!(
        env.last_client("authorize").as_deref(),
        Some(ARGUMENT),
        "1. the command's --client-id: {argued}"
    );
    let filed = env.join(&[], &[]);
    assert_eq!(
        env.last_client("authorize").as_deref(),
        Some(FILE_LOOPBACK),
        "2. the file's loopback_client_id before its client_id: {filed}"
    );
    assert!(
        filed.stderr.contains(STALE) && filed.stderr.contains(LOOPBACK),
        "{filed}"
    );
    env.write_login(&format!(
        "client_id = \"{FILE_CLIENT}\"\ndevice_client_id = \"{FILE_DEVICE}\"\n"
    ));
    let shared = env.join(&[], &[]);
    assert_eq!(
        env.last_client("authorize").as_deref(),
        Some(FILE_CLIENT),
        "3. the file's client_id; the device key is not the loopback flow's: {shared}"
    );
    env.write_login("");
    let served = env.join(&[], &[]).ok();
    assert_eq!(
        env.last_client("authorize").as_deref(),
        Some(LOOPBACK),
        "4. the loopback client the server names: {served}"
    );
    assert!(
        served.json()["request"]
            .as_str()
            .is_some_and(|id| id.starts_with("j_")),
        "the server takes the join token of the loopback client: {served}"
    );
    let older = env.older_server();
    let fallback = env.join(&[], &[("OXABL_CACHE_SERVER", &older.url())]);
    assert_eq!(
        env.last_client("authorize").as_deref(),
        Some(BROWSER),
        "5. a server without `clients`: {fallback}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flow_secret_reaches_only_the_token_endpoint_for_its_own_client_and_is_never_kept() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Flows::start().await;
    for secret in [DEVICE_SECRET, LOOPBACK_SECRET] {
        assert!(secret.len() >= 20 && secret.contains('-'), "{secret}");
    }
    env.set_flow("device", DEVICE, DEVICE_SECRET).await;
    env.set_flow("loopback", LOOPBACK, LOOPBACK_SECRET).await;
    let outputs = vec![
        env.login(&[], &[]).ok(),
        env.join(&[], &[]).ok(),
        env.login(&["--client-id", FILE_DEVICE], &[]).exits(1),
    ];

    let requests = env.requests();
    let token_of = |id: &str| {
        requests
            .iter()
            .filter(|r| r.endpoint == "token" && r.client_id.as_deref() == Some(id))
            .collect::<Vec<_>>()
    };
    let paid = token_of(DEVICE);
    assert!(
        !paid.is_empty()
            && paid
                .iter()
                .all(|r| r.secret && r.text.contains(DEVICE_SECRET)),
        "every token request of the device client carries its secret: {requests:?}"
    );
    let paid = token_of(LOOPBACK);
    assert!(
        !paid.is_empty()
            && paid
                .iter()
                .all(|r| r.secret && r.text.contains(LOOPBACK_SECRET)),
        "the loopback client's token request carries its secret: {requests:?}"
    );
    let other = token_of(FILE_DEVICE);
    assert!(
        !other.is_empty() && other.iter().all(|r| !r.secret),
        "another client id gets no secret: {requests:?}"
    );
    for request in &requests {
        let elsewhere = request.endpoint != "token";
        let foreign = request.client_id.as_deref() != Some(DEVICE);
        assert!(
            !(elsewhere || foreign) || !request.text.contains(DEVICE_SECRET),
            "the device secret went to {} for {:?}",
            request.endpoint,
            request.client_id
        );
        let foreign = request.client_id.as_deref() != Some(LOOPBACK);
        assert!(
            !(elsewhere || foreign) || !request.text.contains(LOOPBACK_SECRET),
            "the loopback secret went to {} for {:?}",
            request.endpoint,
            request.client_id
        );
        assert!(
            !elsewhere || !request.secret,
            "no client_secret outside the token endpoint: {request:?}"
        );
    }
    for output in &outputs {
        for secret in [DEVICE_SECRET, LOOPBACK_SECRET] {
            assert!(
                !output.everything().contains(secret),
                "a secret is in the output: {output}"
            );
        }
    }
    for dir in [env.person.dir.path(), env.world.repo.path()] {
        for (path, bytes) in files_under(dir) {
            for secret in [DEVICE_SECRET, LOOPBACK_SECRET] {
                assert!(!holds(&bytes, secret), "a secret is on disk in {path}");
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_secret_in_cache_toml_is_refused_without_quoting_it() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Flows::start().await;
    env.write_login(&format!(
        "client_id = \"{BROWSER}\"\nclient_secret = \"{DEVICE_SECRET}\"\n"
    ));
    let before = env.requests().len();
    let refused = env.login(&[], &[]).exits(2);
    assert!(
        refused
            .stderr
            .contains("the client secret comes from the server; remove it from cache.toml"),
        "{refused}"
    );
    assert!(!refused.everything().contains(DEVICE_SECRET), "{refused}");
    assert_eq!(env.requests().len(), before, "nothing was asked");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn approve_and_the_owner_vault_use_the_loopback_client_id() {
    use base64::Engine;
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Flows::start().await;
    env.set_flow("loopback", LOOPBACK, LOOPBACK_SECRET).await;
    env.write_login(&format!(
        "client_id = \"{BROWSER}\"\nloopback_client_id = \"{LOOPBACK}\"\n"
    ));

    let vault = env.owner.cli(&["owner", "vault"]).ok().json();
    assert_eq!(
        vault["client_id"], LOOPBACK,
        "the vault pins the id join tokens carry"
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
    let sealed = base64::engine::general_purpose::STANDARD
        .decode(got.json()["vault"].as_str().expect("vault"))
        .expect("base64");
    let document = open_vault(&sealed, vault["passphrase"].as_str().expect("passphrase"))
        .expect("the printed passphrase opens it");
    assert_eq!(document["client_id"], LOOPBACK);

    let joined = env.join(&[], &[]).ok().json();
    assert!(
        joined["request"]
            .as_str()
            .is_some_and(|id| id.starts_with("j_"))
    );
    let pass = env
        .owner
        .cli(&[
            "approve",
            "--admit",
            "groups=/staff",
            "--ca-file",
            &env.ca_file,
        ])
        .ok()
        .json();
    assert_eq!(
        pass["requests"][0]["decision"], "approved",
        "a join token of the loopback client passes the owner's check: {pass}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn login_and_join_take_an_audience_array_only_when_azp_names_their_client() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Flows::start().await;
    env.set_flow("device", DEVICE, DEVICE_SECRET).await;
    env.set_flow("loopback", LOOPBACK, LOOPBACK_SECRET).await;
    env.write_login(&format!(
        "client_id = \"{BROWSER}\"\ndevice_client_id = \"{DEVICE}\"\nloopback_client_id = \"{LOOPBACK}\"\n"
    ));
    let refusals = |own: &str| {
        [
            (
                "an aud array without azp, its client id first",
                json!({"aud": [own, BROWSER, "project-acme"], "azp": null}),
            ),
            (
                "an azp naming its client id, which aud does not hold",
                json!({"aud": [BROWSER, "project-acme"], "azp": own}),
            ),
            (
                "an aud array whose azp is another application of the project",
                json!({"azp": BROWSER}),
            ),
            (
                "its client id alone, azp naming another client",
                json!({"aud": own, "azp": BROWSER}),
            ),
            ("an aud that is a number", json!({"aud": 7})),
            (
                "an aud array with a member that is not a string",
                json!({"aud": [own, 7]}),
            ),
        ]
    };
    for (command, own) in [("login", DEVICE), ("join", LOOPBACK)] {
        for (what, changes) in refusals(own) {
            env.serve_project(changes);
            let before = env.exchanges();
            let refused = if command == "login" {
                env.login(&[], &[])
            } else {
                env.join(&[], &[])
            };
            assert_eq!(refused.code, 1, "{command}, {what}: {refused}");
            assert!(
                refused.stderr.contains("audience"),
                "{command}, {what}: {refused}"
            );
            assert_eq!(
                env.exchanges(),
                before,
                "{command}, {what}: the ID token never left the process"
            );
        }
    }

    env.serve_project(json!({}));
    let logged_in = env.login(&[], &[]).ok().json();
    assert_eq!(logged_in["logged_in"], true, "{logged_in}");
    assert_eq!(env.last_client("device").as_deref(), Some(DEVICE));
    let joined = env.join(&[], &[]).ok().json();
    assert!(
        joined["request"]
            .as_str()
            .is_some_and(|id| id.starts_with("j_")),
        "{joined}"
    );
    assert_eq!(env.last_client("authorize").as_deref(), Some(LOOPBACK));
    let pass = env
        .owner
        .cli(&[
            "approve",
            "--admit",
            "groups=/staff",
            "--ca-file",
            &env.ca_file,
        ])
        .ok()
        .json();
    assert_eq!(
        pass["requests"][0]["decision"], "approved",
        "the owner's check takes an aud array whose azp is the loopback client: {pass}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_administrator_sets_and_clears_a_flow_client_against_the_server() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Flows::start().await;
    let mut admin = Person::new("admin");
    admin.use_repo(env.world.repo.path());
    admin.use_token(&env.world.tenant_admin);
    let show = |who: &Person| who.cli(&["tenant", "sign-in", "show"]).ok().json();
    assert_eq!(
        show(&admin)["clients"]["device"],
        json!({"client_id": BROWSER, "state": "active", "pending_until": null, "secret_set": false}),
        "a flow without its own client id uses the sign-in's"
    );
    let wrong = admin.secret_file("wrong-secret", "fake-wrong-secret-of-the-cli-tests");
    let right = admin.secret_file("device-secret", DEVICE_SECRET);
    let ca = env.ca_file.clone();
    let set = |who: &Person, flow: &str, id: &str, extra: &[&str], env: &[(&str, &str)]| {
        let mut args = vec![
            "tenant",
            "sign-in",
            "client",
            "set",
            "--flow",
            flow,
            "--client-id",
            id,
            "--ca-file",
            &ca,
        ];
        args.extend_from_slice(extra);
        who.cli_with(&args, env)
    };
    let mut outputs = Vec::new();

    let refused = set(
        &admin,
        "device",
        DEVICE,
        &["--client-secret-file", &wrong.display().to_string()],
        &[],
    )
    .exits(1);
    assert!(
        refused.stderr.contains("nothing was sent"),
        "a secret the issuer refuses is not sent: {refused}"
    );
    assert_eq!(show(&admin)["clients"]["device"]["client_id"], BROWSER);
    outputs.push(refused);

    let done = set(
        &admin,
        "device",
        DEVICE,
        &["--client-secret-file", &right.display().to_string()],
        &[],
    )
    .ok();
    assert_eq!(done.json()["state"], "active", "{done}");
    assert_eq!(
        show(&admin)["clients"]["device"],
        json!({"client_id": DEVICE, "state": "active", "pending_until": null, "secret_set": true})
    );
    outputs.push(done);
    outputs.push(admin.text(&["tenant", "sign-in", "show"]).ok());

    let tokenless = set(&admin, "loopback", LOOPBACK, &["--pending"], &[]).exits(1);
    assert!(
        tokenless.stderr.contains("only a person who signs in"),
        "a tenant token cannot name a pending id: {tokenless}"
    );

    let session = env
        .world
        .server
        .api(
            "",
            "POST",
            "/v1/auth/oidc",
            Some(&json!({"tenant": env.world.tenant, "id_token": env.id_token(BROWSER)})),
        )
        .await;
    assert_eq!(session.status, 200, "{}", session.body);
    let mut person = Person::new("person-admin");
    person.use_repo(env.world.repo.path());
    person.use_token(session.json()["token"].as_str().expect("token"));
    let loopback_secret = person.secret_file("loopback-secret", LOOPBACK_SECRET);
    let secret_flag = loopback_secret.display().to_string();
    let pending = set(
        &person,
        "loopback",
        LOOPBACK,
        &["--client-secret-file", &secret_flag, "--pending"],
        &[],
    )
    .ok();
    assert_eq!(pending.json()["state"], "pending", "{pending}");
    let until = pending.json()["pending_until"].as_i64().expect("until");
    assert_eq!(
        show(&admin)["clients"]["loopback"],
        json!({"client_id": LOOPBACK, "state": "pending", "pending_until": until, "secret_set": true})
    );
    outputs.push(pending);

    let file = admin.cli(&["cache-toml"]).ok().json()["cache_toml"]
        .as_str()
        .expect("cache.toml")
        .to_owned();
    assert!(
        file.ends_with(&format!(
            "[login]\nissuer = \"{}\"\nclient_id = \"{BROWSER}\"\ndevice_client_id = \"{DEVICE}\"\nloopback_client_id = \"{LOOPBACK}\"\n",
            env.issuer
        )),
        "cache-toml pins each flow's own client id, a pending one too: {file}"
    );

    let browser = env.browser();
    let proven = set(
        &person,
        "loopback",
        LOOPBACK,
        &["--client-secret-file", &secret_flag],
        &[("BROWSER", &browser)],
    )
    .ok();
    assert_eq!(proven.json()["state"], "active", "{proven}");
    assert_eq!(show(&admin)["clients"]["loopback"]["state"], "active");
    outputs.push(proven);

    let cleared = admin
        .cli(&["tenant", "sign-in", "client", "clear", "--flow", "device"])
        .ok();
    assert_eq!(cleared.json()["cleared"], true);
    assert_eq!(
        show(&admin)["clients"]["device"],
        json!({"client_id": BROWSER, "state": "active", "pending_until": null, "secret_set": false}),
        "the flow uses the sign-in's client id again"
    );
    let file = admin.cli(&["cache-toml"]).ok().json()["cache_toml"]
        .as_str()
        .expect("cache.toml")
        .to_owned();
    assert!(
        !file.contains("device_client_id") && file.contains("loopback_client_id"),
        "a flow without its own client id gets no key: {file}"
    );

    for output in &outputs {
        for secret in [DEVICE_SECRET, LOOPBACK_SECRET] {
            assert!(!output.everything().contains(secret), "{output}");
        }
    }
    for request in env.requests() {
        if request.endpoint != "token" {
            assert!(
                !request.text.contains(DEVICE_SECRET) && !request.text.contains(LOOPBACK_SECRET),
                "a secret went to {}",
                request.endpoint
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_server_without_flow_clients_is_named_too_old() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Flows::start().await;
    let older = OlderServer::start(
        &env.world.server.public,
        vec![Canned {
            method: "GET",
            path: "/v1/tenant/sign-in".to_owned(),
            status: 200,
            body: json!({"issuer": env.issuer, "client_id": BROWSER, "required_claim": null})
                .to_string(),
        }],
    );
    let mut admin = Person::new("admin");
    admin.use_repo(env.world.repo.path());
    admin.use_token(&env.world.tenant_admin);
    let shown = admin
        .cli(&["tenant", "sign-in", "show", "--server", &older.url()])
        .ok()
        .json();
    assert_eq!(
        shown,
        json!({"issuer": env.issuer, "client_id": BROWSER, "required_claim": null}),
        "an older server's sign-in shows as it did"
    );
    let refused = admin
        .cli(&[
            "tenant",
            "sign-in",
            "client",
            "set",
            "--flow",
            "device",
            "--client-id",
            DEVICE,
            "--pending",
            "--server",
            &older.url(),
        ])
        .exits(1);
    assert!(refused.stderr.contains("too old"), "{refused}");
}

/// The JSON inside an invite.
fn invite_json(text: &str) -> Value {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text.trim().strip_prefix("oxc-invite:").expect("prefix"))
        .expect("base64");
    serde_json::from_slice(&bytes[..bytes.len() - 4]).expect("JSON")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_invite_with_flow_client_ids_round_trips_and_one_without_stays_as_it_was() {
    let owned = Owned::start().await;
    let invite = |extra: &[&str]| {
        let mut args = vec![
            "invite",
            "--name",
            "Codebase",
            "--issuer",
            "https://login.example.com",
            "--client-id",
            BROWSER,
        ];
        args.extend_from_slice(extra);
        owned.owner.cli(&args).ok().json()["invite"]
            .as_str()
            .expect("invite")
            .to_owned()
    };
    let text = invite(&[
        "--device-client-id",
        DEVICE,
        "--loopback-client-id",
        LOOPBACK,
    ]);
    let parsed = Invite::parse(&text).expect("an invite");
    assert_eq!(parsed.flow_client_id(SignInFlow::Device), Some(DEVICE));
    assert_eq!(parsed.flow_client_id(SignInFlow::Loopback), Some(LOOPBACK));
    assert_eq!(Invite::parse(&parsed.to_text()).expect("again"), parsed);
    assert!(
        parsed.cache_toml().ends_with(&format!(
            "[login]\nissuer = \"https://login.example.com\"\nclient_id = \"{BROWSER}\"\ndevice_client_id = \"{DEVICE}\"\nloopback_client_id = \"{LOOPBACK}\"\n"
        )),
        "{}",
        parsed.cache_toml()
    );
    let checkout = owned.world.checkout(&parsed.cache_toml());
    let mut reader = owned.member("reader", "reader", &["read"]).await;
    reader.use_repo(checkout.path());
    let status = reader.cli(&["status"]).ok().json();
    assert_eq!(
        status["principal"]["label"], "reader",
        "the invite's cache.toml with flow keys opens the cache: {status}"
    );

    let shared = invite(&["--device-client-id", BROWSER]);
    let wire = invite_json(&shared);
    assert!(
        wire.get("device_client_id").is_none() && wire.get("loopback_client_id").is_none(),
        "an id equal to client_id is not written, so older apps still open the invite: {wire}"
    );
    let plain = Invite::parse(&invite(&[])).expect("an invite without flow ids");
    assert_eq!(plain.flow_client_id(SignInFlow::Device), Some(BROWSER));
    assert_eq!(plain.flow_client_id(SignInFlow::Loopback), Some(BROWSER));
    assert_eq!(Invite::parse(&shared).expect("parse"), plain);
}
