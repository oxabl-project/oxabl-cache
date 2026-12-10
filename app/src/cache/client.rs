use std::time::Duration;

use laravel::http::Method;
use laravel::http::client::{self as http, Client, PendingRequest, reqwest};
use laravel::stream::TryStreamExt;
use laravel::task;
use serde::de::DeserializeOwned;
use serde_json::json;

use super::error::{Error, Refusal};
use super::ids::{CacheId, JoinRequestId, OwnerKey, SessionToken, TenantId};
use super::owner::{JoinBatch, JoinDecision, ROSTER_BYTES_MAX, Roster, StoredVault, VaultWritten, etag_version};
use super::protocol::{CacheInfo, Flow, LoginConfig, Me, NewSession};
use super::tenant::{
    AccessPolicy, AdminCache, ApiToken, FlowSet, Issuer, NewAccessPolicy, NewFlowClient, NewSignIn, PrincipalGrant,
    SavedPolicy, SignInIssuer, User, WorkloadPolicy,
};
use crate::config::mode::{OperatorToken, ServerUrl};

const BINARY: &str = "application/vnd.oxabl-cache.v1";

/// How long a call may take and how much it may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// From the start of the call to the last byte of the answer.
    pub timeout: Duration,
    pub connect_timeout: Duration,
    pub response_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(15),
            connect_timeout: Duration::from_secs(5),
            response_bytes: 4 * 1024 * 1024,
        }
    }
}

/// The typed client of the cache server's `/v1` API. It holds no credential: each call takes the
/// member's session token, so one client serves every member.
pub struct CacheClient {
    http: Client,
    base: String,
    limits: Limits,
}

impl CacheClient {
    pub fn new(server: &ServerUrl, limits: Limits) -> Self {
        let http = Client::new()
            .timeout(limits.timeout)
            .connect_timeout(limits.connect_timeout)
            .user_agent(concat!("oxabl-cache-app/", env!("CARGO_PKG_VERSION")))
            // A redirect would carry the member's token to an address the server did not name...
            .configure_transport(|transport| transport.redirect(reqwest::redirect::Policy::none()));

        Self {
            http,
            base: server.origin().to_owned(),
            limits,
        }
    }

    pub async fn login_config(&self, tenant: Option<&TenantId>) -> Result<LoginConfig, Error> {
        let mut request = self.request(Method::GET, "/v1/auth/login-config", None);
        if let Some(tenant) = tenant {
            request = request.query([("tenant", tenant.as_str())]);
        }

        self.json(request).await
    }

    /// Exchanges an ID token for a session. Without `tenant`, a single-tenant server answers for its own.
    pub async fn exchange(&self, tenant: Option<&TenantId>, id_token: &str) -> Result<NewSession, Error> {
        let body = match tenant {
            Some(tenant) => json!({ "tenant": tenant, "id_token": id_token }),
            None => json!({ "id_token": id_token }),
        };

        self.json(self.request(Method::POST, "/v1/auth/oidc", None).json(body))
            .await
    }

    pub async fn sign_out(&self, token: &SessionToken) -> Result<(), Error> {
        self.empty(self.request(Method::DELETE, "/v1/auth/session", Some(token)))
            .await
    }

    pub async fn me(&self, token: &SessionToken) -> Result<Me, Error> {
        self.json(self.request(Method::GET, "/v1/me", Some(token))).await
    }

    pub async fn cache(&self, token: &SessionToken, cache: &CacheId) -> Result<CacheInfo, Error> {
        self.json(self.request(Method::GET, &format!("/v1/caches/{cache}"), Some(token)))
            .await
    }

    pub async fn tenant_caches(&self, token: &SessionToken) -> Result<Vec<AdminCache>, Error> {
        self.list(self.request(Method::GET, "/v1/tenant/caches", Some(token)), "caches")
            .await
    }

    /// Creates a cache with one owner key, which a tenant admin may do. The server picks the id.
    pub async fn create_cache(
        &self,
        token: &SessionToken,
        display_name: &str,
        owner_key: &OwnerKey,
    ) -> Result<CacheId, Error> {
        #[derive(serde::Deserialize)]
        struct Created {
            id: CacheId,
        }

        let body = json!({ "display_name": display_name, "owner_keys": [owner_key] });
        let created: Created = self
            .json(self.request(Method::POST, "/v1/tenant/caches", Some(token)).json(body))
            .await?;

        Ok(created.id)
    }

    /// Sets the cache's own hard quota, at most the tenant's (400 otherwise), or with `None` clears
    /// it so the cache follows the tenant's. A tenant admin may do this.
    pub async fn set_cache_quota(
        &self,
        token: &SessionToken,
        cache: &CacheId,
        own_hard_bytes: Option<u64>,
    ) -> Result<AdminCache, Error> {
        let path = format!("/v1/tenant/caches/{cache}/quota");
        let request = self.request(Method::PUT, &path, Some(token));

        self.json(request.json(json!({ "hard_bytes": own_hard_bytes }))).await
    }

    /// Sets one principal's standing scopes on one cache, which a tenant admin may do. A session
    /// keeps the grants it was opened with, so the principal holds them from its next sign-in.
    pub async fn put_grant(
        &self,
        token: &SessionToken,
        principal: &str,
        cache: &CacheId,
        scopes: &[&str],
    ) -> Result<(), Error> {
        let body = json!({ "principal": principal, "cache": cache, "scopes": scopes });

        self.empty(self.request(Method::PUT, "/v1/tenant/grants", Some(token)).json(body))
            .await
    }

    pub async fn owner_keys(&self, token: &SessionToken, cache: &CacheId) -> Result<Vec<OwnerKey>, Error> {
        let path = format!("/v1/tenant/caches/{cache}/owner-keys");

        self.list(self.request(Method::GET, &path, Some(token)), "owner_keys")
            .await
    }

    /// Replaces the owner keys of a cache, which a tenant admin may do.
    pub async fn put_owner_keys(&self, token: &SessionToken, cache: &CacheId, keys: &[OwnerKey]) -> Result<(), Error> {
        let path = format!("/v1/tenant/caches/{cache}/owner-keys");
        let request = self.request(Method::PUT, &path, Some(token));

        self.empty(request.json(json!({ "owner_keys": keys }))).await
    }

    pub async fn tokens(&self, token: &SessionToken) -> Result<Vec<ApiToken>, Error> {
        self.list(self.request(Method::GET, "/v1/tenant/tokens", Some(token)), "tokens")
            .await
    }

    pub async fn users(&self, token: &SessionToken) -> Result<Vec<User>, Error> {
        self.list(self.request(Method::GET, "/v1/tenant/users", Some(token)), "users")
            .await
    }

    pub async fn grants(&self, token: &SessionToken) -> Result<Vec<PrincipalGrant>, Error> {
        self.list(self.request(Method::GET, "/v1/tenant/grants", Some(token)), "grants")
            .await
    }

    pub async fn issuers(&self, token: &SessionToken) -> Result<Vec<Issuer>, Error> {
        self.list(
            self.request(Method::GET, "/v1/tenant/oidc/issuers", Some(token)),
            "issuers",
        )
        .await
    }

    pub async fn workload_policies(&self, token: &SessionToken) -> Result<Vec<WorkloadPolicy>, Error> {
        self.list(
            self.request(Method::GET, "/v1/tenant/oidc/policies", Some(token)),
            "policies",
        )
        .await
    }

    pub async fn sign_in(&self, token: &SessionToken) -> Result<SignInIssuer, Error> {
        self.json(self.request(Method::GET, "/v1/tenant/sign-in", Some(token)))
            .await
    }

    /// Sets the pair people sign in with. A pair another tenant holds or has reserved answers
    /// 409 `audience_held`; a proof the server does not accept answers 403.
    pub async fn set_sign_in(&self, token: &SessionToken, sign_in: &NewSignIn) -> Result<(), Error> {
        let request = self.request(Method::PUT, "/v1/tenant/sign-in", Some(token));

        self.empty(request.json(sign_in)).await
    }

    pub async fn clear_sign_in(&self, token: &SessionToken) -> Result<(), Error> {
        self.empty(self.request(Method::DELETE, "/v1/tenant/sign-in", Some(token)))
            .await
    }

    /// Names the device or loopback flow's own client id without a proof: it waits for the naming
    /// admin's first sign-in with it (202), or the server takes it at once (204) when the tenant
    /// holds it already or only the secret changed. 409 `audience_held` when another tenant holds
    /// or reserved it.
    pub async fn set_flow_client(
        &self,
        token: &SessionToken,
        flow: Flow,
        client: &NewFlowClient,
    ) -> Result<FlowSet, Error> {
        #[derive(serde::Deserialize)]
        struct Pending {
            pending_until: u64,
        }

        let path = format!("/v1/tenant/sign-in/clients/{}", flow.as_str());
        let request = self.request(Method::PUT, &path, Some(token)).json(client);
        let answer = self.send(request, self.limits.response_bytes).await?;
        if answer.status != 202 {
            return Ok(FlowSet::Done);
        }
        let pending: Pending = decode_json(&answer.body)?;

        Ok(FlowSet::Pending {
            pending_until: pending.pending_until,
        })
    }

    /// Clears the flow's own client id: the flow uses the sign-in's again, and the server keeps the
    /// id reserved for the tenant for 14 days.
    pub async fn clear_flow_client(&self, token: &SessionToken, flow: Flow) -> Result<(), Error> {
        let path = format!("/v1/tenant/sign-in/clients/{}", flow.as_str());

        self.empty(self.request(Method::DELETE, &path, Some(token))).await
    }

    pub async fn access_policies(&self, token: &SessionToken) -> Result<Vec<AccessPolicy>, Error> {
        let request = self.request(Method::GET, "/v1/tenant/access-policies", Some(token));

        self.list(request, "policies").await
    }

    pub async fn create_access_policy(
        &self,
        token: &SessionToken,
        policy: &NewAccessPolicy,
    ) -> Result<SavedPolicy, Error> {
        #[derive(serde::Deserialize)]
        struct Saved {
            name: String,
        }

        let request = self.request(Method::POST, "/v1/tenant/access-policies", Some(token));
        let answer = self.send(request.json(policy), self.limits.response_bytes).await?;
        let saved: Saved = decode_json(&answer.body)?;

        Ok(SavedPolicy {
            name: saved.name,
            created: answer.status == 201,
        })
    }

    pub async fn delete_access_policy(&self, token: &SessionToken, name: &str) -> Result<(), Error> {
        let request = self.request(Method::DELETE, "/v1/tenant/access-policies", Some(token));

        self.empty(request.json(json!({ "name": name }))).await
    }

    pub async fn vault(&self, token: &SessionToken, cache: &CacheId) -> Result<StoredVault, Error> {
        let request = self.request(Method::GET, &format!("/v1/caches/{cache}/vault"), Some(token));
        let answer = self.send(request, self.limits.response_bytes).await?;

        StoredVault::decode(&answer.body)
    }

    /// Stores the next vault version: the stored version plus one, or 1 when there is none.
    pub async fn put_vault(
        &self,
        token: &SessionToken,
        cache: &CacheId,
        version: u64,
        sealed: &[u8],
    ) -> Result<VaultWritten, Error> {
        use base64::Engine as _;

        let body = json!({ "version": version, "vault": base64::engine::general_purpose::STANDARD.encode(sealed) });
        let request = self.request(Method::PUT, &format!("/v1/caches/{cache}/vault"), Some(token));

        self.json(request.json(body)).await
    }

    /// The pending join requests, oldest first, with their ID tokens kept for the owner worker only.
    pub async fn join_requests(&self, token: &SessionToken, cache: &CacheId) -> Result<JoinBatch, Error> {
        let path = format!("/v1/caches/{cache}/join-requests");
        let answer = self
            .send(
                self.request(Method::GET, &path, Some(token)),
                self.limits.response_bytes,
            )
            .await?;

        JoinBatch::decode(&answer.body)
    }

    pub async fn decide_join_request(
        &self,
        token: &SessionToken,
        cache: &CacheId,
        request: &JoinRequestId,
        decision: JoinDecision,
    ) -> Result<(), Error> {
        let path = format!("/v1/caches/{cache}/join-requests/{request}/state");
        let request = self.request(Method::POST, &path, Some(token));

        self.empty(request.json(json!({ "state": decision }))).await
    }

    pub async fn roster(&self, token: &SessionToken, cache: &CacheId) -> Result<Roster, Error> {
        let request = self
            .request(Method::GET, &format!("/v1/caches/{cache}/roster"), Some(token))
            .accept(BINARY);
        let answer = self.send(request, ROSTER_BYTES_MAX).await?;

        Ok(Roster {
            version: etag_version(answer.etag.as_deref())?,
            bytes: answer.body,
        })
    }

    /// Publishes the next roster. A stale `current_version` answers [`Error::is_stale`].
    pub async fn put_roster(
        &self,
        token: &SessionToken,
        cache: &CacheId,
        current_version: u64,
        roster: &[u8],
    ) -> Result<(), Error> {
        let request = self
            .request(Method::PUT, &format!("/v1/caches/{cache}/roster"), Some(token))
            .header("if-match", format!("\"v{current_version}\""))
            .body(roster.to_vec(), BINARY);

        self.empty(request).await
    }

    pub(super) fn limits(&self) -> Limits {
        self.limits
    }

    /// A call to the operator API with the operator token.
    pub(super) fn admin_request(&self, method: Method, path: &str, token: &OperatorToken) -> PendingRequest {
        debug_assert!(
            path.starts_with("/admin/v1/"),
            "an operator path starts with /admin/v1/"
        );

        self.http
            .request(method, format!("{}{path}", self.base))
            .accept_json()
            .token(token.expose())
    }

    fn request(&self, method: Method, path: &str, token: Option<&SessionToken>) -> PendingRequest {
        debug_assert!(path.starts_with("/v1/"), "an API path starts with /v1/");
        let request = self.http.request(method, format!("{}{path}", self.base)).accept_json();

        match token {
            Some(token) => request.token(token.expose()),
            None => request,
        }
    }

    async fn json<T: DeserializeOwned>(&self, request: PendingRequest) -> Result<T, Error> {
        let answer = self.send(request, self.limits.response_bytes).await?;

        decode_json(&answer.body)
    }

    async fn list<T: DeserializeOwned>(&self, request: PendingRequest, key: &str) -> Result<Vec<T>, Error> {
        let answer = self.send(request, self.limits.response_bytes).await?;
        let mut object: serde_json::Map<String, serde_json::Value> = decode_json(&answer.body)?;
        let items = object
            .remove(key)
            .ok_or_else(|| Error::Malformed(format!("missing field `{key}`")))?;

        serde_json::from_value(items).map_err(|error| Error::Malformed(format!("{key}: {error}")))
    }

    async fn empty(&self, request: PendingRequest) -> Result<(), Error> {
        self.send(request, self.limits.response_bytes).await.map(drop)
    }

    /// Sends one request and reads at most `bytes_max` of its answer, within the call's time limit.
    /// It never retries: a page shows the failure and the person may try again.
    pub(super) async fn send(&self, request: PendingRequest, bytes_max: usize) -> Result<Answer, Error> {
        let call = async {
            let response = request.stream().await.map_err(transport)?;
            let status = response.status().as_u16();
            let etag = response.header("etag").map(str::to_owned);
            let mut chunks = response.chunks();
            let mut body = Vec::new();
            while let Some(chunk) = chunks.try_next().await.map_err(transport)? {
                if body.len() + chunk.len() > bytes_max {
                    return Err(Error::TooLarge(bytes_max));
                }
                body.extend_from_slice(&chunk);
            }

            Ok::<_, Error>(Answer { status, etag, body })
        };
        let answer = task::timeout(self.limits.timeout, call)
            .await
            .map_err(|_| Error::Timeout)??;

        match answer.status {
            200..=299 => Ok(answer),
            401 => Err(Error::Unauthenticated),
            status => Err(Error::Refused(Refusal::from_response(status, &answer.body))),
        }
    }
}

pub(super) struct Answer {
    status: u16,
    etag: Option<String>,
    pub(super) body: Vec<u8>,
}

fn transport(error: http::Error) -> Error {
    match error {
        http::Error::Connection(_) if error.is_timeout() => Error::Timeout,
        http::Error::Connection(_) => {
            tracing::warn!(%error, "the cache server could not be reached");
            Error::Unreachable
        }
        other => Error::Invalid(other.to_string()),
    }
}

pub(super) fn decode_json<T: DeserializeOwned>(body: &[u8]) -> Result<T, Error> {
    serde_json::from_slice(body).map_err(|error| Error::Malformed(error.to_string()))
}
