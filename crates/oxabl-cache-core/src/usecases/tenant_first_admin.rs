//! A tenant created together with its first administrator and its sign-in pair.

use crate::domain::admin_invite::{AdminBound, AdminVia};
use crate::domain::oidc::{Issuer, SignIn};
use crate::domain::tenant::{Tenant, TenantStatus};
use crate::engine::Engine;
use crate::error::{Conflict, Error, Result};
use crate::ids::{CredentialId, PrincipalId, TenantId};
use crate::ports::metadata::MetaTx;
use crate::ports::{Clock, IdentityVerifier, MetadataStore, ObjectStore, PackAssembler, TxScope};
use crate::usecases::events::raise_admin_bound;
use crate::usecases::oidc_rules::{check_client_id, check_issuer_url};
use crate::usecases::required_claim::RequiredClaimChange;
use crate::usecases::sign_in::{check_named, replace_sign_in, with_named};
use crate::usecases::sign_in_proof::Proof;
use crate::usecases::tenant_bootstrap::{AdminProof, admin_issuer, bind_admin};
use crate::usecases::tenant_create::TenantSpec;

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Creates a tenant with its limits, registers the proof's issuer, makes the proven
    /// (issuer, client id) pair its sign-in, stores the named flow client ids as pending for
    /// the token's subject, and binds that subject as `tenant:admin`, all in one transaction; returns the tenant and, when it is new, its
    /// administrator.
    /// The issuer gets `admin.required_claim`, which the token must carry; a shared
    /// issuer needs one.
    /// The same request with the same token again returns the tenant that token created.
    /// The token used for another name is `Forbidden`; a name taken by another request
    /// is `Conflict(Exists)`. For operators; the caller authenticated as `operator`, which
    /// the new administrator's `admin.bound` event names.
    pub async fn create_tenant_with_admin<V: IdentityVerifier>(
        &self,
        verifier: &V,
        operator: CredentialId,
        spec: TenantSpec,
        admin: AdminProof,
    ) -> Result<(Tenant, Option<PrincipalId>)> {
        if spec.name.is_empty() {
            return Err(Error::bad_request("a tenant needs a name"));
        }
        let id = TenantId::random();
        check_issuer_url(&admin.issuer)?;
        check_client_id(&id, &admin.client_id)?;
        check_named(&id, &admin.client_id, &admin.clients)?;
        let now = self.now();
        let fresh = admin_issuer(id, admin.issuer, now);
        let change = match admin.required_claim {
            Some(wanted) => RequiredClaimChange::Set(wanted),
            None => RequiredClaimChange::Keep,
        };
        let issuer = Issuer {
            required_claim: self.changed_condition(&fresh, &change)?,
            ..fresh
        };
        verifier.probe_issuer(&issuer.url).await?;
        let proof = self
            .prove_pair(verifier, &issuer, &admin.client_id, &admin.id_token)
            .await?;
        let tenant = Tenant {
            id,
            name: spec.name,
            status: TenantStatus::Active,
            hard_bytes: spec.hard_bytes,
            egress_bytes: spec.egress_bytes,
            rate: spec.rate,
            burst: spec.burst,
            created_at: now,
            suspended_at: None,
        };
        let named = SignIn::new(issuer.url.clone(), admin.client_id);
        let clients = admin.clients;
        let events = self.config.events;
        self.meta
            .transact_in(TxScope::Global, move |tx| {
                if tx.tenant_name_taken(&tenant.name)? {
                    return retried(tx, &proof, &tenant).map(|found| (found, None));
                }
                proof.consume(tx, &id, now)?;
                if !tx.insert_tenant(&tenant)? || !tx.insert_issuer(&issuer)? {
                    return Err(Error::internal("a new tenant id collided"));
                }
                let wanted = with_named(named, &clients, &proof.subject, now);
                replace_sign_in(tx, &id, None, Some(&wanted), now)?;
                let (admin, _) = bind_admin(tx, &id, &wanted.issuer, &proof.subject, now)?;
                let bound = AdminBound {
                    tenant: id,
                    principal: admin,
                    via: AdminVia::TenantCreation { operator },
                };
                raise_admin_bound(tx, events, &bound, now)?;
                Ok((tenant, Some(admin)))
            })
            .await
    }
}

/// The tenant an earlier attempt of the same request created with this token, when
/// its name and limits are the ones asked for.
fn retried(tx: &dyn MetaTx, proof: &Proof, wanted: &Tenant) -> Result<Tenant> {
    let created = proof
        .used_for(tx)?
        .map(|tenant| tx.tenant(&tenant))
        .transpose()?
        .flatten();
    match created {
        Some(found)
            if found.name == wanted.name
                && found.hard_bytes == wanted.hard_bytes
                && found.egress_bytes == wanted.egress_bytes
                && found.rate == wanted.rate
                && found.burst == wanted.burst =>
        {
            Ok(found)
        }
        _ => Err(Error::Conflict(Conflict::Exists)),
    }
}
