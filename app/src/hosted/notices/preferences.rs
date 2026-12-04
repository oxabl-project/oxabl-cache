//! `GET, PUT /orgs/{org}/notices`: the account's own notice preferences in this organization. The
//! page lists the kinds that reach the account's role, each on unless turned off. An owner cannot
//! turn off the notice of a suspension.

use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::model::row;
use laravel::prelude::*;
use serde::Serialize;

use crate::hosted::organizations::Current;
use crate::models::{NoticeKind, NoticePreference, OrganizationPolicy};

#[derive(Serialize)]
struct KindRow {
    kind: NoticeKind,
    enabled: bool,
    can_turn_off: bool,
    /// Whether the app mails this kind yet.
    sent: bool,
}

pub async fn show(current: Current) -> laravel::Result<Page> {
    let Current {
        organization,
        membership,
    } = current;
    let choices = NoticePreference::query()
        .filter(NoticePreference::organization_id.eq(organization.id))
        .filter(NoticePreference::user_id.eq(membership.user_id))
        .get()
        .await?;
    let rows: Vec<KindRow> = NoticeKind::ALL
        .into_iter()
        .filter(|kind| kind.reaches(membership.role))
        .map(|kind| {
            let can_turn_off = kind.can_turn_off(membership.role);
            let chosen = choices
                .iter()
                .find(|choice| choice.kind == kind)
                .map(|choice| choice.enabled);
            KindRow {
                kind,
                enabled: !can_turn_off || chosen.unwrap_or(true),
                can_turn_off,
                sent: kind.is_sent(),
            }
        })
        .collect();

    Ok(inertia::render(
        "Notices",
        props! {
            organization => props! { id => &organization.public_id, name => &organization.name },
            role => membership.role,
            kinds => rows,
            manager => membership.can(OrganizationPolicy::manage_members, ()).await?,
        },
    ))
}

/// The kinds the account keeps on; every other kind that reaches its role is turned off.
#[laravel::input]
#[validate(authenticated)]
pub struct NoticeChoices {
    #[validate(max_items(16))]
    pub enabled: Option<Vec<NoticeKind>>,
}

pub async fn update(current: Current, Valid(form): Valid<NoticeChoices>) -> laravel::Result<Redirect> {
    let Current {
        organization,
        membership,
    } = current;
    let enabled = form.enabled.unwrap_or_default();

    db::transaction(async |_| {
        for kind in NoticeKind::ALL.into_iter().filter(|kind| kind.reaches(membership.role)) {
            let on = !kind.can_turn_off(membership.role) || enabled.contains(&kind);
            NoticePreference::upsert(
                row!([NoticePreference {
                    user_id: membership.user_id,
                    organization_id: organization.id,
                    kind: kind,
                    enabled: on,
                }]),
                (
                    NoticePreference::user_id,
                    NoticePreference::organization_id,
                    NoticePreference::kind,
                ),
                [NoticePreference::enabled],
            )
            .await?;
        }
        Ok(())
    })
    .await?;

    Ok(Redirect::to(format!("{}/notices", organization.path())).with("status", "Your notices are saved."))
}
