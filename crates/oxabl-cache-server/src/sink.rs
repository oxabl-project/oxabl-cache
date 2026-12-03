//! The event sink adapter: posts batches of outbox events, signed, to `[notify] url` through
//! the egress guard. POST only; a redirect is a failure, never followed.

use crate::config::{Notify, signing_secret};
use aws_lc_rs::hmac;
use oxabl_cache_core::domain::event::PendingEvent;
use oxabl_cache_egress::{Bytes, EgressError, GuardedClient, Method, Target};
use serde_json::{Value, json};
use std::time::Duration;

/// The header that carries the unix time the body was signed at.
pub(crate) const TIMESTAMP_HEADER: &str = "oxabl-cache-timestamp";
/// The header that carries `v1=` and the HMAC-SHA256, in hex, of `<timestamp>.<body>`.
pub(crate) const SIGNATURE_HEADER: &str = "oxabl-cache-signature";
/// The longest one post may take.
const POST_TIMEOUT: Duration = Duration::from_secs(10);
/// The most of an answer read; the body is not used.
const ANSWER_LIMIT: usize = 64 * 1024;
pub(crate) const USER_AGENT: &str = concat!("oxabl-cache-server/", env!("CARGO_PKG_VERSION"));

/// Why a post did not deliver its batch.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Failure {
    /// The receiver answered with a status other than 2xx; a redirect is one.
    Status(u16),
    /// The call failed or was refused by the egress guard.
    Call(EgressError),
}

impl Failure {
    /// A word for the metric label and the log line.
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::Status(300..=399) => "redirect",
            Self::Status(_) => "status",
            Self::Call(EgressError::Url(_) | EgressError::Address) => "refused_address",
            Self::Call(EgressError::Resolve) => "resolve",
            Self::Call(EgressError::Connect) => "connect",
            Self::Call(EgressError::Tls) => "tls",
            Self::Call(EgressError::Http | EgressError::Body) => "http",
            Self::Call(EgressError::Timeout) => "timeout",
        }
    }
}

/// The receiver of the event sink.
pub(crate) struct Sink {
    client: GuardedClient,
    url: String,
    key: hmac::Key,
}

impl Sink {
    /// The sink of `notify`; reads its secret now. Errors never hold the secret or the URL.
    pub(crate) fn new(notify: &Notify) -> Result<Self, String> {
        let secret = signing_secret(&notify.secret)?;
        let client = GuardedClient::builder()
            .allowed_private_ranges(notify.allowed_private_ranges.clone())
            .resolver(notify.resolver.clone())
            .extra_ca_pem(notify.extra_ca_pem.clone())
            .max_body(ANSWER_LIMIT)
            .timeout(POST_TIMEOUT)
            .build()
            .map_err(|error| format!("notify: {error}"))?;
        Ok(Self {
            client,
            url: notify.url.clone(),
            key: hmac::Key::new(hmac::HMAC_SHA256, secret.expose().as_bytes()),
        })
    }

    fn target(&self) -> Result<Target, Failure> {
        self.client.target(&self.url).map_err(Failure::Call)
    }

    /// Posts `events` signed at `now`; `Ok` when the receiver answered 2xx.
    pub(crate) async fn post(&self, events: &[PendingEvent], now: i64) -> Result<(), Failure> {
        let target = self.target()?;
        let body = body(events);
        let timestamp = now.to_string();
        let signature = sign(&self.key, &timestamp, &body);
        let answer = self
            .client
            .send(
                &target,
                Method::POST,
                &[
                    ("content-type", "application/json"),
                    ("user-agent", USER_AGENT),
                    (TIMESTAMP_HEADER, &timestamp),
                    (SIGNATURE_HEADER, &signature),
                ],
                Bytes::from(body),
            )
            .await
            .map_err(Failure::Call)?;
        match answer.status {
            200..=299 => Ok(()),
            status => Err(Failure::Status(status)),
        }
    }
}

/// `v1=` and the HMAC-SHA256 of `<timestamp>.<body>`, in lowercase hex.
pub(crate) fn sign(key: &hmac::Key, timestamp: &str, body: &str) -> String {
    let mut context = hmac::Context::with_key(key);
    context.update(timestamp.as_bytes());
    context.update(b".");
    context.update(body.as_bytes());
    let tag = context.sign();
    let hex: String = tag
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("v1={hex}")
}

/// `{"events": [...]}`, each event with its id, kind, tenant, creation time and data.
fn body(events: &[PendingEvent]) -> String {
    let events: Vec<Value> = events
        .iter()
        .map(|pending| {
            let event = &pending.event;
            let data: Value = serde_json::from_str(&event.data).unwrap_or(Value::Null);
            json!({
                "id": event.id.to_string(),
                "kind": event.kind.name(),
                "tenant": event.tenant.to_string(),
                "created_at": event.created_at,
                "data": data,
            })
        })
        .collect();
    json!({ "events": events }).to_string()
}
