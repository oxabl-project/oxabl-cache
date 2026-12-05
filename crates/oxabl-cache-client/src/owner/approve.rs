use std::time::{Duration, SystemTime, UNIX_EPOCH};

use oxabl_cache_crypto::id_token::KeySet;
pub use oxabl_cache_crypto::join::{ApprovalRule, JoinOutcome, join_nonce};
use oxabl_cache_crypto::join::{
    JoinDecision, JoinRequest, JoinScope, MAX_PER_PASS, plan_admissions,
};
use reqwest::Client;
use serde::Deserialize;
use url::Url;

use super::Owner;
use super::error::OwnerError;
use crate::login::{SignInFlow, fetch_server_login};

/// Largest discovery or key document read.
const MAX_DOCUMENT_BYTES: usize = 256 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);

/// The result of one approval pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalPass {
    pub outcomes: Vec<JoinOutcome>,
    /// The roster version that added the approved devices, when one was published.
    pub roster_version: Option<u64>,
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    jwks_uri: String,
}

async fn document(http: &Client, url: &str) -> Result<Vec<u8>, OwnerError> {
    let response = http
        .get(url)
        .timeout(FETCH_TIMEOUT)
        .send()
        .await
        .map_err(|_| OwnerError::Unreachable)?;
    if !response.status().is_success() {
        return Err(OwnerError::Invalid(
            "the issuer's documents could not be read",
        ));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| OwnerError::Unreachable)?;
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err(OwnerError::Invalid("an issuer document is too large"));
    }
    Ok(bytes.to_vec())
}

/// The issuer's signing keys, found through its discovery document, which must name it.
async fn issuer_keys(http: &Client, issuer: &str) -> Result<KeySet, OwnerError> {
    let discovery: Discovery = serde_json::from_slice(
        &document(http, &format!("{issuer}/.well-known/openid-configuration")).await?,
    )
    .map_err(|_| OwnerError::Invalid("the issuer's discovery document is not valid"))?;
    if discovery.issuer.trim_end_matches('/') != issuer {
        return Err(OwnerError::Invalid(
            "the discovery document names another issuer",
        ));
    }
    let keys = Url::parse(&discovery.jwks_uri)
        .ok()
        .filter(|url| url.scheme() == "https")
        .ok_or(OwnerError::Invalid("the issuer's key URL is not https"))?;
    KeySet::parse(&document(http, keys.as_str()).await?)
        .ok_or(OwnerError::Invalid("the issuer's key set is not valid"))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

impl Owner {
    /// Verifies every pending join request by itself (the issuer's keys, the signature, the
    /// issuer, the audience, the sign-in's age and the nonce that binds the device) and adds
    /// the verified devices a rule admits, in one roster version. The issuer and the audience
    /// (the loopback client id: `loopback_client_id`, else `client_id`, else
    /// `oxabl-cache:<tenant>`) are the `[login]` pins of the repository; the server names
    /// nothing that is trusted. When the server says that people now join with another client
    /// id, the pass fails with
    /// [`OwnerError::ClientIdChanged`] and decides nothing. A request whose proof fails is
    /// rejected; a verified one no rule admits waits.
    pub async fn approve_joins(&self, rules: &[ApprovalRule]) -> Result<ApprovalPass, OwnerError> {
        let inner = &self.cache.inner;
        let (issuer, client_id) = self
            .pinned_join_sign_in("approving joins needs the [login] issuer in .oxabl/cache.toml")?;
        let mut rows = inner
            .api
            .pending_join_requests()
            .await
            .map_err(OwnerError::from_api)?;
        rows.truncate(MAX_PER_PASS);
        if rows.is_empty() {
            return Ok(ApprovalPass {
                outcomes: Vec::new(),
                roster_version: None,
            });
        }
        let hint = fetch_server_login(&self.http, inner.api.server(), &inner.pins.tenant).await;
        let named = hint
            .filter(|s| s.is_for(&issuer))
            .map(|s| s.flow(SignInFlow::Loopback).client_id);
        if let Some(server) = named.filter(|named| *named != client_id) {
            return Err(OwnerError::ClientIdChanged {
                pinned: client_id,
                server,
            });
        }
        let keys = issuer_keys(&self.http, &issuer).await?;
        let requests: Vec<JoinRequest> = rows
            .into_iter()
            .map(|row| JoinRequest {
                id: row.id,
                label: row.label,
                descriptor: row.descriptor,
                id_token: row.id_token,
            })
            .collect();
        let scope = JoinScope {
            keys: &keys,
            issuer: &issuer,
            audience: &client_id,
            cache: &inner.pins.cache,
            now: now(),
        };
        let view = inner.view();
        let plan = plan_admissions(view.roster.members(), &requests, scope, rules, &[]);
        drop(view);
        let roster_version = if plan.added.is_empty() {
            None
        } else {
            Some(self.add_entries(plan.added).await?.roster_version)
        };
        let outcomes = plan.outcomes;
        for outcome in &outcomes {
            let approved = match outcome.decision {
                JoinDecision::Approved { .. } => true,
                JoinDecision::Rejected(_) => false,
                JoinDecision::Waiting => continue,
            };
            inner
                .api
                .decide_join_request(&outcome.id, approved)
                .await
                .map_err(OwnerError::from_api)?;
        }
        if roster_version.is_some() {
            crate::roster_refresh::refresh(inner.clone()).await;
        }
        Ok(ApprovalPass {
            outcomes,
            roster_version,
        })
    }
}
