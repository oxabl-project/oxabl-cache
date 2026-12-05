//! OIDC issuers and workload trust policies.

use crate::domain::scope::Grant;
use crate::ids::{PrincipalId, TenantId};
use std::fmt;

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

/// Seconds a pending flow client id waits for the sign-in that proves it.
pub const PENDING_CLIENT_SECS: i64 = 24 * 60 * 60;

/// How the people of a tenant sign in: the issuer and the client id of the tenant's
/// registration at it, which is the audience of their ID tokens. The device and loopback
/// flows may each have a client id of their own; a flow without one uses `client_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    /// The issuer URL, registered for the tenant.
    pub issuer: String,
    /// The client id at the issuer; [`default_audience`] when the tenant chose it. The
    /// browser flow and every flow without its own client id use it.
    pub client_id: String,
    /// The client id of the device flow (`login`), when it has its own.
    pub device: Option<FlowClient>,
    /// The client id of the loopback flow (`join`), when it has its own.
    pub loopback: Option<FlowClient>,
}

/// A sign-in flow that may have a client id of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// The device authorization grant of `login`.
    Device,
    /// The loopback authorization code flow of `join`.
    Loopback,
}

impl Flow {
    /// Both flows, in protocol order.
    pub const ALL: [Self; 2] = [Self::Device, Self::Loopback];

    /// The protocol name of the flow.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::Loopback => "loopback",
        }
    }

    /// Parses a protocol flow name.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|flow| flow.name() == name)
    }
}

/// The client secret of an installed-app client, which its IdP documents as not
/// confidential. Its `Debug` output never holds the value.
#[derive(Clone, PartialEq, Eq)]
pub struct ClientSecret(String);

impl ClientSecret {
    /// Wraps a secret.
    pub const fn new(value: String) -> Self {
        Self(value)
    }

    /// The secret itself, for the store and for `login-config`.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ClientSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ClientSecret(..)")
    }
}

/// Whether a flow's own client id is proven.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowState {
    /// Proven: an accepted audience of the sign-in issuer, held by the tenant.
    Active,
    /// Named but not proven: not an accepted audience, and it reserves nothing. Only a
    /// token whose subject is `subject` completes it, until `until`.
    Pending {
        /// The subject of the administrator who named it.
        subject: String,
        /// Expiry, unix seconds.
        until: i64,
    },
    /// Proven by `subject`, but another tenant holds the pair or has it reserved.
    Held {
        /// The subject of the administrator who named it.
        subject: String,
    },
}

impl FlowState {
    /// The protocol name of the state.
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Pending { .. } => "pending",
            Self::Held { .. } => "held",
        }
    }

    /// The stored columns: the state's name, the subject and the pending expiry.
    pub fn columns(&self) -> (&'static str, Option<&str>, Option<i64>) {
        match self {
            Self::Active => (self.name(), None, None),
            Self::Pending { subject, until } => (self.name(), Some(subject), Some(*until)),
            Self::Held { subject } => (self.name(), Some(subject), None),
        }
    }

    /// The state of stored columns; `None` when they do not describe one.
    pub fn from_columns(name: &str, subject: Option<String>, until: Option<i64>) -> Option<Self> {
        match (name, subject, until) {
            ("active", None, None) => Some(Self::Active),
            ("pending", Some(subject), Some(until)) => Some(Self::Pending { subject, until }),
            ("held", Some(subject), None) => Some(Self::Held { subject }),
            _ => None,
        }
    }
}

/// The own client id of a device or loopback flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowClient {
    /// The client id at the sign-in issuer.
    pub client_id: String,
    /// The installed-app client's secret, when it has one.
    pub secret: Option<ClientSecret>,
    /// Whether the client id is proven.
    pub state: FlowState,
    /// When it was named or last changed, unix seconds.
    pub set_at: i64,
}

impl FlowClient {
    /// Whether it is pending past its expiry.
    pub fn expired(&self, now: i64) -> bool {
        matches!(self.state, FlowState::Pending { until, .. } if until <= now)
    }
}

impl SignIn {
    /// A sign-in whose flows all use `client_id`.
    pub const fn new(issuer: String, client_id: String) -> Self {
        Self {
            issuer,
            client_id,
            device: None,
            loopback: None,
        }
    }

    /// The own client id of `flow`, when it has one.
    pub const fn flow(&self, flow: Flow) -> Option<&FlowClient> {
        match flow {
            Flow::Device => self.device.as_ref(),
            Flow::Loopback => self.loopback.as_ref(),
        }
    }

    /// The own client id of `flow`, to change.
    pub const fn flow_mut(&mut self, flow: Flow) -> &mut Option<FlowClient> {
        match flow {
            Flow::Device => &mut self.device,
            Flow::Loopback => &mut self.loopback,
        }
    }

    /// The client id `flow` uses: its own, in any state, else `client_id`.
    pub fn client_id_of(&self, flow: Flow) -> &str {
        self.flow(flow)
            .map_or(self.client_id.as_str(), |own| own.client_id.as_str())
    }

    /// The pairs the sign-in issuer accepts for this sign-in besides the default audience:
    /// `client_id` and each active flow id, once each.
    pub fn accepted_pairs(&self) -> Vec<AudiencePair> {
        let mut ids = vec![self.client_id.as_str()];
        for flow in Flow::ALL {
            if let Some(own) = self.flow(flow)
                && own.state == FlowState::Active
                && !ids.contains(&own.client_id.as_str())
            {
                ids.push(&own.client_id);
            }
        }
        ids.into_iter()
            .map(|id| AudiencePair {
                issuer: self.issuer.clone(),
                audience: id.to_owned(),
            })
            .collect()
    }

    /// The sign-in without the pending flow ids that expired by `now`.
    #[must_use]
    pub fn live(mut self, now: i64) -> Self {
        for flow in Flow::ALL {
            let slot = self.flow_mut(flow);
            if slot.as_ref().is_some_and(|own| own.expired(now)) {
                *slot = None;
            }
        }
        self
    }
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
