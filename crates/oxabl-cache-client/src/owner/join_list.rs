//! Reading a cache's join requests, which needs `cache:admin` and no identity.

use std::sync::Arc;

use super::error::OwnerError;
use crate::api::{Api, http_client};
use crate::auth::Authenticator;
use crate::config::{Config, check_server, roots};
use crate::state::StateDirs;
use crate::stats::Counters;

/// Which join requests to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinRequestState {
    Pending,
    Approved,
    Rejected,
}

impl JoinRequestState {
    fn name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
        }
    }
}

/// A join request as the server holds it. Nothing in it is verified: only an owner's
/// approval pass checks the ID token it carries, and it is not shown here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRequestInfo {
    /// `j_…`.
    pub id: String,
    pub principal: String,
    pub label: String,
    /// The device's public member descriptor.
    pub descriptor: String,
    /// Unix seconds.
    pub created_at: i64,
    pub state: String,
    pub decided_at: Option<i64>,
}

/// The join requests of the repository's cache in `state` from the last 14 days, oldest
/// first, read with the credential of `config`, which needs `cache:admin` on the cache.
pub async fn list_join_requests(
    config: &Config,
    state: JoinRequestState,
) -> Result<Vec<JoinRequestInfo>, OwnerError> {
    check_server(&config.server).map_err(|e| OwnerError::Open(e.into()))?;
    let roots = roots::load(config.ca_file.as_deref()).map_err(|e| OwnerError::Open(e.into()))?;
    let http = http_client(1, &roots).map_err(|_| OwnerError::Unreachable)?;
    let server = config.server.as_str().trim_end_matches('/').to_owned();
    let dirs = StateDirs::new(config.state_dir.as_deref());
    let auth = Authenticator::establish(
        &config.credentials,
        &http,
        &server,
        config.pins.tenant,
        config
            .pins
            .login
            .as_ref()
            .and_then(|login| login.client_id.as_deref()),
        &dirs,
    )
    .await
    .map_err(OwnerError::Open)?;
    let api = Api::new(
        http,
        &server,
        &config.pins.cache.to_text(),
        Arc::new(auth),
        Arc::new(Counters::default()),
    );
    let rows = api
        .join_requests(state.name())
        .await
        .map_err(OwnerError::from_api)?;
    Ok(rows
        .into_iter()
        .map(|row| JoinRequestInfo {
            id: row.id,
            principal: row.principal,
            label: row.label,
            descriptor: row.descriptor,
            created_at: row.created_at,
            state: row.state,
            decided_at: row.decided_at,
        })
        .collect())
}
