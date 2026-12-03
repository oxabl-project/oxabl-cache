//! Proof that the caller controls an (issuer, client id) pair: a fresh ID token the
//! issuer minted for that client id, used once.

use crate::domain::oidc::Issuer;
use crate::encoding::hex_encode;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::ids::TenantId;
use crate::ports::metadata::MetaTx;
use crate::ports::{Clock, IdentityVerifier, MetadataStore, ObjectStore, PackAssembler};

/// Seconds a proof token may be old.
pub const MAX_PROOF_AGE_SECS: i64 = 10 * 60;
/// Seconds of clock difference allowed on a proof token's `iat`, as on every token.
const PROOF_SKEW_SECS: i64 = 60;
const REFUSED: &str = "the ID token does not prove the issuer and client id";

/// A verified proof token, to be consumed in the transaction it authorises.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Proof {
    issuer: String,
    token_id: String,
    expires_at: i64,
    /// The subject the token names.
    pub(crate) subject: String,
    /// The person's name for display, from the token.
    pub(crate) label: String,
}

impl Proof {
    /// Records the token as used for `tenant`; `Forbidden` when it was used before.
    pub(crate) fn consume(&self, tx: &mut dyn MetaTx, tenant: &TenantId, now: i64) -> Result<()> {
        if tx.consume_id_token(tenant, &self.issuer, &self.token_id, self.expires_at, now)? {
            Ok(())
        } else {
            Err(Error::Forbidden("the ID token was used before"))
        }
    }

    /// The tenant the token was used for, when it was used.
    pub(crate) fn used_for(&self, tx: &dyn MetaTx) -> Result<Option<TenantId>> {
        tx.id_token_tenant(&self.issuer, &self.token_id)
    }
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Verifies that `id_token` is signed by `issuer` for exactly `client_id`, carries the
    /// issuer's required claim and is at most [`MAX_PROOF_AGE_SECS`] old. The token is named by the hash of its `jti`, or of the
    /// whole token when it has none, so that it can be used once.
    pub(crate) async fn prove_pair<V: IdentityVerifier>(
        &self,
        verifier: &V,
        issuer: &Issuer,
        client_id: &str,
        id_token: &str,
    ) -> Result<Proof> {
        let trusted = [Issuer {
            audiences: vec![client_id.to_owned()],
            ..issuer.clone()
        }];
        let identity = verifier
            .verify(&trusted, id_token)
            .await
            .map_err(|error| match error {
                Error::Unauthenticated => Error::Forbidden(REFUSED),
                other => other,
            })?;
        if identity.audience != client_id || identity.issuer != issuer.url {
            return Err(Error::Forbidden(REFUSED));
        }
        if !self.carries_required_claim(issuer, &identity)? {
            return Err(Error::Forbidden(
                "the ID token does not carry the issuer's required claim",
            ));
        }
        if identity.issued_at < self.now() - MAX_PROOF_AGE_SECS {
            return Err(Error::Forbidden("the ID token is older than 10 minutes"));
        }
        let jti = identity
            .claims
            .iter()
            .find(|(name, value)| name == "jti" && !value.is_empty())
            .map(|(_, value)| value.as_str());
        let token_id = match jti {
            Some(jti) => format!(
                "jti:{}",
                hex_encode(blake3::hash(jti.as_bytes()).as_bytes())
            ),
            None => format!(
                "token:{}",
                hex_encode(blake3::hash(id_token.as_bytes()).as_bytes())
            ),
        };
        Ok(Proof {
            label: identity.label().to_owned(),
            subject: identity.subject,
            issuer: identity.issuer,
            token_id,
            expires_at: identity.issued_at + MAX_PROOF_AGE_SECS + PROOF_SKEW_SECS,
        })
    }
}
