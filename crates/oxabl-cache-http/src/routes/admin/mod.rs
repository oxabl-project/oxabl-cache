//! Operator administration routes.

pub(crate) mod admins;
pub(crate) mod audiences;
pub(crate) mod health;
pub(crate) mod operator_tokens;
pub(crate) mod scrub;
pub(crate) mod tenants;
pub(crate) mod usage;

use axum::http::Method;
use oxabl_cache_core::domain::operator::OperatorScope;

/// The scope a scoped operator token needs for a route, by method and route template.
/// A route missing here is refused to every scoped token.
pub(crate) fn scope_of(method: &Method, route: &str) -> Option<OperatorScope> {
    let scope = match (method.as_str(), route) {
        ("GET", "/admin/v1/tenants" | "/admin/v1/tenants/{tenant}") => OperatorScope::TenantsRead,
        ("POST", "/admin/v1/tenants")
        | ("PATCH", "/admin/v1/tenants/{tenant}")
        | ("PUT", "/admin/v1/tenants/{tenant}/quota") => OperatorScope::TenantsWrite,
        ("DELETE", "/admin/v1/tenants/{tenant}") => OperatorScope::TenantsDelete,
        ("POST", "/admin/v1/tenants/{tenant}/admins") => OperatorScope::TenantsAdmins,
        ("POST", "/admin/v1/tenants/{tenant}/tokens") => OperatorScope::TenantTokens,
        ("GET" | "POST", "/admin/v1/operator-tokens")
        | ("DELETE", "/admin/v1/operator-tokens/{id}") => OperatorScope::Tokens,
        ("GET", "/admin/v1/usage") => OperatorScope::Usage,
        ("POST", "/admin/v1/caches/{cache}/scrub") => OperatorScope::Scrub,
        ("GET", "/admin/v1/health") => OperatorScope::Health,
        ("POST", "/admin/v1/audiences/release") => OperatorScope::AudiencesWrite,
        _ => return None,
    };
    Some(scope)
}
