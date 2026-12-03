//! The configuration file as written. Every section rejects unknown keys, and no
//! secret has a field here: secrets are named by a `*_file` path or a `*_env` variable.

use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Raw {
    pub server: Server,
    pub tls: Option<Tls>,
    pub metadata: Metadata,
    pub store: Store,
    #[serde(default)]
    pub keys: Keys,
    #[serde(default)]
    pub gc: Gc,
    #[serde(default)]
    pub defaults: Defaults,
    #[serde(default)]
    pub oidc: Oidc,
    #[serde(default)]
    pub log: Log,
    pub dashboard: Option<Dashboard>,
    #[serde(default)]
    pub tenancy: Tenancy,
    #[serde(default)]
    pub notify: Notify,
    #[serde(default)]
    pub webhooks: Webhooks,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Server {
    pub listen: Option<String>,
    pub admin_listen: Option<String>,
    pub metrics_listen: Option<String>,
    pub public_url: Option<String>,
    pub url_lifetime: Option<String>,
    pub shutdown_timeout: Option<String>,
    #[serde(default)]
    pub admin_on_public: bool,
    pub metrics_token_env: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tls {
    pub cert_file: Option<String>,
    pub key_file: Option<String>,
    pub key_env: Option<String>,
    #[serde(default)]
    pub terminated_upstream: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Metadata {
    pub url: Option<String>,
    pub url_env: Option<String>,
    pub password_file: Option<String>,
    pub password_env: Option<String>,
    pub ca_file: Option<String>,
    pub max_connections: Option<usize>,
    pub statement_timeout: Option<String>,
    pub idle_in_transaction_timeout: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Store {
    pub kind: String,
    pub root: Option<String>,
    pub endpoint: Option<String>,
    pub region: Option<String>,
    pub bucket: Option<String>,
    pub prefix: Option<String>,
    pub path_style: Option<bool>,
    pub access_key_id_file: Option<String>,
    pub access_key_id_env: Option<String>,
    pub secret_access_key_file: Option<String>,
    pub secret_access_key_env: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Keys {
    pub url_key_file: Option<String>,
    pub url_key_env: Option<String>,
    pub claim_hash_key_file: Option<String>,
    pub claim_hash_key_env: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Gc {
    pub grace: Option<String>,
    pub lease: Option<String>,
    pub interval: Option<String>,
    pub compaction_live_ratio: Option<f64>,
    pub orphan_scan: Option<String>,
    pub batch: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Defaults {
    pub retention_days: Option<u32>,
    pub hard_quota: Option<String>,
    pub soft_quota_ratio: Option<f64>,
    pub rate: Option<u32>,
    pub burst: Option<u32>,
    pub max_caches: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Oidc {
    #[serde(default)]
    pub issuer_allowlist: Vec<String>,
    #[serde(default)]
    pub allowed_private_ranges: Vec<String>,
    #[serde(default)]
    pub dns_servers: Vec<String>,
    pub extra_ca_file: Option<String>,
    #[serde(default)]
    pub shared_issuers: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Log {
    pub level: Option<String>,
    pub format: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Dashboard {
    pub dir: String,
    #[serde(default)]
    pub connect_src: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tenancy {
    pub mode: Option<String>,
    pub name: Option<String>,
    pub admin_issuer: Option<String>,
    pub admin_claim: Option<String>,
    pub admin_value: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Notify {
    pub url: Option<String>,
    pub secret_file: Option<String>,
    pub secret_env: Option<String>,
    #[serde(default)]
    pub allowed_private_ranges: Vec<String>,
    #[serde(default)]
    pub dns_servers: Vec<String>,
    pub extra_ca_file: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Webhooks {
    #[serde(default)]
    pub allowed_private_ranges: Vec<String>,
    #[serde(default)]
    pub dns_servers: Vec<String>,
    pub extra_ca_file: Option<String>,
}
