use oxabl_cache_e2e::cache_server::{CacheServer, Reply, Tenant};
use oxabl_cache_e2e::fake_dns::FakeDns;
use oxabl_cache_e2e::idp::ca::TestCa;
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::idp::server::{Decoy, Idp};
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::workdir::TestDir;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;

pub const PUBLIC: &str = "10.99.0.10";
pub const PRIVATE: &str = "10.0.0.5";
pub const DECOYS: [&str; 6] = [
    "127.0.0.1",
    "172.16.0.1",
    "192.168.1.1",
    "100.64.0.1",
    "169.254.169.254",
    PRIVATE,
];
pub const ADDRESSES: [&str; 6] = [
    PUBLIC,
    "172.16.0.1",
    "192.168.1.1",
    "100.64.0.1",
    "169.254.169.254",
    PRIVATE,
];

pub const REPOSITORY: &str = "acme/widgets";
pub const REPOSITORY_ID: &str = "918273645";

pub fn key(alg: Alg, kid: &str) -> Arc<SigningKey> {
    Arc::new(SigningKey::generate(alg, kid))
}

/// A tenant on a running server, with a fake IdP at `PUBLIC` and a decoy at `PRIVATE`.
pub struct Env {
    pub dns: FakeDns,
    pub idp: Idp,
    pub decoys: Vec<Decoy>,
    pub server: CacheServer,
    pub tenant: Tenant,
    _ca_dir: TestDir,
}

impl Env {
    pub async fn start() -> Self {
        Self::with("").await
    }

    /// `extra` is added to the `[oidc]` section.
    pub async fn with(extra: &str) -> Self {
        Self::with_environment(extra, &[]).await
    }

    /// [`Self::with`], with `environment` added to the server's.
    pub async fn with_environment(extra: &str, environment: &[(String, String)]) -> Self {
        let ca = TestCa::new();
        let ca_dir = TestDir::new("ca").expect("ca dir");
        let ca_file = ca_dir.path().join("ca.pem");
        std::fs::write(&ca_file, ca.pem()).expect("ca file");
        let dns = FakeDns::start("127.0.0.1:0".parse().expect("addr")).await;
        for name in ["idp.test", "rebind.test"] {
            dns.set(name, PUBLIC);
        }
        dns.set("private.test", PRIVATE);
        let at = |host: &str| -> SocketAddr { format!("{host}:443").parse().expect("addr") };
        let idp = Idp::start(at(PUBLIC), &ca, &["idp.test", "rebind.test"]).await;
        let mut decoys = Vec::new();
        for host in DECOYS {
            decoys.push(Decoy::start(at(host)).await);
        }
        decoys.push(Decoy::start("[::1]:443".parse().expect("addr")).await);
        let server = CacheServer::start_with(
            crate::BACKEND,
            &format!(
                "allowed_private_ranges = [\"{PUBLIC}/32\"]\ndns_servers = [\"{}\"]\nextra_ca_file = \"{}\"\n{extra}",
                dns.addr,
                ca_file.display()
            ),
            environment,
        )
        .await;
        let tenant = server.tenant("acme").await;
        Self {
            dns,
            idp,
            decoys,
            server,
            tenant,
            _ca_dir: ca_dir,
        }
    }

    /// An HTTP client of the fake identity provider at `idp.test`, trusting its test CA.
    pub fn idp_http(&self) -> reqwest::Client {
        let pem = std::fs::read(self._ca_dir.path().join("ca.pem")).expect("ca file");
        reqwest::Client::builder()
            .no_proxy()
            .add_root_certificate(reqwest::Certificate::from_pem(&pem).expect("ca"))
            .resolve("idp.test", format!("{PUBLIC}:443").parse().expect("addr"))
            .build()
            .expect("client")
    }

    /// Connections the listeners on addresses no fetch may reach have received.
    pub fn decoy_connections(&self) -> usize {
        self.decoys.iter().map(Decoy::connections).sum()
    }

    pub async fn admin(&self, method: &str, path: &str, body: Option<&Value>) -> Reply {
        self.server
            .api(&self.tenant.admin, method, path, body)
            .await
    }

    pub async fn register(&self, issuer: &str, shape: &str, id_claims: &[&str]) -> Reply {
        self.admin(
            "POST",
            "/v1/tenant/oidc/issuers",
            Some(&json!({"issuer": issuer, "shape": shape, "id_claims": id_claims})),
        )
        .await
    }

    pub async fn policy(&self, name: &str, issuer: &str, claims: Value, scopes: &[&str]) -> Reply {
        self.admin(
            "POST",
            "/v1/tenant/oidc/policies",
            Some(&json!({
                "name": name,
                "issuer": issuer,
                "claims": claims,
                "grants": [{"cache": self.tenant.cache, "scopes": scopes}],
            })),
        )
        .await
    }

    /// `PUT /v1/tenant/sign-in` with `admin`'s token.
    pub async fn set_sign_in(
        &self,
        admin: &str,
        issuer: &str,
        client_id: &str,
        id_token: &str,
    ) -> Reply {
        let body = json!({"issuer": issuer, "client_id": client_id, "id_token": id_token});
        self.server
            .api(admin, "PUT", "/v1/tenant/sign-in", Some(&body))
            .await
    }

    pub async fn exchange_for(&self, tenant: &str, id_token: &str) -> Reply {
        self.server
            .api(
                "",
                "POST",
                "/v1/auth/oidc",
                Some(&json!({"tenant": tenant, "id_token": id_token})),
            )
            .await
    }

    pub async fn exchange(&self, id_token: &str) -> Reply {
        self.exchange_for(&self.tenant.id, id_token).await
    }

    /// Registers the GitHub-shaped issuer at `prefix` with `key` and a writer policy.
    pub async fn github_writer(&self, prefix: &str, key: Arc<SigningKey>) -> String {
        let issuer = format!("https://idp.test{prefix}");
        self.idp.publish(prefix, vec![key]);
        let registered = self.register(&issuer, "github", &[]).await;
        assert_eq!(registered.status, 201, "{}", registered.body);
        let policy = self
            .policy(
                "writer",
                &issuer,
                json!({
                    "repository_id": REPOSITORY_ID,
                    "ref": "refs/heads/main",
                    "environment": "cache-writer",
                }),
                &["read", "write:trusted"],
            )
            .await;
        assert_eq!(policy.status, 201, "{}", policy.body);
        issuer
    }
}

pub fn error_code(reply: &Reply) -> String {
    reply.json()["error"]["code"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

pub fn token_of(reply: &Reply) -> String {
    reply.json()["token"].as_str().expect("token").to_owned()
}

/// A fresh ID token of `issuer` for `audience` with a `jti` of its own: the proof a
/// sign-in change needs.
pub fn proof(key: &SigningKey, issuer: &str, audience: &str) -> String {
    let mut claims = tokens::generic(issuer, audience, "admin-person");
    claims["jti"] = json!(oxabl_cache_e2e::random::hex(16));
    tokens::sign(key, &claims)
}

pub fn conflict_reason(reply: &Reply) -> String {
    reply.json()["error"]["reason"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}
