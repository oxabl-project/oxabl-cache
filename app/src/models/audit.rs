use laravel::model::{create, model};
use laravel::time::Timestamp;
use serde_json::Value;

/// One action in an organization: who did it, to whom or what, and when. `details` is small JSON
/// and never holds a secret, such as an invitation's token.
#[model(table = "audit_log")]
pub struct AuditEntry {
    pub id: i64,
    pub organization_id: i64,
    pub actor_id: Option<i64>,
    pub action: String,
    pub target: String,
    pub details: Value,
    pub created_at: Timestamp,
}

/// What the audit log records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditAction {
    OrganizationCreated,
    InvitationSent,
    InvitationResent,
    InvitationRevoked,
    InvitationAccepted,
    RoleChanged,
    MemberRemoved,
    MemberLeft,
    TenantCreated,
    TenantAdopted,
    DeletionRequested,
    DeletionStopped,
    CheckoutStarted,
    PortalOpened,
    SubscriptionChanged,
    SubscriptionCanceled,
    PaymentFailed,
    PaymentRecovered,
    QuotaSet,
    BillingSuspended,
    BillingResumed,
    Lapsed,
    OperatorSuspended,
    OperatorResumed,
    OperatorQuotaSet,
    OverrideEnded,
}

impl AuditAction {
    pub const fn name(self) -> &'static str {
        match self {
            Self::OrganizationCreated => "organization.created",
            Self::InvitationSent => "invitation.sent",
            Self::InvitationResent => "invitation.resent",
            Self::InvitationRevoked => "invitation.revoked",
            Self::InvitationAccepted => "invitation.accepted",
            Self::RoleChanged => "member.role_changed",
            Self::MemberRemoved => "member.removed",
            Self::MemberLeft => "member.left",
            Self::TenantCreated => "tenant.created",
            Self::TenantAdopted => "tenant.adopted",
            Self::DeletionRequested => "organization.deleting",
            Self::DeletionStopped => "organization.deletion_stopped",
            Self::CheckoutStarted => "billing.checkout_started",
            Self::PortalOpened => "billing.portal_opened",
            Self::SubscriptionChanged => "billing.subscription_changed",
            Self::SubscriptionCanceled => "billing.subscription_canceled",
            Self::PaymentFailed => "billing.payment_failed",
            Self::PaymentRecovered => "billing.payment_recovered",
            Self::QuotaSet => "billing.quota_set",
            Self::BillingSuspended => "billing.suspended",
            Self::BillingResumed => "billing.resumed",
            Self::Lapsed => "organization.lapsed",
            Self::OperatorSuspended => "operator.suspended",
            Self::OperatorResumed => "operator.resumed",
            Self::OperatorQuotaSet => "operator.quota_set",
            Self::OverrideEnded => "operator.override_ended",
        }
    }
}

impl AuditEntry {
    /// Writes one entry. Inside a transaction it commits or rolls back with the action.
    pub async fn record(
        organization_id: i64,
        actor_id: Option<i64>,
        action: AuditAction,
        target: &str,
        details: Value,
    ) -> laravel::Result<()> {
        create!(AuditEntry {
            organization_id: organization_id,
            actor_id: actor_id,
            action: action.name(),
            target: target,
            details: details,
            created_at: laravel::now(),
        })
        .await?;

        Ok(())
    }
}
