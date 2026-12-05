//! Deleting an organization, and the daily teardown sweep.
//!
//! An organization without a tenant goes at once. One with a tenant is marked `deleting`: its
//! tenant is suspended, and `delete_after` is the server's `suspended_at` plus 31 days. The server
//! refuses the app's scoped token a delete before 30 days of suspension by its own clock
//! (`409 delete_hold`), so the extra day covers a clock that runs behind. Each day the sweep tries
//! the organizations past `delete_after`; nothing sleeps for a month.
//!
//! A lapsed organization, whose subscription ended (`crate::hosted::billing`), meets the sweep the
//! same way: billing suspends its tenant and sets `delete_after`, and the sweep deletes it then.

use laravel::db;
use laravel::model::{create, update};
use laravel::time::{SignedDuration, Timestamp};
use serde_json::json;

use crate::cache::{AdminClient, TenantId};
use crate::models::{
    AuditAction, AuditEntry, BillingOverride, DeletedOrganization, Invitation, Membership, Organization,
    OrganizationStatus, OrganizationUsage,
};

/// Days after the server's `suspended_at` when the sweep deletes the tenant: the server's hold of
/// 30 days, and one more.
pub const DELETE_AFTER_DAYS: i64 = 31;

/// When the sweep may delete a tenant suspended at `suspended_at` (Unix seconds).
pub fn delete_after(suspended_at: i64) -> laravel::Result<Timestamp> {
    let not_a_time = |error: laravel::time::Error| laravel::Error::msg(format!("the server's suspended_at: {error}"));

    Timestamp::from_second(suspended_at)
        .and_then(|suspended| suspended.checked_add(SignedDuration::from_hours(DELETE_AFTER_DAYS * 24)))
        .map_err(not_a_time)
}

/// Removes the organization's rows, its memberships, invitations, audit log and usage with it, in
/// one transaction, and keeps a `deleted_organizations` row without a name or a person.
pub async fn remove(organization: &Organization) -> laravel::Result<()> {
    db::transaction(async |_| {
        OrganizationUsage::query()
            .filter(OrganizationUsage::organization_id.eq(organization.id))
            .delete()
            .await?;
        AuditEntry::query()
            .filter(AuditEntry::organization_id.eq(organization.id))
            .delete()
            .await?;
        BillingOverride::query()
            .filter(BillingOverride::organization_id.eq(organization.id))
            .delete()
            .await?;
        Invitation::query()
            .filter(Invitation::organization_id.eq(organization.id))
            .delete()
            .await?;
        Membership::query()
            .filter(Membership::organization_id.eq(organization.id))
            .delete()
            .await?;
        Organization::query()
            .filter(Organization::id.eq(organization.id))
            .delete()
            .await?;
        create!(DeletedOrganization {
            public_id: &organization.public_id,
            tenant_id: organization.tenant_id.clone(),
            deleted_at: laravel::now(),
        })
        .await?;

        Ok(())
    })
    .await?;
    tracing::info!(
        organization = %organization.public_id,
        tenant = organization.tenant_id.as_deref().unwrap_or("none"),
        "the organization is deleted"
    );

    Ok(())
}

/// What the sweep did with one organization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The tenant is deleted (202) or gone (404), and so are the organization's rows.
    Deleted,
    /// The tenant is active again: someone resumed it, so the organization is no longer deleting.
    Stopped,
    /// The tenant's `suspended_at` moved, and `delete_after` with it.
    Moved,
    /// The server holds the delete still; the sweep tries again the next day.
    Held,
    /// The server failed or refused; the sweep tries again the next day.
    Failed,
}

/// What one sweep did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sweep {
    pub outcomes: Vec<(String, Outcome)>,
}

impl Sweep {
    pub fn count(&self, outcome: Outcome) -> usize {
        self.outcomes.iter().filter(|(_, each)| *each == outcome).count()
    }
}

/// Tries every deleting organization whose `delete_after` has passed. Each one stands alone: a
/// failure is logged, without the token, and the organization waits for the next day.
pub async fn sweep(admin: &AdminClient) -> laravel::Result<Sweep> {
    let due = Organization::query()
        .filter(Organization::status.is_in(OrganizationStatus::DOOMED))
        .filter(Organization::delete_after.le(Timestamp::from(laravel::now())))
        .order_by(Organization::delete_after.asc())
        .get()
        .await?;

    let mut sweep = Sweep::default();
    for organization in due {
        let outcome = sweep_one(admin, &organization).await?;
        sweep.outcomes.push((organization.public_id, outcome));
    }

    Ok(sweep)
}

async fn sweep_one(admin: &AdminClient, organization: &Organization) -> laravel::Result<Outcome> {
    let Some(tenant) = organization
        .tenant_id
        .as_deref()
        .and_then(|tenant| tenant.parse::<TenantId>().ok())
    else {
        remove(organization).await?;
        return Ok(Outcome::Deleted);
    };

    match admin.delete_tenant(&tenant).await {
        Ok(()) => {
            remove(organization).await?;
            Ok(Outcome::Deleted)
        }
        Err(error) if error.is_not_found() => {
            remove(organization).await?;
            Ok(Outcome::Deleted)
        }
        Err(error) if error.is_conflict("delete_hold") => recheck(admin, organization, &tenant).await,
        Err(error) => {
            tracing::warn!(
                %error,
                organization = %organization.public_id,
                "the cache server did not delete the tenant; the sweep tries again tomorrow"
            );
            Ok(Outcome::Failed)
        }
    }
}

/// After a `delete_hold`: an active tenant was resumed, so the deletion stops; a moved
/// `suspended_at` moves `delete_after`; otherwise the sweep waits for the next day.
async fn recheck(admin: &AdminClient, organization: &Organization, tenant: &TenantId) -> laravel::Result<Outcome> {
    let found = match admin.tenant(tenant).await {
        Ok(found) => found,
        Err(error) if error.is_not_found() => {
            remove(organization).await?;
            return Ok(Outcome::Deleted);
        }
        Err(error) => {
            tracing::warn!(
                %error,
                organization = %organization.public_id,
                "the cache server held the delete and its tenant could not be read; the sweep tries again tomorrow"
            );
            return Ok(Outcome::Failed);
        }
    };

    if found.is_active() {
        stop(organization).await?;
        return Ok(Outcome::Stopped);
    }
    let Some(suspended_at) = found.suspended_at else {
        tracing::warn!(organization = %organization.public_id, "the suspended tenant has no suspended_at");
        return Ok(Outcome::Failed);
    };
    let moved = delete_after(suspended_at)?;
    if organization.delete_after == Some(moved) {
        return Ok(Outcome::Held);
    }
    update!(Organization::query()
        .filter(Organization::id.eq(organization.id))
        .filter(Organization::status.is_in(OrganizationStatus::DOOMED)) {
        delete_after: Some(moved),
        updated_at: laravel::now(),
    })
    .await?;

    Ok(Outcome::Moved)
}

/// The tenant is active again: the organization is no longer deleting.
async fn stop(organization: &Organization) -> laravel::Result<()> {
    db::transaction(async |_| {
        let stopped = update!(Organization::query()
            .filter(Organization::id.eq(organization.id))
            .filter(Organization::status.is_in(OrganizationStatus::DOOMED)) {
            status: OrganizationStatus::Active,
            delete_after: None::<Timestamp>,
            // The tenant is active: a billing suspension, if any, is over. Billing suspends it
            // again on its next run if its rules still say so.
            billing_suspended_at: None::<Timestamp>,
            updated_at: laravel::now(),
        })
        .await?;
        if stopped == 1 {
            AuditEntry::record(
                organization.id,
                None,
                AuditAction::DeletionStopped,
                &organization.name,
                json!({ "tenant": organization.tenant_id }),
            )
            .await?;
        }

        Ok(())
    })
    .await
}
