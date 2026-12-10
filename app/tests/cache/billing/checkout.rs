//! The billing page and Stripe: one customer for each organization, Checkout and portal sessions
//! with the plan's price, the billing page's addresses and an idempotency key, the warning before
//! a plan below the stored bytes, who reaches the page, deletion cancelling the subscription, and
//! no Stripe secret in any answer or log.

use app::models::{AuditEntry, Organization, OrganizationUsage};
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

use super::support::{
    CUSTOMER, GIB, ITEM, STRIPE, STRIPE_KEY, SUBSCRIPTION, WEBHOOK_SECRET, billed, by_stripe_key, fresh, now, post,
    signature, unbilled, with_customer,
};
use crate::hosted::{Team, account, confirmed, handed, view};

const CHECKOUT_URL: &str = "https://checkout.stripe.com/c/pay/cs_test_Session0001";
const PORTAL_URL: &str = "https://billing.stripe.com/p/session/test_Portal0001";
const APP: &str = "https://app.example.test";

/// A fake Stripe: a customer, a Checkout session and a portal session, as Stripe answers them.
fn stripe() -> HttpFake {
    client::fake()
        .with(
            &format!("{STRIPE}/v1/customers"),
            json!({"id": CUSTOMER, "object": "customer"}),
        )
        .with(
            &format!("{STRIPE}/v1/checkout/sessions"),
            json!({"id": "cs_test_Session0001", "object": "checkout.session", "url": CHECKOUT_URL}),
        )
        .with(
            &format!("{STRIPE}/v1/billing_portal/sessions"),
            json!({"id": "bps_Test0001", "object": "billing_portal.session", "url": PORTAL_URL}),
        )
        .prevent_stray_requests()
}

fn to(request: &Request, path: &str) -> bool {
    request.method().as_str() == "POST" && request.url() == format!("{STRIPE}{path}")
}

fn idempotency_key(request: &Request) -> String {
    request.header("idempotency-key").unwrap_or_default().to_owned()
}

async fn choose(app: &Application, team: &Team, user: &app::models::User, plan: &str) -> TestResponse {
    app.post(team.path("/billing/plan"))
        .acting_as(user)
        .with_session(confirmed(user))
        .form([("plan", plan)])
        .await
}

/// The notice the last action left, read from the billing page after `after`.
async fn notice_after(app: &Application, team: &Team, after: &TestResponse) -> String {
    let shown = app
        .get(team.path("/billing"))
        .acting_as(&team.owner)
        .with_cookies_from(after)
        .await;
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

#[laravel::test(app = billed)]
async fn the_first_plan_makes_one_customer_and_a_checkout_session_back_to_the_billing_page(app: Application) {
    let http = stripe();
    let team = Team::new("Example Works", None).await;
    let page = format!("{APP}/orgs/{}/billing", team.organization.public_id);

    choose(&app, &team, &team.owner, "team")
        .await
        .assert_redirect_to(CHECKOUT_URL);
    choose(&app, &team, &team.billing, "business")
        .await
        .assert_redirect_to(CHECKOUT_URL);

    let sent = http.sent();
    let customers: Vec<&Request> = sent.iter().filter(|request| to(request, "/v1/customers")).collect();
    assert_eq!(customers.len(), 1, "one customer for the organization");
    assert_eq!(
        idempotency_key(customers[0]),
        format!("customer-{}", team.organization.public_id)
    );
    assert_eq!(
        customers[0].data()["metadata[organization]"],
        team.organization.public_id
    );
    assert_eq!(fresh(&team).await.stripe_customer_id.as_deref(), Some(CUSTOMER));
    let sessions: Vec<&Request> = sent
        .iter()
        .filter(|request| to(request, "/v1/checkout/sessions"))
        .collect();
    assert_eq!(sessions.len(), 2);
    for (session, price) in sessions.iter().zip(["price_team", "price_business"]) {
        let form = session.data();
        assert_eq!(form["mode"], "subscription");
        assert_eq!(form["customer"], CUSTOMER);
        assert_eq!(form["line_items[0][price]"], price);
        assert_eq!(form["line_items[0][quantity]"], "1");
        assert_eq!(form["client_reference_id"], team.organization.public_id);
        assert_eq!(form["success_url"], format!("{page}?checkout=done"));
        assert_eq!(form["cancel_url"], format!("{page}?checkout=canceled"));
        assert!(idempotency_key(session).starts_with("checkout-"));
    }
    assert_ne!(
        idempotency_key(sessions[0]),
        idempotency_key(sessions[1]),
        "each choice is its own session"
    );
    assert!(sent.iter().all(by_stripe_key), "every call carries the key");
    let started = AuditEntry::query()
        .filter(AuditEntry::action.eq("billing.checkout_started"))
        .get()
        .await
        .expect("a query");
    assert_eq!(
        started
            .iter()
            .map(|entry| (entry.actor_id, entry.details["plan"].clone()))
            .collect::<Vec<_>>(),
        [
            (Some(team.owner.id), json!("team")),
            (Some(team.billing.id), json!("business"))
        ]
    );
}

#[laravel::test(app = billed)]
async fn a_call_without_an_answer_is_sent_again_with_the_same_idempotency_key(app: Application) {
    let http = client::fake()
        .with(
            &format!("{STRIPE}/v1/customers"),
            client::sequence()
                .push(client::failed_connection())
                .push(json!({"id": CUSTOMER})),
        )
        .with(
            &format!("{STRIPE}/v1/checkout/sessions"),
            client::sequence()
                .push(503)
                .push(json!({"id": "cs_1", "url": CHECKOUT_URL})),
        )
        .prevent_stray_requests();
    let team = Team::new("Example Works", None).await;

    choose(&app, &team, &team.owner, "team")
        .await
        .assert_redirect_to(CHECKOUT_URL);

    let sent = http.sent();
    for path in ["/v1/customers", "/v1/checkout/sessions"] {
        let keys: Vec<String> = sent
            .iter()
            .filter(|request| to(request, path))
            .map(idempotency_key)
            .collect();
        assert_eq!(keys.len(), 2, "{path}");
        assert_eq!(keys[0], keys[1], "{path}: the same key");
        assert!(!keys[0].is_empty(), "{path}");
    }
}

#[laravel::test(app = billed)]
async fn with_a_subscription_a_plan_change_opens_the_portals_confirmation(app: Application) {
    let http = stripe();
    let team = Team::new("Example Works", None).await;
    with_customer(&team).await;
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        plan: Some("team".to_owned()),
        stripe_subscription_id: Some(SUBSCRIPTION.to_owned()),
        stripe_subscription_item_id: Some(ITEM.to_owned()),
        subscription_status: Some("active".to_owned()),
    })
    .await
    .expect("subscribed");

    let same = choose(&app, &team, &team.owner, "team").await;
    assert_eq!(
        notice_after(&app, &team, &same).await,
        "The organization is on that plan already."
    );
    choose(&app, &team, &team.owner, "business")
        .await
        .assert_redirect_to(PORTAL_URL);
    app.post(team.path("/billing/portal"))
        .acting_as(&team.billing)
        .with_session(confirmed(&team.billing))
        .await
        .assert_redirect_to(PORTAL_URL);

    let sent = http.sent();
    assert!(!sent.iter().any(|request| to(request, "/v1/checkout/sessions")));
    assert!(!sent.iter().any(|request| to(request, "/v1/customers")));
    let portals: Vec<&Request> = sent
        .iter()
        .filter(|request| to(request, "/v1/billing_portal/sessions"))
        .collect();
    assert_eq!(portals.len(), 2);
    let change = portals[0].data();
    let page = format!("{APP}/orgs/{}/billing", team.organization.public_id);
    assert_eq!(change["customer"], CUSTOMER);
    assert_eq!(change["return_url"], page);
    assert_eq!(change["flow_data[type]"], "subscription_update_confirm");
    assert_eq!(
        change["flow_data[subscription_update_confirm][subscription]"],
        SUBSCRIPTION
    );
    assert_eq!(change["flow_data[subscription_update_confirm][items][0][id]"], ITEM);
    assert_eq!(
        change["flow_data[subscription_update_confirm][items][0][price]"],
        "price_business"
    );
    assert!(idempotency_key(portals[0]).starts_with("portal-"));
    assert_eq!(
        portals[1].data()["flow_data[type]"],
        Value::Null,
        "the portal on its own"
    );
}

/// The usage job's read of this month: `bytes` stored on average so far.
async fn stored_on_average(organization: &Organization, bytes: u64) {
    let today = app::hosted::usage::today();
    let days = u64::try_from(today.day()).expect("a day");
    create!(OrganizationUsage {
        organization_id: organization.id,
        month: app::hosted::usage::month_of(today),
        metric: "stored_byte_days",
        value: i64::try_from(bytes * days).expect("fits"),
        read_at: laravel::now(),
    })
    .await
    .expect("a usage row");
}

#[laravel::test(app = billed)]
async fn a_plan_below_the_stored_bytes_is_said_and_needs_the_persons_word(app: Application) {
    let http = stripe();
    let team = Team::new("Example Works", Some("t_0123456789abcdefghjkmnpqrs")).await;
    stored_on_average(&team.organization, 3 * GIB).await;

    let page = app.get(team.path("/billing")).acting_as(&team.owner).await;
    page.assert_ok();
    let props = page.assert_inertia().page().props.clone();
    let below: Vec<(String, bool)> = props["plans"]
        .as_array()
        .expect("plans")
        .iter()
        .map(|plan| {
            (
                plan["name"].as_str().expect("a name").to_owned(),
                plan["below_usage"] == json!(true),
            )
        })
        .collect();
    assert_eq!(
        below,
        [("small", true), ("team", false), ("business", false)].map(|(name, below)| (name.to_owned(), below))
    );
    assert_eq!(props["usage"]["stored_bytes"], json!(3 * GIB));
    assert_eq!(props["plan"]["name"], "starter");

    let refused = choose(&app, &team, &team.owner, "small").await;
    assert!(
        notice_after(&app, &team, &refused)
            .await
            .starts_with("The Small plan stores less than the organization stores now."),
    );
    http.assert_nothing_sent();

    app.post(team.path("/billing/plan"))
        .acting_as(&team.owner)
        .with_session(confirmed(&team.owner))
        .form([("plan", "small"), ("below_usage", "1")])
        .await
        .assert_redirect_to(CHECKOUT_URL);
    let started = AuditEntry::query()
        .filter(AuditEntry::action.eq("billing.checkout_started"))
        .first()
        .await
        .expect("a query")
        .expect("the entry");
    assert_eq!(started.details["below_usage"], json!(true));
}

/// A session whose confirmation is `age` seconds old, with or without a second factor.
fn confirmed_ago(user: &app::models::User, age: i64, second_factor: bool) -> Value {
    json!({"account_confirmed": {
        "user_id": user.id,
        "at": laravel::now().timestamp().as_second() - age,
        "second_factor": second_factor,
    }})
}

async fn write(
    app: &Application,
    team: &Team,
    user: &app::models::User,
    path: &str,
    session: Option<Value>,
) -> TestResponse {
    let request = app.post(team.path(path)).acting_as(user);
    let request = match session {
        Some(session) => request.with_session(session),
        None => request,
    };
    request.form([("plan", "team")]).await
}

#[laravel::test(app = billed)]
async fn billing_writes_without_a_recent_confirmation_send_nothing_to_stripe_and_ask_for_one(app: Application) {
    let http = stripe();
    let team = Team::new("Example Works", None).await;
    with_customer(&team).await;
    let page = team.path("/billing");

    for path in ["/billing/plan", "/billing/portal"] {
        for session in [None, Some(confirmed_ago(&team.owner, 11 * 60, true))] {
            write(&app, &team, &team.owner, path, session)
                .await
                .assert_redirect_to("/confirm-password");
        }
    }
    http.assert_nothing_sent();

    // The page itself stays open without a confirmation.
    app.get(&page)
        .acting_as(&team.billing)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Billing");

    // After the password, the person is back on the billing page, and the write goes on.
    let refused = write(&app, &team, &team.billing, "/billing/plan", None).await;
    refused.assert_redirect_to("/confirm-password");
    let confirmation = app
        .post("/confirm-password")
        .acting_as(&team.billing)
        .with_cookies_from(&refused)
        .form([("password", "password")])
        .await;
    confirmation.assert_redirect_to(&page);
    app.post(team.path("/billing/plan"))
        .acting_as(&team.billing)
        .with_cookies_from(&confirmation)
        .form([("plan", "team")])
        .await
        .assert_redirect_to(CHECKOUT_URL);
    assert!(
        http.sent().iter().any(|request| to(request, "/v1/checkout/sessions")),
        "the confirmed write reached Stripe"
    );
}

#[laravel::test(app = billed)]
async fn with_two_factor_sign_in_billing_writes_need_the_code_too(app: Application) {
    let http = stripe();
    let team = Team::new("Example Works", None).await;
    with_customer(&team).await;
    let owner = crate::two_factor::turned_on(&team.owner).await;

    for path in ["/billing/plan", "/billing/portal"] {
        write(&app, &team, &owner, path, Some(confirmed_ago(&owner, 0, false)))
            .await
            .assert_redirect_to("/confirm-password");
    }
    http.assert_nothing_sent();

    // The password and then the code bring the owner back to the billing page.
    let refused = write(&app, &team, &owner, "/billing/portal", None).await;
    let password = app
        .post("/confirm-password")
        .acting_as(&owner)
        .with_cookies_from(&refused)
        .form([("password", "password")])
        .await;
    password.assert_redirect_to("/confirm-password/two-factor");
    let code = app
        .post("/confirm-password/two-factor")
        .acting_as(&owner)
        .with_cookies_from(&password)
        .form([("code", crate::two_factor::code_now(crate::two_factor::SECRET))])
        .await;
    code.assert_redirect_to(team.path("/billing"));
    app.post(team.path("/billing/portal"))
        .acting_as(&owner)
        .with_cookies_from(&code)
        .await
        .assert_redirect_to(PORTAL_URL);
    write(
        &app,
        &team,
        &owner,
        "/billing/plan",
        Some(confirmed_ago(&owner, 0, true)),
    )
    .await
    .assert_redirect_to(CHECKOUT_URL);
}

#[laravel::test(app = billed)]
async fn only_owners_and_billing_reach_billing(app: Application) {
    let http = client::fake().prevent_stray_requests();
    let team = Team::new("Example Works", None).await;
    let outsider = account("outsider@example.test").await;

    for (user, status) in [(&team.admin, 403), (&team.member, 403), (&outsider, 404)] {
        app.get(team.path("/billing"))
            .acting_as(user)
            .await
            .assert_status(status);
        choose(&app, &team, user, "team").await.assert_status(status);
        app.post(team.path("/billing/portal"))
            .acting_as(user)
            .with_session(confirmed(user))
            .await
            .assert_status(status);
    }
    for (user, can) in [(&team.owner, true), (&team.billing, true)] {
        app.get(team.path("/billing"))
            .acting_as(user)
            .await
            .assert_ok()
            .assert_inertia()
            .component("Billing")
            .equals("configured", can);
    }
    http.assert_nothing_sent();
}

#[laravel::test(app = unbilled)]
async fn without_stripe_billing_says_it_is_not_configured_and_nothing_else_breaks(app: Application) {
    let http = client::fake().prevent_stray_requests();
    let team = Team::new("Example Works", None).await;

    app.get(team.path("/billing"))
        .acting_as(&team.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("configured", false)
        .equals("plan", Value::Null);
    let refused = choose(&app, &team, &team.owner, "team").await;
    assert_eq!(
        notice_after(&app, &team, &refused).await,
        "Billing is not configured on this service. Nothing changed."
    );
    app.get(team.path("")).acting_as(&team.owner).await.assert_ok();
    app.get(team.path("/members")).acting_as(&team.owner).await.assert_ok();
    http.assert_nothing_sent();
}

#[laravel::test(app = billed)]
async fn an_answer_that_is_not_stripes_page_is_refused(app: Application) {
    let _http = client::fake()
        .with(&format!("{STRIPE}/v1/customers"), json!({"id": CUSTOMER}))
        .with(
            &format!("{STRIPE}/v1/checkout/sessions"),
            json!({"id": "cs_1", "url": "http://checkout.example.test/pay"}),
        )
        .prevent_stray_requests();
    let team = Team::new("Example Works", None).await;

    let refused = choose(&app, &team, &team.owner, "team").await;

    refused.assert_redirect_to(team.path("/billing"));
    assert!(
        notice_after(&app, &team, &refused)
            .await
            .starts_with("Stripe did not take the request")
    );
}

#[laravel::test(app = billed)]
async fn deleting_an_organization_cancels_its_subscription_first(app: Application) {
    let team = Team::new("Example Works", None).await;
    with_customer(&team).await;
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        stripe_subscription_id: Some(SUBSCRIPTION.to_owned()),
        subscription_status: Some("active".to_owned()),
    })
    .await
    .expect("subscribed");
    let cancel_url = format!("{STRIPE}/v1/subscriptions/{SUBSCRIPTION}");

    // Stripe fails: nothing changes.
    let failing = client::fake().with(&cancel_url, 500).prevent_stray_requests();
    let refused = app
        .post(team.path("/deletion"))
        .acting_as(&team.owner)
        .with_session(confirmed(&team.owner))
        .form([("name", "Example Works")])
        .await;
    assert!(
        notice_after(&app, &team, &refused)
            .await
            .starts_with("Stripe did not cancel the organization's subscription")
    );
    assert!(team.fresh().await.is_some());
    drop(failing);

    let http = client::fake()
        .with(&cancel_url, json!({"id": SUBSCRIPTION, "status": "canceled"}))
        .prevent_stray_requests();
    app.post(team.path("/deletion"))
        .acting_as(&team.owner)
        .with_session(confirmed(&team.owner))
        .form([("name", "Example Works")])
        .await
        .assert_redirect_to("/orgs");

    http.assert_sent(|request| {
        request.method().as_str() == "DELETE" && request.url() == cancel_url && by_stripe_key(request)
    });
    http.assert_sent_count(1);
    assert!(
        team.fresh().await.is_none(),
        "an organization without a tenant goes at once"
    );
}

#[laravel::test(app = billed)]
async fn a_suspended_or_lapsed_organization_keeps_its_account_pages(app: Application) {
    let _http = client::fake().prevent_stray_requests();
    let team = Team::new("Example Works", Some("t_0123456789abcdefghjkmnpqrs")).await;
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        status: app::models::OrganizationStatus::Lapsed,
        billing_suspended_at: Some(laravel::time::Timestamp::from(laravel::now())),
        delete_after: Some(laravel::time::Timestamp::from(laravel::now())),
    })
    .await
    .expect("lapsed");

    for page in ["", "/members", "/billing", "/audit-log", "/notices", "/deletion"] {
        app.get(team.path(page))
            .acting_as(&team.owner)
            .with_session(confirmed(&team.owner))
            .await
            .assert_ok();
    }
    app.get(team.path("/billing"))
        .acting_as(&team.billing)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("subscription.suspended", true);
}

/// The app's log is checked for the key and the secret by the browser suite, which reads the whole
/// process's log: a test's own subscriber does not see every line a request logs.
#[laravel::test(app = billed)]
async fn no_stripe_key_or_webhook_secret_reaches_an_answer(app: Application) {
    assert!(STRIPE_KEY.len() >= 20 && WEBHOOK_SECRET.len() >= 20);
    let _http = client::fake()
        .with(
            &format!("{STRIPE}/v1/customers"),
            client::response().status(401).json(json!({"error": {
                "type": "invalid_request_error",
                "code": "api_key_expired",
                "message": format!("Expired API Key provided: {STRIPE_KEY}"),
            }})),
        )
        .prevent_stray_requests();
    let team = Team::new("Example Works", None).await;

    let answers = vec![
        app.get(team.path("/billing")).acting_as(&team.owner).await,
        choose(&app, &team, &team.owner, "team").await,
        post(
            &app,
            "{}",
            Some(&signature("whsec_fake-wrong-secret-for-the-test", now(), "{}")),
        )
        .await,
        post(&app, "not json", Some(&signature(WEBHOOK_SECRET, now(), "not json"))).await,
    ];
    let message = notice_after(&app, &team, &answers[1]).await;

    assert!(
        message.contains("Stripe did not take the request (Stripe answered 401 (api_key_expired))"),
        "{message}"
    );
    for answer in &answers {
        answer.assert_dont_see(STRIPE_KEY).assert_dont_see(WEBHOOK_SECRET);
    }
    assert!(!message.contains(STRIPE_KEY));
    let config = format!("{:?}", laravel::config().section::<app::config::billing::Billing>());
    assert!(
        !config.contains(STRIPE_KEY) && !config.contains(WEBHOOK_SECRET),
        "{config}"
    );
}

/// The version whose shapes the app reads (`docs/hosted.md`, "Billing"). A change of it is a
/// change of this test, after the shapes were checked against the new version's events.
const PINNED_VERSION: &str = "2026-06-24.dahlia";

#[laravel::test(app = billed)]
async fn every_call_to_stripe_names_the_api_version_whose_shapes_the_app_reads(app: Application) {
    let cancel_url = format!("{STRIPE}/v1/subscriptions/{SUBSCRIPTION}");
    let http = stripe().with(&cancel_url, json!({"id": SUBSCRIPTION, "status": "canceled"}));
    let team = Team::new("Example Works", None).await;

    choose(&app, &team, &team.owner, "team")
        .await
        .assert_redirect_to(CHECKOUT_URL);
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        plan: Some("small".to_owned()),
        stripe_subscription_id: Some(SUBSCRIPTION.to_owned()),
        stripe_subscription_item_id: Some(ITEM.to_owned()),
        subscription_status: Some("active".to_owned()),
    })
    .await
    .expect("subscribed");
    choose(&app, &team, &team.owner, "team")
        .await
        .assert_redirect_to(PORTAL_URL);
    app.post(team.path("/billing/portal"))
        .acting_as(&team.owner)
        .with_session(confirmed(&team.owner))
        .await
        .assert_redirect_to(PORTAL_URL);
    app.post(team.path("/deletion"))
        .acting_as(&team.owner)
        .with_session(confirmed(&team.owner))
        .form([("name", "Example Works")])
        .await
        .assert_redirect_to("/orgs");

    let sent = http.sent();
    let calls: Vec<String> = sent
        .iter()
        .map(|request| format!("{} {}", request.method(), request.url()))
        .collect();
    assert_eq!(
        calls,
        [
            format!("POST {STRIPE}/v1/customers"),
            format!("POST {STRIPE}/v1/checkout/sessions"),
            format!("POST {STRIPE}/v1/billing_portal/sessions"),
            format!("POST {STRIPE}/v1/billing_portal/sessions"),
            format!("DELETE {cancel_url}"),
        ],
        "a customer, Checkout, the portal's confirmation, the portal, the cancellation"
    );
    for request in &sent {
        assert_eq!(
            request.header("stripe-version"),
            Some(PINNED_VERSION),
            "{} {}: the pinned API version",
            request.method(),
            request.url()
        );
    }
}

#[laravel::test(app = billed)]
async fn a_plan_chosen_with_a_stale_confirmation_goes_to_checkout_after_the_password(app: Application) {
    let http = stripe();
    let team = Team::new("Example Works", None).await;
    with_customer(&team).await;
    let page = team.path("/billing");

    let refused = write(
        &app,
        &team,
        &team.owner,
        "/billing/plan",
        Some(confirmed_ago(&team.owner, 11 * 60, true)),
    )
    .await;
    refused.assert_redirect_to("/confirm-password");
    let confirmation = app
        .post("/confirm-password")
        .acting_as(&team.owner)
        .with_cookies_from(&refused)
        .form([("password", "password")])
        .await;
    confirmation.assert_redirect_to(&page);
    http.assert_nothing_sent();

    let shown = view(&app, &team.owner, &page, &confirmation).await;
    let held = handed(&shown);
    assert_eq!(held["method"], "post", "{held}");
    assert_eq!(held["url"], team.path("/billing/plan"));
    assert_eq!(held["data"], json!({"plan": "team"}));
    app.post(held["url"].as_str().expect("the write's address"))
        .acting_as(&team.owner)
        .with_cookies_from(&shown)
        .form([("plan", held["data"]["plan"].as_str().expect("the plan"))])
        .await
        .assert_redirect_to(CHECKOUT_URL);
    assert!(
        http.sent().iter().any(|request| to(request, "/v1/checkout/sessions")),
        "the held write reached Stripe"
    );
    assert_eq!(handed(&view(&app, &team.owner, &page, &shown).await), Value::Null);
}
