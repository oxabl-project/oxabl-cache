//! `POST /hooks/cache`: the receiver of the cache server's event sink (protocol.md, "Event sink").
//!
//! The route has no session and no CSRF check: the server signs each request instead. Before the
//! body is parsed or anything is written, the request needs both headers, a timestamp within five
//! minutes of the app's clock, and the HMAC-SHA256 of `<timestamp>.<raw body>` under the
//! `[notify]` secret (or the previous one, during a rotation), compared in constant time. Each event is then stored once by its id; a
//! redelivered event is answered 200 and does nothing more.

use hmac::{Hmac, KeyInit, Mac};
use laravel::axum::body::Bytes;
use laravel::axum::http::HeaderMap;
use laravel::db::{self, values};
use laravel::http::middleware::Throttle;
use laravel::http::{Next, middleware};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::Sha256;

use super::send::SendNotices;
use crate::cache::{EventId, TenantId};
use crate::config::notices::CacheEvents;
use crate::models::{CacheEvent, NoticeKind, Organization};

/// The largest batch the hook reads, in bytes. The server sends at most 100 events of ids and
/// numbers in one request, a few tens of kilobytes.
pub const BODY_BYTES_MAX: usize = 256 * 1024;
/// How far the signed timestamp may be from the app's clock, either way.
pub const TIMESTAMP_SECONDS_MAX: i64 = 5 * 60;
const KIND_CHARS_MAX: usize = 64;

pub const TIMESTAMP_HEADER: &str = "oxabl-cache-timestamp";
pub const SIGNATURE_HEADER: &str = "oxabl-cache-signature";

/// Requests to the hook from one address.
#[middleware]
pub async fn throttle_cache_events(request: Request, next: Next) -> laravel::Result<Response> {
    let limit = laravel::config().section::<CacheEvents>().per_minute;

    Throttle::per_minute(limit)
        .bucket("cache-events")
        .handle(request, next)
        .await
}

#[derive(Deserialize)]
struct Batch {
    events: Vec<WireEvent>,
}

#[derive(Deserialize)]
struct WireEvent {
    id: EventId,
    kind: String,
    tenant: TenantId,
    created_at: i64,
    data: Map<String, Value>,
}

pub async fn store(headers: HeaderMap, body: Bytes) -> laravel::Result<Response> {
    let keys = laravel::config().section::<CacheEvents>().keys();
    if keys.is_empty() {
        return Err(laravel::abort_with(503, "The cache events receiver is not set up."));
    }
    if !signed(&keys, &headers, &body, laravel::now().timestamp().as_second()) {
        return Err(laravel::abort_with(
            401,
            "The request is not signed by the cache server.",
        ));
    }

    let batch: Batch = serde_json::from_slice(&body)
        .map_err(|_| laravel::abort_with(400, "The body is not a batch of cache events."))?;
    if batch
        .events
        .iter()
        .any(|event| event.kind.is_empty() || event.kind.len() > KIND_CHARS_MAX)
    {
        return Err(laravel::abort_with(400, "An event's kind is not a name."));
    }
    let received = batch.events.len();

    db::transaction(async |_| {
        for event in &batch.events {
            keep(event).await?;
        }
        Ok(())
    })
    .await?;

    Ok(Json(json!({ "received": received })).into_response())
}

/// Whether the request carries both headers, a timestamp within five minutes of `now` (unix
/// seconds) and the signature of that timestamp and the raw body under one of `keys`.
fn signed(keys: &[Vec<u8>], headers: &HeaderMap, body: &[u8], now: i64) -> bool {
    let header = |name| headers.get(name).and_then(|value| value.to_str().ok());
    let (Some(timestamp), Some(signature)) = (header(TIMESTAMP_HEADER), header(SIGNATURE_HEADER)) else {
        return false;
    };
    let Some(seconds) = timestamp
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| timestamp.parse::<i64>().ok())
        .flatten()
    else {
        return false;
    };
    if (now - seconds).abs() > TIMESTAMP_SECONDS_MAX {
        return false;
    }
    let Some(expected) = signature.strip_prefix("v1=").and_then(decode_hex) else {
        return false;
    };

    keys.iter().any(|key| {
        let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
        mac.update(timestamp.as_bytes());
        mac.update(b".");
        mac.update(body);
        mac.verify_slice(&expected).is_ok()
    })
}

/// Lowercase hex of 32 bytes, the signature's only shape.
fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if text.len() != 64 {
        return None;
    }
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    debug_assert!(rest.is_empty());
    pairs
        .iter()
        .map(|&[high, low]| Some(digit(high)? << 4 | digit(low)?))
        .collect()
}

/// Stores the event unless its id is stored already, and queues its notices when it is new, of a
/// kind that has notices, and of a tenant an organization owns.
async fn keep(event: &WireEvent) -> laravel::Result<()> {
    let organization = Organization::first_where(Organization::tenant_id.eq(event.tenant.as_str())).await?;
    let occurred_at = Timestamp::from_second(event.created_at)
        .map_err(|_| laravel::abort_with(400, "An event's time is out of range."))?;
    let inserted = db::table("cache_events")
        .insert_or_ignore(values! {
            event_id: event.id.as_str(),
            kind: event.kind.as_str(),
            tenant_id: event.tenant.as_str(),
            organization_id: organization.as_ref().map(|organization| organization.id),
            data: Value::Object(event.data.clone()).to_string(),
            occurred_at: occurred_at,
            received_at: Timestamp::from(laravel::now()),
        })
        .await?;
    if inserted == 0 || organization.is_none() || NoticeKind::of_event(&event.kind).is_none() {
        return Ok(());
    }

    let stored = CacheEvent::first_where(CacheEvent::event_id.eq(event.id.as_str()))
        .await?
        .ok_or_else(|| laravel::abort(500))?;
    SendNotices { event: stored }.dispatch().await?;

    Ok(())
}
