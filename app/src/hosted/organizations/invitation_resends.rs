//! `POST /orgs/{org}/invitations/{invitation}/resend`: the invitation mailed again with a new
//! link, valid seven days from now. The old link stops working, since only one token's hash is
//! kept.

use laravel::db;
use laravel::inertia::HttpResponse;
use laravel::model::update;
use laravel::prelude::*;
use serde_json::json;

use super::invitations::{InvitationAddress, back_to_invitations, manageable, pending_count, send};
use super::{Current, hold};
use crate::http::handlers::sign_in_settings::Notice;
use crate::models::{AuditAction, AuditEntry, Invitation, PENDING_INVITATIONS_MAX, User};

pub async fn store(
    current: Current,
    Authenticated(user): Authenticated<User>,
    Params(InvitationAddress { invitation }): Params<InvitationAddress>,
) -> laravel::Result<HttpResponse> {
    let invitation = manageable(&current, invitation).await?;
    let (token, token_hash) = Invitation::new_token();

    let renewed = db::transaction(async |_| {
        hold(&current.organization).await?;
        let mut invitation = Invitation::find_or_fail(invitation.id).await?;
        if invitation.accepted_at.is_some() || invitation.revoked_at.is_some() {
            return Err(laravel::abort(404));
        }
        // An expired invitation comes back to the waiting ones, under the same cap.
        let full = pending_count(current.organization.id).await? >= PENDING_INVITATIONS_MAX as u64;
        if !invitation.is_pending() && full {
            return Ok(None);
        }
        update!(invitation {
            token_hash: &token_hash,
            expires_at: Invitation::expiry_from_now(),
            sent_at: laravel::now(),
        })
        .await?;
        AuditEntry::record(
            current.organization.id,
            Some(user.id),
            AuditAction::InvitationResent,
            &invitation.email,
            json!({ "invitation_id": invitation.id, "role": invitation.role }),
        )
        .await?;

        Ok(Some(invitation))
    })
    .await?;

    let Some(invitation) = renewed else {
        return back_to_invitations(
            &current,
            Notice::error("This organization has 50 invitations waiting. Revoke one first."),
        );
    };
    send(&current, &user, &invitation.email, invitation.role, &token).await?;

    back_to_invitations(
        &current,
        Notice::ok(format!("A new link is on its way to {}.", invitation.email)),
    )
}
