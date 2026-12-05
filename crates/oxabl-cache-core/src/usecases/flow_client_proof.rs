//! Completing a pending flow client id: the first sign-in with it, by the person who named
//! it, proves it.

use crate::domain::oidc::{AudiencePair, Flow, FlowState};
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::ids::TenantId;
use crate::ports::{Clock, IdentityVerifier, MetadataStore, ObjectStore, PackAssembler, TxScope};
use crate::usecases::sign_in::{claimable, live_sign_in, replace_sign_in};

/// Why a token for a pending flow client id completed nothing. The exchange answers each
/// with the same 401 as any refused token.
pub const OTHER_SUBJECT: &str =
    "the ID token names another person than the one who named the client id";
/// The pair of a completed flow client id is held or reserved by another tenant.
pub const HELD_ELSEWHERE: &str = "another tenant holds the client id";

fn bound_to(state: &FlowState, subject: &str) -> bool {
    match state {
        FlowState::Pending { subject: named, .. } | FlowState::Held { subject: named } => {
            named == subject
        }
        FlowState::Active => false,
    }
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Tries `id_token` as the proof of a pending or held flow client id of the tenant's
    /// sign-in: a fresh, unused token of the sign-in issuer for that client id, carrying the
    /// required claim, whose subject named it. Returns `true` when it made the client id
    /// active and `false` when the token is for none of them. A token for one that another
    /// person named is `Forbidden`; when another tenant holds or reserved the pair, the
    /// client id becomes `held`, the token is used, and the answer is `Forbidden`.
    pub(crate) async fn complete_flow_client<V: IdentityVerifier>(
        &self,
        verifier: &V,
        tenant: TenantId,
        id_token: &str,
    ) -> Result<bool> {
        let now = self.now();
        let found = self
            .meta
            .read(move |tx| {
                let Some(sign_in) = live_sign_in(tx, &tenant, now)? else {
                    return Ok(None);
                };
                let issuer = tx.issuer(&tenant, &sign_in.issuer)?;
                Ok(issuer.map(|issuer| (sign_in, issuer)))
            })
            .await?;
        let Some((sign_in, issuer)) = found else {
            return Ok(false);
        };
        let mut candidates: Vec<&str> = Vec::new();
        for flow in Flow::ALL {
            if let Some(own) = sign_in.flow(flow)
                && own.state != FlowState::Active
                && !candidates.contains(&own.client_id.as_str())
            {
                candidates.push(&own.client_id);
            }
        }
        for client_id in candidates {
            let proof = match self
                .prove_pair(verifier, &issuer, client_id, id_token)
                .await
            {
                Ok(proof) => proof,
                Err(Error::Unavailable(detail)) => return Err(Error::Unavailable(detail)),
                Err(_) => continue,
            };
            let named = Flow::ALL.iter().any(|flow| {
                sign_in.flow(*flow).is_some_and(|own| {
                    own.client_id == client_id && bound_to(&own.state, &proof.subject)
                })
            });
            if !named {
                return Err(Error::Forbidden(OTHER_SUBJECT));
            }
            let pair = AudiencePair {
                issuer: issuer.url.clone(),
                audience: client_id.to_owned(),
            };
            let held = self
                .meta
                .transact_in(TxScope::Global, move |tx| {
                    let current = live_sign_in(tx, &tenant, now)?
                        .filter(|found| found.issuer == pair.issuer)
                        .ok_or(Error::Unauthenticated)?;
                    let available = claimable(tx, &tenant, &pair, now)?;
                    let mut wanted = current.clone();
                    let mut matched = false;
                    for flow in Flow::ALL {
                        if let Some(own) = wanted.flow_mut(flow).as_mut()
                            && own.client_id == pair.audience
                            && bound_to(&own.state, &proof.subject)
                        {
                            own.state = if available {
                                FlowState::Active
                            } else {
                                FlowState::Held {
                                    subject: proof.subject.clone(),
                                }
                            };
                            matched = true;
                        }
                    }
                    if !matched {
                        return Err(Error::Unauthenticated);
                    }
                    proof.consume(tx, &tenant, now)?;
                    replace_sign_in(tx, &tenant, Some(&current), Some(&wanted), now)?;
                    Ok(!available)
                })
                .await?;
            if held {
                return Err(Error::Forbidden(HELD_ELSEWHERE));
            }
            return Ok(true);
        }
        Ok(false)
    }
}
