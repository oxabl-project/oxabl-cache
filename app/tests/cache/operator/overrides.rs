//! The operator's word over billing, against the billing rules: the next `billing:enforce` leaves
//! an override alone, clearing it hands the tenant back to billing at once, and a change of
//! billing's own state (a payment, a new plan, a new subscription) ends it.

use app::models::{AuditEntry, BillingOverride, Organization, OrganizationStatus, OverrideKind, User};
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Value, json};

use super::{admin_server, admin_writes, billed_console, console_audit, operator, recorded_tenant};
use crate::billing::support::{
    CUSTOMER, GIB, SUBSCRIPTION, at, deliver, event, fresh, invoice, now, recorded_tenant as billed_tenant,
};
use crate::hosted::{Team, confirmed};

const DAY: i64 = 86_400;

fn limits(hard: u64, egress: u64, rate: u32, burst: u32) -> String {
    json!({"hard_bytes": hard, "egress_bytes": egress, "rate": rate, "burst": burst}).to_string()
}

fn starter() -> String {
    limits(GIB, 10 * GIB, 10, 20)
}

fn small() -> String {
    limits(2 * GIB, 20 * GIB, 20, 40)
}

fn tenant_path() -> String {
    format!("/admin/v1/tenants/{}", recorded_tenant())
}

fn suspend() -> (String, String, Value) {
    ("PATCH".to_owned(), tenant_path(), json!({"status": "suspended"}))
}

fn resume() -> (String, String, Value) {
    ("PATCH".to_owned(), tenant_path(), json!({"status": "active"}))
}

fn quota(text: &str) -> (String, String, Value) {
    (
        "PUT".to_owned(),
        format!("{}/quota", tenant_path()),
        serde_json::from_str(text).expect("limits"),
    )
}

/// An organization whose subscription to the default plan's tenant fell behind: the grace of a
/// failed payment ended a day ago, and billing suspended the tenant.
async fn unpaid_team() -> Team {
    assert_eq!(billed_tenant(), recorded_tenant());
    let team = Team::new("Example Works", Some(&recorded_tenant())).await;
    let t = now();
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        stripe_customer_id: Some(CUSTOMER.to_owned()),
        stripe_subscription_id: Some(SUBSCRIPTION.to_owned()),
        subscription_status: Some("past_due".to_owned()),
        paid_until: Some(at(t + 20 * DAY)),
        payment_failed_at: Some(at(t - 8 * DAY)),
        grace_ends_at: Some(at(t - DAY)),
        billing_suspended_at: Some(at(t - DAY)),
        tenant_limits: Some(starter()),
    })
    .await
    .expect("the billing state");
    team
}

async fn held(team: &Team) -> Vec<(OverrideKind, String, Option<String>, String)> {
    BillingOverride::query()
        .filter(BillingOverride::organization_id.eq(team.organization.id))
        .order_by(BillingOverride::id.asc())
        .get()
        .await
        .expect("a query")
        .into_iter()
        .map(|row| (row.kind, row.value, row.basis, row.reason))
        .collect()
}

async fn as_operator(app: &Application, user: &User, method: &str, path: &str, form: &[(&str, &str)]) {
    let page = format!("/console/tenants/{}", recorded_tenant());
    let request = match method {
        "POST" => app.post(format!("{page}{path}")),
        "PUT" => app.put(format!("{page}{path}")),
        _ => app.delete(format!("{page}{path}")),
    };
    request
        .acting_as(user)
        .with_session(confirmed(user))
        .form(form.to_vec())
        .await
        .assert_redirect_to(&page);
}

async fn enforce(app: &Application) {
    app.command("billing:enforce").await.assert_successful();
}

async fn org_actions(team: &Team) -> Vec<String> {
    AuditEntry::query()
        .filter(AuditEntry::organization_id.eq(team.organization.id))
        .order_by(AuditEntry::id.asc())
        .get()
        .await
        .expect("a query")
        .into_iter()
        .map(|entry| entry.action)
        .collect()
}

#[laravel::test(app = billed_console)]
async fn a_resume_over_billing_holds_until_cleared_then_billing_suspends_again(app: Application) {
    let http = admin_server("tenant_suspended.200");
    let team = unpaid_team().await;
    let user = operator("op@example.test").await;
    let grace = fresh(&team).await.grace_ends_at.expect("a grace").as_second();

    enforce(&app).await;
    assert_eq!(admin_writes(&http), [], "billing has the tenant as it asks");

    as_operator(
        &app,
        &user,
        "POST",
        "/status",
        &[("status", "active"), ("reason", "customer on the phone")],
    )
    .await;
    assert_eq!(admin_writes(&http), [resume()]);
    assert_eq!(
        held(&team).await,
        [(
            OverrideKind::Status,
            "active".to_owned(),
            Some(format!("unpaid:{grace}")),
            "customer on the phone".to_owned()
        )]
    );
    assert_eq!(fresh(&team).await.billing_suspended_at, None);

    // The next daily run leaves the tenant active.
    enforce(&app).await;
    enforce(&app).await;
    assert_eq!(admin_writes(&http), [resume()]);

    // Clearing the override hands the tenant back: billing suspends it at once.
    as_operator(
        &app,
        &user,
        "DELETE",
        "/overrides/status",
        &[("reason", "no payment came")],
    )
    .await;
    assert_eq!(admin_writes(&http), [resume(), suspend()]);
    assert_eq!(held(&team).await, []);
    assert!(fresh(&team).await.billing_suspended_at.is_some());
    let audit: Vec<(String, String)> = console_audit()
        .await
        .into_iter()
        .map(|row| (row.action, row.reason))
        .collect();
    assert_eq!(
        audit,
        [
            ("tenant.resumed".to_owned(), "customer on the phone".to_owned()),
            ("override.cleared".to_owned(), "no payment came".to_owned()),
        ]
    );
    let actions = org_actions(&team).await;
    assert!(actions.contains(&"operator.resumed".to_owned()), "{actions:?}");
    assert!(actions.contains(&"operator.override_ended".to_owned()), "{actions:?}");
    assert!(actions.contains(&"billing.suspended".to_owned()), "{actions:?}");
}

#[laravel::test(app = billed_console)]
async fn a_payment_after_the_resume_ends_the_override(app: Application) {
    let http = admin_server("tenant_suspended.200");
    let team = unpaid_team().await;
    let user = operator("op@example.test").await;
    let grace = fresh(&team).await.grace_ends_at.expect("a grace").as_second();
    as_operator(
        &app,
        &user,
        "POST",
        "/status",
        &[("status", "active"), ("reason", "goodwill")],
    )
    .await;

    deliver(&app, &event("evt_paid_1", "invoice.paid", now(), invoice(SUBSCRIPTION)))
        .await
        .assert_ok();

    assert_eq!(held(&team).await, [], "billing's state changed: it asks active now");
    let ended = console_audit().await.into_iter().last().expect("a row");
    assert_eq!(
        (ended.action.as_str(), ended.actor.as_str()),
        ("override.ended", "billing")
    );
    assert_eq!(ended.before["basis"], json!(format!("unpaid:{grace}")));
    // Billing asks what the operator did, so nothing more goes to the server.
    assert_eq!(admin_writes(&http), [resume()]);

    // A later failure whose grace runs out is billing's again.
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        payment_failed_at: Some(at(now() - 9 * DAY)),
        paid_at: Some(at(now() - 10 * DAY)),
        grace_ends_at: Some(at(now() - 2 * DAY)),
    })
    .await
    .expect("a new failure");
    enforce(&app).await;
    assert_eq!(admin_writes(&http), [resume(), suspend()]);
}

#[laravel::test(app = billed_console)]
async fn new_limits_hold_until_the_plan_changes_and_a_renewal_does_not_end_them(app: Application) {
    let http = admin_server("tenant_active.200");
    let team = Team::new("Example Works", Some(&recorded_tenant())).await;
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        plan: Some("small".to_owned()),
        stripe_customer_id: Some(CUSTOMER.to_owned()),
        stripe_subscription_id: Some(SUBSCRIPTION.to_owned()),
        subscription_status: Some("active".to_owned()),
        paid_until: Some(at(now() + 20 * DAY)),
        tenant_limits: Some(small()),
    })
    .await
    .expect("the billing state");
    let user = operator("op@example.test").await;

    as_operator(
        &app,
        &user,
        "PUT",
        "/quota",
        &[
            ("hard_bytes", "53687091200"),
            ("egress_bytes", "536870912000"),
            ("rate", "50"),
            ("burst", "100"),
            ("reason", "trial of the team plan"),
        ],
    )
    .await;
    let team_limits = limits(50 * GIB, 500 * GIB, 50, 100);
    assert_eq!(admin_writes(&http), [quota(&team_limits)]);
    assert_eq!(held(&team).await.len(), 1);
    assert_eq!(held(&team).await[0].2.as_deref(), Some("small"));

    // A renewal moves the paid period; the plan stays, so the override stands.
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        paid_until: Some(at(now() + 50 * DAY)),
    })
    .await
    .expect("a renewal");
    enforce(&app).await;
    assert_eq!(admin_writes(&http), [quota(&team_limits)]);

    // A plan change is billing's state changing: the override ends and the plan's limits apply.
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        plan: Some("business".to_owned()),
    })
    .await
    .expect("a plan change");
    enforce(&app).await;
    assert_eq!(held(&team).await, []);
    assert_eq!(
        admin_writes(&http),
        [quota(&team_limits), quota(&limits(500 * GIB, 5000 * GIB, 200, 400))]
    );
}

#[laravel::test(app = billed_console)]
async fn clearing_a_limits_override_sets_the_plans_limits_at_once(app: Application) {
    let http = admin_server("tenant_active.200");
    let team = Team::new("Example Works", Some(&recorded_tenant())).await;
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        plan: Some("small".to_owned()),
        subscription_status: Some("active".to_owned()),
        paid_until: Some(at(now() + 20 * DAY)),
        tenant_limits: Some(small()),
    })
    .await
    .expect("the billing state");
    let user = operator("op@example.test").await;
    as_operator(
        &app,
        &user,
        "PUT",
        "/quota",
        &[("hard_bytes", "1"), ("rate", "1"), ("burst", "1"), ("reason", "test")],
    )
    .await;
    enforce(&app).await;
    assert_eq!(
        admin_writes(&http).len(),
        1,
        "the daily run leaves the operator's limits"
    );

    as_operator(
        &app,
        &user,
        "DELETE",
        "/overrides/limits",
        &[("reason", "back to the plan")],
    )
    .await;

    assert_eq!(admin_writes(&http).last(), Some(&quota(&small())));
    assert_eq!(held(&team).await, []);
}

#[laravel::test(app = billed_console)]
async fn billing_never_resumes_a_tenant_an_operator_suspended(app: Application) {
    let http = admin_server("tenant_active.200");
    let team = Team::new("Example Works", Some(&recorded_tenant())).await;
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        tenant_limits: Some(starter()),
    })
    .await
    .expect("the billing state");
    let user = operator("op@example.test").await;

    as_operator(
        &app,
        &user,
        "POST",
        "/status",
        &[("status", "suspended"), ("reason", "abuse")],
    )
    .await;
    assert_eq!(held(&team).await[0].2, None, "no change of billing's state ends it");
    // Billing's grace runs out, and then a payment comes: billing still leaves the status alone.
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        payment_failed_at: Some(at(now() - 9 * DAY)),
        grace_ends_at: Some(at(now() - 2 * DAY)),
    })
    .await
    .expect("unpaid");
    enforce(&app).await;
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        paid_at: Some(at(now())),
        grace_ends_at: None::<Timestamp>,
    })
    .await
    .expect("paid");
    enforce(&app).await;
    assert_eq!(admin_writes(&http), [suspend()]);

    // The operator's resume ends it, since billing asks nothing now.
    as_operator(
        &app,
        &user,
        "POST",
        "/status",
        &[("status", "active"), ("reason", "resolved")],
    )
    .await;
    assert_eq!(held(&team).await, []);
}

#[laravel::test(app = billed_console)]
async fn resuming_a_lapsed_organizations_tenant_stops_its_teardown(app: Application) {
    let http = admin_server("tenant_suspended.200");
    let team = Team::new("Example Works", Some(&recorded_tenant())).await;
    let ended = now() - 2 * DAY;
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        subscription_status: Some("canceled".to_owned()),
        paid_until: Some(at(ended)),
        billing_suspended_at: Some(at(ended)),
        status: OrganizationStatus::Lapsed,
        delete_after: Some(at(ended + 31 * DAY)),
        tenant_limits: Some(starter()),
    })
    .await
    .expect("lapsed");
    let user = operator("op@example.test").await;

    as_operator(
        &app,
        &user,
        "POST",
        "/status",
        &[("status", "active"), ("reason", "dispute")],
    )
    .await;

    let organization = fresh(&team).await;
    assert_eq!(
        (organization.status, organization.delete_after),
        (OrganizationStatus::Active, None)
    );
    assert_eq!(held(&team).await[0].2, Some(format!("ended:{ended}")));
    enforce(&app).await;
    assert_eq!(
        admin_writes(&http),
        [resume()],
        "billing neither suspends it nor lapses it again"
    );
    assert!(
        org_actions(&team)
            .await
            .contains(&"organization.deletion_stopped".to_owned())
    );

    app.get(format!("/console/tenants/{}", recorded_tenant()))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("billing.overrides.0.kind", "status")
        .equals("billing.overrides.0.reason", "dispute")
        .equals("billing.wants_suspended", "ended");
}
