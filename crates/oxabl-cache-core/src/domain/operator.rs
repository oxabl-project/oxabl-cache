//! Operator scopes: what a scoped operator token may do, one scope per route group.

use crate::error::{Error, Result};
use crate::ids::CredentialId;

/// A route group of the operator API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperatorScope {
    /// List and read tenants.
    TenantsRead,
    /// Create tenants with their first admin, change their status and quotas.
    TenantsWrite,
    /// Bind a tenant administrator.
    TenantsAdmins,
    /// Delete a tenant suspended for at least the delete hold.
    TenantsDelete,
    /// Mint tenant administrator tokens.
    TenantTokens,
    /// Re-verify the packs of a cache.
    Scrub,
    /// Export usage.
    Usage,
    /// Read the health of the store and the metadata.
    Health,
    /// Create, list and revoke operator tokens.
    Tokens,
    /// Release a disputed (issuer, audience) pair.
    AudiencesWrite,
}

impl OperatorScope {
    /// Every scope, in protocol order.
    pub const ALL: [OperatorScope; 10] = [
        OperatorScope::TenantsRead,
        OperatorScope::TenantsWrite,
        OperatorScope::TenantsAdmins,
        OperatorScope::TenantsDelete,
        OperatorScope::TenantTokens,
        OperatorScope::Scrub,
        OperatorScope::Usage,
        OperatorScope::Health,
        OperatorScope::Tokens,
        OperatorScope::AudiencesWrite,
    ];

    const fn bit(self) -> u16 {
        1 << (self as u16)
    }

    /// The protocol name of the scope.
    pub const fn name(self) -> &'static str {
        match self {
            OperatorScope::TenantsRead => "tenants:read",
            OperatorScope::TenantsWrite => "tenants:write",
            OperatorScope::TenantsAdmins => "tenants:admins",
            OperatorScope::TenantsDelete => "tenants:delete",
            OperatorScope::TenantTokens => "tenant-tokens",
            OperatorScope::Scrub => "scrub",
            OperatorScope::Usage => "usage",
            OperatorScope::Health => "health",
            OperatorScope::Tokens => "tokens",
            OperatorScope::AudiencesWrite => "audiences:write",
        }
    }

    /// Parses a protocol scope name.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scope| scope.name() == name)
    }
}

/// A non-empty set of operator scopes, stored as a bit mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OperatorScopes(u16);

impl OperatorScopes {
    /// Reads a stored mask; `None` when it is empty or holds unknown bits.
    pub fn from_bits(bits: u16) -> Option<Self> {
        let known = OperatorScope::ALL
            .iter()
            .fold(0, |mask, scope| mask | scope.bit());
        (bits != 0 && bits & !known == 0).then_some(Self(bits))
    }

    /// The stored mask.
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Whether the set holds `scope`.
    pub const fn contains(self, scope: OperatorScope) -> bool {
        self.0 & scope.bit() != 0
    }

    /// Whether every scope of `self` is in `other`.
    pub const fn within(self, other: OperatorScopes) -> bool {
        self.0 & !other.0 == 0
    }

    /// The scopes of the set, in protocol order.
    pub fn iter(self) -> impl Iterator<Item = OperatorScope> {
        OperatorScope::ALL
            .into_iter()
            .filter(move |scope| self.contains(*scope))
    }

    /// Parses protocol names; an empty list or an unknown name is `BadRequest`.
    pub fn parse<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<Self> {
        let mut bits = 0;
        for name in names {
            let scope = OperatorScope::parse(name)
                .ok_or_else(|| Error::bad_request(format!("unknown operator scope '{name}'")))?;
            bits |= scope.bit();
        }
        Self::from_bits(bits).ok_or_else(|| Error::bad_request("a scoped token needs a scope"))
    }
}

/// An authenticated operator: its token and, for a scoped token, what it may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Operator {
    /// The token's public id.
    pub token: CredentialId,
    /// `None` for an unscoped token, which may do everything.
    pub scopes: Option<OperatorScopes>,
}

impl Operator {
    /// Refuses a scoped token without `scope`.
    pub fn require(&self, scope: OperatorScope) -> Result<()> {
        match self.scopes {
            Some(scopes) if !scopes.contains(scope) => {
                Err(Error::Forbidden("the operator token lacks the scope"))
            }
            _ => Ok(()),
        }
    }

    /// Refuses every scoped token.
    pub fn require_unscoped(&self) -> Result<()> {
        if self.scopes.is_some() {
            Err(Error::Forbidden("this needs an unscoped operator token"))
        } else {
            Ok(())
        }
    }

    /// Whether the token is unscoped.
    pub const fn is_unscoped(&self) -> bool {
        self.scopes.is_none()
    }
}
