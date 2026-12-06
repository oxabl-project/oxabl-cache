//! Creating and suspending tenants.

use crate::domain::event::{EventData, EventKind};
use crate::domain::tenant::{Tenant, TenantStatus, check_name};
use crate::engine::Engine;
use crate::error::{Conflict, Error, Result};
use crate::ids::TenantId;
use crate::ports::{Clock, MetadataStore, ObjectStore, PackAssembler};
use crate::usecases::events::raise;

/// The limits of a new tenant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantSpec {
    /// Operator-visible name.
    pub name: String,
    /// Hard limit on live plus pending bytes across the tenant's caches.
    pub hard_bytes: Option<u64>,
    /// Monthly egress limit.
    pub egress_bytes: Option<u64>,
    /// Requests per second.
    pub rate: u32,
    /// Burst size.
    pub burst: u32,
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Creates a tenant (an operator action). A name is unique ignoring ASCII case: a
    /// second tenant of that name is `Conflict(Exists)`. A name the rule refuses is a
    /// bad request.
    pub async fn create_tenant(&self, spec: TenantSpec) -> Result<TenantId> {
        check_name(&spec.name).map_err(Error::bad_request)?;
        let tenant = Tenant {
            id: TenantId::random(),
            name: spec.name,
            status: TenantStatus::Active,
            hard_bytes: spec.hard_bytes,
            egress_bytes: spec.egress_bytes,
            rate: spec.rate,
            burst: spec.burst,
            created_at: self.now(),
            suspended_at: None,
        };
        let id = tenant.id;
        self.meta
            .transact(move |tx| {
                if tx.tenant_name_taken(&tenant.name)? {
                    return Err(Error::Conflict(Conflict::Exists));
                }
                if tx.insert_tenant(&tenant)? {
                    Ok(())
                } else {
                    Err(Error::Conflict(Conflict::Exists))
                }
            })
            .await?;
        Ok(id)
    }

    /// Suspends or resumes a tenant (an operator action). Every credential of a
    /// suspended tenant is refused at once. The suspension time is stamped when an
    /// active tenant is suspended, kept when a suspended one is suspended again, and
    /// cleared on resume.
    pub async fn set_tenant_status(&self, tenant: TenantId, status: TenantStatus) -> Result<()> {
        let now = self.now();
        let events = self.config.events;
        self.meta
            .transact(move |tx| {
                let current = tx.tenant(&tenant)?.ok_or(Error::NotFound)?;
                let suspended_at = match (current.status, status) {
                    (_, TenantStatus::Active) => None,
                    (TenantStatus::Active, TenantStatus::Suspended) => {
                        let data = EventData::new()
                            .text("tenant", &tenant.to_string())
                            .int("suspended_at", now);
                        let dedup = format!("{}:{tenant}:{now}", EventKind::TenantSuspended.name());
                        raise(
                            tx,
                            events,
                            EventKind::TenantSuspended,
                            tenant,
                            data,
                            Some(dedup),
                            now,
                        )?;
                        Some(now)
                    }
                    (TenantStatus::Suspended, TenantStatus::Suspended) => {
                        Some(current.suspended_at.unwrap_or(now))
                    }
                };
                if tx.set_tenant_status(&tenant, status, suspended_at)? {
                    Ok(())
                } else {
                    Err(Error::NotFound)
                }
            })
            .await
    }
}
