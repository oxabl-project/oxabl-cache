//! Single-tenant mode: the one tenant of a self-hosted installation and its
//! administrators, named by the IdP.

use crate::config::AdminRule;
use crate::domain::oidc::{Issuer, IssuerShape, SignIn, default_audience};
use crate::domain::tenant::{Tenant, TenantStatus, check_name};
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::ids::TenantId;
use crate::ports::{Clock, MetadataStore, ObjectStore, PackAssembler, VerifiedIdentity};
use crate::usecases::oidc_rules::check_issuer_url;

/// Requests per second and burst of the single tenant.
const RATE: u32 = 200;
const BURST: u32 = 800;

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// In single-tenant mode, creates the tenant when it does not exist, registers the
    /// administrators' issuer and makes it the sign-in issuer when none is set, and
    /// remembers the tenant. Running it again changes nothing. The name rule applies only
    /// when the tenant is created: a stored name is never checked. `None` in multi-tenant
    /// mode.
    pub async fn ensure_single_tenant(&self) -> Result<Option<TenantId>> {
        let Some(single) = self.config.single_tenant.clone() else {
            return Ok(None);
        };
        if let Some(rule) = &single.admin {
            check_issuer_url(&rule.issuer)?;
        }
        let now = self.now();
        let id = self
            .meta
            .transact(move |tx| {
                let existing = tx
                    .all_tenants()?
                    .into_iter()
                    .find(|tenant| tenant.name == single.name);
                let id = match existing {
                    Some(tenant) => tenant.id,
                    None => {
                        check_name(&single.name).map_err(Error::bad_request)?;
                        if tx.tenant_name_taken(&single.name)? {
                            return Err(Error::bad_request(
                                "another tenant already has this name in other letter case",
                            ));
                        }
                        let tenant = Tenant {
                            id: TenantId::random(),
                            name: single.name.clone(),
                            status: TenantStatus::Active,
                            hard_bytes: None,
                            egress_bytes: None,
                            rate: RATE,
                            burst: BURST,
                            created_at: now,
                            suspended_at: None,
                        };
                        if !tx.insert_tenant(&tenant)? {
                            return Err(Error::internal("a new tenant id collided"));
                        }
                        tenant.id
                    }
                };
                if let Some(rule) = &single.admin {
                    if tx.issuer(&id, &rule.issuer)?.is_none() {
                        tx.insert_issuer(&Issuer {
                            tenant: id,
                            url: rule.issuer.clone(),
                            shape: IssuerShape::Custom,
                            id_claims: vec!["sub".to_owned()],
                            audiences: vec![default_audience(&id)],
                            required_claim: None,
                            created_at: now,
                        })?;
                    }
                    if tx.sign_in(&id)?.is_none() {
                        let sign_in = SignIn::new(rule.issuer.clone(), default_audience(&id));
                        tx.set_sign_in(&id, Some(&sign_in))?;
                    }
                }
                Ok(id)
            })
            .await?;
        let remembered = *self.single_tenant.get_or_init(|| id);
        if remembered != id {
            return Err(Error::internal("the single tenant changed while running"));
        }
        Ok(Some(id))
    }

    /// The tenant of a single-tenant installation, once [`Self::ensure_single_tenant`] ran.
    pub fn single_tenant(&self) -> Option<TenantId> {
        self.single_tenant.get().copied()
    }

    /// Whether `identity` administers `tenant` under the single-tenant admin rule.
    pub(crate) fn admin_rule_matches(&self, tenant: TenantId, identity: &VerifiedIdentity) -> bool {
        let rule: Option<&AdminRule> = self
            .config
            .single_tenant
            .as_ref()
            .and_then(|single| single.admin.as_ref());
        let Some(rule) = rule else {
            return false;
        };
        self.single_tenant() == Some(tenant)
            && identity.issuer == rule.issuer
            && identity
                .claims
                .iter()
                .chain(&identity.members)
                .any(|(name, value)| *name == rule.claim && *value == rule.value)
    }
}
