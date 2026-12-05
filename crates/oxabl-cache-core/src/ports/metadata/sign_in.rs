//! How people sign in: access policies and the tenant's sign-in issuer.

use crate::domain::oidc::{AccessPolicy, SignIn};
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
    /// Sets or clears the issuer and client ids people of the tenant sign in with: the
    /// stored flow client ids become exactly those of `sign_in`.
    fn set_sign_in(&mut self, tenant: &TenantId, sign_in: Option<&SignIn>) -> Result<()>;
    /// The issuer and client ids people of the tenant sign in with, with every stored flow
    /// client id, expired ones included. A sign-in a release before client ids wrote has
    /// the tenant's default audience as its client id.
    fn sign_in(&self, tenant: &TenantId) -> Result<Option<SignIn>>;
}
