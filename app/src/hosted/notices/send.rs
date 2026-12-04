//! The job that turns one stored event into notices: one mail for each person the event's kind
//! reaches in the organization, unless they turned the kind off there.

use laravel::db::{self, values};
use laravel::mail;
use laravel::queue::{Queueable, job};
use laravel::time::Timestamp;
use serde_json::{Map, Value};

use super::mail::NoticeMail;
use crate::models::{CacheEvent, Membership, NoticeKind, NoticePreference, Organization, User};

/// Mails the notices of one stored event. A failed attempt is tried again with backoff; the
/// unique `(cache_event_id, user_id)` row of each notice, written in the transaction that queues
/// its mail, keeps a retry from mailing anyone twice.
#[derive(Queueable)]
pub struct SendNotices {
    pub event: CacheEvent,
}

#[job(name = "notices.send", tries = 5, backoff = [10.seconds(), 1.minutes(), 5.minutes()])]
impl SendNotices {
    async fn handle(self) -> laravel::Result<()> {
        let event = self.event;
        let (Some(kind), Some(organization_id)) = (NoticeKind::of_event(&event.kind), event.organization_id) else {
            return Ok(());
        };
        let Some(organization) = Organization::find(organization_id).await? else {
            return Ok(());
        };
        let data: Map<String, Value> = serde_json::from_str(&event.data).unwrap_or_default();

        for user in recipients(&organization, kind).await? {
            db::transaction(async |_| {
                let inserted = db::table("notices")
                    .insert_or_ignore(values! {
                        cache_event_id: event.id,
                        user_id: user.id,
                        created_at: Timestamp::from(laravel::now()),
                    })
                    .await?;
                if inserted > 0 {
                    mail::to(&user)
                        .queue(NoticeMail::new(kind, &organization, &data))
                        .await?;
                }
                Ok(())
            })
            .await?;
        }

        Ok(())
    }
}

/// The members of the organization whose role `kind` reaches, less those who turned it off there.
/// A kind a role may not turn off reaches it whatever its preference says.
pub async fn recipients(organization: &Organization, kind: NoticeKind) -> laravel::Result<Vec<User>> {
    let memberships = Membership::query()
        .filter(Membership::organization_id.eq(organization.id))
        .filter(Membership::role.is_in(kind.roles().iter().copied()))
        .get()
        .await?;
    let turned_off = NoticePreference::query()
        .filter(NoticePreference::organization_id.eq(organization.id))
        .filter(NoticePreference::kind.eq(kind))
        .filter(NoticePreference::enabled.eq(false))
        .pluck(NoticePreference::user_id)
        .await?;
    let reached = memberships
        .iter()
        .filter(|membership| !kind.can_turn_off(membership.role) || !turned_off.contains(&membership.user_id))
        .map(|membership| membership.user_id);

    User::query()
        .filter(User::id.is_in(reached))
        .order_by(User::id.asc())
        .get()
        .await
}
