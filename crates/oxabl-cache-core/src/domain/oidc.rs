//! OIDC issuers and workload trust policies.

use crate::domain::scope::Grant;
use crate::ids::{PrincipalId, TenantId};

/// The claim names a registered issuer pins as immutable identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssuerShape {
    /// Tokens like those of GitHub Actions.
    GitHub,
    /// Tokens like those of GitLab CI.
    GitLab,
    /// Any other issuer; the registration declares its id claims.
    Custom,
}

impl IssuerShape {
    /// The protocol name of the shape.
    pub const fn name(self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::GitLab => "gitlab",
            Self::Custom => "custom",
        }
    }

    /// Parses a protocol shape name.
    pub fn parse(name: &str) -> Option<Self> {
        [Self::GitHub, Self::GitLab, Self::Custom]
            .into_iter()
            .find(|shape| shape.name() == name)
    }
}

/// An identity provider a tenant trusts to issue ID tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issuer {
    /// The tenant that trusts it.
    pub tenant: TenantId,
    /// The issuer URL, exactly as tokens carry it in `iss`.
    pub url: String,
    /// Which immutable id claims it pins.
    pub shape: IssuerShape,
    /// The declared id claims of a custom issuer; empty for the other shapes.
    pub id_claims: Vec<String>,
    /// The audiences its tokens may carry, ordered: always [`default_audience`], and the
    /// client id of the tenant's sign-in when this issuer is the sign-in issuer.
    pub audiences: Vec<String>,
    /// A claim every token of the issuer must carry for this tenant, such as the
    /// organization of a shared issuer; only a keyed hash of the value is kept.
    pub required_claim: Option<ClaimCondition>,
    /// Registration time, unix seconds.
    pub created_at: i64,
}

/// Issuers whose accounts belong to many organizations: a tenant registers them only with
/// a required claim. The operator adds more with `[oidc] shared_issuers`.
pub const SHARED_ISSUERS: [&str; 5] = [
    "https://accounts.google.com",
    "https://gitlab.com",
    "https://token.actions.githubusercontent.com",
    "https://login.microsoftonline.com/9188040d-6c67-4c5b-b112-36a304b66dad/v2.0",
    "https://sts.windows.net/9188040d-6c67-4c5b-b112-36a304b66dad/",
];

/// The prefix of every default audience. Only a tenant's own default carries it.
pub const AUDIENCE_PREFIX: &str = "oxabl-cache:";

/// Seconds a released (issuer, audience) pair stays reserved: the longest age of a sign-in
/// an owner's client accepts, so a token minted for the old holder expires before
/// another tenant can accept it.
pub const AUDIENCE_RESERVATION_SECS: i64 = 14 * 24 * 60 * 60;

/// The audience every issuer of a tenant accepts: `oxabl-cache:<tenant>`. Workload
/// issuers, such as GitHub Actions, mint tokens for it.
pub fn default_audience(tenant: &TenantId) -> String {
    format!("{AUDIENCE_PREFIX}{tenant}")
}

/// An audience at an issuer; held by at most one tenant across the installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudiencePair {
    /// The issuer URL.
    pub issuer: String,
    /// The audience its tokens carry.
    pub audience: String,
}

/// How the people of a tenant sign in: the issuer and the client id of the tenant's
/// registration at it, which is the audience of their ID tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    /// The issuer URL, registered for the tenant.
    pub issuer: String,
    /// The client id at the issuer; [`default_audience`] when the tenant chose it.
    pub client_id: String,
}

impl Issuer {
    /// The alternatives of immutable id claims: a policy must match every claim of at
    /// least one alternative.
    pub fn id_claim_sets(&self) -> Vec<Vec<&str>> {
        match self.shape {
            IssuerShape::GitHub => vec![
                vec!["repository_id"],
                vec!["repository_owner_id", "repository"],
            ],
            IssuerShape::GitLab => vec![vec!["project_id"], vec!["namespace_id", "project_path"]],
            IssuerShape::Custom => self
                .id_claims
                .iter()
                .map(|claim| vec![claim.as_str()])
                .collect(),
        }
    }

    /// Whether a policy matching exactly `claims` pins an immutable id.
    pub fn pins_identity(&self, claims: &[&str]) -> bool {
        self.id_claim_sets()
            .iter()
            .any(|set| set.iter().all(|claim| claims.contains(claim)))
    }
}

/// A sign-in rule for people: a verified user whose token carries the claim value
/// gets the grants, and is registered on first sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessPolicy {
    /// The tenant it belongs to.
    pub tenant: TenantId,
    /// The tenant's name for the policy; the natural key.
    pub name: String,
    /// The issuer URL the token must come from.
    pub issuer: String,
    /// The condition: one claim, scalar or a member of an array claim.
    pub condition: ClaimCondition,
    /// What a matching user may do, per cache: `read` and `write:personal` only.
    pub grants: Vec<Grant>,
    /// Creation time, unix seconds.
    pub created_at: i64,
}

/// An exact-match condition on one claim; only a keyed hash of the value is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimCondition {
    /// The claim name.
    pub claim: String,
    /// The keyed hash of the expected value.
    pub value_hash: [u8; 32],
}

/// A workload identity: the claims a CI job must present and what it then may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkloadPolicy {
    /// The principal sessions of this policy act as.
    pub id: PrincipalId,
    /// The tenant it belongs to.
    pub tenant: TenantId,
    /// The issuer URL the token must come from.
    pub issuer: String,
    /// The tenant's name for the policy; the natural key.
    pub name: String,
    /// Every condition must hold.
    pub conditions: Vec<ClaimCondition>,
    /// What a matching workload may do.
    pub grants: Vec<Grant>,
    /// Creation time, unix seconds.
    pub created_at: i64,
}
