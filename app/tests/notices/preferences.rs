//! `/orgs/{org}/notices`: each person turns each kind off for one organization. A kind turned off
//! is not mailed to them, except a suspension, which every owner gets.

use app::hosted::notices::mail::NoticeMail;
use app::models::{NoticeKind, NoticePreference, Role};
use laravel::mail;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::support::{OTHER_TENANT, TENANT, Team, batch, deliver, event, hosted, join_request};

fn suspended(n: u8) -> Value {
    event(
        n,
        "tenant.suspended",
        TENANT,
        json!({"tenant": TENANT, "suspended_at": 1_800_000_000}),
    )
}

async fn save(app: &Application, team: &Team, role: Role, enabled: &[&str]) {
    app.put(team.path("/notices"))
        .acting_as(team.user(role))
        .json(json!({ "enabled": enabled }))
        .await
        .assert_redirect_to(team.path("/notices"));
}

/// The page's rows for the account in `role`.
async fn kinds(app: &Application, team: &Team, role: Role) -> Vec<Value> {
    let response = app.get(team.path("/notices")).acting_as(team.user(role)).await;
    response.assert_ok();
    let page = response.assert_inertia();
    page.component("Notices");
    page.prop("kinds")
        .and_then(Value::as_array)
        .cloned()
        .expect("the kinds")
}

#[laravel::test(app = hosted)]
async fn the_page_lists_the_kinds_of_the_viewers_role_each_on_by_default(app: Application) {
    let team = Team::new(TENANT).await;

    let kinds_of = |role| {
        let app = &app;
        let team = &team;
        async move {
            kinds(app, team, role)
                .await
                .iter()
                .map(|row| {
                    assert_eq!(row["enabled"], json!(true), "{row}");
                    (
                        row["kind"].as_str().expect("a kind").to_owned(),
                        row["can_turn_off"] == json!(true),
                    )
                })
                .collect::<Vec<_>>()
        }
    };

    let owner = kinds_of(Role::Owner).await;
    assert_eq!(
        owner,
        [
            ("join_request", true),
            ("token_expiring", true),
            ("quota_warning", true),
            ("quota_full", true),
            ("tenant_suspended", false),
            ("admin_bound", true),
            ("payment_failed", true),
        ]
        .map(|(kind, off)| (kind.to_owned(), off))
    );
    let billing: Vec<String> = kinds_of(Role::Billing)
        .await
        .into_iter()
        .map(|(kind, _)| kind)
        .collect();
    assert_eq!(
        billing,
        ["quota_warning", "quota_full", "tenant_suspended", "payment_failed"]
    );
    assert!(
        kinds_of(Role::Billing).await.iter().all(|(_, off)| *off),
        "billing may turn a suspension off"
    );
    assert!(kinds_of(Role::Member).await.is_empty(), "a member gets no notices");
}

#[laravel::test(app = hosted)]
async fn a_kind_turned_off_is_not_mailed_to_that_person_only(app: Application) {
    let mail = mail::fake();
    let team = Team::new(TENANT).await;
    save(
        &app,
        &team,
        Role::Admin,
        &["token_expiring", "quota_warning", "quota_full"],
    )
    .await;

    deliver(&app, &batch(&[join_request(1, TENANT)])).await.assert_ok();

    mail.assert_queued_where::<NoticeMail>(|queued| queued.has_to("owner@example.test"));
    mail.assert_queued_times::<NoticeMail>(1);
    let rows = kinds(&app, &team, Role::Admin).await;
    let join = rows
        .iter()
        .find(|row| row["kind"] == "join_request")
        .expect("join requests");
    assert_eq!(join["enabled"], json!(false));
}

#[laravel::test(app = hosted)]
async fn a_preference_holds_for_its_organization_only(app: Application) {
    let mail = mail::fake();
    let team = Team::new(TENANT).await;
    let other = Team::named(OTHER_TENANT, "2").await;
    // The admin of the first team is also an admin of the second.
    crate::support::join(&other.organization, &team.admin, Role::Admin).await;
    save(&app, &team, Role::Admin, &[]).await;

    deliver(&app, &batch(&[join_request(1, OTHER_TENANT)]))
        .await
        .assert_ok();

    mail.assert_queued_where::<NoticeMail>(|queued| queued.has_to("admin@example.test"));
}

#[laravel::test(app = hosted)]
async fn an_owner_cannot_turn_off_a_suspension_and_billing_can(app: Application) {
    let mail = mail::fake();
    let team = Team::new(TENANT).await;
    save(&app, &team, Role::Owner, &[]).await;
    save(&app, &team, Role::Billing, &[]).await;

    let stored = NoticePreference::query()
        .filter(NoticePreference::user_id.eq(team.owner.id))
        .filter(NoticePreference::kind.eq(NoticeKind::TenantSuspended))
        .first()
        .await
        .expect("a query")
        .expect("the owner's choice");
    assert!(stored.enabled, "the owner's suspension notice stays on");

    deliver(&app, &batch(&[suspended(1), join_request(2, TENANT)]))
        .await
        .assert_ok();

    mail.assert_queued_where::<NoticeMail>(|queued| {
        queued.has_to("owner@example.test") && queued.mailable().kind == NoticeKind::TenantSuspended
    });
    mail.assert_queued_times::<NoticeMail>(2);
    mail.assert_queued_where::<NoticeMail>(|queued| {
        queued.has_to("admin@example.test") && queued.mailable().kind == NoticeKind::JoinRequest
    });
}

#[laravel::test(app = hosted)]
async fn an_owner_who_had_turned_suspensions_off_still_gets_them(app: Application) {
    let mail = mail::fake();
    let team = Team::new(TENANT).await;
    // A row written another way, such as by an older page, does not silence an owner.
    laravel::model::create!(NoticePreference {
        user_id: team.owner.id,
        organization_id: team.organization.id,
        kind: NoticeKind::TenantSuspended,
        enabled: false,
    })
    .await
    .expect("a preference");

    deliver(&app, &batch(&[suspended(1)])).await.assert_ok();

    mail.assert_queued_where::<NoticeMail>(|queued| queued.has_to("owner@example.test"));
}

#[laravel::test(app = hosted)]
async fn turning_a_kind_back_on_mails_it_again(app: Application) {
    let mail = mail::fake();
    let team = Team::new(TENANT).await;
    save(&app, &team, Role::Owner, &[]).await;
    save(&app, &team, Role::Owner, &["join_request"]).await;

    deliver(&app, &batch(&[join_request(1, TENANT)])).await.assert_ok();

    mail.assert_queued_where::<NoticeMail>(|queued| queued.has_to("owner@example.test"));
}

#[laravel::test(app = hosted)]
async fn someone_outside_the_organization_gets_404(app: Application) {
    let team = Team::new(TENANT).await;
    let other = Team::named(OTHER_TENANT, "2").await;

    app.get(team.path("/notices"))
        .acting_as(&other.owner)
        .await
        .assert_status(404);
    app.put(team.path("/notices"))
        .acting_as(&other.owner)
        .json(json!({ "enabled": [] }))
        .await
        .assert_status(404);
    assert_eq!(NoticePreference::query().count().await.expect("a count"), 0);
}

#[laravel::test(app = hosted)]
async fn an_unknown_kind_is_refused(app: Application) {
    let team = Team::new(TENANT).await;

    let response = app
        .put(team.path("/notices"))
        .acting_as(&team.owner)
        .json(json!({ "enabled": ["everything"] }))
        .await;

    assert_eq!(response.status(), 422);
    assert_eq!(NoticePreference::query().count().await.expect("a count"), 0);
}
