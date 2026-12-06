//! The console's actions on a tenant page 50 a row, newest first, each row once, and never
//! another tenant's.

use app::http::cursor::PAGE_SIZE;
use app::models::{Actor, ConsoleAction, ConsoleAuditEntry, ConsoleRecord};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use super::{admin_server, hosted_console, operator, recorded_tenant};
use crate::hosted::account;
use crate::recorded::Recorded;

fn other_tenant() -> String {
    let listed = Recorded::load("tenants_list.200").body.expect("a body");
    let id = listed["tenants"][0]["id"].as_str().expect("an id").to_owned();
    assert_ne!(id, recorded_tenant());

    id
}

async fn act(tenant: &str, rows: usize, label: &str) {
    let actor = Actor {
        id: None,
        name: "op@example.test".to_owned(),
    };
    for n in 0..rows {
        ConsoleAuditEntry::record(ConsoleRecord {
            actor: &actor,
            action: ConsoleAction::Suspended,
            tenant: Some(tenant),
            organization: None,
            before: json!({}),
            after: json!({}),
            reason: &format!("{label}-{n:03}"),
        })
        .await
        .expect("a row");
    }
}

/// Follows "Older" from the newest page to the oldest.
async fn walk(app: &Application, tenant: &str, user: &app::models::User) -> (Vec<i64>, Vec<String>, Vec<usize>) {
    let (mut ids, mut reasons, mut pages) = (Vec::new(), Vec::new(), Vec::new());
    let mut address = format!("/console/tenants/{tenant}");
    for round in 0.. {
        assert!(round < 20, "the pages never end");
        let page = app.get(&address).acting_as(user).await;
        page.assert_ok();
        let page = page.assert_inertia();
        page.equals("actions.newest", round == 0);
        let Some(Value::Array(rows)) = page.prop("actions.rows").cloned() else {
            panic!("rows");
        };
        pages.push(rows.len());
        for row in &rows {
            ids.push(row["id"].as_i64().expect("an id"));
            reasons.push(row["reason"].as_str().expect("a reason").to_owned());
        }
        match page.prop("actions.older").and_then(Value::as_str) {
            Some(cursor) => address = format!("/console/tenants/{tenant}?before={cursor}"),
            None => break,
        }
    }

    (ids, reasons, pages)
}

#[laravel::test(app = hosted_console)]
async fn a_tenant_with_120_actions_pages_through_all_of_them(app: Application) {
    let _http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let tenant = recorded_tenant();
    act(&tenant, 120, "ours").await;

    let (ids, reasons, pages) = walk(&app, &tenant, &user).await;

    assert_eq!(pages, [PAGE_SIZE as usize, PAGE_SIZE as usize, 20]);
    let mut stored: Vec<i64> = ConsoleAuditEntry::query()
        .filter(ConsoleAuditEntry::tenant_id.eq(tenant.as_str()))
        .get()
        .await
        .expect("a query")
        .iter()
        .map(|row| row.id)
        .collect();
    stored.sort_by(|a, b| b.cmp(a));
    assert_eq!(stored.len(), 120);
    assert_eq!(ids, stored, "every action once, newest first");
    assert_eq!((reasons[0].as_str(), reasons[119].as_str()), ("ours-119", "ours-000"));
}

#[laravel::test(app = hosted_console)]
async fn two_tenants_never_mix_and_a_foreign_cursor_is_refused(app: Application) {
    let _http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let (ours, theirs) = (recorded_tenant(), other_tenant());
    for _ in 0..3 {
        act(&ours, 20, "ours").await;
        act(&theirs, 20, "theirs").await;
    }
    act("t_00000000000000000000000000", 5, "nobody").await;

    let (our_ids, our_reasons, _) = walk(&app, &ours, &user).await;
    let (their_ids, their_reasons, _) = walk(&app, &theirs, &user).await;

    assert_eq!((our_ids.len(), their_ids.len()), (60, 60));
    assert!(our_reasons.iter().all(|reason| reason.starts_with("ours-")));
    assert!(their_reasons.iter().all(|reason| reason.starts_with("theirs-")));
    for foreign in [their_ids[0], their_ids[10], their_ids[59]] {
        let response = app
            .get(format!("/console/tenants/{ours}?before={foreign}"))
            .acting_as(&user)
            .await;
        response.assert_status(404);
        response.assert_dont_see("theirs-");
    }
    app.get(format!("/console/tenants/{ours}?before=99999999"))
        .acting_as(&user)
        .await
        .assert_status(404);
}

#[laravel::test(app = hosted_console)]
async fn a_page_older_than_the_oldest_action_says_so(app: Application) {
    let _http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let tenant = recorded_tenant();
    act(&tenant, 3, "ours").await;
    let oldest = ConsoleAuditEntry::query()
        .filter(ConsoleAuditEntry::tenant_id.eq(tenant.as_str()))
        .order_by(ConsoleAuditEntry::id.asc())
        .first()
        .await
        .expect("a query")
        .expect("a row");

    app.get(format!("/console/tenants/{tenant}?before={}", oldest.id))
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("actions.rows", 0)
        .equals("actions.older", Value::Null)
        .equals("actions.newest", false);
}

#[laravel::test(app = hosted_console)]
async fn who_may_not_open_the_console_gets_what_they_get_today_with_a_cursor(app: Application) {
    let http = admin_server("tenant_active.200");
    let person = account("someone@example.test").await;
    let tenant = recorded_tenant();
    act(&tenant, 60, "ours").await;
    let first = ConsoleAuditEntry::query()
        .order_by(ConsoleAuditEntry::id.desc())
        .first()
        .await
        .expect("a query")
        .expect("a row");

    for path in [
        format!("/console/tenants/{tenant}?before={}", first.id),
        format!("/console/tenants/{tenant}?before=nonsense"),
    ] {
        let response = app.get(&path).acting_as(&person).await;
        response.assert_status(403);
        response.assert_dont_see("ours-");
        app.get(&path).await.assert_redirect_to("/log-in");
    }
    assert!(http.sent().is_empty(), "the server is not called for them");
}

#[laravel::test(app = hosted_console)]
async fn a_malformed_cursor_is_a_404_and_never_a_500(app: Application) {
    let _http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let tenant = recorded_tenant();
    act(&tenant, 60, "ours").await;

    for cursor in [
        "abc",
        "-1",
        "0",
        "1.5",
        "007",
        "99999999999999999999",
        "1;drop%20table%20console_audit",
        "1%20or%201=1",
        "%27",
    ] {
        let response = app
            .get(format!("/console/tenants/{tenant}?before={cursor}"))
            .acting_as(&user)
            .await;
        response.assert_status(404);
        response.assert_dont_see("ours-");
    }
}
