//! `GET /orgs/{org}/members`, `PUT, DELETE /orgs/{org}/members/{membership}`: the members and
//! their roles, a role changed, a member removed, and leaving (removing oneself).
//!
//! The organization keeps at least one owner: the last owner cannot leave, be removed or be
//! demoted. The count is taken inside the change's transaction, after the organization's row is
//! written, so two changes cannot each see the other owner and leave none.

use laravel::db;
use laravel::inertia::{self, HttpResponse, Page, props};
use laravel::model::update;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Current, hold, owner_count};
use crate::http::handlers::sign_in_settings::Notice;
use crate::http::member::{Member, OrgPlace, Place};
use crate::models::{AuditAction, AuditEntry, Membership, OrganizationPolicy, Role, User};

pub const LAST_OWNER: &str = "An organization keeps at least one owner. Make someone else an owner first.";

#[derive(Serialize)]
struct MemberRow {
    id: i64,
    name: String,
    email: String,
    role: Role,
    you: bool,
    /// The roles the viewer may give this member; empty when they may not change it.
    roles: Vec<Role>,
    removable: bool,
}

pub async fn index(current: Current) -> laravel::Result<Page> {
    let Current {
        organization,
        membership: actor,
    } = current;
    let memberships = Membership::query()
        .filter(Membership::organization_id.eq(organization.id))
        .order_by(Membership::created_at.asc())
        .get()
        .await?;
    let users = User::query()
        .filter(User::id.is_in(memberships.iter().map(|membership| membership.user_id)))
        .get()
        .await?;

    let mut rows = Vec::with_capacity(memberships.len());
    for membership in &memberships {
        let Some(user) = users.iter().find(|user| user.id == membership.user_id) else {
            continue;
        };
        let mut roles = Vec::new();
        for role in Role::ALL {
            if actor.can(OrganizationPolicy::change_role, (membership, &role)).await? {
                roles.push(role);
            }
        }
        rows.push(MemberRow {
            id: membership.id,
            name: user.name.clone(),
            email: user.email.clone(),
            role: membership.role,
            you: membership.id == actor.id,
            roles,
            removable: actor.can(OrganizationPolicy::remove, membership).await?,
        });
    }

    Ok(inertia::render(
        "Members",
        props! {
            organization => props! { id => &organization.public_id, name => &organization.name },
            members => rows,
            can_invite => actor.can(OrganizationPolicy::manage_members, ()).await?,
        },
    ))
}

/// The route's `{membership}`, by name, after `{org}`.
#[derive(Deserialize)]
pub struct MemberAddress {
    membership: i64,
}

/// The membership of the address, in this organization only.
async fn target_of(current: &Current, id: i64) -> laravel::Result<Membership> {
    Membership::query()
        .filter(Membership::id.eq(id))
        .filter(Membership::organization_id.eq(current.organization.id))
        .first()
        .await?
        .ok_or_else(|| laravel::abort(404))
}

async fn email_of(membership: &Membership) -> laravel::Result<String> {
    Ok(User::find_or_fail(membership.user_id).await?.email)
}

#[laravel::input]
#[validate(authenticated)]
pub struct RoleChange {
    role: Role,
}

pub async fn update(
    current: Current,
    Params(MemberAddress { membership }): Params<MemberAddress>,
    Valid(form): Valid<RoleChange>,
) -> laravel::Result<HttpResponse> {
    let target = target_of(&current, membership).await?;
    current
        .membership
        .authorize(OrganizationPolicy::change_role, (&target, &form.role))
        .await?;
    let email = email_of(&target).await?;

    let changed = db::transaction(async |_| {
        hold(&current.organization).await?;
        let mut target = Membership::find_or_fail(target.id).await?;
        let from = target.role;
        if from == form.role {
            return Ok(Some(from));
        }
        if from == Role::Owner && owner_count(&current.organization).await? <= 1 {
            return Ok(None);
        }
        update!(target { role: form.role }).await?;
        AuditEntry::record(
            current.organization.id,
            Some(current.membership.user_id),
            AuditAction::RoleChanged,
            &email,
            json!({ "user_id": target.user_id, "from": from, "to": form.role }),
        )
        .await?;

        Ok(Some(from))
    })
    .await?;

    let notice = match changed {
        None => Notice::error(LAST_OWNER),
        Some(_) => Notice::ok(format!("{email} is now {}.", form.role.label())),
    };
    back_to_members(&current, notice)
}

/// Removes a member, or the account itself, which is leaving.
pub async fn destroy(
    current: Current,
    session: Session,
    Params(MemberAddress { membership }): Params<MemberAddress>,
) -> laravel::Result<HttpResponse> {
    let target = target_of(&current, membership).await?;
    current
        .membership
        .authorize(OrganizationPolicy::remove, &target)
        .await?;
    let leaving = target.id == current.membership.id;
    let email = email_of(&target).await?;

    let removed = db::transaction(async |_| {
        hold(&current.organization).await?;
        let target = Membership::find_or_fail(target.id).await?;
        if target.role == Role::Owner && owner_count(&current.organization).await? <= 1 {
            return Ok(false);
        }
        let action = if leaving {
            AuditAction::MemberLeft
        } else {
            AuditAction::MemberRemoved
        };
        AuditEntry::record(
            current.organization.id,
            Some(current.membership.user_id),
            action,
            &email,
            json!({ "user_id": target.user_id, "role": target.role }),
        )
        .await?;
        target.delete().await?;

        Ok(true)
    })
    .await?;

    if !removed {
        return back_to_members(&current, Notice::error(LAST_OWNER));
    }
    if !leaving {
        return back_to_members(&current, Notice::ok(format!("{email} is removed.")));
    }

    // The cache session of the organization left goes with it.
    let place = Place::Organization(OrgPlace {
        public_id: current.organization.public_id.clone(),
        tenant: None,
    });
    Member::forget(&session, &place);
    inertia::flash("notice", Notice::ok(format!("You left {}.", current.organization.name)))?;
    inertia::location("/orgs")
}

fn back_to_members(current: &Current, notice: Notice) -> laravel::Result<HttpResponse> {
    inertia::flash("notice", notice)?;

    inertia::location(format!("{}/members", current.organization.path()))
}
