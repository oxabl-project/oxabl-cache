use std::time::{Duration, SystemTime, UNIX_EPOCH};

use oxabl_cache_crypto::id_token::{self, KeySet, SignedIn};
use oxabl_cache_format::Role;
use reqwest::Client;
use serde::Deserialize;
use url::Url;

use super::Owner;
use super::error::OwnerError;
use crate::api::JoinRequestRow;

/// Oldest sign-in a join request may rest on, in seconds.
const MAX_SIGN_IN_AGE_SECS: i64 = 14 * 24 * 60 * 60;
/// Requests decided in one pass at most.
const MAX_PER_PASS: usize = 64;
/// Suffixes tried to make a joining person's label unique.
const MAX_LABEL_SUFFIX: u32 = 99;
/// Largest discovery or key document read.
const MAX_DOCUMENT_BYTES: usize = 256 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);
const NONCE_DOMAIN: &[u8] = b"oxabl-cache v1 join";

/// Joining people whose verified token carries `value` in `claim` get `role`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRule {
    pub claim: String,
    pub value: String,
    pub role: Role,
}

/// What a pass did with one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinDecision {
    /// Added to the roster under `label`.
    Approved { label: String, role: Role },
    /// Verified, but no rule matched: it waits for a decision by hand.
    Waiting,
    /// Its proof did not verify; the server is told to reject it.
    Rejected(&'static str),
}

/// One request and what became of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinOutcome {
    pub id: String,
    pub label: String,
    pub decision: JoinDecision,
}

/// The result of one approval pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalPass {
    pub outcomes: Vec<JoinOutcome>,
    /// The roster version that added the approved devices, when one was published.
    pub roster_version: Option<u64>,
}

/// The join nonce of `descriptor` for the cache: hex BLAKE3 of the domain, the cache id's bytes
/// and the descriptor text.
pub fn join_nonce(cache: &oxabl_cache_format::CacheId, descriptor: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(NONCE_DOMAIN);
    hasher.update(&cache.0);
    hasher.update(descriptor.as_bytes());
    hasher.finalize().to_hex().to_string()
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    jwks_uri: String,
}

async fn document(http: &Client, url: &str) -> Result<Vec<u8>, OwnerError> {
    let response = http
        .get(url)
        .timeout(FETCH_TIMEOUT)
        .send()
        .await
        .map_err(|_| OwnerError::Unreachable)?;
    if !response.status().is_success() {
        return Err(OwnerError::Invalid(
            "the issuer's documents could not be read",
        ));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| OwnerError::Unreachable)?;
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err(OwnerError::Invalid("an issuer document is too large"));
    }
    Ok(bytes.to_vec())
}

/// The issuer's signing keys, found through its discovery document, which must name it.
async fn issuer_keys(http: &Client, issuer: &str) -> Result<KeySet, OwnerError> {
    let discovery: Discovery = serde_json::from_slice(
        &document(http, &format!("{issuer}/.well-known/openid-configuration")).await?,
    )
    .map_err(|_| OwnerError::Invalid("the issuer's discovery document is not valid"))?;
    if discovery.issuer.trim_end_matches('/') != issuer {
        return Err(OwnerError::Invalid(
            "the discovery document names another issuer",
        ));
    }
    let keys = Url::parse(&discovery.jwks_uri)
        .ok()
        .filter(|url| url.scheme() == "https")
        .ok_or(OwnerError::Invalid("the issuer's key URL is not https"))?;
    KeySet::parse(&document(http, keys.as_str()).await?)
        .ok_or(OwnerError::Invalid("the issuer's key set is not valid"))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

impl Owner {
    fn check(
        &self,
        keys: &KeySet,
        issuer: &str,
        row: &JoinRequestRow,
    ) -> Result<SignedIn, &'static str> {
        let pins = &self.cache.inner.pins;
        if oxabl_cache_crypto::identity_string::parse_descriptor(&row.descriptor).is_err() {
            return Err("not a member descriptor");
        }
        let audience = format!("oxabl-cache:{}", pins.tenant.to_text());
        let person = id_token::verify(
            &row.id_token,
            keys,
            issuer,
            &audience,
            now(),
            MAX_SIGN_IN_AGE_SECS,
        )?;
        if person.claim("nonce") == Some(join_nonce(&pins.cache, &row.descriptor).as_str()) {
            Ok(person)
        } else {
            Err("the sign-in does not bind this device")
        }
    }

    fn free_label(&self, wanted: &str, taken: &[String]) -> Option<String> {
        let roster = self.roster();
        let held = |label: &str| {
            taken.iter().any(|t| t == label) || roster.members.iter().any(|m| m.label == label)
        };
        if !held(wanted) {
            return Some(wanted.to_owned());
        }
        (2..=MAX_LABEL_SUFFIX)
            .map(|n| format!("{wanted}-{n}"))
            .find(|label| !held(label))
    }

    /// Verifies every pending join request by itself (the issuer's keys, the signature, the
    /// issuer, the audience, the sign-in's age and the nonce that binds the device) and adds
    /// the verified devices a rule admits, in one roster version. The issuer is the `[login]`
    /// issuer the repository pins; the server names nothing that is trusted. A request whose
    /// proof fails is rejected; a verified one no rule admits waits.
    pub async fn approve_joins(&self, rules: &[ApprovalRule]) -> Result<ApprovalPass, OwnerError> {
        let inner = &self.cache.inner;
        let issuer = inner
            .pins
            .login
            .as_ref()
            .map(|login| login.issuer.as_str().trim_end_matches('/').to_owned())
            .ok_or(OwnerError::Invalid(
                "approving joins needs the [login] issuer in .oxabl/cache.toml",
            ))?;
        let mut rows = inner
            .api
            .pending_join_requests()
            .await
            .map_err(OwnerError::from_api)?;
        rows.truncate(MAX_PER_PASS);
        if rows.is_empty() {
            return Ok(ApprovalPass {
                outcomes: Vec::new(),
                roster_version: None,
            });
        }
        let keys = issuer_keys(&self.http, &issuer).await?;
        let mut outcomes = Vec::with_capacity(rows.len());
        let mut added: Vec<(String, String, Role)> = Vec::new();
        for row in &rows {
            let decision = match self.check(&keys, &issuer, row) {
                Err(why) => JoinDecision::Rejected(why),
                Ok(person) => {
                    let rule = rules
                        .iter()
                        .find(|rule| person.holds(&rule.claim, &rule.value));
                    let taken: Vec<String> =
                        added.iter().map(|(_, label, _)| label.clone()).collect();
                    match (rule, self.free_label(&row.label, &taken)) {
                        (Some(rule), Some(label)) => {
                            added.push((row.descriptor.clone(), label.clone(), rule.role));
                            JoinDecision::Approved {
                                label,
                                role: rule.role,
                            }
                        }
                        _ => JoinDecision::Waiting,
                    }
                }
            };
            outcomes.push(JoinOutcome {
                id: row.id.clone(),
                label: row.label.clone(),
                decision,
            });
        }
        let roster_version = if added.is_empty() {
            None
        } else {
            Some(self.add_members(&added).await?.roster_version)
        };
        for outcome in &outcomes {
            let approved = match outcome.decision {
                JoinDecision::Approved { .. } => true,
                JoinDecision::Rejected(_) => false,
                JoinDecision::Waiting => continue,
            };
            inner
                .api
                .decide_join_request(&outcome.id, approved)
                .await
                .map_err(OwnerError::from_api)?;
        }
        if roster_version.is_some() {
            crate::roster_refresh::refresh(inner.clone()).await;
        }
        Ok(ApprovalPass {
            outcomes,
            roster_version,
        })
    }
}
