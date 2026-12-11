//! What each console page and action asks of the cache server, against its recorded answers: the
//! list with the month's usage, one tenant, a suspension, a resume, new limits and the health
//! report; the console audit of each action; and a missing scope said on the page.

use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::Value;

use super::{
    admin_calls, admin_server, admin_writes, assert_no_secret, by_operator, console_audit, hosted_console,
    notice_after, operator, recorded_tenant,
};
use crate::hosted::{Logs, Team, confirmed};
use crate::recorded::{Recorded, SERVER};

fn recorded_body(name: &str) -> Value {
    Recorded::load(name).body.expect("a body")
}

#[laravel::test(app = hosted_console)]
async fn the_list_shows_each_tenant_with_its_month_and_its_organization(app: Application) {
    app.freeze_second();
    let http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let listed = recorded_body("tenants_list.200");
    let wizard = listed["tenants"][0]["id"].as_str().expect("an id").to_owned();
    assert_eq!(listed["tenants"][0]["name"], "o_0123456789abcdefghjkmnpqrs");
    let team = Team::new("Example Works", Some(&wizard)).await;
    let usage = recorded_body("usage.200");
    let used = usage["usage"][0]["tenant"].as_str().expect("a tenant").to_owned();

    let page = app.get("/console").acting_as(&user).await;

    page.assert_ok()
        .assert_inertia()
        .component("ConsoleTenants")
        .equals("hosted", true)
        .equals("filter", Value::Null)
        .equals("tenants.value.total", 3)
        .equals("tenants.value.page", 1)
        .equals("tenants.value.pages", 1)
        .equals("tenants.value.rows.0.name", "acme")
        .equals("tenants.value.rows.1.name", "globex")
        .equals("tenants.value.rows.2.id", wizard.as_str())
        .equals(
            "tenants.value.rows.2.organization.id",
            team.organization.public_id.as_str(),
        )
        .equals("tenants.value.rows.2.organization.name", "Example Works")
        .equals("tenants.value.rows.0.organization", Value::Null)
        .equals("usage.status", "ready")
        .equals(&format!("usage.value.by_tenant.{used}.requests"), 1);
    let calls = admin_calls(&http);
    assert_eq!(
        calls
            .iter()
            .map(|(method, path, _)| format!("{method} {path}"))
            .collect::<Vec<_>>(),
        ["GET /admin/v1/tenants", "GET /admin/v1/usage"]
    );
    let month = app::hosted::usage::month_of(app::hosted::usage::today());
    http.assert_sent(|request| {
        request.url() == format!("{SERVER}/admin/v1/usage?month={month}") && by_operator(request)
    });
    assert_no_secret("the list", &page.text());
}

#[laravel::test(app = hosted_console)]
async fn the_list_filters_by_status_and_pages(app: Application) {
    let tenants: Vec<Value> = (0..120)
        .map(|index| {
            serde_json::json!({
                "id": format!("t_{:026}", index),
                "name": format!("tenant-{index:03}"),
                "status": if index % 2 == 0 { "active" } else { "suspended" },
                "hard_bytes": null, "egress_bytes": null, "rate": 50, "burst": 200,
                "created_at": 1_796_389_778_u64,
                "suspended_at": if index % 2 == 0 { Value::Null } else { serde_json::json!(1_796_389_778_u64) },
            })
        })
        .collect();
    let list = Recorded::load("tenants_list.200").with_body(move |body| body["tenants"] = Value::from(tenants));
    let http = client::fake()
        .with(&format!("{SERVER}/admin/v1/tenants"), list.response())
        .with(
            &format!("{SERVER}/admin/v1/usage*"),
            Recorded::load("usage.200").response(),
        )
        .prevent_stray_requests();
    let user = operator("op@example.test").await;

    app.get("/console?status=suspended&page=2")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filter", "suspended")
        .equals("tenants.value.total", 60)
        .equals("tenants.value.pages", 2)
        .equals("tenants.value.page", 2)
        .equals("tenants.value.rows.0.name", "tenant-101")
        .equals("tenants.value.rows.0.status", "suspended")
        .equals("tenants.value.rows.0.deletable_at", 1_796_389_778_i64 + 30 * 86_400);
    app.get("/console?status=active&page=9")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("tenants.value.page", 2)
        .equals("tenants.value.rows.9.name", "tenant-118");
    app.get("/console?status=everything")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("filter", Value::Null)
        .equals("tenants.value.total", 120);
    let _ = http;
}

#[laravel::test(app = hosted_console)]
async fn a_missing_scope_is_said_on_the_page_not_failed(app: Application) {
    let http = client::fake()
        .with(
            &format!("{SERVER}/admin/v1/tenants"),
            Recorded::load("tenants_list.403").response(),
        )
        .with(
            &format!("{SERVER}/admin/v1/usage*"),
            Recorded::load("usage.403").response(),
        )
        .with(
            &format!("{SERVER}/admin/v1/health"),
            Recorded::load("health.403").response(),
        )
        .with(
            &format!("{SERVER}/admin/v1/tenants/*"),
            Recorded::load("tenants_list.403").response(),
        )
        .prevent_stray_requests();
    let user = operator("op@example.test").await;

    let list = app.get("/console").acting_as(&user).await;
    list.assert_ok()
        .assert_inertia()
        .equals("tenants.status", "failed")
        .equals(
            "tenants.message",
            "The cache server refused the call: the app's operator token lacks the scope tenants:read.",
        )
        .equals("usage.status", "failed")
        .equals(
            "usage.message",
            "The cache server refused the call: the app's operator token lacks the scope usage.",
        );
    app.get(format!("/console/tenants/{}", recorded_tenant()))
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("tenant.status", "failed");
    let health = app.get("/console/health").acting_as(&user).await;
    health
        .assert_ok()
        .assert_inertia()
        .equals("server.status", "failed")
        .equals(
            "server.message",
            "The cache server refused the call: the app's operator token lacks the scope health.",
        );
    assert_no_secret("the list", &list.text());
    assert_no_secret("the health page", &health.text());
    let _ = http;
}

#[laravel::test(app = hosted_console)]
async fn the_health_page_reads_the_servers_report(app: Application) {
    let http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;

    app.get("/console/health")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("server.status", "ready")
        .equals("server.value.metadata", "ok")
        .equals("server.value.store", "ok")
        .equals("server.value.gc_leader", true)
        .equals("billing_configured", false)
        .equals("stripe", Value::Null);
    http.assert_sent(|request| request.url() == format!("{SERVER}/admin/v1/health") && by_operator(request));
}

#[laravel::test(app = hosted_console)]
async fn one_tenant_shows_its_hold_its_usage_and_no_billing_without_an_organization(app: Application) {
    app.freeze_second();
    let http = admin_server("tenant_suspended.200");
    let user = operator("op@example.test").await;
    let suspended_at = recorded_body("tenant_suspended.200")["suspended_at"]
        .as_i64()
        .expect("a time");

    app.get(format!("/console/tenants/{}", recorded_tenant()))
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("ConsoleTenant")
        .equals("tenant.status", "ready")
        .equals("tenant.value.status", "suspended")
        .equals("tenant.value.suspended_at", suspended_at)
        .equals("tenant.value.deletable_at", suspended_at + 30 * 86_400)
        .equals("usage.status", "ready")
        .equals("billing", Value::Null)
        .equals("actions.rows", serde_json::json!([]))
        .equals("actions.older", Value::Null)
        .equals("actions.newest", true);
    app.get("/console/tenants/not-a-tenant")
        .acting_as(&user)
        .await
        .assert_status(404);
    let _ = http;
}

#[laravel::test(app = hosted_console)]
async fn a_suspension_and_a_resume_call_the_server_and_are_audited_with_the_reason(app: Application) {
    app.freeze_second();
    let (logs, _guard) = Logs::capture();
    let http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let tenant = recorded_tenant();
    let page = format!("/console/tenants/{tenant}");
    let suspended_at = recorded_body("tenant_suspend.200")["suspended_at"]
        .as_i64()
        .expect("a time");

    let suspended = app
        .post(format!("{page}/status"))
        .acting_as(&user)
        .with_session(confirmed(&user))
        .form([("status", "suspended"), ("reason", "abuse report 42")])
        .await;
    suspended.assert_redirect_to(&page);
    assert_eq!(
        notice_after(&app, Some(&user), &page, &suspended).await,
        "The tenant is suspended. Nobody can sign in to its caches, and its tokens stop working."
    );
    app.post(format!("{page}/status"))
        .acting_as(&user)
        .with_session(confirmed(&user))
        .form([("status", "active"), ("reason", "cleared")])
        .await
        .assert_redirect_to(&page);

    let tenant_path = format!("/admin/v1/tenants/{tenant}");
    assert_eq!(
        admin_writes(&http),
        [
            (
                "PATCH".to_owned(),
                tenant_path.clone(),
                serde_json::json!({"status": "suspended"})
            ),
            ("PATCH".to_owned(), tenant_path, serde_json::json!({"status": "active"})),
        ]
    );
    assert!(http.sent().iter().all(by_operator));
    let audit = console_audit().await;
    assert_eq!(audit.len(), 2);
    assert_eq!(
        (
            audit[0].action.as_str(),
            audit[0].actor.as_str(),
            audit[0].actor_id,
            audit[0].tenant_id.as_deref()
        ),
        (
            "tenant.suspended",
            "op@example.test",
            Some(user.id),
            Some(tenant.as_str())
        )
    );
    assert_eq!(
        audit[0].before,
        serde_json::json!({"status": "active", "suspended_at": null})
    );
    assert_eq!(
        audit[0].after,
        serde_json::json!({"status": "suspended", "suspended_at": suspended_at})
    );
    assert_eq!(audit[0].reason, "abuse report 42");
    assert_eq!(
        (audit[1].action.as_str(), audit[1].reason.as_str()),
        ("tenant.resumed", "cleared")
    );

    let shown = app.get(&page).acting_as(&user).await;
    shown
        .assert_inertia()
        .equals("actions.rows.0.action", "tenant.resumed")
        .equals("actions.rows.1.reason", "abuse report 42");
    assert_no_secret("the tenant's page", &shown.text());
    assert_no_secret("the log", &logs.text());
}

#[laravel::test(app = hosted_console)]
async fn new_limits_go_to_the_server_whole_with_no_limit_as_null(app: Application) {
    let http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let tenant = recorded_tenant();
    let page = format!("/console/tenants/{tenant}");

    app.put(format!("{page}/quota"))
        .acting_as(&user)
        .with_session(confirmed(&user))
        .form([
            ("hard_bytes", "53687091200"),
            ("egress_bytes", ""),
            ("rate", "50"),
            ("burst", "100"),
            ("reason", "a larger customer"),
        ])
        .await
        .assert_redirect_to(&page);

    assert_eq!(
        admin_writes(&http),
        [(
            "PUT".to_owned(),
            format!("/admin/v1/tenants/{tenant}/quota"),
            serde_json::json!({"hard_bytes": 53_687_091_200_u64, "egress_bytes": null, "rate": 50, "burst": 100}),
        )]
    );
    let audit = console_audit().await;
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].action, "tenant.quota_set");
    let active = recorded_body("tenant_active.200");
    let quota = recorded_body("tenant_quota.200");
    let limits = |body: &Value| {
        serde_json::json!({"hard_bytes": body["hard_bytes"], "egress_bytes": body["egress_bytes"],
            "rate": body["rate"], "burst": body["burst"]})
    };
    assert_eq!(audit[0].before, limits(&active));
    assert_eq!(audit[0].after, limits(&quota));
    assert_eq!(audit[0].reason, "a larger customer");
}

#[laravel::test(app = hosted_console)]
async fn an_action_without_a_reason_or_with_bad_limits_sends_nothing(app: Application) {
    let http = admin_server("tenant_active.200");
    let user = operator("op@example.test").await;
    let page = format!("/console/tenants/{}", recorded_tenant());

    app.post(format!("{page}/status"))
        .acting_as(&user)
        .with_session(confirmed(&user))
        .form([("status", "suspended"), ("reason", "")])
        .await
        .assert_status(302);
    app.post(format!("{page}/status"))
        .acting_as(&user)
        .with_session(confirmed(&user))
        .form([("status", "deleted"), ("reason", "why not")])
        .await
        .assert_redirect_to(&page);
    for (hard, rate) in [("-1", "5"), ("lots", "5"), ("10", "0"), ("10", "")] {
        app.put(format!("{page}/quota"))
            .acting_as(&user)
            .with_session(confirmed(&user))
            .form([("hard_bytes", hard), ("rate", rate), ("burst", "5"), ("reason", "why")])
            .await
            .assert_status(302);
    }

    assert_eq!(admin_writes(&http), []);
    assert!(console_audit().await.is_empty());
}

#[laravel::test(app = hosted_console)]
async fn a_refused_write_changes_nothing_and_names_the_scope(app: Application) {
    let read = Recorded::load("tenant_active.200");
    let refused = Recorded::load("tenants_list.403");
    let tenant = recorded_tenant();
    let http = client::fake()
        .with(&read.url(), move |request: &client::Request| -> client::FakeHandler {
            match request.method().as_str() {
                "GET" => read.response().into(),
                _ => refused.response().into(),
            }
        })
        .prevent_stray_requests();
    let user = operator("op@example.test").await;
    let page = format!("/console/tenants/{tenant}");

    let after = app
        .post(format!("{page}/status"))
        .acting_as(&user)
        .with_session(confirmed(&user))
        .form([("status", "suspended"), ("reason", "abuse")])
        .await;

    assert_eq!(
        notice_after(&app, Some(&user), &page, &after).await,
        "The cache server refused the call: the app's operator token lacks the scope tenants:write."
    );
    assert!(console_audit().await.is_empty());
    let _ = http;
}
