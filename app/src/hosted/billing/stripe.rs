//! The calls the app makes to Stripe's API, with the framework's HTTP client: a customer for each
//! organization, a Checkout session, a customer portal session, and cancelling a subscription; and
//! for the operator console's Stripe panel, reads of the webhook endpoints, the account's default
//! API version and the customer portal's configuration.
//!
//! Each create carries an `Idempotency-Key`, and a call that got no answer (no connection, a
//! timeout, a 5xx) is sent once more with the same key, so Stripe makes the object once. The
//! secret key goes only into the `Authorization` header: no error, log line or page carries it,
//! and an error names only the status and Stripe's error code.

use std::time::Duration;

use laravel::http::Method;
use laravel::http::client::{self as http, Client, PendingRequest, reqwest};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::config::billing::{Billing, Plan, STRIPE_API, StripeSecret};
use crate::models::Organization;

/// The API version of every call, sent as `Stripe-Version`. The webhook endpoint must send its
/// events in the same version: the shapes `super::events` reads are this version's.
pub const API_VERSION: &str = "2026-06-24.dahlia";

/// Without it Stripe leaves `products` out of a portal configuration.
pub const PORTAL_PRODUCTS_EXPANSION: &str = "data.features.subscription_update.products";
const TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Why a call to Stripe gave no value. No variant holds the key or Stripe's message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StripeError {
    #[error("Stripe answered {status}{}", .code.as_deref().map(|code| format!(" ({code})")).unwrap_or_default())]
    Refused { status: u16, code: Option<String> },
    #[error("Stripe did not answer in time")]
    Timeout,
    #[error("Stripe could not be reached")]
    Unreachable,
    #[error("the request to Stripe could not be sent")]
    Invalid,
    #[error("Stripe's answer has an unexpected shape")]
    Malformed,
}

impl StripeError {
    fn is_transient(&self) -> bool {
        match self {
            Self::Timeout | Self::Unreachable => true,
            Self::Refused { status, .. } => *status >= 500,
            _ => false,
        }
    }
}

/// The client of Stripe's API, with the secret key.
pub struct Stripe {
    http: Client,
    base: String,
    key: StripeSecret,
}

/// Where a Checkout or portal session sends the person: Stripe's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub url: String,
}

/// A plan change the portal confirms: the subscription's item moves to the plan's price.
pub struct PlanChange<'a> {
    pub subscription: &'a str,
    pub item: &'a str,
    pub price: &'a str,
}

#[derive(Deserialize)]
struct Created {
    id: String,
}

#[derive(Deserialize)]
struct Redirect {
    url: String,
}

/// A webhook endpoint as `GET /v1/webhook_endpoints` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WebhookEndpoint {
    pub id: String,
    pub url: String,
    /// `None` when the endpoint was made without one: it then sends the account's default.
    pub api_version: Option<String>,
    pub enabled_events: Vec<String>,
    /// `enabled` or `disabled`.
    pub status: String,
}

/// The customer portal's default configuration: whether it allows plan changes, and the prices
/// it offers for them. `prices` is `None` when Stripe left the portal's products out of the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalConfiguration {
    pub plan_changes: bool,
    pub prices: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct List<T> {
    data: Vec<T>,
}

#[derive(Deserialize)]
struct PortalWire {
    features: PortalFeatures,
}

#[derive(Deserialize)]
struct PortalFeatures {
    subscription_update: SubscriptionUpdate,
}

#[derive(Deserialize)]
struct SubscriptionUpdate {
    enabled: bool,
    #[serde(default)]
    products: Option<Vec<PortalProduct>>,
}

#[derive(Deserialize)]
struct PortalProduct {
    #[serde(default)]
    prices: Vec<String>,
}

#[derive(Deserialize)]
struct Envelope {
    error: EnvelopeBody,
}

#[derive(Deserialize)]
struct EnvelopeBody {
    code: Option<String>,
}

impl Stripe {
    /// The client, when the deployment configured billing (`STRIPE_SECRET_KEY` and the plans).
    pub fn from_config(billing: &Billing) -> Option<Self> {
        let key = billing.secret_key.clone().filter(|_| billing.is_configured())?;
        let http = Client::new()
            .timeout(TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .user_agent(concat!("oxabl-cache-app/", env!("CARGO_PKG_VERSION")))
            .configure_transport(|transport| transport.redirect(reqwest::redirect::Policy::none()));

        Some(Self {
            http,
            base: billing.api().to_owned(),
            key,
        })
    }

    /// A new customer for the organization (`POST /v1/customers`). The key is the organization's
    /// own, so two requests at once within Stripe's 24 hours make one customer.
    pub async fn create_customer(&self, organization: &Organization) -> Result<String, StripeError> {
        let form = vec![
            ("name", organization.name.clone()),
            ("metadata[organization]", organization.public_id.clone()),
        ];
        let created: Created = self
            .create("/v1/customers", &format!("customer-{}", organization.public_id), form)
            .await?;
        if !is_stripe_id(&created.id, "cus_") {
            return Err(StripeError::Malformed);
        }

        Ok(created.id)
    }

    /// A Checkout session in subscription mode for `plan`'s price, which returns to the billing
    /// page (`POST /v1/checkout/sessions`).
    pub async fn checkout(
        &self,
        organization: &Organization,
        customer: &str,
        plan: &Plan,
        billing_page: &str,
    ) -> Result<Session, StripeError> {
        let price = plan.price.clone().ok_or(StripeError::Invalid)?;
        let form = vec![
            ("mode", "subscription".to_owned()),
            ("customer", customer.to_owned()),
            ("client_reference_id", organization.public_id.clone()),
            ("line_items[0][price]", price),
            ("line_items[0][quantity]", "1".to_owned()),
            ("success_url", format!("{billing_page}?checkout=done")),
            ("cancel_url", format!("{billing_page}?checkout=canceled")),
            ("metadata[organization]", organization.public_id.clone()),
            ("metadata[plan]", plan.name.clone()),
            (
                "subscription_data[metadata][organization]",
                organization.public_id.clone(),
            ),
        ];
        let key = format!("checkout-{}", laravel::str::uuid());
        let redirect: Redirect = self.create("/v1/checkout/sessions", &key, form).await?;

        self.session(redirect)
    }

    /// A customer portal session that returns to the billing page
    /// (`POST /v1/billing_portal/sessions`). With a plan change it opens the portal's confirmation
    /// of that change.
    pub async fn portal(
        &self,
        customer: &str,
        billing_page: &str,
        change: Option<PlanChange<'_>>,
    ) -> Result<Session, StripeError> {
        let mut form = vec![
            ("customer", customer.to_owned()),
            ("return_url", billing_page.to_owned()),
        ];
        if let Some(change) = change {
            form.extend([
                ("flow_data[type]", "subscription_update_confirm".to_owned()),
                (
                    "flow_data[subscription_update_confirm][subscription]",
                    change.subscription.to_owned(),
                ),
                (
                    "flow_data[subscription_update_confirm][items][0][id]",
                    change.item.to_owned(),
                ),
                (
                    "flow_data[subscription_update_confirm][items][0][price]",
                    change.price.to_owned(),
                ),
                (
                    "flow_data[subscription_update_confirm][items][0][quantity]",
                    "1".to_owned(),
                ),
                ("flow_data[after_completion][type]", "redirect".to_owned()),
                (
                    "flow_data[after_completion][redirect][return_url]",
                    format!("{billing_page}?checkout=done"),
                ),
            ]);
        }
        let key = format!("portal-{}", laravel::str::uuid());
        let redirect: Redirect = self.create("/v1/billing_portal/sessions", &key, form).await?;

        self.session(redirect)
    }

    /// Cancels a subscription at once (`DELETE /v1/subscriptions/{id}`). A subscription Stripe
    /// does not know (404) is cancelled already.
    pub async fn cancel(&self, subscription: &str) -> Result<(), StripeError> {
        if !is_stripe_id(subscription, "sub_") {
            return Err(StripeError::Invalid);
        }
        let path = format!("/v1/subscriptions/{subscription}");
        let send = || self.request(Method::DELETE, &path).send();
        match answer(send().await) {
            Err(error) if error.is_transient() => answer(send().await),
            other => other,
        }
        .map(drop)
        .or_else(|error| match error {
            StripeError::Refused { status: 404, .. } => Ok(()),
            other => Err(other),
        })
    }

    /// The account's webhook endpoints (`GET /v1/webhook_endpoints`, at most 100).
    pub async fn webhook_endpoints(&self) -> Result<Vec<WebhookEndpoint>, StripeError> {
        let request = self
            .request(Method::GET, "/v1/webhook_endpoints")
            .query([("limit", "100")]);
        let body = answer(request.send().await)?;
        let list: List<WebhookEndpoint> = serde_json::from_slice(&body).map_err(|_| StripeError::Malformed)?;

        Ok(list.data)
    }

    /// The account's default API version: the `Stripe-Version` Stripe answers to a request that
    /// names none. This is the one call without the pinned version; it reads one endpoint and only
    /// keeps the header.
    pub async fn default_api_version(&self) -> Result<Option<String>, StripeError> {
        let request = self
            .http
            .request(Method::GET, format!("{}/v1/webhook_endpoints", self.base))
            .accept_json()
            .token(self.key.expose())
            .query([("limit", "1")]);
        let response = request.send().await;
        let version = response
            .as_ref()
            .ok()
            .and_then(|response| response.header("stripe-version"))
            .map(str::to_owned);
        answer(response)?;

        Ok(version)
    }

    /// The customer portal's default configuration, with its products expanded: Stripe leaves them
    /// out of the answer otherwise
    /// (`GET /v1/billing_portal/configurations?is_default=true`); `None` when the account has none.
    pub async fn portal_configuration(&self) -> Result<Option<PortalConfiguration>, StripeError> {
        let request = self.request(Method::GET, "/v1/billing_portal/configurations").query([
            ("is_default", "true"),
            ("limit", "1"),
            ("expand[]", PORTAL_PRODUCTS_EXPANSION),
        ]);
        let body = answer(request.send().await)?;
        let list: List<PortalWire> = serde_json::from_slice(&body).map_err(|_| StripeError::Malformed)?;

        Ok(list.data.into_iter().next().map(|portal| {
            let update = portal.features.subscription_update;
            PortalConfiguration {
                plan_changes: update.enabled,
                prices: update
                    .products
                    .map(|products| products.into_iter().flat_map(|product| product.prices).collect()),
            }
        }))
    }

    async fn create<T: DeserializeOwned>(
        &self,
        path: &str,
        idempotency_key: &str,
        form: Vec<(&str, String)>,
    ) -> Result<T, StripeError> {
        let send = || {
            self.request(Method::POST, path)
                .header("Idempotency-Key", idempotency_key)
                .form(form.clone())
                .send()
        };
        let body = match answer(send().await) {
            Err(error) if error.is_transient() => {
                tracing::warn!(%error, path, "a call to Stripe is sent again once, with the same idempotency key");
                answer(send().await)
            }
            other => other,
        }?;

        serde_json::from_slice(&body).map_err(|_| StripeError::Malformed)
    }

    fn request(&self, method: Method, path: &str) -> PendingRequest {
        self.http
            .request(method, format!("{}{path}", self.base))
            .accept_json()
            .header("Stripe-Version", API_VERSION)
            .token(self.key.expose())
    }

    /// Stripe's page, which must be https, or the test's own address for Stripe.
    fn session(&self, redirect: Redirect) -> Result<Session, StripeError> {
        let own = self.base != STRIPE_API && redirect.url.starts_with(&format!("{}/", self.base));
        if !redirect.url.starts_with("https://") && !own {
            return Err(StripeError::Malformed);
        }

        Ok(Session { url: redirect.url })
    }
}

fn answer(sent: Result<http::Response, http::Error>) -> Result<Vec<u8>, StripeError> {
    let response = sent.map_err(|error| match error {
        http::Error::Connection(_) if error.is_timeout() => StripeError::Timeout,
        http::Error::Connection(_) => StripeError::Unreachable,
        _ => StripeError::Invalid,
    })?;
    let status = response.status().as_u16();
    if (200..300).contains(&status) {
        return Ok(response.bytes().to_vec());
    }
    let code = serde_json::from_slice::<Envelope>(response.bytes())
        .ok()
        .and_then(|envelope| envelope.error.code);

    Err(StripeError::Refused { status, code })
}

/// Whether `text` is a Stripe id with `prefix`: letters, digits and `_`, at most 255 characters.
pub fn is_stripe_id(text: &str, prefix: &str) -> bool {
    text.len() <= 255
        && text.strip_prefix(prefix).is_some_and(|rest| {
            !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
}
