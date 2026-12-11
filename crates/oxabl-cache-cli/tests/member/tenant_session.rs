//! Who may run the tenant commands: a stored login session of a tenant administrator, or an
//! admin token file; a member is told what is missing. No repository is needed when the
//! server and the tenant are named.

use std::sync::Arc;

use oxabl_cache_e2e::idp::device::Device;
use oxabl_cache_e2e::netns;
use serde_json::json;

use crate::approve::{ADDRESS, Joining, PREFIX};
use crate::support::person::Person;
use crate::support::recorder::Recorder;
use crate::support::session;

/// The client id the tenant's sign-in names in the tests that take the issuer from the server.
const SIGN_IN_CLIENT: &str = "3f2c1d4e-8a7b-4c6d-9e0f-1a2b3c4d5e6f";

impl Joining {
    /// A person whose sign-in at the issuer the tenant makes an administrator.
    async fn administrator_by_sign_in(&self) -> Person {
        let (dana, logged_in) = self.administrator_signing_in(None).await;
        let logged_in = logged_in.ok().json();
        assert_eq!(logged_in["logged_in"], true, "{logged_in}");
        dana
    }

    /// An administrator who has no repository and signs in with `--server` and `--tenant`
    /// only: the tenant names `SIGN_IN_CLIENT` for its sign-in, so the issuer and the client
    /// id can only come from the server. Returns the person and the outcome of their login.
    async fn administrator_signing_in_without_a_repository(
        &self,
    ) -> (Person, crate::support::cli::Output) {
        let put = self
            .world
            .server
            .api(
                &self.world.tenant_admin,
                "PUT",
                "/v1/tenant/sign-in",
                Some(&json!({
                    "issuer": self.issuer,
                    "client_id": SIGN_IN_CLIENT,
                    "id_token": self.proof(SIGN_IN_CLIENT, 0, json!({})),
                })),
            )
            .await;
        assert_eq!(put.status, 204, "{}", put.body);
        self.administrator_signing_in(Some(SIGN_IN_CLIENT)).await
    }

    async fn administrator_signing_in(
        &self,
        client: Option<&str>,
    ) -> (Person, crate::support::cli::Output) {
        let registered = self
            .world
            .server
            .api(
                &self.world.tenant_admin,
                "POST",
                "/v1/tenant/users",
                Some(&json!({"issuer": self.issuer, "subject": "dana", "label": "dana"})),
            )
            .await;
        assert_eq!(registered.status, 201, "{}", registered.body);
        let granted = self
            .world
            .server
            .api(
                &self.world.tenant_admin,
                "PUT",
                "/v1/tenant/grants",
                Some(&json!({
                    "principal": registered.json()["id"],
                    "scopes": ["tenant:admin"],
                })),
            )
            .await;
        assert_eq!(granted.status, 204, "{}", granted.body);
        self._idp.device(
            PREFIX,
            Device {
                client_id: client.map_or_else(
                    || format!("oxabl-cache:{}", self.world.tenant),
                    str::to_owned,
                ),
                key: Arc::clone(&self.key),
                subject: "dana".to_owned(),
                audience: client.map(str::to_owned),
                pending_polls: 0,
                slow_down: false,
                deny: false,
            },
        );
        let mut dana = Person::new("dana");
        let output = match client {
            None => {
                dana.use_repo(self.world.repo.path());
                dana.cli(&["login", "--ca-file", &self.ca_file])
            }
            Some(_) => dana.cli(&[
                "login",
                "--server",
                &self.world.url(),
                "--tenant",
                &self.world.tenant,
                "--ca-file",
                &self.ca_file,
            ]),
        };
        (dana, output)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_administrator_signed_in_with_a_device_code_runs_tenant_commands_and_a_member_does_not()
{
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let dana = env.administrator_by_sign_in().await;
    let listed = dana.cli(&["tenant", "issuer", "list"]).ok().json();
    assert_eq!(listed["issuers"][0]["issuer"], env.issuer, "{listed}");

    let (alice, filed) = env.join("alice", "/oxabl-readers").await;
    assert_eq!(filed.status, 201, "{}", filed.body);
    let refused = alice.cli(&["tenant", "issuer", "list"]).exits(1);
    assert!(
        refused.stderr.contains("tenant:admin") && refused.stderr.contains("oxabl-cache login"),
        "a member's session is told how to get an administrator's: {}",
        refused.stderr
    );

    let admin = env.admin();
    let admin_file = admin.token_file.clone().expect("admin token file");
    let overridden = alice
        .cli(&[
            "tenant",
            "issuer",
            "list",
            "--admin-token-file",
            &admin_file.display().to_string(),
        ])
        .ok()
        .json();
    assert_eq!(overridden["issuers"][0]["issuer"], env.issuer);
    let wrong = alice
        .cli(&[
            "tenant",
            "issuer",
            "list",
            "--admin-token-file",
            &alice
                .token_file
                .clone()
                .expect("token file")
                .display()
                .to_string(),
        ])
        .exits(1);
    assert!(
        wrong.stderr.contains("admin token") && wrong.stderr.contains("tenant:admin"),
        "{}",
        wrong.stderr
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tenant_commands_need_a_credential_and_a_tenant_but_no_repository() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let mut admin = env.admin();
    let nobody = Person::new("nobody");
    let none = nobody.cli(&["tenant", "issuer", "list"]).exits(2);
    assert!(none.stderr.contains(".oxabl/cache.toml"), "{}", none.stderr);
    assert!(none.stderr.contains("--tenant"), "{}", none.stderr);

    let server = env.world.url();
    let tenant = env.world.tenant.clone();
    let credentialless = nobody
        .cli(&[
            "tenant", "issuer", "list", "--server", &server, "--tenant", &tenant,
        ])
        .exits(2);
    assert!(
        credentialless.stderr.contains("no credentials"),
        "{}",
        credentialless.stderr
    );

    admin.repo = None;
    let listed = admin
        .cli(&[
            "tenant", "issuer", "list", "--server", &server, "--tenant", &tenant,
        ])
        .ok()
        .json();
    assert_eq!(listed["issuers"][0]["issuer"], env.issuer, "{listed}");

    let other = "t_00000000000000000000000000";
    let elsewhere = admin
        .cli(&[
            "tenant", "issuer", "list", "--server", &server, "--tenant", other,
        ])
        .exits(1);
    assert!(
        elsewhere.stderr.contains("another tenant"),
        "{}",
        elsewhere.stderr
    );
    let bad = admin
        .cli(&[
            "tenant", "issuer", "list", "--server", &server, "--tenant", "acme",
        ])
        .exits(2);
    assert!(bad.stderr.contains("tenant id"), "{}", bad.stderr);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_administrator_with_no_repository_signs_in_with_a_server_and_a_tenant_and_signs_out_again()
 {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let (dana, login) = env.administrator_signing_in_without_a_repository().await;
    assert!(dana.repo.is_none());
    let login = login.ok();
    let note = format!(
        "the ID token goes to {} (from --server), signed by the issuer {} (from the login-config of {})",
        env.world.url(),
        env.issuer,
        env.world.url()
    );
    assert!(
        login.stderr.contains(&note) && login.stderr.contains("check the address"),
        "the person is told which server receives the token and where it and the issuer came from:\n{}",
        login.stderr
    );
    assert_eq!(login.json()["logged_in"], true);
    let asked = env._idp.device_requests(PREFIX);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].contains(&format!("client_id={SIGN_IN_CLIENT}")),
        "the client id is the one the server names: {}",
        asked[0]
    );
    let session = session::file(&dana.state, &env.world.url(), &env.world.tenant)
        .expect("the session is stored for the server and the tenant");

    let server = env.world.url();
    let tenant = env.world.tenant.clone();
    let flags = ["--server", &server, "--tenant", &tenant];
    let run = |head: &[&str]| dana.cli(&[head, &flags[..]].concat());
    let listed = run(&["tenant", "issuer", "list"]).ok().json();
    assert_eq!(
        listed["issuers"][0]["issuer"], env.issuer,
        "the stored session runs a tenant command: {listed}"
    );

    let out = run(&["logout"]).ok().json();
    assert_eq!(
        (out["removed"].as_bool(), out["revoked"].as_bool()),
        (Some(true), Some(true))
    );
    assert!(!session.exists(), "the session file is deleted");
    let after = run(&["tenant", "issuer", "list"]).exits(2);
    assert!(after.stderr.contains("no credentials"), "{}", after.stderr);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn login_and_logout_with_no_repository_name_the_flag_they_miss() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let nobody = Person::new("nobody");
    let server = env.world.url();
    let tenant = env.world.tenant.clone();
    for (args, named) in [
        (vec!["login"], "--server and --tenant"),
        (vec!["login", "--server", &server], "--tenant"),
        (vec!["login", "--tenant", &tenant], "--server"),
        (vec!["logout", "--server", &server], "--tenant"),
        (vec!["logout"], "--server and --tenant"),
    ] {
        let refused = nobody.cli(&args).exits(2);
        assert!(
            refused.stderr.contains(named) && refused.stderr.contains(".oxabl/cache.toml"),
            "{args:?} must name {named}: {}",
            refused.stderr
        );
    }
    let bad = nobody
        .cli(&["login", "--server", &server, "--tenant", "acme"])
        .exits(2);
    assert!(bad.stderr.contains("tenant id"), "{}", bad.stderr);
    assert!(
        env._idp.device_requests(PREFIX).is_empty(),
        "nothing was asked of the identity provider"
    );
    assert!(!nobody.state.join("session").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_no_repository_a_session_goes_only_to_the_server_it_was_opened_at() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let (dana, login) = env.administrator_signing_in_without_a_repository().await;
    login.ok();
    let server = env.world.url();
    let tenant = env.world.tenant.clone();
    let stored = session::file(&dana.state, &server, &tenant).expect("a session at the server");
    let other = Recorder::start();
    let elsewhere = other.url();

    let out = dana
        .cli(&["logout", "--server", &elsewhere, "--tenant", &tenant])
        .ok()
        .json();
    assert_eq!(out["removed"], false, "the other server has no session");
    let refused = dana
        .cli(&[
            "tenant", "issuer", "list", "--server", &elsewhere, "--tenant", &tenant,
        ])
        .exits(2);
    assert!(
        refused.stderr.contains("no credentials"),
        "{}",
        refused.stderr
    );
    assert!(
        !other.saw_a_credential(),
        "the other server received no bearer: {:?}",
        other.heads()
    );
    assert!(stored.exists(), "the session of the first server stays");

    let port = server.rsplit_once(':').expect("a port").1;
    let lookalike = format!("http://127.0.0.1/{port}");
    let out = dana
        .cli(&["logout", "--server", &lookalike, "--tenant", &tenant])
        .ok()
        .json();
    assert_eq!(
        out["removed"], false,
        "a server whose address differs only in punctuation is another server"
    );
    assert!(stored.exists());

    let empty = dana
        .cli_with(
            &["logout", "--tenant", &tenant],
            &[("OXABL_CACHE_SERVER", "")],
        )
        .exits(2);
    assert!(
        empty.stderr.contains("pass --server") && !empty.stderr.contains("not a URL"),
        "an empty OXABL_CACHE_SERVER is unset: {}",
        empty.stderr
    );
    let listed = dana
        .cli_with(
            &["tenant", "issuer", "list", "--tenant", &tenant],
            &[("OXABL_CACHE_SERVER", &server)],
        )
        .ok()
        .json();
    assert_eq!(
        listed["issuers"][0]["issuer"], env.issuer,
        "the session still opens the first server: {listed}"
    );
    let out = dana
        .cli_with(
            &["logout", "--tenant", &tenant],
            &[("OXABL_CACHE_SERVER", &server)],
        )
        .ok()
        .json();
    assert_eq!(
        (out["removed"].as_bool(), out["revoked"].as_bool()),
        (Some(true), Some(true)),
        "OXABL_CACHE_SERVER names the server of a logout with no repository"
    );
    assert!(!stored.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_servers_whose_addresses_differ_only_in_punctuation_keep_a_session_each() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let (dana, login) = env.administrator_signing_in_without_a_repository().await;
    login.ok();
    let server = env.world.url();
    let tenant = env.world.tenant.clone();
    let (host, port) = server
        .trim_start_matches("http://")
        .rsplit_once(':')
        .expect("a port");
    let lookalike_url = format!("http://{host}/{port}");
    let token = "lookalike-session-token-fake";
    let lookalike = Recorder::opening_sessions(&format!("{host}:80"), &lookalike_url, token);
    let at_lookalike = |dana: &Person| {
        dana.cli(&[
            "login",
            "--server",
            &lookalike_url,
            "--tenant",
            &tenant,
            "--issuer",
            &env.issuer,
            "--client-id",
            SIGN_IN_CLIENT,
            "--ca-file",
            &env.ca_file,
        ])
    };

    let out = at_lookalike(&dana).ok().json();
    assert_eq!(out["logged_in"], true, "{out}");
    assert!(
        lookalike
            .heads()
            .iter()
            .any(|head| head.contains("/v1/auth/oidc")),
        "the lookalike opened the session: {:?}",
        lookalike.heads()
    );
    let first = session::file(&dana.state, &server, &tenant).expect("the first server's session");
    let second =
        session::file(&dana.state, &lookalike_url, &tenant).expect("the lookalike's session");
    assert_ne!(first, second, "two servers, two session files");
    let listed = dana
        .cli(&[
            "tenant", "issuer", "list", "--server", &server, "--tenant", &tenant,
        ])
        .ok()
        .json();
    assert_eq!(
        listed["issuers"][0]["issuer"], env.issuer,
        "the first server's session survives the lookalike's login: {listed}"
    );

    // A file of the lookalike's name that records another server is a name collision: the
    // login refuses to replace it.
    let recorded = std::fs::read_to_string(&second).expect("session file");
    let collided = recorded.replace(&lookalike_url, "http://elsewhere.example.test");
    assert_ne!(collided, recorded);
    std::fs::write(&second, &collided).expect("session file");
    let refused = at_lookalike(&dana).exits(1);
    assert_eq!(
        std::fs::read_to_string(&second).expect("session file"),
        collided,
        "the other server's session is kept: {}",
        refused.stderr
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_with_no_repository_names_the_variable_that_chose_the_server() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let (dana, login) = env.administrator_signing_in_without_a_repository().await;
    login.ok();
    let server = env.world.url();
    let again = dana
        .cli_with(
            &[
                "login",
                "--tenant",
                &env.world.tenant,
                "--issuer",
                &env.issuer,
                "--ca-file",
                &env.ca_file,
            ],
            &[("OXABL_CACHE_SERVER", &server)],
        )
        .ok();
    let note = format!(
        "the ID token goes to {server} (from OXABL_CACHE_SERVER), signed by the issuer {} (from --issuer)",
        env.issuer
    );
    assert!(again.stderr.contains(&note), "{}", again.stderr);
}
