//! The console's Stripe panel, hosted with billing configured. It only reads: the webhook
//! endpoints, the account's default API version and the customer portal's configuration. It says
//! whether an endpoint points at this app's `/hooks/stripe`, sends the API version the app pins,
//! and enables the six events the app handles, and whether the portal allows plan changes to the
//! plans' prices. A key that may not read something leaves that check unknown, naming the
//! permission; the panel never fails the page and never writes to Stripe.

use serde::Serialize;

use crate::config::billing::Billing;
use crate::hosted::billing::stripe::{API_VERSION, PortalConfiguration, Stripe, StripeError, WebhookEndpoint};

/// The events the app's webhook handles, which the endpoint must enable.
pub const HANDLED_EVENTS: [&str; 6] = [
    "checkout.session.completed",
    "customer.subscription.created",
    "customer.subscription.updated",
    "customer.subscription.deleted",
    "invoice.paid",
    "invoice.payment_failed",
];

const ENDPOINTS_PERMISSION: &str = "Webhook Endpoints: Read";
const PORTAL_PERMISSION: &str = "Customer portal: Read";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ok,
    Problem,
    /// Stripe did not say: the key lacks a permission, or Stripe failed.
    Unknown,
}

/// One finding of the panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub name: &'static str,
    pub state: State,
    pub message: String,
}

impl Check {
    fn new(name: &'static str, state: State, message: impl Into<String>) -> Self {
        Self {
            name,
            state,
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EndpointRow {
    pub id: String,
    pub url: String,
    pub api_version: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StripeHealth {
    /// The address an endpoint must name: `<APP_URL>/hooks/stripe`.
    pub hook_url: String,
    pub pinned_version: &'static str,
    pub default_version: Option<String>,
    /// `None` when the key may not read them.
    pub endpoints: Option<Vec<EndpointRow>>,
    pub checks: Vec<Check>,
}

/// What a refused or failed read says: a 403 names the permission the key lacks.
fn unreadable(name: &'static str, what: &str, permission: &str, error: &StripeError) -> Check {
    let message = match error {
        StripeError::Refused { status: 403, .. } => {
            format!("The Stripe key may not read {what}: give the restricted key the permission \"{permission}\".")
        }
        StripeError::Refused { status: 401, .. } => "Stripe does not accept the key (STRIPE_SECRET_KEY).".to_owned(),
        other => format!("Stripe did not give {what} ({other})."),
    };

    Check::new(name, State::Unknown, message)
}

/// Reads Stripe and says what it finds.
pub async fn check(billing: &Billing, hook_url: String) -> Option<StripeHealth> {
    let stripe = Stripe::from_config(billing)?;
    let (endpoints, default_version, portal) = tokio::join!(
        stripe.webhook_endpoints(),
        stripe.default_api_version(),
        stripe.portal_configuration()
    );
    if let Err(error) = &endpoints {
        tracing::warn!(%error, "the console could not read Stripe's webhook endpoints");
    }
    let default_version = default_version.ok().flatten();
    let prices: Vec<&str> = billing
        .plans
        .as_ref()
        .map(|plans| plans.paid().filter_map(|plan| plan.price.as_deref()).collect())
        .unwrap_or_default();

    let mut checks = endpoint_checks(&endpoints, default_version.as_deref(), &hook_url);
    checks.extend(portal_checks(&portal, &prices));

    Some(StripeHealth {
        hook_url,
        pinned_version: API_VERSION,
        default_version,
        endpoints: endpoints.ok().map(|endpoints| {
            endpoints
                .into_iter()
                .map(|endpoint| EndpointRow {
                    id: endpoint.id,
                    url: endpoint.url,
                    api_version: endpoint.api_version,
                    status: endpoint.status,
                })
                .collect()
        }),
        checks,
    })
}

/// The checks of the webhook endpoint that names `hook_url`.
pub fn endpoint_checks(
    endpoints: &Result<Vec<WebhookEndpoint>, StripeError>,
    default_version: Option<&str>,
    hook_url: &str,
) -> Vec<Check> {
    let endpoints = match endpoints {
        Ok(endpoints) => endpoints,
        Err(error) => {
            return vec![unreadable(
                "endpoint",
                "the webhook endpoints",
                ENDPOINTS_PERMISSION,
                error,
            )];
        }
    };
    let mut ours: Vec<&WebhookEndpoint> = endpoints.iter().filter(|endpoint| endpoint.url == hook_url).collect();
    ours.sort_by_key(|endpoint| endpoint.status != "enabled");
    let Some(endpoint) = ours.first() else {
        let others: Vec<&str> = endpoints.iter().map(|endpoint| endpoint.url.as_str()).collect();
        let named = match others.is_empty() {
            true => "The account has no webhook endpoint.".to_owned(),
            false => format!("The endpoints point at: {}.", others.join(", ")),
        };
        return vec![Check::new(
            "endpoint",
            State::Problem,
            format!("No webhook endpoint points at {hook_url}. {named}"),
        )];
    };

    let mut checks = vec![Check::new(
        "endpoint",
        State::Ok,
        format!("The endpoint {} points at {hook_url}.", endpoint.id),
    )];
    checks.push(match endpoint.status.as_str() {
        "enabled" => Check::new("endpoint_enabled", State::Ok, "The endpoint is enabled."),
        other => Check::new(
            "endpoint_enabled",
            State::Problem,
            format!("The endpoint is {other}: Stripe sends it no event."),
        ),
    });
    checks.push(version_check(endpoint, default_version));
    checks.push(events_check(endpoint));

    checks
}

fn version_check(endpoint: &WebhookEndpoint, default_version: Option<&str>) -> Check {
    let (version, whose) = match (endpoint.api_version.as_deref(), default_version) {
        (Some(version), _) => (version, "its own version"),
        (None, Some(version)) => (version, "the account's default version, since it names none"),
        (None, None) => {
            return Check::new(
                "api_version",
                State::Unknown,
                "The endpoint names no API version, and Stripe did not say the account's default.",
            );
        }
    };
    if version == API_VERSION {
        return Check::new(
            "api_version",
            State::Ok,
            format!("The endpoint sends events in {version}, {whose}, which the app reads."),
        );
    }

    Check::new(
        "api_version",
        State::Problem,
        format!(
            "The endpoint sends events in {version}, {whose}; the app reads {API_VERSION}. Make a new endpoint \
             with api_version {API_VERSION}."
        ),
    )
}

fn events_check(endpoint: &WebhookEndpoint) -> Check {
    let all = endpoint.enabled_events.iter().any(|event| event == "*");
    let missing: Vec<&str> = HANDLED_EVENTS
        .into_iter()
        .filter(|event| !all && !endpoint.enabled_events.iter().any(|enabled| enabled == event))
        .collect();
    if missing.is_empty() {
        return Check::new(
            "events",
            State::Ok,
            "The endpoint enables the six events the app handles.",
        );
    }

    Check::new(
        "events",
        State::Problem,
        format!("The endpoint does not enable {}.", missing.join(", ")),
    )
}

/// The checks of the customer portal: plan changes on, to each paid plan's price.
pub fn portal_checks(portal: &Result<Option<PortalConfiguration>, StripeError>, prices: &[&str]) -> Vec<Check> {
    let portal = match portal {
        Ok(Some(portal)) => portal,
        Ok(None) => {
            return vec![Check::new(
                "portal",
                State::Problem,
                "The account has no default customer portal configuration.",
            )];
        }
        Err(error) => {
            return vec![unreadable(
                "portal",
                "the customer portal's configuration",
                PORTAL_PERMISSION,
                error,
            )];
        }
    };
    if !portal.plan_changes {
        return vec![Check::new(
            "portal",
            State::Problem,
            "The customer portal does not allow plan changes: Stripe refuses every plan change the billing page asks \
             for.",
        )];
    }
    let mut checks = vec![Check::new(
        "portal",
        State::Ok,
        "The customer portal allows plan changes.",
    )];
    let Some(offered) = &portal.prices else {
        checks.push(Check::new(
            "portal_prices",
            State::Unknown,
            "Stripe did not return the portal's products, so the prices it offers are not known.",
        ));
        return checks;
    };
    let missing: Vec<&str> = prices
        .iter()
        .copied()
        .filter(|price| !offered.iter().any(|offered| offered == price))
        .collect();
    checks.push(match missing.is_empty() {
        true => Check::new("portal_prices", State::Ok, "The portal offers every paid plan's price."),
        false => Check::new(
            "portal_prices",
            State::Problem,
            format!("The portal does not offer the prices {}.", missing.join(", ")),
        ),
    });

    checks
}
