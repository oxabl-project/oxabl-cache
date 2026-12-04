//! `GET, POST /orgs/{org}/invitations` and `DELETE /orgs/{org}/invitations/{invitation}`: the
//! invitations waiting, a new one by email with a role, and a revoked one. An owner invites with
//! any role; an admin with any but owner, and manages only those invitations.

use laravel::db;
use laravel::inertia::{self, HttpResponse, Page, props};
use laravel::mail;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::invalid;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::invitation_mail::InvitationMail;
use super::{Current, hold};
use crate::http::handlers::sign_in_settings::Notice;
use crate::models::{
    AuditAction, AuditEntry, Invitation, Membership, OrganizationPolicy, PENDING_INVITATIONS_MAX, Role, User,
};

const FULL: &str = "This organization has 50 invitations waiting. Revoke one, or wait until some are accepted.";

#[derive(Serialize)]
struct InvitationRow {
    id: i64,
    email: String,
    role: Role,
    sent_at: Timestamp,
    expires_at: Timestamp,
    expired: bool,
    /// Whether the viewer may resend or revoke it.
    manageable: bool,
}

/// Invitations not accepted and not revoked, the expired ones too, which a resend renews.
fn open(organization_id: i64) -> laravel::db::Builder<Invitation> {
    Invitation::query()
        .filter(Invitation::organization_id.eq(organization_id))
        .filter(Invitation::accepted_at.is_null())
        .filter(Invitation::revoked_at.is_null())
}

/// How many invitations wait now, for the cap.
pub async fn pending_count(organization_id: i64) -> laravel::Result<u64> {
    open(organization_id)
        .filter(Invitation::expires_at.is_future())
        .count()
        .await
}

pub async fn index(current: Current) -> laravel::Result<Page> {
    let Current {
        organization,
        membership: actor,
    } = current;
    actor.authorize(OrganizationPolicy::manage_members, ()).await?;
    let invitations = open(organization.id).order_by(Invitation::sent_at.desc()).get().await?;

    let mut rows = Vec::with_capacity(invitations.len());
    for invitation in invitations {
        rows.push(InvitationRow {
            id: invitation.id,
            manageable: actor
                .can(OrganizationPolicy::manage_invitation, &invitation.role)
                .await?,
            expired: !invitation.is_pending(),
            email: invitation.email,
            role: invitation.role,
            sent_at: invitation.sent_at,
            expires_at: invitation.expires_at,
        });
    }
    let mut roles = Vec::new();
    for role in Role::ALL {
        if actor.can(OrganizationPolicy::invite, &role).await? {
            roles.push(role);
        }
    }

    Ok(inertia::render(
        "Invitations",
        props! {
            organization => props! { id => &organization.public_id, name => &organization.name },
            invitations => rows,
            roles => roles,
            pending_max => PENDING_INVITATIONS_MAX,
        },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct NewInvitation {
    #[transform(lowercase)]
    #[validate(required, email, max_length(255))]
    email: String,
    role: Role,
}

/// Why a new invitation was refused after its form was valid.
enum Refusal {
    Member,
    Invited,
    Full,
}

pub async fn store(
    current: Current,
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<NewInvitation>,
) -> laravel::Result<HttpResponse> {
    current
        .membership
        .authorize(OrganizationPolicy::invite, &form.role)
        .await?;
    let email = Invitation::normalize(&form.email);
    let (token, token_hash) = Invitation::new_token();

    let made = db::transaction(async |_| {
        hold(&current.organization).await?;
        if is_member(current.organization.id, &email).await? {
            return Ok(Err(Refusal::Member));
        }
        let waiting = open(current.organization.id)
            .filter(Invitation::email.eq(&email))
            .filter(Invitation::expires_at.is_future())
            .exists()
            .await?;
        if waiting {
            return Ok(Err(Refusal::Invited));
        }
        if pending_count(current.organization.id).await? >= PENDING_INVITATIONS_MAX as u64 {
            return Ok(Err(Refusal::Full));
        }
        let invitation = create!(Invitation {
            organization_id: current.organization.id,
            email: &email,
            role: form.role,
            token_hash: &token_hash,
            invited_by: user.id,
            expires_at: Invitation::expiry_from_now(),
            sent_at: laravel::now(),
        })
        .await?;
        AuditEntry::record(
            current.organization.id,
            Some(user.id),
            AuditAction::InvitationSent,
            &email,
            json!({ "invitation_id": invitation.id, "role": form.role }),
        )
        .await?;

        Ok(Ok(invitation))
    })
    .await?;

    match made {
        Ok(_) => {}
        Err(Refusal::Member) => invalid!(email => "That email belongs to a member of this organization."),
        Err(Refusal::Invited) => invalid!(email => "That email has an invitation waiting. Resend it instead."),
        Err(Refusal::Full) => invalid!(email => FULL),
    }
    send(&current, &user, &email, form.role, &token).await?;

    back_to_invitations(&current, Notice::ok(format!("An invitation is on its way to {email}.")))
}

/// Mails the link. The token leaves the app only in this mail.
pub async fn send(current: &Current, inviter: &User, email: &str, role: Role, token: &str) -> laravel::Result<()> {
    mail::to(email)
        .queue(InvitationMail::new(
            &current.organization.name,
            &inviter.name,
            role,
            token,
        ))
        .await
}

async fn is_member(organization_id: i64, email: &str) -> laravel::Result<bool> {
    let members = Membership::query()
        .filter(Membership::organization_id.eq(organization_id))
        .pluck(Membership::user_id)
        .await?;

    User::query()
        .filter(User::id.is_in(members))
        .filter(User::email.eq(email))
        .exists()
        .await
}

/// The route's `{invitation}`, by name, after `{org}`.
#[derive(Deserialize)]
pub struct InvitationAddress {
    pub invitation: i64,
}

/// The open invitation of the address, in this organization only, that the viewer may manage.
pub async fn manageable(current: &Current, id: i64) -> laravel::Result<Invitation> {
    let invitation = open(current.organization.id)
        .filter(Invitation::id.eq(id))
        .first()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    current
        .membership
        .authorize(OrganizationPolicy::manage_invitation, &invitation.role)
        .await?;

    Ok(invitation)
}

/// Revokes the invitation: its link stops working at once.
pub async fn destroy(
    current: Current,
    Params(InvitationAddress { invitation }): Params<InvitationAddress>,
) -> laravel::Result<HttpResponse> {
    let invitation = manageable(&current, invitation).await?;
    db::transaction(async |_| {
        // Only while it is still open: an acceptance at the same moment wins or loses whole.
        let revoked = update!(open(current.organization.id).filter(Invitation::id.eq(invitation.id)) {
            revoked_at: laravel::now(),
        })
        .await?;
        if revoked == 0 {
            return Err(laravel::abort(404));
        }
        AuditEntry::record(
            current.organization.id,
            Some(current.membership.user_id),
            AuditAction::InvitationRevoked,
            &invitation.email,
            json!({ "invitation_id": invitation.id, "role": invitation.role }),
        )
        .await
    })
    .await?;

    back_to_invitations(
        &current,
        Notice::ok(format!("The invitation for {} is revoked.", invitation.email)),
    )
}

pub fn back_to_invitations(current: &Current, notice: Notice) -> laravel::Result<HttpResponse> {
    inertia::flash("notice", notice)?;

    inertia::location(format!("{}/invitations", current.organization.path()))
}
