//! How people sign in: access policies and the tenant's sign-in issuer.

use crate::domain::oidc::AccessPolicy;
use crate::error::Result;
use crate::ids::TenantId;

/// Queries and writes of human sign-in.
pub trait SignInTx {
    /// Inserts an access policy; `false` if the tenant already has one of that name.
    fn insert_access_policy(&mut self, policy: &AccessPolicy) -> Result<bool>;
    /// The tenant's access policy of this name.
    fn access_policy_named(&self, tenant: &TenantId, name: &str) -> Result<Option<AccessPolicy>>;
    /// The tenant's access policies, ordered by name.
    fn access_policies_of(&self, tenant: &TenantId) -> Result<Vec<AccessPolicy>>;
    /// Deletes an access policy; `false` if it does not exist.
    fn delete_access_policy(&mut self, tenant: &TenantId, name: &str) -> Result<bool>;
    /// Sets or clears the issuer people of the tenant sign in with.
    fn set_sign_in_issuer(&mut self, tenant: &TenantId, issuer: Option<&str>) -> Result<()>;
    /// The issuer people of the tenant sign in with.
    fn sign_in_issuer(&self, tenant: &TenantId) -> Result<Option<String>>;
}
