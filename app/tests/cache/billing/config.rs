//! The deployment's billing settings: the plans are checked at start, and Stripe's address is
//! Stripe's own unless a test names a loopback one.

use laravel::http::client;
use laravel::testing::prelude::*;

use super::support::{CUSTOMER, STRIPE_KEY, plans};
use crate::hosted::{OPERATOR_TOKEN, Team, confirmed};

fn with(name: &str, value: &str) -> Result<Application, String> {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("STRIPE_SECRET_KEY", STRIPE_KEY)
        .with_env("BILLING_PLANS", plans(false))
        .with_env(name, value)
        .try_create()
        .map_err(|error| error.to_string())
}

#[test]
fn stripes_address_is_stripes_unless_a_test_names_a_loopback_one() {
    for base in [
        "https://api.stripe.example.test",
        "http://10.0.0.1:12111",
        "https://api.stripe.com/v2",
    ] {
        let refused = with("STRIPE_API_BASE", base).err().unwrap_or_default();
        assert!(refused.contains("STRIPE_API_BASE"), "{base}: {refused}");
        assert!(!refused.contains(STRIPE_KEY), "{base}: no key in the error");
    }
    for base in ["http://127.0.0.1:12111", "http://localhost:12111", "http://[::1]:12111"] {
        assert!(with("STRIPE_API_BASE", base).is_ok(), "{base}");
    }
}

#[test]
fn plans_that_break_a_rule_stop_the_app_at_start() {
    let plan = |extra: serde_json::Value| {
        let mut plan = json!({"name": "team", "title": "Team", "price": "price_team",
            "hard_bytes": 1, "egress_bytes": 1, "rate": 1, "burst": 1});
        for (key, value) in extra.as_object().expect("an object") {
            plan[key] = value.clone();
        }
        plan
    };
    let default =
        json!({"name": "starter", "title": "Starter", "hard_bytes": 1, "egress_bytes": 1, "rate": 1, "burst": 1});
    for (case, list) in [
        ("no default plan", json!([plan(json!({}))])),
        (
            "two default plans",
            json!([default, {"name": "basic", "title": "Basic", "hard_bytes": 1, "egress_bytes": 1, "rate": 1, "burst": 1}]),
        ),
        (
            "two plans of one name",
            json!([default, plan(json!({})), plan(json!({"price": "price_other"}))]),
        ),
        (
            "two plans of one price",
            json!([default, plan(json!({})), plan(json!({"name": "other"}))]),
        ),
        (
            "a price that is not a price id",
            json!([default, plan(json!({"price": "10 USD"}))]),
        ),
        ("a name with capitals", json!([default, plan(json!({"name": "Team"}))])),
        ("a free paid plan", json!([default, plan(json!({"free": true}))])),
        ("a rate of zero", json!([default, plan(json!({"rate": 0}))])),
        ("an unknown field", json!([default, plan(json!({"seats": 5}))])),
    ] {
        let refused = with("BILLING_PLANS", &list.to_string()).err().unwrap_or_default();
        assert!(refused.contains("BILLING_PLANS"), "{case}: {refused}");
    }
    assert!(with("BILLING_PLANS", &plans(true)).is_ok());
}

fn tested() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("OXABL_OPERATOR_TOKEN", OPERATOR_TOKEN)
        .with_env("STRIPE_SECRET_KEY", STRIPE_KEY)
        .with_env("BILLING_PLANS", plans(false))
        .with_env("STRIPE_API_BASE", "http://127.0.0.1:12111")
        .create()
}

#[laravel::test(app = tested)]
async fn a_tests_loopback_address_is_where_the_calls_go(app: Application) {
    let http = client::fake()
        .with("http://127.0.0.1:12111/v1/customers", json!({"id": CUSTOMER}))
        .with(
            "http://127.0.0.1:12111/v1/checkout/sessions",
            json!({"id": "cs_1", "url": "http://127.0.0.1:12111/checkout/cs_1"}),
        )
        .prevent_stray_requests();
    let team = Team::new("Example Works", None).await;

    app.post(team.path("/billing/plan"))
        .acting_as(&team.owner)
        .with_session(confirmed(&team.owner))
        .form([("plan", "team")])
        .await
        .assert_redirect_to("http://127.0.0.1:12111/checkout/cs_1");

    http.assert_sent_count(2);
}
