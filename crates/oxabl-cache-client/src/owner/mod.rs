//! Changing a cache's roster as one of its owners, and creating the first roster.

mod approve;
mod error;
mod init;
mod join_list;
mod members;
mod owners;
mod publish;
mod vault;

use oxabl_cache_format::Role;

use crate::cache::Cache;
use crate::config::{Config, owner_key_text};
use crate::roster_summary::RosterSummary;

pub use approve::{ApprovalPass, ApprovalRule, JoinOutcome, join_nonce};
pub use error::OwnerError;
pub use init::{InitReport, InitRequest, init};
pub use join_list::{JoinRequestInfo, JoinRequestState, list_join_requests};
pub use oxabl_cache_crypto::join::JoinDecision;
pub use publish::{Published, Purge};
pub use vault::StoredVault;

/// A cache handle whose identity is an owner, which signs the rosters it publishes.
pub struct Owner {
    cache: Cache,
    http: reqwest::Client,
}

impl Owner {
    /// Opens the cache like [`Cache::open`] and checks that the identity is an `owner` member
    /// whose signing key the repository pins.
    pub async fn open(config: Config) -> Result<Owner, OwnerError> {
        let roots = crate::config::roots::load(config.ca_file.as_deref())
            .map_err(|_| OwnerError::Invalid("the CA file does not parse"))?;
        let http = crate::api::http_client(1, &roots, &config.program)
            .map_err(|_| OwnerError::Unreachable)?;
        let cache = Cache::open(config).await?;
        let inner = &cache.inner;
        let owns = inner.view().role(&inner.identity) == Some(Role::Owner);
        if !owns
            || !inner
                .pins
                .owner_keys
                .contains(&inner.identity.signing_public())
        {
            return Err(OwnerError::NotAnOwner);
        }
        Ok(Owner { cache, http })
    }

    /// The verified roster in force.
    pub fn roster(&self) -> RosterSummary {
        RosterSummary::of(&self.cache.inner.view().roster)
    }

    /// The id of the cache.
    pub fn cache_id(&self) -> String {
        self.cache.inner.pins.cache.to_text()
    }

    /// The issuer and the loopback client id of the `[login]` table of `.oxabl/cache.toml`:
    /// the client id that join tokens carry. It is `loopback_client_id`, else `client_id`, else
    /// `oxabl-cache:<tenant>`. `missing` is the refusal when there is no table.
    pub(crate) fn pinned_join_sign_in(
        &self,
        missing: &'static str,
    ) -> Result<(String, String), OwnerError> {
        let pins = &self.cache.inner.pins;
        let login = pins.login.as_ref().ok_or(OwnerError::Invalid(missing))?;
        let client_id = login
            .flow_client_id(crate::login::SignInFlow::Loopback)
            .map_or_else(
                || oxabl_cache_crypto::vault::default_client_id(&pins.tenant),
                str::to_owned,
            );
        Ok((
            login.issuer.as_str().trim_end_matches('/').to_owned(),
            client_id,
        ))
    }

    /// The owner keys the repository pins, in the spelling of `owner_keys`.
    pub fn pinned_owner_keys(&self) -> Vec<String> {
        self.cache
            .inner
            .pins
            .owner_keys
            .iter()
            .map(owner_key_text)
            .collect()
    }
}
