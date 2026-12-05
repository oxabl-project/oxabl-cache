//! Releasing a disputed (issuer, audience) pair from the tenant that holds it.

use crate::domain::oidc::{AudiencePair, Flow, default_audience};
use crate::domain::tenant::TenantStatus;
use crate::engine::Engine;
use crate::error::{Conflict, Error, Result};
use crate::ids::TenantId;
use crate::ports::{Clock, MetadataStore, ObjectStore, PackAssembler, TxScope};
use crate::usecases::oidc_rules::{check_client_id, check_issuer_url};
use crate::usecases::sign_in::release;

/// A pair an operator takes away from the tenant that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudienceDispute {
    /// The tenant the operator names as the holder.
    pub tenant: TenantId,
    /// The pair.
    pub pair: AudiencePair,
    /// Frees the pair at once instead of reserving it.
    pub skip_reservation: bool,
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Releases a pair held by a suspended tenant: its issuer stops accepting the
    /// audience, a sign-in on the pair is cleared (its flow client ids go into the
    /// reservation for the tenant), and a flow client id on the pair is cleared. The pair stays reserved for no
    /// tenant, or is free at once with `skip_reservation`. A pair nobody holds is
    /// `NotFound`; held by another tenant than the one named, `Conflict(HolderMismatch)`;
    /// held by an active tenant, `Conflict(HolderActive)`. An operator action.
    pub async fn release_disputed_audience(&self, dispute: AudienceDispute) -> Result<()> {
        let AudienceDispute {
            tenant,
            pair,
            skip_reservation,
        } = dispute;
        check_issuer_url(&pair.issuer)?;
        check_client_id(&tenant, &pair.audience)?;
        if pair.audience == default_audience(&tenant) {
            return Err(Error::bad_request(
                "a tenant's default audience is never released",
            ));
        }
        let now = self.now();
        self.meta
            .transact_in(TxScope::Global, move |tx| {
                let holder = tx.audience_holder(&pair)?.ok_or(Error::NotFound)?;
                if holder != tenant {
                    return Err(Error::Conflict(Conflict::HolderMismatch));
                }
                let found = tx.tenant(&tenant)?.ok_or(Error::NotFound)?;
                if found.status == TenantStatus::Active {
                    return Err(Error::Conflict(Conflict::HolderActive));
                }
                if let Some(sign_in) = tx.sign_in(&tenant)?.filter(|s| s.issuer == pair.issuer) {
                    if sign_in.client_id == pair.audience {
                        for other in sign_in.accepted_pairs() {
                            if other != pair {
                                release(tx, &tenant, &other, Some(&tenant), now)?;
                            }
                        }
                        tx.set_sign_in(&tenant, None)?;
                    } else {
                        let mut kept = sign_in;
                        for flow in Flow::ALL {
                            let slot = kept.flow_mut(flow);
                            if slot
                                .as_ref()
                                .is_some_and(|own| own.client_id == pair.audience)
                            {
                                *slot = None;
                            }
                        }
                        tx.set_sign_in(&tenant, Some(&kept))?;
                    }
                }
                if !tx.release_audience(&tenant, &pair, None, now)? {
                    return Err(Error::internal("the holder of a pair did not hold it"));
                }
                if skip_reservation {
                    tx.forget_audience_release(&pair)?;
                }
                Ok(())
            })
            .await
    }
}
