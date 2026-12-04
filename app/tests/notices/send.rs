//! The job that mails an event's notices: queued once for each new event, and safe to run again,
//! since one event mails one person at most once.

use app::hosted::notices::mail::NoticeMail;
use app::hosted::notices::send::SendNotices;
use app::models::{CacheEvent, Notice};
use laravel::db::{self, values};
use laravel::mail;
use laravel::queue;
use laravel::testing::prelude::*;

use crate::support::{TENANT, Team, batch, deliver, event_id, hosted, join_request};

async fn the_event(n: u8) -> CacheEvent {
    CacheEvent::first_where(CacheEvent::event_id.eq(event_id(n)))
        .await
        .expect("a query")
        .expect("the event")
}

#[laravel::test(app = hosted)]
async fn a_new_event_queues_one_job_and_a_redelivery_queues_none(app: Application) {
    let queue = queue::fake();
    Team::new(TENANT).await;

    deliver(&app, &batch(&[join_request(1, TENANT)])).await.assert_ok();
    deliver(&app, &batch(&[join_request(1, TENANT)])).await.assert_ok();

    queue.assert_pushed_times::<SendNotices>(1);
}

#[laravel::test(app = hosted)]
async fn a_job_run_again_mails_nobody_twice(app: Application) {
    let queue = queue::fake();
    let mail = mail::fake();
    Team::new(TENANT).await;
    deliver(&app, &batch(&[join_request(1, TENANT)])).await.assert_ok();
    queue.assert_pushed_times::<SendNotices>(1);

    app.job(SendNotices {
        event: the_event(1).await,
    })
    .await
    .assert_succeeded();
    app.job(SendNotices {
        event: the_event(1).await,
    })
    .await
    .assert_succeeded();

    mail.assert_queued_times::<NoticeMail>(2);
    assert_eq!(Notice::query().count().await.expect("a count"), 2);
}

#[laravel::test(app = hosted)]
async fn a_retry_after_a_partial_run_mails_only_who_was_not_mailed(app: Application) {
    let queue = queue::fake();
    let mail = mail::fake();
    let team = Team::new(TENANT).await;
    deliver(&app, &batch(&[join_request(1, TENANT)])).await.assert_ok();
    queue.assert_pushed_times::<SendNotices>(1);
    let event = the_event(1).await;
    // The first attempt mailed the owner, then failed.
    db::table("notices")
        .insert(values! {
            cache_event_id: event.id,
            user_id: team.owner.id,
            created_at: laravel::time::Timestamp::from(laravel::now()),
        })
        .await
        .expect("the owner's notice");

    app.job(SendNotices { event }).await.assert_succeeded();

    mail.assert_queued_times::<NoticeMail>(1);
    mail.assert_queued_where::<NoticeMail>(|queued| queued.has_to("admin@example.test"));
}
