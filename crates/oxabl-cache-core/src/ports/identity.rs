//! Verification of external identity tokens.

use crate::domain::oidc::Issuer;
use crate::error::Result;
use std::future::Future;

/// What a verified identity token asserts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedIdentity {
    /// The issuer URL.
    pub issuer: String,
    /// The subject of the token.
    pub subject: String,
    /// The audience the token carries, one of the issuer's audiences.
    pub audience: String,
    /// The token's `iat`, unix seconds.
    pub issued_at: i64,
    /// The scalar claims a trust policy may match, as name and value.
    pub claims: Vec<(String, String)>,
    /// The string members of array claims (such as `groups`), as name and value; an
    /// access policy may match them, a workload policy never does.
    pub members: Vec<(String, String)>,
}

impl VerifiedIdentity {
    /// The first non-empty of `preferred_username`, `email` and the subject.
    pub fn label(&self) -> &str {
        ["preferred_username", "email"]
            .into_iter()
            .find_map(|name| {
                self.claims
                    .iter()
                    .find(|(claim, value)| claim == name && !value.is_empty())
                    .map(|(_, value)| value.as_str())
            })
            .unwrap_or(&self.subject)
    }
}

/// The origins, `scheme://host[:port]`, of an issuer's endpoints a browser talks to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuerOrigins {
    /// The origin of the discovery document's `token_endpoint`, when it names one.
    pub token_endpoint: Option<String>,
    /// The origin of the discovery document's `jwks_uri`.
    pub jwks_uri: Option<String>,
}

/// Validates OIDC identity tokens and vets issuers.
pub trait IdentityVerifier: Send + Sync + 'static {
    /// Verifies signature, algorithm, issuer and times, and that the audience is one of
    /// the audiences of the token's own issuer in `issuers`; fails closed. A token that
    /// is not valid is `Unauthenticated`, an issuer whose keys cannot be fetched
    /// `Unavailable`.
    fn verify(
        &self,
        issuers: &[Issuer],
        id_token: &str,
    ) -> impl Future<Output = Result<VerifiedIdentity>> + Send;

    /// The endpoint origins of an issuer's discovery document, fetched through the same
    /// guard and cache as its keys; `None` when the document cannot be had.
    fn issuer_origins(&self, issuer: &str) -> impl Future<Output = Option<IssuerOrigins>> + Send;

    /// Checks that an issuer may be registered: the operator allows it and its
    /// discovery and key documents can be fetched safely. A refusal is `BadRequest`.
    fn probe_issuer(&self, issuer: &str) -> impl Future<Output = Result<()>> + Send;
}
