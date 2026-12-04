//! `GET /invitations/{token}`, `GET, POST /invitation`: the link of an invitation's mail, the page
//! that shows it, and its acceptance.
//!
//! The link's token goes into the encrypted session at once and the browser moves on to
//! `/invitation`, so no page, prop or later address carries it. Accepting needs a logged-in
//! account whose verified email is the invited one (in any case). Anyone else learns only which
//! email the invitation is for, never the organization. A link works once, for seven days, until
//! it is revoked or a resend replaces it.

use laravel::db;
use laravel::inertia::{self, HttpResponse, Page, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use serde_json::json;

use super::membership_of;
use crate::http::handlers::sign_in_settings::Notice;
use crate::models::{AuditAction, AuditEntry, Invitation, Membership, Organization, TOKEN_CHARS, User};

const TOKEN: &str = "invitation_token";

/// Keeps the token in the session, out of the address bar and the history.
pub async fn show(session: Session, Params(token): Params<String>) -> Redirect {
    session.put(TOKEN, token);

    Redirect::to("/invitation")
}

/// What the account may do with the invitation in its session.
enum Standing {
    /// No link was opened in this session.
    Missing,
    /// Tampered, used, revoked, replaced by a resend, or expired: all look the same.
    Invalid,
    WrongAccount {
        email: String,
    },
    Unverified {
        email: String,
    },
    AlreadyMember {
        organization: Box<Organization>,
    },
    Ready {
        invitation: Box<Invitation>,
        organization: Box<Organization>,
    },
}

impl Standing {
    fn state(&self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Invalid => "invalid",
            Self::WrongAccount { .. } => "wrong_account",
            Self::Unverified { .. } => "unverified",
            Self::AlreadyMember { .. } => "already_member",
            Self::Ready { .. } => "ready",
        }
    }
}

async fn standing(session: &Session, user: &User) -> laravel::Result<Standing> {
    let Some(token) = session.get::<String>(TOKEN) else {
        return Ok(Standing::Missing);
    };
    let well_formed = token.len() == TOKEN_CHARS && token.bytes().all(|byte| byte.is_ascii_alphanumeric());
    if !well_formed {
        return Ok(Standing::Invalid);
    }
    let found = Invitation::first_where(Invitation::token_hash.eq(Invitation::hash(&token))).await?;
    let Some(invitation) = found.filter(Invitation::is_pending) else {
        return Ok(Standing::Invalid);
    };
    if Invitation::normalize(&user.email) != invitation.email {
        return Ok(Standing::WrongAccount {
            email: invitation.email,
        });
    }
    if user.email_verified_at.is_none() {
        return Ok(Standing::Unverified {
            email: invitation.email,
        });
    }
    let organization = Organization::find_or_fail(invitation.organization_id).await?;
    if membership_of(&organization, user.id).await?.is_some() {
        return Ok(Standing::AlreadyMember {
            organization: Box::new(organization),
        });
    }

    Ok(Standing::Ready {
        invitation: Box::new(invitation),
        organization: Box::new(organization),
    })
}

pub async fn create(Authenticated(user): Authenticated<User>, session: Session) -> laravel::Result<Page> {
    let standing = standing(&session, &user).await?;
    let state = standing.state();
    let page = match standing {
        Standing::Missing | Standing::Invalid => props! { state => state },
        Standing::WrongAccount { email } | Standing::Unverified { email } => {
            props! { state => state, email => email, account_email => &user.email }
        }
        Standing::AlreadyMember { organization } => props! {
            state => state,
            organization => props! { id => organization.public_id, name => organization.name },
        },
        Standing::Ready {
            invitation,
            organization,
        } => {
            let inviter = match invitation.invited_by {
                Some(id) => User::find(id).await?.map(|inviter| inviter.name),
                None => None,
            };
            props! {
                state => state,
                organization => props! { id => organization.public_id, name => organization.name },
                role => invitation.role,
                inviter => inviter,
            }
        }
    };

    Ok(inertia::render("Invitation", page))
}

/// Accepts once: the invitation is marked accepted only while it is still open, in the same
/// transaction as the membership, so a second acceptance, a revoke or an expiry in between wins
/// or loses whole.
pub async fn store(Authenticated(user): Authenticated<User>, session: Session) -> laravel::Result<HttpResponse> {
    let Standing::Ready {
        invitation,
        organization,
    } = standing(&session, &user).await?
    else {
        return inertia::location("/invitation");
    };

    let accepted = db::transaction(async |_| {
        let taken = update!(Invitation::query()
            .filter(Invitation::id.eq(invitation.id))
            .filter(Invitation::accepted_at.is_null())
            .filter(Invitation::revoked_at.is_null())
            .filter(Invitation::expires_at.is_future())
            .filter(Invitation::token_hash.eq(&invitation.token_hash)) {
            accepted_at: laravel::now(),
        })
        .await?;
        if taken == 0 {
            return Ok(false);
        }
        create!(Membership {
            organization_id: organization.id,
            user_id: user.id,
            role: invitation.role,
        })
        .await?;
        AuditEntry::record(
            organization.id,
            Some(user.id),
            AuditAction::InvitationAccepted,
            &invitation.email,
            json!({ "invitation_id": invitation.id, "user_id": user.id, "role": invitation.role }),
        )
        .await?;

        Ok(true)
    })
    .await?;

    if !accepted {
        return inertia::location("/invitation");
    }
    session.forget(TOKEN);
    inertia::flash(
        "notice",
        Notice::ok(format!(
            "You joined {} as {}.",
            organization.name,
            invitation.role.label()
        )),
    )?;

    inertia::location(organization.path())
}
