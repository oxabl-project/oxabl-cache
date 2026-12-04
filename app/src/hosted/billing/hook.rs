//! `POST /hooks/stripe`: Stripe's webhook endpoint.
//!
//! The route has no session and no CSRF check: Stripe signs each request instead. Before the body
//! is parsed or anything is written, the `Stripe-Signature` header must hold `t=` and at least one
//! `v1=`, `t` within 300 seconds of the app's clock either way, and one `v1` equal to the
//! HMAC-SHA256 of `<t>.<raw body>` under `STRIPE_WEBHOOK_SECRET`, compared in constant time, as
//! Stripe documents. A bad signature is a 400, as Stripe's guide answers. An event of the other
//! mode than the secret key's (`livemode`) is a 400 too. Each event is then stored once by its id;
//! a redelivered event is a 200 that does nothing more.

use hmac::{Hmac, KeyInit, Mac};
use laravel::axum::body::Bytes;
use laravel::axum::http::HeaderMap;
use laravel::http::middleware::Throttle;
use laravel::http::{Next, middleware};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::Sha256;

use super::events::{self, StripeEvent};
use super::rules::ReconcileBilling;
use crate::config::billing::Billing;

/// The largest event the hook reads, in bytes. A subscription or an invoice with its lines is a
/// few tens of kilobytes.
pub const BODY_BYTES_MAX: usize = 512 * 1024;
/// Stripe's default tolerance for the signed timestamp.
pub const TOLERANCE_SECONDS: i64 = 300;
pub const SIGNATURE_HEADER: &str = "stripe-signature";
const SIGNATURES_MAX: usize = 8;
const EVENT_ID_CHARS_MAX: usize = 255;
const KIND_CHARS_MAX: usize = 64;

/// Requests to the hook from one address.
#[middleware]
pub async fn throttle_stripe_events(request: Request, next: Next) -> laravel::Result<Response> {
    let limit = laravel::config().section::<Billing>().events_per_minute;

    Throttle::per_minute(limit)
        .bucket("stripe-events")
        .handle(request, next)
        .await
}

#[derive(Deserialize)]
struct WireEvent {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    created: i64,
    livemode: bool,
    data: WireData,
}

#[derive(Deserialize)]
struct WireData {
    object: Map<String, Value>,
}

pub async fn store(headers: HeaderMap, body: Bytes) -> laravel::Result<Response> {
    let billing = laravel::config().section::<Billing>().clone();
    // Without the key's mode an event's mode cannot be checked: nothing is taken.
    let (Some(key), Some(live)) = (billing.webhook_key(), billing.is_live_mode()) else {
        return Err(laravel::abort_with(503, "The Stripe webhook is not set up."));
    };
    let header = headers.get(SIGNATURE_HEADER).and_then(|value| value.to_str().ok());
    if !signed(key, header, &body, laravel::now().timestamp().as_second()) {
        return Err(laravel::abort_with(400, "The request is not signed by Stripe."));
    }

    let wire: WireEvent =
        serde_json::from_slice(&body).map_err(|_| laravel::abort_with(400, "The body is not a Stripe event."))?;
    let shaped = wire.id.starts_with("evt_")
        && wire.id.len() <= EVENT_ID_CHARS_MAX
        && !wire.kind.is_empty()
        && wire.kind.len() <= KIND_CHARS_MAX;
    let created = Timestamp::from_second(wire.created).ok();
    let (true, Some(created)) = (shaped, created) else {
        return Err(laravel::abort_with(400, "The body is not a Stripe event."));
    };
    if wire.livemode != live {
        tracing::warn!(event = %wire.id, livemode = wire.livemode, "a Stripe event of the other mode than the key's is refused");
        return Err(laravel::abort_with(
            400,
            "The event is not of the secret key's Stripe mode.",
        ));
    }
    let event = StripeEvent {
        id: wire.id,
        kind: wire.kind,
        created,
        object: wire.data.object,
    };

    let handled = events::HANDLED.contains(&event.kind.as_str());
    let received = events::receive(&event).await?;
    if let Some(Some(organization)) = received {
        // After the commit, so the job reads what the event wrote. A job that cannot be queued
        // waits for the daily run.
        if let Err(error) = (ReconcileBilling { organization }).dispatch().await {
            tracing::warn!(%error, "the billing job was not queued; the daily run reconciles the organization");
        }
    }

    Ok(Json(json!({ "received": true, "new": received.is_some(), "handled": handled })).into_response())
}

/// Whether `header` is Stripe's signature of `body` under `key`: a `t` within the tolerance of
/// `now` (Unix seconds) and a `v1` that matches. Other schemes (`v0`) are ignored.
pub fn signed(key: &[u8], header: Option<&str>, body: &[u8], now: i64) -> bool {
    let Some(header) = header else {
        return false;
    };
    let mut timestamp = None;
    let mut signatures = Vec::new();
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", value)) if timestamp.is_none() => timestamp = Some(value),
            Some(("v1", value)) if signatures.len() < SIGNATURES_MAX => signatures.push(value),
            _ => {}
        }
    }
    let Some(timestamp) = timestamp else {
        return false;
    };
    let Some(seconds) = (!timestamp.is_empty() && timestamp.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| timestamp.parse::<i64>().ok())
        .flatten()
    else {
        return false;
    };
    if (now - seconds).abs() > TOLERANCE_SECONDS {
        return false;
    }

    signatures.into_iter().filter_map(decode_hex).any(|expected| {
        let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
        mac.update(timestamp.as_bytes());
        mac.update(b".");
        mac.update(body);
        mac.verify_slice(&expected).is_ok()
    })
}

/// Lowercase hex of 32 bytes, the signature's shape.
fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if text.len() != 64 {
        return None;
    }
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let (pairs, _) = text.as_bytes().as_chunks::<2>();
    pairs
        .iter()
        .map(|&[high, low]| Some(digit(high)? << 4 | digit(low)?))
        .collect()
}
