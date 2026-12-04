use std::collections::HashSet;
use std::convert::Infallible;
use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;

use laravel::config::Section;
use laravel::http::client::reqwest::Url;
use serde::{Deserialize, Serialize};

/// Stripe's API. Production always calls it; only a test may name another address.
pub const STRIPE_API: &str = "https://api.stripe.com";

const PLAN_NAME_CHARS_MAX: usize = 32;
const PLAN_TEXT_CHARS_MAX: usize = 80;
const PRICE_ID_CHARS_MAX: usize = 255;

/// Billing of the hosted service: the plans, and the Stripe settings.
#[derive(Debug, Clone, Section)]
pub struct Billing {
    /// Stripe's secret API key. Without it the billing pages say billing is not configured.
    #[env("STRIPE_SECRET_KEY")]
    pub secret_key: Option<StripeSecret>,

    /// The signing secret of the webhook endpoint (`whsec_…`). Without it `POST /hooks/stripe`
    /// answers 503 and stores nothing.
    #[env("STRIPE_WEBHOOK_SECRET")]
    pub webhook_secret: Option<StripeSecret>,

    /// Another address for Stripe's API, for tests only: an `http` or `https` origin on a
    /// loopback address. The app refuses to start with any other.
    #[env("STRIPE_API_BASE")]
    pub api_base: Option<StripeApiBase>,

    /// The plans, as JSON (see [`Plans`]).
    #[env("BILLING_PLANS")]
    pub plans: Option<Plans>,

    /// Requests to `POST /hooks/stripe` from one address in a minute.
    #[env("STRIPE_EVENTS_PER_MINUTE", default = 300)]
    pub events_per_minute: u32,
}

impl Billing {
    /// Whether people can pay: the secret key and the plans are both set.
    pub fn is_configured(&self) -> bool {
        self.secret_key.as_ref().is_some_and(StripeSecret::is_set) && self.plans.is_some()
    }

    /// The webhook's signing secret, when it is set.
    pub fn webhook_key(&self) -> Option<&[u8]> {
        self.webhook_secret
            .as_ref()
            .filter(|secret| secret.is_set())
            .map(|secret| secret.0.as_bytes())
    }

    /// Whether the secret key is a live one (`…_live_…`) or a test one (`…_test_…`); `None`
    /// without a key or with a key of neither mode.
    pub fn is_live_mode(&self) -> Option<bool> {
        let key = self.secret_key.as_ref()?.expose();
        let (_, rest) = key.split_once('_')?;
        if rest.starts_with("live_") {
            Some(true)
        } else if rest.starts_with("test_") {
            Some(false)
        } else {
            None
        }
    }

    /// The address of Stripe's API: Stripe's own, unless a test named a loopback one.
    pub fn api(&self) -> &str {
        self.api_base.as_ref().map_or(STRIPE_API, |base| base.0.as_str())
    }

    /// The plan an organization is on: its own, or the default plan when it has none or names one
    /// the configuration no longer has. `None` without plans.
    pub fn plan_of(&self, name: Option<&str>) -> Option<&Plan> {
        let plans = self.plans.as_ref()?;

        Some(
            name.and_then(|name| plans.named(name))
                .unwrap_or_else(|| plans.default_plan()),
        )
    }

    /// The paid plan whose Stripe price is `price`.
    pub fn plan_with_price(&self, price: &str) -> Option<&Plan> {
        self.plans.as_ref()?.with_price(price)
    }
}

/// A Stripe secret: the API key or the webhook signing secret. It is never printed: `Debug`
/// shows `[redacted]`, and reading it never fails, so a configuration error cannot echo it.
#[derive(Clone, PartialEq, Eq)]
pub struct StripeSecret(String);

impl StripeSecret {
    pub fn expose(&self) -> &str {
        &self.0
    }

    fn is_set(&self) -> bool {
        !self.0.is_empty()
    }
}

impl FromStr for StripeSecret {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<Self, Infallible> {
        Ok(Self(text.trim().to_owned()))
    }
}

impl fmt::Debug for StripeSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// A test's address for Stripe's API: `http` or `https`, a loopback host, an optional port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripeApiBase(String);

impl StripeApiBase {
    pub fn origin(&self) -> &str {
        &self.0
    }
}

impl FromStr for StripeApiBase {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let url = Url::parse(text).map_err(|_| "expected an http or https address")?;
        let host = url.host_str().unwrap_or_default();
        let loopback = host == "localhost"
            || host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<IpAddr>()
                .is_ok_and(|address| address.is_loopback());
        if !matches!(url.scheme(), "http" | "https") || !loopback {
            return Err("only a test names another address for Stripe's API: an http or https loopback origin");
        }
        if !url.username().is_empty() || url.password().is_some() || url.path() != "/" || url.query().is_some() {
            return Err("expected an origin, without credentials, a path or a query");
        }

        Ok(Self(url.origin().ascii_serialization()))
    }
}

/// One plan: a flat tier by stored-bytes quota (plans/hosted-product.md, D5). Its limits are the
/// tenant's on the cache server. A paid plan names its Stripe price; the price itself lives in
/// Stripe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// Lowercase letters, digits and `-`: the organization keeps it, and Checkout carries it.
    pub name: String,
    /// What the billing page calls it.
    pub title: String,
    /// The Stripe price id (`price_…`). The default plan has none.
    #[serde(default)]
    pub price: Option<String>,
    /// What the billing page says the price is, such as `10 USD a month`. Text only: Stripe
    /// charges the price.
    #[serde(default)]
    pub price_label: Option<String>,
    /// Only on the default plan: a free tier. An organization then stays on it without a
    /// subscription, and an ended subscription falls back to it. Without it an ended
    /// subscription suspends the tenant at the end of the paid period, and the teardown follows.
    #[serde(default)]
    pub free: bool,
    #[serde(flatten)]
    pub limits: PlanLimits,
}

/// The tenant's limits on the cache server, as `PUT /admin/v1/tenants/{t}/quota` takes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanLimits {
    /// The tenant's stored bytes.
    pub hard_bytes: u64,
    /// A fair-use limit on the bytes read in a month, not a price.
    pub egress_bytes: u64,
    /// Requests a second, and the burst above it.
    pub rate: u32,
    pub burst: u32,
}

impl Plan {
    pub fn is_default(&self) -> bool {
        self.price.is_none()
    }
}

/// The deployment's plans, from `BILLING_PLANS`: a JSON array of [`Plan`]s. Exactly one has no
/// `price`: the default plan, for an organization without a subscription (it may be a free tier;
/// the configuration decides). Names and prices are unique. A list that breaks a rule stops the
/// app at start, naming the rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plans(Vec<Plan>);

impl Plans {
    pub fn all(&self) -> &[Plan] {
        &self.0
    }

    pub fn default_plan(&self) -> &Plan {
        self.0
            .iter()
            .find(|plan| plan.is_default())
            .expect("the plans have one default plan")
    }

    /// The plans people pay for, in the configuration's order.
    pub fn paid(&self) -> impl Iterator<Item = &Plan> {
        self.0.iter().filter(|plan| !plan.is_default())
    }

    pub fn named(&self, name: &str) -> Option<&Plan> {
        self.0.iter().find(|plan| plan.name == name)
    }

    pub fn with_price(&self, price: &str) -> Option<&Plan> {
        self.0.iter().find(|plan| plan.price.as_deref() == Some(price))
    }
}

impl FromStr for Plans {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let plans: Vec<Plan> = serde_json::from_str(text).map_err(|error| format!("not a list of plans: {error}"))?;
        let mut names = HashSet::new();
        let mut prices = HashSet::new();
        for plan in &plans {
            let name_ok = !plan.name.is_empty()
                && plan.name.len() <= PLAN_NAME_CHARS_MAX
                && plan
                    .name
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
            if !name_ok {
                return Err(format!(
                    "a plan's name is 1 to {PLAN_NAME_CHARS_MAX} lowercase letters, digits and -"
                ));
            }
            let texts = [Some(&plan.title), plan.price_label.as_ref()];
            if texts.into_iter().flatten().any(|text| {
                text.trim().is_empty()
                    || text.chars().count() > PLAN_TEXT_CHARS_MAX
                    || text.chars().any(char::is_control)
            }) {
                return Err(format!(
                    "plan {}: a title or price label is 1 to {PLAN_TEXT_CHARS_MAX} characters on one line",
                    plan.name
                ));
            }
            if let Some(price) = &plan.price
                && (!price.starts_with("price_")
                    || price.len() > PRICE_ID_CHARS_MAX
                    || !price.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
            {
                return Err(format!("plan {}: a price is a Stripe price id, price_…", plan.name));
            }
            if plan.free && !plan.is_default() {
                return Err(format!(
                    "plan {}: only the default plan, without a price, is free",
                    plan.name
                ));
            }
            if plan.limits.rate == 0 || plan.limits.burst == 0 {
                return Err(format!("plan {}: rate and burst are above zero", plan.name));
            }
            if !names.insert(plan.name.clone()) {
                return Err(format!("two plans are named {}", plan.name));
            }
            if let Some(price) = &plan.price
                && !prices.insert(price.clone())
            {
                return Err(format!("two plans have the price {price}"));
            }
        }
        if plans.iter().filter(|plan| plan.is_default()).count() != 1 {
            return Err("exactly one plan has no price: the default plan".to_owned());
        }

        Ok(Self(plans))
    }
}
