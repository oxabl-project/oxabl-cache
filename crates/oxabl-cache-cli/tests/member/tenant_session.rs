//! Who may run the tenant commands: a stored login session of a tenant administrator, or an
//! admin token file; a member is told what is missing. No repository is needed when the
//! server and the tenant are named.

use std::sync::Arc;

use oxabl_cache_e2e::idp::device::Device;
use oxabl_cache_e2e::netns;
use serde_json::json;

use crate::approve::{ADDRESS, Joining, PREFIX};
use crate::support::person::Person;

impl Joining {
    /// A person whose sign-in at the issuer the tenant makes an administrator.
    async fn administrator_by_sign_in(&self) -> Person {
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
                client_id: format!("oxabl-cache:{}", self.world.tenant),
                key: Arc::clone(&self.key),
                subject: "dana".to_owned(),
                audience: None,
                pending_polls: 0,
                slow_down: false,
                deny: false,
            },
        );
        let mut dana = Person::new("dana");
        dana.use_repo(self.world.repo.path());
        let logged_in = dana.cli(&["login", "--ca-file", &self.ca_file]).ok().json();
        assert_eq!(logged_in["logged_in"], true, "{logged_in}");
        dana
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
