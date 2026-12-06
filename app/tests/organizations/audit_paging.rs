//! The audit log pages: 50 rows a page, newest first, each row once, and never another
//! organization's.

use app::http::cursor::PAGE_SIZE;
use app::models::{AuditAction, AuditEntry, Role};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::support::{Team, hosted};

async fn log(team: &Team, rows: usize, label: &str) {
    for n in 0..rows {
        AuditEntry::record(
            team.organization.id,
            Some(team.owner.id),
            AuditAction::InvitationSent,
            &format!("{label}-{n:03}@example.test"),
            json!({}),
        )
        .await
        .expect("an entry");
    }
}

struct Seen {
    ids: Vec<i64>,
    targets: Vec<String>,
    pages: Vec<usize>,
}

/// Follows "Older" from the newest page to the oldest, as a person does.
async fn walk(app: &Application, team: &Team) -> Seen {
    let mut seen = Seen {
        ids: Vec::new(),
        targets: Vec::new(),
        pages: Vec::new(),
    };
    let mut address = team.path("/audit-log");
    for round in 0.. {
        assert!(round < 20, "the pages never end");
        let page = app.get(&address).acting_as(&team.owner).await;
        page.assert_ok();
        let page = page.assert_inertia();
        page.equals("newest", round == 0);
        let Some(Value::Array(entries)) = page.prop("entries").cloned() else {
            panic!("entries");
        };
        seen.pages.push(entries.len());
        for entry in &entries {
            seen.ids.push(entry["id"].as_i64().expect("an id"));
            seen.targets
                .push(entry["target"].as_str().expect("a target").to_owned());
        }
        match page.prop("older").and_then(Value::as_str) {
            Some(cursor) => address = team.path(&format!("/audit-log?before={cursor}")),
            None => break,
        }
    }

    seen
}

#[laravel::test(app = hosted)]
async fn an_organization_with_120_records_pages_through_all_of_them(app: Application) {
    let team = Team::new().await;
    log(&team, 120, "person").await;

    let seen = walk(&app, &team).await;

    assert_eq!(seen.pages, [PAGE_SIZE as usize, PAGE_SIZE as usize, 20]);
    let mut stored: Vec<i64> = AuditEntry::query()
        .filter(AuditEntry::organization_id.eq(team.organization.id))
        .get()
        .await
        .expect("a query")
        .iter()
        .map(|entry| entry.id)
        .collect();
    stored.sort_by(|a, b| b.cmp(a));
    assert_eq!(stored.len(), 120);
    assert_eq!(seen.ids, stored, "every record once, newest first");
    assert_eq!(seen.targets[0], "person-119@example.test");
    assert_eq!(seen.targets[119], "person-000@example.test");
}

#[laravel::test(app = hosted)]
async fn exactly_one_page_has_no_older_link(app: Application) {
    let team = Team::new().await;
    log(&team, PAGE_SIZE as usize, "person").await;

    let seen = walk(&app, &team).await;

    assert_eq!(seen.pages, [PAGE_SIZE as usize]);
}

#[laravel::test(app = hosted)]
async fn a_page_older_than_the_oldest_row_says_so(app: Application) {
    let team = Team::new().await;
    log(&team, 3, "person").await;
    let oldest = AuditEntry::query()
        .filter(AuditEntry::organization_id.eq(team.organization.id))
        .order_by(AuditEntry::id.asc())
        .first()
        .await
        .expect("a query")
        .expect("a row");

    app.get(team.path(&format!("/audit-log?before={}", oldest.id)))
        .acting_as(&team.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("entries", 0)
        .equals("older", Value::Null)
        .equals("newest", false);
}

#[laravel::test(app = hosted)]
async fn two_organizations_never_mix_and_a_foreign_cursor_is_refused(app: Application) {
    let ours = Team::new().await;
    let theirs = Team::numbered(1).await;
    for _ in 0..3 {
        log(&ours, 20, "ours").await;
        log(&theirs, 20, "theirs").await;
    }

    let ours_seen = walk(&app, &ours).await;
    let theirs_seen = walk(&app, &theirs).await;

    assert_eq!(ours_seen.ids.len(), 60);
    assert_eq!(theirs_seen.ids.len(), 60);
    assert!(ours_seen.targets.iter().all(|target| target.starts_with("ours-")));
    assert!(theirs_seen.targets.iter().all(|target| target.starts_with("theirs-")));

    for foreign in [theirs_seen.ids[10], theirs_seen.ids[0], theirs_seen.ids[59]] {
        let response = app
            .get(ours.path(&format!("/audit-log?before={foreign}")))
            .acting_as(&ours.owner)
            .await;
        response.assert_status(404);
        response.assert_dont_see("theirs-");
    }
    app.get(ours.path("/audit-log?before=99999999"))
        .acting_as(&ours.owner)
        .await
        .assert_status(404);
}

#[laravel::test(app = hosted)]
async fn a_member_who_may_not_read_the_log_gets_what_they_get_today(app: Application) {
    let team = Team::new().await;
    let outsider = Team::numbered(1).await;
    log(&team, 60, "person").await;
    let first = AuditEntry::query()
        .filter(AuditEntry::organization_id.eq(team.organization.id))
        .order_by(AuditEntry::id.desc())
        .first()
        .await
        .expect("a query")
        .expect("a row");

    for role in [Role::Billing, Role::Member] {
        for path in [
            "/audit-log",
            &format!("/audit-log?before={}", first.id),
            "/audit-log?before=nonsense",
        ] {
            let response = app.get(team.path(path)).acting_as(team.user(role)).await;
            response.assert_forbidden();
            response.assert_dont_see("person-");
        }
    }
    for path in ["/audit-log", &format!("/audit-log?before={}", first.id)] {
        let response = app.get(team.path(path)).acting_as(&outsider.owner).await;
        response.assert_status(404);
        response.assert_dont_see("person-");
    }
    app.get(team.path("/audit-log")).await.assert_redirect_to("/log-in");
    for role in [Role::Owner, Role::Admin] {
        app.get(team.path(&format!("/audit-log?before={}", first.id)))
            .acting_as(team.user(role))
            .await
            .assert_ok()
            .assert_inertia()
            .has_count("entries", 50);
    }
}

#[laravel::test(app = hosted)]
async fn a_malformed_cursor_is_a_404_and_never_a_500(app: Application) {
    let team = Team::new().await;
    log(&team, 60, "person").await;

    for cursor in [
        "abc",
        "-1",
        "0",
        "1.5",
        "007",
        "99999999999999999999",
        "1;drop%20table%20audit_log",
        "1%20or%201=1",
        "%27",
    ] {
        let response = app
            .get(team.path(&format!("/audit-log?before={cursor}")))
            .acting_as(&team.owner)
            .await;
        response.assert_status(404);
        response.assert_dont_see("person-");
    }
    app.get(team.path("/audit-log?before="))
        .acting_as(&team.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("newest", true);
    let twice = app
        .get(team.path("/audit-log?before=1&before=2"))
        .acting_as(&team.owner)
        .await;
    assert!(twice.status().as_u16() < 500, "a repeated cursor is no 500");
}
