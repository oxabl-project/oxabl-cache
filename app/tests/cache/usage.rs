//! The hosted service's daily usage job: it reads `GET /admin/v1/usage?month=` and keeps each
//! organization's totals per month and metric; the organization's home shows this month's to
//! owners, admins and billing.

use app::models::{Organization, OrganizationUsage};
use laravel::http::client::{self, FakeResponse, HttpFake, Request};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;

use crate::hosted::{Logs, OPERATOR_SECRET, OPERATOR_TOKEN, Team, hosted, organization, self_hosted};
use crate::recorded::{Recorded, SERVER, context};

const OTHER_TENANT: &str = "t_3g5295qgg1gv8y0esdtjr7ybs6";
/// A tenant of no organization, such as one an operator made by hand.
const ORPHAN_TENANT: &str = "t_0g5295qgg1gv8y0esdtjr7ybs0";
const CACHE: &str = "c_271x3mc4eh5arcpz4vnk6ea5dt";
const OTHER_CACHE: &str = "c_371x3mc4eh5arcpz4vnk6ea5dt";

fn at(time: &str) -> Timestamp {
    time.parse().expect("a time")
}

/// The recorded usage answer for `month`, with these rows: (tenant, cache, metric, value).
fn usage_answer(month: &str, rows: &[(&str, &str, &str, u64)]) -> FakeResponse {
    let recorded = Recorded::load("usage.200");
    let template = recorded.body.as_ref().expect("a body")["usage"][0].clone();
    assert!(template.is_object(), "the recording has a usage row");
    recorded
        .with_body(|body| {
            body["month"] = json!(month);
            body["usage"] = rows
                .iter()
                .map(|(tenant, cache, metric, value)| {
                    let mut row = template.clone();
                    row["tenant"] = json!(tenant);
                    row["cache"] = json!(cache);
                    row["metric"] = json!(metric);
                    row["value"] = json!(value);
                    row
                })
                .collect::<Vec<Value>>()
                .into();
        })
        .response()
}

/// A fake server that answers each month's usage read with `answer(month)` and refuses any other
/// call.
fn usage_server(answer: impl Fn(&str) -> FakeResponse + Send + Sync + 'static) -> HttpFake {
    client::fake()
        .with(&format!("{SERVER}/admin/v1/usage*"), move |request: &Request| {
            answer(&month_of(request))
        })
        .prevent_stray_requests()
}

fn month_of(request: &Request) -> String {
    request
        .url()
        .split_once("?month=")
        .map(|(_, month)| month.to_owned())
        .unwrap_or_default()
}

fn by_operator(request: &Request) -> bool {
    request.has_header("authorization", &format!("Bearer {OPERATOR_TOKEN}"))
}

/// Every kept row as (organization, month, metric, value), sorted.
async fn kept() -> Vec<(i64, String, String, i64)> {
    let mut rows: Vec<_> = OrganizationUsage::query()
        .get()
        .await
        .expect("a query")
        .into_iter()
        .map(|row| (row.organization_id, row.month, row.metric, row.value))
        .collect();
    rows.sort();
    rows
}

async fn value_of(organization: &Organization, month: &str, metric: &str) -> Option<(i64, Timestamp)> {
    OrganizationUsage::query()
        .filter(OrganizationUsage::organization_id.eq(organization.id))
        .filter(OrganizationUsage::month.eq(month))
        .filter(OrganizationUsage::metric.eq(metric))
        .first()
        .await
        .expect("a query")
        .map(|row| (row.value, row.read_at))
}

#[laravel::test(app = hosted)]
async fn the_job_keeps_each_organizations_totals_per_month_and_metric(app: Application) {
    app.travel_to(at("2026-12-15T12:00:00Z"));
    let tenant = context().tenant.to_string();
    let first = organization("First Works", Some(&tenant)).await;
    let second = organization("Second Works", Some(OTHER_TENANT)).await;
    let without_tenant = organization("Unset Works", None).await;
    let http = usage_server(move |month| {
        usage_answer(
            month,
            &[
                (&context().tenant.to_string(), CACHE, "requests", 2),
                (&context().tenant.to_string(), OTHER_CACHE, "requests", 1),
                (&context().tenant.to_string(), CACHE, "egress_bytes", 4096),
                (&context().tenant.to_string(), CACHE, "lookup_ids", 30),
                (OTHER_TENANT, CACHE, "stored_byte_days", 500),
                (ORPHAN_TENANT, CACHE, "requests", 9),
            ],
        )
    });

    app.command("usage:read")
        .await
        .assert_successful()
        .assert_error_output_contains("2026-12: the usage of 2 organizations is kept.");

    http.assert_sent(|request| {
        request.method().as_str() == "GET"
            && request.url() == format!("{SERVER}/admin/v1/usage?month=2026-12")
            && by_operator(request)
    });
    http.assert_sent_count(1);
    let month = "2026-12".to_owned();
    assert_eq!(
        kept().await,
        vec![
            (first.id, month.clone(), "egress_bytes".into(), 4096),
            (first.id, month.clone(), "lookup_ids".into(), 30),
            (first.id, month.clone(), "requests".into(), 3),
            (first.id, month.clone(), "stored_byte_days".into(), 0),
            (second.id, month.clone(), "egress_bytes".into(), 0),
            (second.id, month.clone(), "requests".into(), 0),
            (second.id, month.clone(), "stored_byte_days".into(), 500),
        ],
        "summed over caches, zero for a shown metric without a row, nothing for the tenant of no organization \
         or the organization without a tenant ({})",
        without_tenant.id
    );
    assert_eq!(
        value_of(&first, "2026-12", "requests")
            .await
            .map(|(_, read_at)| read_at),
        Some(at("2026-12-15T12:00:00Z"))
    );
}

#[laravel::test(app = hosted)]
async fn a_second_read_replaces_the_values_of_the_month(app: Application) {
    app.travel_to(at("2026-12-15T12:00:00Z"));
    let first = organization("First Works", Some(&context().tenant.to_string())).await;
    let answers = client::sequence()
        .push(usage_answer(
            "2026-12",
            &[(&context().tenant.to_string(), CACHE, "requests", 3)],
        ))
        .push(usage_answer(
            "2026-12",
            &[(&context().tenant.to_string(), CACHE, "requests", 7)],
        ));
    let _http = client::fake()
        .with(&format!("{SERVER}/admin/v1/usage*"), answers)
        .prevent_stray_requests();

    app.command("usage:read").await.assert_successful();
    app.travel_to(at("2026-12-16T12:00:00Z"));
    app.command("usage:read").await.assert_successful();

    assert_eq!(
        value_of(&first, "2026-12", "requests").await,
        Some((7, at("2026-12-16T12:00:00Z"))),
        "the latest value wins"
    );
    assert_eq!(
        kept().await.len(),
        3,
        "one row for each shown metric, not one for each read"
    );
}

#[laravel::test(app = hosted)]
async fn the_first_three_days_of_a_month_read_the_previous_month_too(app: Application) {
    let first = organization("First Works", Some(&context().tenant.to_string())).await;
    let http = usage_server(|month| {
        let requests = if month == "2026-12" { 40 } else { 2 };
        usage_answer(month, &[(&context().tenant.to_string(), CACHE, "requests", requests)])
    });

    app.travel_to(at("2027-01-03T23:00:00Z"));
    app.command("usage:read").await.assert_successful();
    let months: Vec<String> = http.sent().iter().map(month_of).collect();
    assert_eq!(months, ["2027-01", "2026-12"]);
    assert_eq!(
        value_of(&first, "2026-12", "requests").await.map(|(value, _)| value),
        Some(40)
    );
    assert_eq!(
        value_of(&first, "2027-01", "requests").await.map(|(value, _)| value),
        Some(2)
    );

    app.travel_to(at("2027-01-04T01:00:00Z"));
    app.command("usage:read").await.assert_successful();
    let months: Vec<String> = http.sent().iter().skip(2).map(month_of).collect();
    assert_eq!(months, ["2027-01"], "from the fourth day, only the month itself");
}

#[laravel::test(app = hosted)]
async fn a_refused_or_failed_read_changes_nothing_and_logs_no_token(app: Application) {
    app.travel_to(at("2026-12-15T12:00:00Z"));
    let first = organization("First Works", Some(&context().tenant.to_string())).await;
    let answers = client::sequence()
        .push(usage_answer(
            "2026-12",
            &[(&context().tenant.to_string(), CACHE, "requests", 3)],
        ))
        .push(Recorded::load("usage.403").response())
        .push(503)
        .push(client::failed_connection());
    let _http = client::fake()
        .with(&format!("{SERVER}/admin/v1/usage*"), answers)
        .prevent_stray_requests();
    app.command("usage:read").await.assert_successful();
    let before = kept().await;
    let read_at = value_of(&first, "2026-12", "requests").await;
    assert!(OPERATOR_TOKEN.len() >= 20 && OPERATOR_SECRET.len() >= 20);

    for failure in ["403", "503", "no connection"] {
        app.travel_to(at("2026-12-16T12:00:00Z"));
        let (logs, guard) = Logs::capture();
        let run = app.command("usage:read").await;
        drop(guard);

        run.assert_failed()
            .assert_output_missing(OPERATOR_SECRET)
            .assert_error_output_missing(OPERATOR_SECRET)
            .assert_error_output_contains("2026-12");
        assert_eq!(kept().await, before, "{failure}: nothing changed");
        assert_eq!(value_of(&first, "2026-12", "requests").await, read_at, "{failure}");
        let logged = logs.text();
        assert!(
            logged.contains("the cache server did not give the month's usage"),
            "{failure}: the failure is logged: {logged}"
        );
        assert!(
            !logged.contains(OPERATOR_SECRET),
            "{failure}: no token in the log: {logged}"
        );
    }
}

#[laravel::test(app = hosted)]
async fn only_owners_admins_and_billing_see_this_months_usage(app: Application) {
    app.travel_to(at("2026-12-15T12:00:00Z"));
    let team = Team::new("Example Works", Some(&context().tenant.to_string())).await;
    let unset = Team::new("Unset Works", None).await;
    let _http = usage_server(|month| {
        usage_answer(
            month,
            &[
                (&context().tenant.to_string(), CACHE, "requests", 12),
                (&context().tenant.to_string(), CACHE, "egress_bytes", 2048),
                (&context().tenant.to_string(), CACHE, "stored_byte_days", 1_000_000),
            ],
        )
    });
    app.command("usage:read").await.assert_successful();
    let read_at = at("2026-12-15T12:00:00Z").as_second();

    for user in [&team.owner, &team.admin, &team.billing] {
        app.get(team.path(""))
            .acting_as(user)
            .await
            .assert_ok()
            .assert_inertia()
            .component("Organization")
            .equals("can.read_usage", true)
            .equals(
                "usage",
                json!({
                    "month": "2026-12",
                    "read_at": read_at,
                    "metrics": [
                        {"metric": "stored_byte_days", "value": 1_000_000},
                        {"metric": "egress_bytes", "value": 2048},
                        {"metric": "requests", "value": 12},
                    ],
                }),
            );
    }
    app.get(team.path(""))
        .acting_as(&team.member)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("can.read_usage", false)
        .equals("usage", Value::Null);
    // An organization without a tenant shows nothing, even to its owner.
    app.get(unset.path(""))
        .acting_as(&unset.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("can.read_usage", true)
        .equals("usage", Value::Null);

    // Next month, before its first read, the page says it is not read yet.
    app.travel_to(at("2027-01-01T00:30:00Z"));
    app.get(team.path(""))
        .acting_as(&team.billing)
        .await
        .assert_inertia()
        .equals("usage", json!({"month": "2027-01", "read_at": null, "metrics": []}));
}

#[laravel::test(app = hosted)]
async fn the_hosted_service_schedules_the_daily_jobs(app: Application) {
    app.command("schedule:list")
        .await
        .assert_successful()
        .assert_output_contains("usage:read")
        .assert_output_contains("teardown:sweep");
}

#[laravel::test(app = self_hosted)]
async fn a_self_hosted_install_schedules_no_hosted_job_and_refuses_them(app: Application) {
    let http = client::fake().prevent_stray_requests();
    app.command("schedule:list")
        .await
        .assert_successful()
        .assert_output_missing("usage:read")
        .assert_output_missing("teardown:sweep");
    for job in ["usage:read", "teardown:sweep"] {
        app.command(job)
            .await
            .assert_failed()
            .assert_error_output_contains("belongs to the hosted service");
    }
    http.assert_nothing_sent();
}
