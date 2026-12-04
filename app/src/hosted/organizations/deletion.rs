//! `GET, POST /orgs/{org}/deletion`: an owner deletes the organization, after a recent
//! re-authentication and with its name typed out.
//!
//! Without a tenant the organization goes at once. With one, the tenant is suspended, the
//! organization is marked `deleting` with `delete_after` (the server's `suspended_at` plus 31
//! days), and the teardown sweep deletes both later (`crate::hosted::teardown`).

use laravel::db;
use laravel::http::{Next, middleware};
use laravel::inertia::{self, HttpResponse, Page, props};
use laravel::model::update;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde_json::json;

use super::Current;
use crate::cache::{Error, Provisioning, TenantId};
use crate::config::billing::Billing;
use crate::hosted::accounts::recent;
use crate::hosted::billing::events::is_live;
use crate::hosted::billing::stripe::Stripe;
use crate::hosted::teardown;
use crate::http::handlers::sign_in_settings::Notice;
use crate::http::member::{Member, OrgPlace, Place};
use crate::models::{AuditAction, AuditEntry, Invitation, Organization, OrganizationPolicy, OrganizationStatus, User};

const OWNER_ONLY: &str = "Only an owner deletes the organization.";
const NAME_MISMATCH: &str = "Type the organization's name exactly as it is shown to delete it.";
const DELETING: &str = "This organization is being deleted already.";
const NOT_CONFIGURED: &str = "The hosted service has no operator token, so it cannot suspend this organization's \
                              tenant. Nothing changed; tell the service's operators.";
const OPERATOR_REFUSED: &str = "The cache server refused this service's operator token the scope tenants:write, so \
                                the tenant was not suspended. Nothing changed; tell the service's operators.";
const BILLING_NOT_CONFIGURED: &str = "The organization has a subscription, and billing is not configured on this \
                                      service, so it cannot be cancelled. Nothing changed; tell the service's \
                                      operators.";
const CANCELED_ALREADY: &str = "The organization's subscription is cancelled already: choose a plan on its billing \
                                page to keep it.";
const NO_TENANT_ON_SERVER: &str = "The cache server does not know this organization's tenant. Nothing changed; tell \
                                   the service's operators.";

/// The guard of the deletion: an owner, after a recent re-authentication. Anyone else in the
/// organization gets 403; a request without a recent confirmation goes through
/// `/confirm-password` and comes back.
#[middleware]
pub async fn owner_recently_confirmed(request: Request, next: Next) -> laravel::Result<Response> {
    let Some(current) = request.extension::<Current>().cloned() else {
        return Err(laravel::abort(404));
    };
    if !current.membership.can(OrganizationPolicy::delete, ()).await? {
        return Err(laravel::abort_with(403, OWNER_ONLY));
    }
    let user: Option<User> = request.user().await?;
    let session = request.session()?;
    if user.is_some_and(|user| recent::is_recent(session, &user)) {
        return Ok(next.run(request).await);
    }

    Ok(recent::ask_for_confirmation(&request))
}

pub async fn show(current: Current) -> Page {
    let organization = &current.organization;

    inertia::render(
        "OrganizationDeletion",
        props! {
            organization => props! {
                id => &organization.public_id,
                name => &organization.name,
                has_tenant => organization.tenant_id.is_some(),
                deleting => organization.is_deleting(),
                delete_after => organization.delete_after.map(|at| at.as_second()),
            },
        },
    )
}

#[laravel::input]
#[validate(authenticated)]
pub struct Deletion {
    #[validate(required, max_length(200))]
    name: String,
}

pub async fn store(
    current: Current,
    session: Session,
    provisioning: Inject<Provisioning>,
    Valid(form): Valid<Deletion>,
) -> laravel::Result<HttpResponse> {
    let organization = &current.organization;
    if organization.is_deleting() {
        return back(&current, Notice::error(DELETING));
    }
    if form.name.trim() != organization.name {
        return back(&current, Notice::error(NAME_MISMATCH));
    }
    let tenant = match organization.tenant_id.as_deref().map(str::parse::<TenantId>) {
        None => None,
        Some(Ok(tenant)) => Some(tenant),
        Some(Err(_)) => return Err(laravel::Error::msg("the organization's tenant id is not a tenant id")),
    };
    let admin = provisioning.client();
    if tenant.is_some() && admin.is_none() {
        return back(&current, Notice::error(NOT_CONFIGURED));
    }
    let canceled = match cancel_subscription(&current).await? {
        Ok(canceled) => canceled,
        Err(message) => return back(&current, Notice::error(message)),
    };
    // A failure after the cancellation says that the subscription is gone already.
    let fail = |message: &str| {
        let message = if canceled {
            format!("{message} {CANCELED_ALREADY}")
        } else {
            message.to_owned()
        };
        back(&current, Notice::error(message))
    };

    let (Some(tenant), Some(admin)) = (tenant, admin) else {
        teardown::remove(organization).await?;
        forget_cache_session(&session, organization);
        inertia::flash("notice", Notice::ok(format!("{} is deleted.", organization.name)))?;
        return inertia::location("/orgs");
    };
    let suspended = match admin.suspend_tenant(&tenant).await {
        Ok(suspended) => suspended,
        Err(error) if error.is_forbidden() => {
            tracing::error!("the cache server refused the operator token the scope tenants:write");
            return fail(OPERATOR_REFUSED);
        }
        Err(error) if error.is_not_found() => {
            tracing::error!(organization = %organization.public_id, "the cache server does not know the tenant");
            return fail(NO_TENANT_ON_SERVER);
        }
        Err(error) => {
            tracing::warn!(%error, "the cache server did not suspend the tenant");
            return fail(&not_suspended(&error));
        }
    };
    let Some(suspended_at) = suspended.suspended_at else {
        tracing::error!(organization = %organization.public_id, "the suspended tenant has no suspended_at");
        return fail("The cache server's answer had no suspension time. Nothing changed; try again.");
    };
    let delete_after = teardown::delete_after(suspended_at)?;
    mark_deleting(&current, delete_after).await?;
    forget_cache_session(&session, organization);

    inertia::flash(
        "notice",
        Notice::ok(format!(
            "{} is being deleted. Its tenant is suspended, and the tenant and the organization are deleted after {}.",
            organization.name,
            delete_after.strftime("%Y-%m-%d %H:%M UTC")
        )),
    )?;

    inertia::location(organization.path())
}

/// Cancels the organization's subscription in Stripe first, at once, so nothing is charged for
/// an organization on its way out. Without a live subscription there is nothing to cancel. When
/// Stripe does not cancel it, nothing else happens and the page says why.
async fn cancel_subscription(current: &Current) -> laravel::Result<Result<bool, String>> {
    let organization = &current.organization;
    let live = organization.subscription_status.as_deref().is_some_and(is_live);
    let Some(subscription) = organization.stripe_subscription_id.as_deref().filter(|_| live) else {
        return Ok(Ok(false));
    };
    let billing = laravel::config().section::<Billing>().clone();
    let Some(stripe) = Stripe::from_config(&billing) else {
        return Ok(Err(BILLING_NOT_CONFIGURED.to_owned()));
    };
    if let Err(error) = stripe.cancel(subscription).await {
        tracing::warn!(%error, organization = %organization.public_id, "Stripe did not cancel the subscription");
        return Ok(Err(format!(
            "Stripe did not cancel the organization's subscription ({error}), so nothing changed. Try again."
        )));
    }
    update!(Organization::query().filter(Organization::id.eq(organization.id)) {
        subscription_status: Some("canceled".to_owned()),
        updated_at: laravel::now(),
    })
    .await?;
    AuditEntry::record(
        organization.id,
        Some(current.membership.user_id),
        AuditAction::SubscriptionCanceled,
        &organization.name,
        json!({ "subscription": subscription }),
    )
    .await?;

    Ok(Ok(true))
}

/// Marks the organization `deleting`, revokes its open invitations and writes the audit row, in one
/// transaction, only while it is not deleting yet.
async fn mark_deleting(current: &Current, delete_after: Timestamp) -> laravel::Result<()> {
    let organization = &current.organization;
    db::transaction(async |_| {
        let marked = update!(Organization::query()
            .filter(Organization::id.eq(organization.id))
            .filter(Organization::status.is_in([OrganizationStatus::Active, OrganizationStatus::Lapsed])) {
            status: OrganizationStatus::Deleting,
            delete_after: Some(delete_after),
            updated_at: laravel::now(),
        })
        .await?;
        if marked == 0 {
            return Ok(());
        }
        let revoked = update!(Invitation::query()
            .filter(Invitation::organization_id.eq(organization.id))
            .filter(Invitation::accepted_at.is_null())
            .filter(Invitation::revoked_at.is_null()) {
            revoked_at: Some(Timestamp::from(laravel::now())),
            updated_at: laravel::now(),
        })
        .await?;
        AuditEntry::record(
            organization.id,
            Some(current.membership.user_id),
            AuditAction::DeletionRequested,
            &organization.name,
            json!({
                "tenant": organization.tenant_id,
                "delete_after": delete_after.as_second(),
                "invitations_revoked": revoked,
            }),
        )
        .await?;

        Ok(())
    })
    .await
}

fn not_suspended(error: &Error) -> String {
    if error.is_transient() {
        return "The cache server did not answer, so the tenant was not suspended. Nothing changed; try again."
            .to_owned();
    }

    format!("The cache server did not suspend the tenant: {error}. Nothing changed.")
}

/// The account's own cache session of the organization goes: the server refuses it now.
fn forget_cache_session(session: &Session, organization: &Organization) {
    let place = Place::Organization(OrgPlace {
        public_id: organization.public_id.clone(),
        tenant: None,
    });
    Member::forget(session, &place);
}

fn back(current: &Current, notice: Notice) -> laravel::Result<HttpResponse> {
    inertia::flash("notice", notice)?;

    inertia::location(format!("{}/deletion", current.organization.path()))
}

/// The pages a deleting organization still offers, after `/orgs/{org}`: its home, its members,
/// its audit log and this page. Every other page of it, its caches included, is closed.
const OPEN_WHILE_DELETING: [&str; 4] = ["", "/members", "/audit-log", "/deletion"];

/// Whether a deleting organization still offers the page at `rest`, the path after `/orgs/{org}`.
pub fn open_while_deleting(rest: &str) -> bool {
    OPEN_WHILE_DELETING.iter().any(|open| {
        rest == *open || (!open.is_empty() && rest.strip_prefix(open).is_some_and(|more| more.starts_with('/')))
    })
}

/// A closed page of a deleting organization: a page goes to the organization's home, which says
/// why; any other request is refused.
pub fn closed(request: &Request, organization: &Organization) -> laravel::Result<Response> {
    if request.method() == laravel::http::Method::GET && !request.wants_json() {
        return Ok(Redirect::to(organization.path()).into_response());
    }

    Err(laravel::abort_with(409, DELETING))
}
