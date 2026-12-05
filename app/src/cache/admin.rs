//! The operator side of the cache server's API (`/admin/v1`), with the app's scoped operator
//! token (`OXABL_OPERATOR_TOKEN`). The hosted service uses it to create an organization's tenant,
//! to read the tenants' usage, to suspend and delete the tenant of an organization it deletes, and
//! for billing: to set a tenant's limits, and to suspend and resume it. The operator console reads
//! the tenants, their usage and the server's health, and suspends, resumes and sets limits.

use std::fmt;

use laravel::http::Method;
use serde::{Deserialize, Serialize};

use super::client::{CacheClient, Limits, decode_json};
use super::error::Error;
use super::ids::TenantId;
use super::tenant::ClientSecret;
use crate::config::billing::PlanLimits;
use crate::config::mode::{AppMode, OperatorToken, ServerUrl};

/// The client of `/admin/v1`. It holds the operator token, which no page, prop, log or error
/// carries: `Debug` names only the server.
pub struct AdminClient {
    client: CacheClient,
    token: OperatorToken,
}

impl fmt::Debug for AdminClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AdminClient")
            .field("token", &self.token)
            .finish_non_exhaustive()
    }
}

/// Whether the app may create tenants: it needs `CACHE_SERVER_URL` and `OXABL_OPERATOR_TOKEN`.
/// Without either, provisioning says the service is not configured and nothing else changes.
#[derive(Debug)]
pub struct Provisioning(Option<AdminClient>);

impl Provisioning {
    pub fn from_mode(mode: &AppMode) -> Self {
        let client = match (&mode.cache_server_url, &mode.operator_token) {
            (Some(server), Some(token)) => Some(AdminClient::new(server, token.clone(), Limits::default())),
            _ => None,
        };

        Self(client)
    }

    pub fn client(&self) -> Option<&AdminClient> {
        self.0.as_ref()
    }
}

/// The proof that makes the new tenant's sign-in pair and its first administrator.
#[derive(Clone, Serialize)]
pub struct AdminProof {
    pub issuer: String,
    pub client_id: String,
    pub id_token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required_claim: Option<ClaimCondition>,
    /// The device and loopback flows' own client ids, which wait for the first administrator's
    /// first sign-in with each. Left out when neither flow has one.
    #[serde(skip_serializing_if = "NamedClients::is_empty")]
    pub clients: NamedClients,
}

/// `admin.clients`: a flow's own client id, with the installed-app secret the admin gave.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct NamedClients {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<NamedClient>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loopback: Option<NamedClient>,
}

impl NamedClients {
    pub fn is_empty(&self) -> bool {
        self.device.is_none() && self.loopback.is_none()
    }
}

/// One flow's client id and its secret. `Debug` hides the secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NamedClient {
    pub client_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<ClientSecret>,
}

impl fmt::Debug for AdminProof {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AdminProof")
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field("required_claim", &self.required_claim)
            .field("clients", &self.clients)
            .finish_non_exhaustive()
    }
}

/// A claim every token of a shared issuer must carry for this tenant, with its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClaimCondition {
    pub claim: String,
    pub value: String,
}

/// `POST /admin/v1/tenants` with `admin`, and the limits of the organization's plan. Without
/// limits (no plans configured) the server's defaults apply.
#[derive(Debug, Clone, Serialize)]
pub struct NewTenant {
    pub name: String,
    #[serde(flatten)]
    pub limits: Option<PlanLimits>,
    pub admin: AdminProof,
}

/// A tenant as the server answers it, on creation, in the list, or read alone.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CreatedTenant {
    pub id: TenantId,
    pub name: String,
    pub status: String,
    pub created_at: u64,
    /// When the tenant went from `active` to `suspended`, in Unix seconds; `None` while active.
    pub suspended_at: Option<i64>,
    /// The tenant's limits; `None` for no limit of that kind.
    pub hard_bytes: Option<u64>,
    pub egress_bytes: Option<u64>,
    pub rate: u32,
    pub burst: u32,
}

impl CreatedTenant {
    pub fn is_active(&self) -> bool {
        self.status == "active"
    }
}

/// The limits a tenant gets from `PUT /admin/v1/tenants/{t}/quota`. `None` for the stored bytes
/// or the egress is no limit of that kind; `null` is sent for it, as the server reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenantLimits {
    pub hard_bytes: Option<u64>,
    pub egress_bytes: Option<u64>,
    pub rate: u32,
    pub burst: u32,
}

impl From<&CreatedTenant> for TenantLimits {
    fn from(tenant: &CreatedTenant) -> Self {
        Self {
            hard_bytes: tenant.hard_bytes,
            egress_bytes: tenant.egress_bytes,
            rate: tenant.rate,
            burst: tenant.burst,
        }
    }
}

/// `GET /admin/v1/health`: the metadata store, the object store and whether this server leads
/// the garbage collection. A store that is down is a 503 whose message names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ServerHealth {
    pub metadata: String,
    pub store: String,
    pub gc_leader: bool,
}

/// One row of `GET /admin/v1/usage`: a tenant's metric of one cache, summed over the month.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UsageRow {
    pub tenant: TenantId,
    pub metric: String,
    pub value: u64,
}

#[derive(Deserialize)]
struct Listed {
    tenants: Vec<CreatedTenant>,
}

impl AdminClient {
    pub fn new(server: &ServerUrl, token: OperatorToken, limits: Limits) -> Self {
        Self {
            client: CacheClient::new(server, limits),
            token,
        }
    }

    /// Creates a tenant with its first administrator. The identical request again answers 200
    /// with the same tenant, so a caller may retry it.
    pub async fn create_tenant(&self, tenant: &NewTenant) -> Result<CreatedTenant, Error> {
        let request = self
            .client
            .admin_request(Method::POST, "/admin/v1/tenants", &self.token)
            .json(tenant);
        let answer = self.client.send(request, self.client.limits().response_bytes).await?;

        decode_json(&answer.body)
    }

    /// The tenant named `name`, from `GET /admin/v1/tenants` (it needs `tenants:read`; the route
    /// has no filter, so the list is read whole). Only an exact name matches, whatever the
    /// answer holds.
    pub async fn tenant_named(&self, name: &str) -> Result<Option<CreatedTenant>, Error> {
        Ok(self.tenants().await?.into_iter().find(|tenant| tenant.name == name))
    }

    /// Every tenant that is not deleted (`tenants:read`), as the server lists them.
    pub async fn tenants(&self) -> Result<Vec<CreatedTenant>, Error> {
        let request = self.client.admin_request(Method::GET, "/admin/v1/tenants", &self.token);
        let answer = self.client.send(request, self.client.limits().response_bytes).await?;
        let listed: Listed = decode_json(&answer.body)?;

        Ok(listed.tenants)
    }

    /// The server's health (`health`). A store that is down is a refusal with status 503.
    pub async fn health(&self) -> Result<ServerHealth, Error> {
        let request = self.client.admin_request(Method::GET, "/admin/v1/health", &self.token);
        let answer = self.client.send(request, self.client.limits().response_bytes).await?;

        decode_json(&answer.body)
    }

    /// One tenant (`tenants:read`). A deleted tenant is 404.
    pub async fn tenant(&self, tenant: &TenantId) -> Result<CreatedTenant, Error> {
        let path = format!("/admin/v1/tenants/{tenant}");
        let request = self.client.admin_request(Method::GET, &path, &self.token);
        let answer = self.client.send(request, self.client.limits().response_bytes).await?;

        decode_json(&answer.body)
    }

    /// Suspends a tenant (`tenants:write`). The server stamps `suspended_at` only when the tenant
    /// was active, so suspending it again keeps the first time.
    pub async fn suspend_tenant(&self, tenant: &TenantId) -> Result<CreatedTenant, Error> {
        let path = format!("/admin/v1/tenants/{tenant}");
        let request = self
            .client
            .admin_request(Method::PATCH, &path, &self.token)
            .json(serde_json::json!({ "status": "suspended" }));
        let answer = self.client.send(request, self.client.limits().response_bytes).await?;

        decode_json(&answer.body)
    }

    /// Resumes a suspended tenant (`tenants:write`). The server clears `suspended_at`.
    pub async fn resume_tenant(&self, tenant: &TenantId) -> Result<CreatedTenant, Error> {
        let path = format!("/admin/v1/tenants/{tenant}");
        let request = self
            .client
            .admin_request(Method::PATCH, &path, &self.token)
            .json(serde_json::json!({ "status": "active" }));
        let answer = self.client.send(request, self.client.limits().response_bytes).await?;

        decode_json(&answer.body)
    }

    /// Sets a tenant's limits (`tenants:write`), all four at once. A tenant over its new stored
    /// quota keeps its bytes; the server refuses writes until usage drops.
    pub async fn set_quota(&self, tenant: &TenantId, limits: &PlanLimits) -> Result<CreatedTenant, Error> {
        let path = format!("/admin/v1/tenants/{tenant}/quota");
        let request = self.client.admin_request(Method::PUT, &path, &self.token).json(limits);
        let answer = self.client.send(request, self.client.limits().response_bytes).await?;

        decode_json(&answer.body)
    }

    /// Sets a tenant's limits as an operator chose them (`tenants:write`); a `None` is no limit.
    pub async fn set_limits(&self, tenant: &TenantId, limits: &TenantLimits) -> Result<CreatedTenant, Error> {
        let path = format!("/admin/v1/tenants/{tenant}/quota");
        let request = self.client.admin_request(Method::PUT, &path, &self.token).json(limits);
        let answer = self.client.send(request, self.client.limits().response_bytes).await?;

        decode_json(&answer.body)
    }

    /// Deletes a tenant (`tenants:delete`): 202 when done. The server refuses a scoped token with
    /// 409 `delete_hold` until the tenant has been suspended for 30 days by its clock, and answers
    /// 404 for a tenant deleted already.
    pub async fn delete_tenant(&self, tenant: &TenantId) -> Result<(), Error> {
        let path = format!("/admin/v1/tenants/{tenant}");
        let request = self.client.admin_request(Method::DELETE, &path, &self.token);

        self.client
            .send(request, self.client.limits().response_bytes)
            .await
            .map(drop)
    }

    /// Every tenant's usage of `month` (`YYYY-MM`, UTC), one row per tenant, cache and metric
    /// (`usage`).
    pub async fn usage(&self, month: &str) -> Result<Vec<UsageRow>, Error> {
        #[derive(Deserialize)]
        struct Usage {
            usage: Vec<UsageRow>,
        }

        let request = self
            .client
            .admin_request(Method::GET, "/admin/v1/usage", &self.token)
            .query([("month", month)]);
        let answer = self.client.send(request, self.client.limits().response_bytes).await?;
        let usage: Usage = decode_json(&answer.body)?;

        Ok(usage.usage)
    }
}
