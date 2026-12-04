//! Each kind of event reaches exactly the roles it is for, in the organization that owns the
//! tenant, and nobody else. A mail names ids and numbers only.

use app::hosted::notices::mail::NoticeMail;
use app::models::{NoticeKind, Role};
use laravel::mail::{self, MailFake};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::support::{CACHE, OTHER_TENANT, TENANT, Team, batch, deliver, event, hosted, join_request};

/// The addresses mailed a notice of `kind`, sorted.
fn mailed(mail: &MailFake, kind: NoticeKind) -> Vec<String> {
    let mut emails: Vec<String> = mail
        .queued::<NoticeMail>()
        .iter()
        .filter(|queued| queued.mailable().kind == kind)
        .flat_map(|queued| {
            ["owner", "admin", "billing", "member"]
                .into_iter()
                .flat_map(|role| [format!("{role}@example.test"), format!("{role}2@example.test")])
                .filter(|email| queued.has_to(email))
                .collect::<Vec<_>>()
        })
        .collect();
    emails.sort();
    emails
}

fn emails(roles: &[Role]) -> Vec<String> {
    let mut emails: Vec<String> = roles
        .iter()
        .map(|role| format!("{}@example.test", role.label()))
        .collect();
    emails.sort();
    emails
}

fn events() -> Vec<(NoticeKind, Value)> {
    vec![
        (NoticeKind::JoinRequest, join_request(1, TENANT)),
        (
            NoticeKind::TokenExpiring,
            event(
                2,
                "token.expiring",
                TENANT,
                json!({"tenant": TENANT, "token": "abcdefghjkmnpqrs", "principal": "p_0000000000000000000000000a", "expires_at": 1_900_000_000, "days": 14}),
            ),
        ),
        (
            NoticeKind::QuotaWarning,
            event(
                3,
                "quota.warning",
                TENANT,
                json!({"tenant": TENANT, "cache": CACHE, "used_bytes": 858_993_459u64, "quota_bytes": 1_073_741_824u64}),
            ),
        ),
        (
            NoticeKind::QuotaFull,
            event(
                4,
                "quota.full",
                TENANT,
                json!({"tenant": TENANT, "cache": null, "used_bytes": 1_073_741_824u64, "quota_bytes": 1_073_741_824u64}),
            ),
        ),
        (
            NoticeKind::TenantSuspended,
            event(
                5,
                "tenant.suspended",
                TENANT,
                json!({"tenant": TENANT, "suspended_at": 1_800_000_000}),
            ),
        ),
        (
            NoticeKind::AdminBound,
            event(
                6,
                "admin.bound",
                TENANT,
                json!({"tenant": TENANT, "principal": "p_0000000000000000000000000b", "via": "promotion", "by": "p_0000000000000000000000000a"}),
            ),
        ),
    ]
}

#[laravel::test(app = hosted)]
async fn each_kind_reaches_exactly_its_roles_in_the_tenants_organization(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;
    // The same roles in another organization, with another tenant, hear of nothing.
    Team::named(OTHER_TENANT, "2").await;
    let events = events();
    let all: Vec<Value> = events.iter().map(|(_, event)| event.clone()).collect();

    deliver(&app, &batch(&all)).await.assert_ok();

    let expected = [
        (NoticeKind::JoinRequest, emails(&[Role::Owner, Role::Admin])),
        (NoticeKind::TokenExpiring, emails(&[Role::Owner, Role::Admin])),
        (
            NoticeKind::QuotaWarning,
            emails(&[Role::Owner, Role::Admin, Role::Billing]),
        ),
        (
            NoticeKind::QuotaFull,
            emails(&[Role::Owner, Role::Admin, Role::Billing]),
        ),
        (NoticeKind::TenantSuspended, emails(&[Role::Owner, Role::Billing])),
        (NoticeKind::AdminBound, emails(&[Role::Owner])),
    ];
    for (kind, emails) in expected {
        assert_eq!(mailed(&mail, kind), emails, "{kind:?}");
    }
    mail.assert_queued_times::<NoticeMail>(2 + 2 + 3 + 3 + 2 + 1);
}

#[laravel::test(app = hosted)]
async fn every_owner_hears_of_a_suspension(app: Application) {
    let mail = mail::fake();
    let team = Team::new(TENANT).await;
    let second = crate::support::account("second-owner@example.test").await;
    crate::support::join(&team.organization, &second, Role::Owner).await;
    let (_, suspended) = events().remove(4);

    deliver(&app, &batch(&[suspended])).await.assert_ok();

    for email in [
        "owner@example.test",
        "second-owner@example.test",
        "billing@example.test",
    ] {
        mail.assert_queued_where::<NoticeMail>(|queued| queued.has_to(email));
    }
    mail.assert_queued_times::<NoticeMail>(3);
}

#[laravel::test(app = hosted)]
async fn a_mail_says_what_happened_and_links_to_where_to_act(app: Application) {
    let mail = mail::fake();
    let team = Team::new(TENANT).await;

    deliver(&app, &batch(&[join_request(1, TENANT)])).await.assert_ok();

    let link = format!("http://localhost{}", team.path(&format!("/caches/{CACHE}")));
    mail.assert_queued_where::<NoticeMail>(|queued| {
        queued.subject() == format!("Someone asked to join cache {CACHE} of Example Works")
            && queued
                .text()
                .is_some_and(|text| text.contains(&link) && text.contains("/notices"))
    });
}

#[laravel::test(app = hosted)]
async fn no_secret_id_token_or_descriptor_reaches_a_mail(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;
    // A server that put such values in an event, under its fields or beside them, still mails ids
    // and numbers only.
    let id_token = "eyJhbGciOiJFUzI1NiJ9.eyJzdWIiOiJib2IifQ.c2lnbmF0dXJlLW9mLXRoZS1pZC10b2tlbi1mb3ItdGhlLXRlc3Q";
    let descriptor = "oxabl-cache-member-1qwertyuiopasdfghjklzxcvbnm0123456789";
    let token = "oxc_abcdefghjkmnpqrs_secretpartofthetokenthatisfiftytwocharslong0000";
    let leaky = event(
        7,
        "join_request.created",
        TENANT,
        json!({"tenant": TENANT, "cache": descriptor, "request": id_token, "principal": token, "id_token": id_token, "descriptor": descriptor}),
    );
    let bound = event(
        8,
        "admin.bound",
        TENANT,
        json!({"tenant": TENANT, "principal": id_token, "via": "invite", "invite": token, "invited_by": descriptor}),
    );

    let expiring = event(
        9,
        "token.expiring",
        TENANT,
        json!({"tenant": TENANT, "token": token, "principal": descriptor, "expires_at": 1_900_000_000, "days": 3}),
    );

    deliver(&app, &batch(&[leaky, bound, expiring])).await.assert_ok();

    let signature = id_token.rsplit('.').next().expect("a signature");
    let token_secret = token.rsplit_once('_').expect("a secret part").1;
    let checked = [
        ("the ID token's signature", signature),
        ("the descriptor", descriptor),
        ("the token's secret", token_secret),
        ("the event sink's secret", crate::support::SECRET),
    ];
    let queued = mail.queued::<NoticeMail>();
    assert_eq!(
        queued.len(),
        5,
        "the owner and the admin twice, and the owner once more"
    );
    for (what, part) in checked {
        assert!(part.len() >= 20, "{what} is long enough to mean a leak");
        for mail in &queued {
            let text = mail.text().unwrap_or_default();
            assert!(!text.contains(part), "{what} is in a mail: {text}");
            assert!(!mail.subject().contains(part), "{what} is in a subject");
        }
    }
}
