//! A cache's customer webhooks: list, add, enable and remove. They need `cache:admin` on the
//! cache, which a member's token or session can hold without being a tenant administrator.

use oxabl_cache_crypto::SecretString;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{TenantError, TenantTarget, Wire, parse};

/// A webhook as the server lists it: the URL's host only, never the secret.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WebhookInfo {
    /// `w_…`.
    pub id: String,
    pub host: String,
    pub events: Vec<String>,
    /// The principal that added it.
    pub created_by: String,
    pub created_at: i64,
    pub last_attempt_at: Option<i64>,
    /// `delivered`, the reason of the last failure, or `None` before the first attempt.
    pub last_status: Option<String>,
    /// Failed attempts since the last delivery.
    pub failures: u32,
    /// Set when the webhook failed for three days and was disabled.
    pub disabled_at: Option<i64>,
}

/// A webhook the server just made. The URL and the secret exist only here: the listing shows
/// the host, and the server never shows the secret again.
#[derive(Debug, Clone)]
pub struct CreatedWebhook {
    pub info: WebhookInfo,
    pub url: String,
    /// 64 hex characters; the key that signs each delivery.
    pub secret: SecretString,
}

#[derive(Deserialize)]
struct Created {
    #[serde(flatten)]
    info: WebhookInfo,
    url: String,
    secret: String,
}

#[derive(Deserialize)]
struct Listing {
    webhooks: Vec<WebhookInfo>,
}

/// The webhooks of one cache, called with a credential that holds `cache:admin` on it.
pub struct WebhookAdmin {
    wire: Wire,
    cache: String,
}

/// `<prefix>_` and lowercase base32 text, so that an id never changes the path it is put in.
pub(super) fn is_id(text: &str, prefix: &str) -> bool {
    text.strip_prefix(prefix).is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

impl WebhookAdmin {
    /// Resolves the credential of `target` for the cache `cache`, `c_…`. The server decides
    /// on each call whether the credential holds `cache:admin`.
    pub async fn open(target: &TenantTarget, cache: &str) -> Result<Self, TenantError> {
        if !is_id(cache, "c_") {
            return Err(TenantError::Invalid("a cache id is c_ and base32 text"));
        }
        Ok(Self {
            wire: Wire::establish(target).await?,
            cache: cache.to_owned(),
        })
    }

    fn path(&self, id: Option<&str>) -> Result<String, TenantError> {
        match id {
            None => Ok(format!("/v1/caches/{}/webhooks", self.cache)),
            Some(id) if is_id(id, "w_") => Ok(format!("/v1/caches/{}/webhooks/{id}", self.cache)),
            Some(_) => Err(TenantError::Invalid("a webhook id is w_ and base32 text")),
        }
    }

    /// The cache's webhooks, oldest first.
    pub async fn list_webhooks(&self) -> Result<Vec<WebhookInfo>, TenantError> {
        let answer = self.wire.send(Method::GET, &self.path(None)?, None).await?;
        Ok(parse::<Listing>(&answer)?.webhooks)
    }

    /// Adds a webhook after the server vetted the URL. `events` are the kinds it hears of;
    /// `None` is every kind.
    pub async fn add_webhook(
        &self,
        url: &str,
        events: Option<&[String]>,
    ) -> Result<CreatedWebhook, TenantError> {
        let mut body = json!({ "url": url });
        if let Some(events) = events {
            body["events"] = Value::from(events);
        }
        let answer = self
            .wire
            .send(Method::POST, &self.path(None)?, Some(&body))
            .await?;
        let created: Created = parse(&answer)?;
        Ok(CreatedWebhook {
            info: created.info,
            url: created.url,
            secret: SecretString::from(created.secret),
        })
    }

    /// Enables a disabled webhook again, as if it had never failed.
    pub async fn enable_webhook(&self, id: &str) -> Result<WebhookInfo, TenantError> {
        let answer = self
            .wire
            .send(
                Method::PATCH,
                &self.path(Some(id))?,
                Some(&json!({"enabled": true})),
            )
            .await?;
        parse(&answer)
    }

    /// Removes a webhook and its undelivered deliveries.
    pub async fn remove_webhook(&self, id: &str) -> Result<(), TenantError> {
        self.wire
            .send(Method::DELETE, &self.path(Some(id))?, None)
            .await
            .map(drop)
    }
}
