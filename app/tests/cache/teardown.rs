//! Deleting an organization (an owner, after a recent re-authentication, with its name typed out)
//! and the daily teardown sweep that deletes its tenant 31 days after the server suspended it.

use app::models::{
    AuditEntry, DeletedOrganization, Invitation, Membership, Organization, OrganizationStatus, OrganizationUsage, Role,
};
use laravel::http::client::{self, FakeHandler, HttpFake, Request};
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::testing::{TestCommandResult, TestResponse};
use laravel::time::{Timestamp, ToSpan};

use crate::hosted::{
    Logs, OPERATOR_SECRET, OPERATOR_TOKEN, Team, account, confirmed, handed, hosted, organization, view,
};
use crate::recorded::{Recorded, SERVER};

const NAME: &str = "Example Works";
/// A cache session of the organization in the browser session, which a deletion drops.
const MEMBER_TOKEN: &str = "oxs_member_session_of_the_deleting_organization";

/// The tenant the recordings suspend, read and hold.
fn recorded_tenant() -> String {
    Recorded::load("tenant_suspend.200").body.expect("a body")["id"]
        .as_str()
        .expect("an id")
        .to_owned()
}

fn suspended_at(recording: &str) -> i64 {
    Recorded::load(recording).body.expect("a body")["suspended_at"]
        .as_i64()
        .expect("a suspension time")
}

fn plus_31_days(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).expect("a time") + (31 * 24).hours()
}

fn tenant_url(tenant: &str) -> String {
    format!("{SERVER}/admin/v1/tenants/{tenant}")
}

fn by_operator(request: &Request) -> bool {
    request.has_header("authorization", &format!("Bearer {OPERATOR_TOKEN}"))
}

/// A fake server whose tenant `tenant` answers `answer`, and that refuses any other call.
fn tenant_server(tenant: &str, answer: impl Into<FakeHandler>) -> HttpFake {
    client::fake()
        .with(&tenant_url(tenant), answer)
        .prevent_stray_requests()
}

async fn delete_as(app: &Application, team: &Team, user: &app::models::User, name: &str) -> TestResponse {
    app.post(team.path("/deletion"))
        .acting_as(user)
        .with_session(confirmed(user))
        .form([("name", name)])
        .await
}

/// The notice the last action left, read from `page` after `after`.
async fn notice_after(app: &Application, team: &Team, page: &str, after: &TestResponse) -> String {
    let shown = app.get(page).acting_as(&team.owner).with_cookies_from(after).await;
    shown.assert_ok();
    shown
        .assert_inertia()
        .page()
        .flash
        .get("notice")
        .map_or_else(String::new, |notice| {
            notice["message"].as_str().unwrap_or_default().to_owned()
        })
}

/// Rows the organization owns: members, invitations, audit rows and usage.
async fn rows_of(organization: &Organization) -> (u64, u64, u64, u64) {
    let id = organization.id;
    (
        Membership::query()
            .filter(Membership::organization_id.eq(id))
            .count()
            .await
            .expect("a count"),
        Invitation::query()
            .filter(Invitation::organization_id.eq(id))
            .count()
            .await
            .expect("a count"),
        AuditEntry::query()
            .filter(AuditEntry::organization_id.eq(id))
            .count()
            .await
            .expect("a count"),
        OrganizationUsage::query()
            .filter(OrganizationUsage::organization_id.eq(id))
            .count()
            .await
            .expect("a count"),
    )
}

/// An open invitation, an audit row and a usage row, so a deletion has rows to take.
async fn furnish(organization: &Organization) {
    create!(Invitation {
        organization_id: organization.id,
        email: "invited@example.test",
        role: Role::Member,
        token_hash: Invitation::hash("an-invitation-token"),
        invited_by: None::<i64>,
        expires_at: Invitation::expiry_from_now(),
        sent_at: laravel::now(),
    })
    .await
    .expect("an invitation");
    AuditEntry::record(
        organization.id,
        None,
        app::models::AuditAction::OrganizationCreated,
        &organization.name,
        json!({}),
    )
    .await
    .expect("an audit row");
    create!(OrganizationUsage {
        organization_id: organization.id,
        month: "2026-12",
        metric: "requests",
        value: 3,
        read_at: laravel::now(),
    })
    .await
    .expect("a usage row");
}

async fn deleted_rows() -> Vec<(String, Option<String>)> {
    DeletedOrganization::query()
        .get()
        .await
        .expect("a query")
        .into_iter()
        .map(|row| (row.public_id, row.tenant_id))
        .collect()
}

/// A deleting organization whose tenant the recordings name, due for the sweep at `delete_after`.
async fn deleting(name: &str, delete_after: Timestamp) -> Organization {
    let organization = organization(name, Some(&recorded_tenant())).await;
    laravel::model::update!(Organization::query().filter(Organization::id.eq(organization.id)) {
        status: OrganizationStatus::Deleting,
        delete_after: Some(delete_after),
    })
    .await
    .expect("marked deleting");

    Organization::find_or_fail(organization.id)
        .await
        .expect("the organization")
}

#[laravel::test(app = hosted)]
async fn an_owner_with_two_factor_sign_in_confirms_with_the_code_before_the_deletion(app: Application) {
    let team = Team::new(NAME, None).await;
    let http = client::fake().prevent_stray_requests();
    let owner = crate::two_factor::turned_on(&team.owner).await;
    let password_only = serde_json::json!({"account_confirmed": {
        "user_id": owner.id,
        "at": laravel::now().timestamp().as_second(),
    }});

    app.get(team.path("/deletion"))
        .acting_as(&owner)
        .with_session(password_only.clone())
        .await
        .assert_redirect_to("/confirm-password");
    app.post(team.path("/deletion"))
        .acting_as(&owner)
        .with_session(password_only)
        .form([("name", NAME)])
        .await
        .assert_redirect_to("/confirm-password");
    assert!(team.fresh().await.is_some(), "nothing is deleted");
    http.assert_nothing_sent();

    app.get(team.path("/deletion"))
        .acting_as(&owner)
        .with_session(confirmed(&owner))
        .await
        .assert_ok()
        .assert_inertia()
        .component("OrganizationDeletion");
}

#[laravel::test(app = hosted)]
async fn a_deletion_left_for_another_page_is_not_run_by_a_later_confirmation(app: Application) {
    let team = Team::new(NAME, None).await;
    let http = client::fake().prevent_stray_requests();
    let stale = serde_json::json!({"account_confirmed": {
        "user_id": team.owner.id,
        "at": laravel::now().timestamp().as_second() - 11 * 60,
        "second_factor": true,
    }});

    let refused = app
        .post(team.path("/deletion"))
        .acting_as(&team.owner)
        .with_session(stale)
        .form([("name", NAME)])
        .await;
    refused.assert_redirect_to("/confirm-password");
    assert!(
        refused.session("account_confirm_held_write").is_some(),
        "the deletion is held"
    );
    // The person looks at the organization's home instead of confirming.
    let home = view(&app, &team.owner, &team.path(""), &refused).await;
    home.assert_ok();
    home.assert_session_missing("account_confirm_held_write");

    // Later they only open the deletion page, and confirm.
    let asked = app
        .get(team.path("/deletion"))
        .acting_as(&team.owner)
        .with_cookies_from(&home)
        .await;
    asked.assert_redirect_to("/confirm-password");
    let confirmation = app
        .post("/confirm-password")
        .acting_as(&team.owner)
        .with_cookies_from(&asked)
        .form([("password", "password")])
        .await;
    confirmation.assert_redirect_to(team.path("/deletion"));
    let shown = view(&app, &team.owner, &team.path("/deletion"), &confirmation).await;
    let held = handed(&shown);
    assert_eq!(
        held,
        serde_json::Value::Null,
        "the abandoned deletion is handed to the page: {held}"
    );
    assert!(team.fresh().await.is_some(), "nothing is deleted");
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted)]
async fn only_an_owner_after_a_recent_confirmation_reaches_the_deletion(app: Application) {
    let team = Team::new(NAME, None).await;
    let http = client::fake().prevent_stray_requests();
    let outsider = account("outsider@example.test").await;

    for user in [&team.admin, &team.billing, &team.member] {
        app.get(team.path("/deletion"))
            .acting_as(user)
            .with_session(confirmed(user))
            .await
            .assert_status(403);
        delete_as(&app, &team, user, NAME).await.assert_status(403);
    }
    app.get(team.path("/deletion"))
        .acting_as(&outsider)
        .with_session(confirmed(&outsider))
        .await
        .assert_status(404);
    delete_as(&app, &team, &outsider, NAME).await.assert_status(404);
    // Without a recent confirmation, or with another account's, the owner confirms first.
    app.get(team.path("/deletion"))
        .acting_as(&team.owner)
        .await
        .assert_redirect_to("/confirm-password");
    app.post(team.path("/deletion"))
        .acting_as(&team.owner)
        .with_session(confirmed(&team.admin))
        .form([("name", NAME)])
        .await
        .assert_redirect_to("/confirm-password");
    assert!(team.fresh().await.is_some(), "nothing is deleted");

    app.get(team.path("/deletion"))
        .acting_as(&team.owner)
        .with_session(confirmed(&team.owner))
        .await
        .assert_ok()
        .assert_inertia()
        .component("OrganizationDeletion")
        .equals("organization.has_tenant", false)
        .equals("organization.deleting", false);
    for (user, can) in [(&team.owner, true), (&team.admin, false)] {
        app.get(team.path(""))
            .acting_as(user)
            .await
            .assert_inertia()
            .equals("can.delete", can);
    }
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted)]
async fn the_name_must_be_typed_exactly(app: Application) {
    let team = Team::new(NAME, None).await;

    for typed in ["example works", "Example", "Other Works"] {
        let refused = delete_as(&app, &team, &team.owner, typed).await;
        let message = notice_after(&app, &team, &team.path("/deletion"), &refused).await;
        assert_eq!(
            message, "Type the organization's name exactly as it is shown to delete it.",
            "{typed}"
        );
        assert!(team.fresh().await.is_some(), "{typed}: nothing is deleted");
    }
    assert!(deleted_rows().await.is_empty());
}

#[laravel::test(app = hosted)]
async fn an_organization_without_a_tenant_goes_at_once(app: Application) {
    let team = Team::new(NAME, None).await;
    furnish(&team.organization).await;
    let http = client::fake().prevent_stray_requests();

    let deleted = delete_as(&app, &team, &team.owner, NAME).await;

    deleted.assert_redirect_to("/orgs");
    assert!(team.fresh().await.is_none(), "the organization is gone");
    assert_eq!(rows_of(&team.organization).await, (0, 0, 0, 0), "with its rows");
    assert_eq!(
        deleted_rows().await,
        [(team.organization.public_id.clone(), None)],
        "a record without a name or a person"
    );
    http.assert_nothing_sent();
    app.get(team.path("")).acting_as(&team.owner).await.assert_status(404);
}

#[laravel::test(app = hosted)]
async fn an_organization_with_a_tenant_suspends_it_and_closes_its_pages(app: Application) {
    app.freeze_second();
    let tenant = recorded_tenant();
    let team = Team::new(NAME, Some(&tenant)).await;
    furnish(&team.organization).await;
    let http = tenant_server(&tenant, Recorded::load("tenant_suspend.200").response());
    let session = json!({
        "account_confirmed": {"user_id": team.owner.id, "at": laravel::now().timestamp().as_second()},
        "org_members": {team.organization.public_id.as_str(): {
            "token": MEMBER_TOKEN, "tenant": tenant, "tenant_in_address": tenant,
            "expires_at": laravel::now().timestamp().as_second() + 3600,
        }},
    });

    let deleted = app
        .post(team.path("/deletion"))
        .acting_as(&team.owner)
        .with_session(session)
        .form([("name", NAME)])
        .await;

    deleted
        .assert_redirect_to(team.path(""))
        .assert_session_missing(&format!("org_members.{}", team.organization.public_id))
        .assert_dont_see(OPERATOR_SECRET);
    http.assert_sent(|request| {
        request.method().as_str() == "PATCH"
            && request.url() == tenant_url(&tenant)
            && by_operator(request)
            && request.data() == json!({"status": "suspended"})
    });
    http.assert_sent_count(1);
    let delete_after = plus_31_days(suspended_at("tenant_suspend.200"));
    let organization = team.fresh().await.expect("the organization stays until the sweep");
    assert_eq!(
        (organization.status, organization.delete_after),
        (OrganizationStatus::Deleting, Some(delete_after)),
        "delete_after is the server's suspended_at plus 31 days"
    );
    let rows = AuditEntry::query()
        .filter(AuditEntry::organization_id.eq(organization.id))
        .filter(AuditEntry::action.eq("organization.deleting"))
        .get()
        .await
        .expect("a query");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].actor_id, rows[0].details.clone()),
        (
            Some(team.owner.id),
            json!({"tenant": tenant, "delete_after": delete_after.as_second(), "invitations_revoked": 1}),
        )
    );
    let open = Invitation::query()
        .filter(Invitation::organization_id.eq(organization.id))
        .filter(Invitation::revoked_at.is_null())
        .count()
        .await
        .expect("a count");
    assert_eq!(open, 0, "the open invitations are revoked");
    let message = notice_after(&app, &team, &team.path(""), &deleted).await;
    assert!(message.starts_with("Example Works is being deleted."), "{message}");

    // Its home says so; its account pages stay; its cache pages, invitations and wizard close.
    for user in [&team.owner, &team.member] {
        app.get(team.path(""))
            .acting_as(user)
            .await
            .assert_ok()
            .assert_inertia()
            .equals("organization.deleting", true)
            .equals("organization.delete_after", delete_after.as_second())
            .equals("org.deleting", true);
        app.get(team.path("/members")).acting_as(user).await.assert_ok();
    }
    app.get(team.path("/audit-log"))
        .acting_as(&team.owner)
        .await
        .assert_ok();
    for page in [
        "/caches",
        "/caches/c_1xj5c3jtx4p3p5bbc9b91pfreh",
        "/sign-in",
        "/settings/sign-in",
        "/invitations",
        "/identity-provider",
    ] {
        app.get(team.path(page))
            .acting_as(&team.owner)
            .with_session(confirmed(&team.owner))
            .await
            .assert_redirect_to(team.path(""));
    }
    for (method, page) in [
        ("POST", "/sign-in/start"),
        ("POST", "/invitations"),
        ("DELETE", "/session"),
        ("GET", "/caches/c_1xj5c3jtx4p3p5bbc9b91pfreh/owner/vault"),
    ] {
        let request = match method {
            "POST" => app.post(team.path(page)),
            "DELETE" => app.delete(team.path(page)),
            _ => app.get(team.path(page)).header("accept", "application/json"),
        };
        request
            .acting_as(&team.owner)
            .with_session(confirmed(&team.owner))
            .await
            .assert_status(409);
    }

    // A second deletion sends nothing.
    let again = delete_as(&app, &team, &team.owner, NAME).await;
    let message = notice_after(&app, &team, &team.path("/deletion"), &again).await;
    assert_eq!(message, "This organization is being deleted already.");
    http.assert_sent_count(1);
}

#[laravel::test(app = hosted)]
async fn a_suspension_the_server_does_not_make_changes_nothing(app: Application) {
    let tenant = recorded_tenant();
    let team = Team::new(NAME, Some(&tenant)).await;
    let _http = tenant_server(
        &tenant,
        client::sequence()
            .push(503)
            .push(client::failed_connection())
            .push(Recorded::load("tenants_list.403").response())
            .push(Recorded::load("tenant.404").response()),
    );

    for expected in [
        "The cache server did not answer, so the tenant was not suspended. Nothing changed; try again.",
        "The cache server did not answer, so the tenant was not suspended. Nothing changed; try again.",
        "The cache server refused this service's operator token the scope tenants:write, so the tenant was not \
         suspended. Nothing changed; tell the service's operators.",
        "The cache server does not know this organization's tenant. Nothing changed; tell the service's operators.",
    ] {
        let refused = delete_as(&app, &team, &team.owner, NAME).await;
        refused.assert_dont_see(OPERATOR_SECRET);
        let message = notice_after(&app, &team, &team.path("/deletion"), &refused).await;
        assert_eq!(message, expected);
        let organization = team.fresh().await.expect("the organization");
        assert_eq!(
            (organization.status, organization.delete_after),
            (OrganizationStatus::Active, None)
        );
    }
}

/// Runs the sweep and returns its log.
async fn sweep(app: &Application) -> (TestCommandResult, String) {
    let (logs, guard) = Logs::capture();
    let run = app.command("teardown:sweep").await;
    drop(guard);
    run.assert_output_missing(OPERATOR_SECRET)
        .assert_error_output_missing(OPERATOR_SECRET);
    let logged = logs.text();
    assert!(!logged.contains(OPERATOR_SECRET), "no token in the log: {logged}");

    (run, logged)
}

#[laravel::test(app = hosted)]
async fn the_sweep_deletes_a_tenant_past_delete_after_and_then_the_organization(app: Application) {
    for (answer, later_tenant) in [
        ("tenant_delete.202", "t_7hxpyx43bqrp51qqmg5sgs2qn7"),
        ("tenant_delete.404", "t_8hxpyx43bqrp51qqmg5sgs2qn8"),
    ] {
        let due = deleting(&format!("Due {answer}"), Timestamp::from(laravel::now()) - 1.minutes()).await;
        furnish(&due).await;
        let later = organization(&format!("Later {answer}"), Some(later_tenant)).await;
        laravel::model::update!(Organization::query().filter(Organization::id.eq(later.id)) {
            status: OrganizationStatus::Deleting,
            delete_after: Some(Timestamp::from(laravel::now()) + 24.hours()),
        })
        .await
        .expect("marked deleting");
        let http = tenant_server(&recorded_tenant(), Recorded::load(answer).response());

        sweep(&app).await.0.assert_successful();

        http.assert_sent(|request| {
            request.method().as_str() == "DELETE"
                && request.url() == tenant_url(&recorded_tenant())
                && by_operator(request)
        });
        http.assert_sent_count(1);
        assert!(Organization::find(due.id).await.expect("a query").is_none(), "{answer}");
        assert_eq!(rows_of(&due).await, (0, 0, 0, 0), "{answer}");
        assert!(
            deleted_rows()
                .await
                .contains(&(due.public_id.clone(), Some(recorded_tenant()))),
            "{answer}"
        );
        let later = Organization::find_or_fail(later.id).await.expect("not due yet");
        assert_eq!(later.status, OrganizationStatus::Deleting, "{answer}");
        laravel::model::update!(Organization::query().filter(Organization::id.eq(later.id)) {
            status: OrganizationStatus::Active,
            delete_after: None::<Timestamp>,
        })
        .await
        .expect("set aside");
    }
}

/// The tenant's delete is held, and reading it answers `read`.
fn held_then(read: Recorded) -> HttpFake {
    let held = Recorded::load("tenant_delete_hold.409").response();
    let read = read.response();
    tenant_server(&recorded_tenant(), move |request: &Request| {
        match request.method().as_str() {
            "DELETE" => held.clone(),
            _ => read.clone(),
        }
    })
}

#[laravel::test(app = hosted)]
async fn a_held_delete_of_a_resumed_tenant_stops_the_deletion(app: Application) {
    let due = deleting(NAME, Timestamp::from(laravel::now()) - 1.minutes()).await;
    let http = held_then(Recorded::load("tenant_active.200"));

    sweep(&app).await.0.assert_successful();

    http.assert_sent(|request| request.method().as_str() == "GET" && by_operator(request));
    let organization = Organization::find_or_fail(due.id).await.expect("kept");
    assert_eq!(
        (organization.status, organization.delete_after),
        (OrganizationStatus::Active, None)
    );
    let stopped = AuditEntry::query()
        .filter(AuditEntry::organization_id.eq(due.id))
        .filter(AuditEntry::action.eq("organization.deletion_stopped"))
        .count()
        .await
        .expect("a count");
    assert_eq!(stopped, 1);
    assert!(deleted_rows().await.is_empty());
}

#[laravel::test(app = hosted)]
async fn a_held_delete_whose_suspension_moved_moves_delete_after(app: Application) {
    let due = deleting(NAME, Timestamp::from(laravel::now()) - 1.minutes()).await;
    let moved = laravel::now().timestamp().as_second() - 3600;
    let _http = held_then(Recorded::load("tenant_suspended.200").with_body(|body| {
        body["suspended_at"] = json!(moved);
    }));

    sweep(&app).await.0.assert_successful();

    let organization = Organization::find_or_fail(due.id).await.expect("kept");
    assert_eq!(
        (organization.status, organization.delete_after),
        (OrganizationStatus::Deleting, Some(plus_31_days(moved)))
    );
}

#[laravel::test(app = hosted)]
async fn a_held_delete_with_the_same_suspension_waits_for_the_next_day(app: Application) {
    app.freeze_second();
    // The server's clock runs behind: the tenant was suspended when the organization says.
    let delete_after = plus_31_days(suspended_at("tenant_suspended.200"));
    let http = held_then(Recorded::load("tenant_suspended.200"));
    app.travel_to(delete_after + 1.minutes());
    let due = deleting(NAME, delete_after).await;

    sweep(&app).await.0.assert_successful();

    http.assert_sent_count(2);
    let organization = Organization::find_or_fail(due.id).await.expect("kept");
    assert_eq!(
        (organization.status, organization.delete_after),
        (OrganizationStatus::Deleting, Some(delete_after))
    );
}

#[laravel::test(app = hosted)]
async fn any_other_failure_keeps_the_organization_and_logs_no_token(app: Application) {
    let due = deleting(NAME, Timestamp::from(laravel::now()) - 1.minutes()).await;
    let answers: [(&str, FakeHandler); 3] = [
        ("503", 503.into()),
        ("no connection", client::failed_connection()),
        ("403", Recorded::load("tenants_list.403").response().into()),
    ];

    for (failure, answer) in answers {
        let _http = tenant_server(&recorded_tenant(), answer);
        let (run, logged) = sweep(&app).await;

        run.assert_failed();
        assert!(
            logged.contains("the cache server did not delete the tenant"),
            "{failure}: the failure is logged: {logged}"
        );
        let organization = Organization::find_or_fail(due.id).await.expect("kept");
        assert_eq!(
            (organization.status, organization.delete_after),
            (OrganizationStatus::Deleting, due.delete_after),
            "{failure}"
        );
    }
    assert!(deleted_rows().await.is_empty());
}
