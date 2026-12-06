//! Tenants and their quotas.

use crate::ids::TenantId;

/// Whether a tenant may use the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TenantStatus {
    /// Requests are served.
    Active,
    /// Every credential of the tenant is refused.
    Suspended,
}

/// A customer account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tenant {
    /// The tenant id.
    pub id: TenantId,
    /// Operator-visible name.
    pub name: String,
    /// Whether requests are served.
    pub status: TenantStatus,
    /// Hard limit on live plus pending bytes across the tenant's caches.
    pub hard_bytes: Option<u64>,
    /// Monthly egress limit; fetch-mode lookups are refused above it.
    pub egress_bytes: Option<u64>,
    /// Requests per second on API routes.
    pub rate: u32,
    /// Burst size of the request rate.
    pub burst: u32,
    /// Creation time, unix seconds.
    pub created_at: i64,
    /// When the tenant went from active to suspended, unix seconds; `None` while active.
    pub suspended_at: Option<i64>,
}

/// Seconds a tenant stays suspended before a scoped operator token may delete it.
pub const DELETE_HOLD_SECS: i64 = 30 * 24 * 60 * 60;

/// The limits an operator can change on a live tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TenantLimits {
    /// Hard limit on live plus pending bytes across the tenant's caches.
    pub hard_bytes: Option<u64>,
    /// Monthly egress limit.
    pub egress_bytes: Option<u64>,
    /// Requests per second on API routes.
    pub rate: u32,
    /// Burst size of the request rate.
    pub burst: u32,
}

/// Longest tenant name, in characters.
pub const NAME_MAX: usize = 64;

/// The rule for the name of a new tenant, as text for an error message.
pub const NAME_RULE: &str = "a tenant name is 1 to 64 characters: ASCII letters, digits, spaces and . , - _ & ', starting with a letter or a digit, with no space at the end and no two spaces in a row";

/// Checks the name of a tenant that is about to be created. Existing tenants keep
/// their names: nothing calls this on read, start or adoption.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    let bytes = name.as_bytes();
    let allowed = |byte: &u8| byte.is_ascii_alphanumeric() || b" .,-_&'".contains(byte);
    let valid = !bytes.is_empty()
        && bytes.len() <= NAME_MAX
        && bytes.iter().all(allowed)
        && bytes[0].is_ascii_alphanumeric()
        && !name.ends_with(' ')
        && !name.contains("  ");
    if valid { Ok(()) } else { Err(NAME_RULE) }
}
