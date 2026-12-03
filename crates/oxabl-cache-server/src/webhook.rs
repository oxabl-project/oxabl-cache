//! The customer webhook adapter: posts each delivery alone, signed with its webhook's secret,
//! through the egress guard. POST only; a redirect is a failure, never followed.

use crate::config::Webhooks;
use crate::sink::{Failure, SIGNATURE_HEADER, TIMESTAMP_HEADER, USER_AGENT, sign};
use aws_lc_rs::hmac;
use oxabl_cache_core::domain::event::PendingEvent;
use oxabl_cache_egress::{Bytes, GuardedClient, Method};
use serde_json::{Value, json};
use std::time::Duration;

/// The longest one post may take: a slow receiver holds up only its own webhook.
const POST_TIMEOUT: Duration = Duration::from_secs(10);
/// The most of an answer read; the body is not used.
const ANSWER_LIMIT: usize = 64 * 1024;

/// The sender of customer webhooks.
pub(crate) struct Hooks {
    client: GuardedClient,
}

impl Hooks {
    pub(crate) fn new(webhooks: &Webhooks) -> Result<Self, String> {
        let client = GuardedClient::builder()
            .allowed_private_ranges(webhooks.allowed_private_ranges.clone())
            .resolver(webhooks.resolver.clone())
            .extra_ca_pem(webhooks.extra_ca_pem.clone())
            .max_body(ANSWER_LIMIT)
            .timeout(POST_TIMEOUT)
            .build()
            .map_err(|error| format!("webhooks: {error}"))?;
        Ok(Self { client })
    }

    /// Posts `delivery` to `url`, signed with `secret` at `now`; `Ok` when the receiver
    /// answered 2xx. The URL is vetted again here, and every address its name resolves to.
    pub(crate) async fn post(
        &self,
        url: &str,
        secret: &str,
        delivery: &PendingEvent,
        now: i64,
    ) -> Result<(), Failure> {
        let target = self.client.target(url).map_err(Failure::Call)?;
        let body = body(delivery);
        let timestamp = now.to_string();
        let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
        let signature = sign(&key, &timestamp, &body);
        let headers: [(&'static str, &str); 4] = [
            ("content-type", "application/json"),
            ("user-agent", USER_AGENT),
            (TIMESTAMP_HEADER, &timestamp),
            (SIGNATURE_HEADER, &signature),
        ];
        let answer = self
            .client
            .send(&target, Method::POST, &headers, Bytes::from(body))
            .await
            .map_err(Failure::Call)?;
        match answer.status {
            200..=299 => Ok(()),
            status => Err(Failure::Status(status)),
        }
    }
}

/// `{"events": [...]}` with the one event: its id, kind, creation time and data. No tenant:
/// the receiver knows whose cache it named.
fn body(delivery: &PendingEvent) -> String {
    let event = &delivery.event;
    let data: Value = serde_json::from_str(&event.data).unwrap_or(Value::Null);
    json!({"events": [{
        "id": event.id.to_string(),
        "kind": event.kind.name(),
        "created_at": event.created_at,
        "data": data,
    }]})
    .to_string()
}
