//! The pending sign-in: what the app keeps between sending the browser to the identity provider
//! and taking the ID token back. A tenant admin's proof of a new sign-in pair runs the same flow,
//! under keys of its own, and never becomes a session.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::cache::{Issuer, LoginConfig, TenantId};
use crate::http::member::Place;
use crate::http::middleware::PageConnectSrc;

/// The session key of the pending sign-in.
pub const PENDING: &str = "pending_sign_in";
/// The session key of the pending proof of a new sign-in pair.
pub const PENDING_PROOF: &str = "pending_sign_in_proof";
/// The session key of a proof that came back and waits for the admin's confirmation.
pub const PROOF: &str = "sign_in_proof";
/// The longest ID token the app reads.
pub const ID_TOKEN_CHARS_MAX: usize = 16_384;
/// How long the browser has to come back from the identity provider, and how long a proof waits.
pub const PENDING_SECONDS: i64 = 10 * 60;

/// One sign-in in progress. It is taken out of the session once, so a callback works once.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pending {
    pub state: String,
    pub nonce: String,
    pub tenant: TenantId,
    /// The tenant as the sign-in address named it; `None` on a single-tenant server.
    pub tenant_in_address: Option<TenantId>,
    pub issuer: String,
    pub client_id: String,
    /// The origins the callback page may connect to: the issuer's, its token endpoint's and its
    /// key set's.
    #[serde(default)]
    pub connect_src: Vec<String>,
    /// Unix seconds.
    pub expires_at: i64,
    /// The organization whose cache session it starts, in the hosted service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
}

impl Pending {
    /// Takes the pending sign-in out of the session, or `None` when there is none, it is too old,
    /// or it was started for another place.
    pub fn take(session: &Session, place: &Place) -> Option<Self> {
        let pending = session.pull::<Self>(PENDING)?;

        (pending.expires_at > now() && pending.organization.as_deref() == place.organization()).then_some(pending)
    }

    /// The pending sign-in of `place`, left in place, for the callback page's policy.
    pub fn peek(session: &Session, place: &Place) -> Option<Self> {
        session
            .get::<Self>(PENDING)
            .filter(|pending| pending.organization.as_deref() == place.organization())
    }
}

/// A tenant admin's sign-in with a new issuer and client id, to prove the pair. It is taken out of
/// the session once, so a proof works once.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingProof {
    pub state: String,
    pub nonce: String,
    pub issuer: String,
    pub client_id: String,
    /// The origins the callback page may connect to.
    pub connect_src: Vec<String>,
    /// Unix seconds.
    pub expires_at: i64,
    /// The organization whose tenant the pair is for, in the hosted service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
}

impl PendingProof {
    pub fn take(session: &Session, place: &Place) -> Option<Self> {
        let pending = session.pull::<Self>(PENDING_PROOF)?;

        (pending.expires_at > now() && pending.organization.as_deref() == place.organization()).then_some(pending)
    }

    pub fn peek(session: &Session, place: &Place) -> Option<Self> {
        session
            .get::<Self>(PENDING_PROOF)
            .filter(|pending| pending.organization.as_deref() == place.organization())
    }
}

/// Who the proof's ID token names, as the token says. The server checks its signature when the
/// admin confirms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub name: Option<String>,
    pub email: Option<String>,
    pub subject: String,
}

/// A proof that came back for a pair. It stays in the session until the admin confirms or
/// cancels it, and its ID token goes only to the cache server, never into a page.
#[derive(Clone, Serialize, Deserialize)]
pub struct Proof {
    pub issuer: String,
    pub client_id: String,
    pub id_token: String,
    pub identity: Identity,
    /// Unix seconds; the server refuses a proof older than ten minutes anyway.
    pub expires_at: i64,
    /// The organization whose tenant the pair is for, in the hosted service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
}

impl std::fmt::Debug for Proof {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Proof")
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field("identity", &self.identity)
            .field("organization", &self.organization)
            .finish_non_exhaustive()
    }
}

impl Proof {
    /// Takes the proof out of the session, or `None` when there is none, it is too old, or it was
    /// made for another place.
    pub fn take(session: &Session, place: &Place) -> Option<Self> {
        let proof = session.pull::<Self>(PROOF)?;

        (proof.expires_at > now() && proof.organization.as_deref() == place.organization()).then_some(proof)
    }

    /// The proof of `place`, left in place, for the confirmation page.
    pub fn peek(session: &Session, place: &Place) -> Option<Self> {
        session
            .get::<Self>(PROOF)
            .filter(|proof| proof.expires_at > now() && proof.organization.as_deref() == place.organization())
    }
}

fn now() -> i64 {
    laravel::now().timestamp().as_second()
}

/// The claims of an ID token the app reads. The signature is not checked here: the cache server
/// checks it when it takes the token.
#[derive(Debug, Default, Deserialize)]
pub struct Claims {
    pub nonce: Option<String>,
    pub sub: Option<String>,
    pub name: Option<String>,
    pub preferred_username: Option<String>,
    pub email: Option<String>,
}

impl Claims {
    pub fn of(id_token: &str) -> Option<Self> {
        serde_json::from_slice(&payload_of(id_token)?).ok()
    }

    /// Every claim of the token, as a JSON object.
    pub fn object_of(id_token: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
        serde_json::from_slice(&payload_of(id_token)?).ok()
    }

    /// The person the token names, or `None` without a subject.
    pub fn identity(self) -> Option<Identity> {
        Some(Identity {
            name: self.name.or(self.preferred_username),
            email: self.email,
            subject: self.sub?,
        })
    }
}

/// The decoded payload of a compact JWT, unchecked.
fn payload_of(id_token: &str) -> Option<Vec<u8>> {
    if id_token.len() > ID_TOKEN_CHARS_MAX {
        return None;
    }
    let mut parts = id_token.split('.');
    let (Some(_header), Some(payload), Some(_signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };

    URL_SAFE_NO_PAD.decode(payload).ok()
}

/// The `nonce` claim of an ID token.
pub fn nonce_claim(id_token: &str) -> Option<String> {
    Claims::of(id_token)?.nonce
}

/// Compares two secrets in time that does not depend on where they differ.
pub fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

/// The origin of an address the server named, for a page's `connect-src`: https, or http on
/// this computer. Anything else, such as text that would end the directive, is left out.
pub fn safe_origin(address: &str) -> Option<String> {
    let url = laravel::http::client::reqwest::Url::parse(address).ok()?;
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    let allowed = url.scheme() == "https" || (url.scheme() == "http" && loopback);

    allowed.then(|| url.origin().ascii_serialization())
}

/// The safe origins of `addresses`, each once, in order.
pub fn origins<'a>(addresses: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut origins: Vec<String> = Vec::new();
    for origin in addresses.into_iter().filter_map(safe_origin) {
        if !origins.contains(&origin) {
            origins.push(origin);
        }
    }

    origins
}

/// What a sign-in with the tenant's issuer connects to: the issuer, its token endpoint and its
/// key set, as the server's login configuration names them.
pub fn login_origins(config: &LoginConfig) -> Vec<String> {
    origins(
        [
            Some(config.issuer.as_str()),
            config.token_endpoint_origin.as_deref(),
            config.jwks_uri_origin.as_deref(),
        ]
        .into_iter()
        .flatten(),
    )
}

/// What a sign-in with a registered issuer connects to: the issuer, its token endpoint and its
/// key set, as the server's issuer list names them. A provider may keep its token endpoint on
/// another origin than the issuer's.
pub fn issuer_origins(issuer: &Issuer) -> Vec<String> {
    origins(
        [
            Some(issuer.issuer.as_str()),
            issuer.token_endpoint_origin.as_deref(),
            issuer.jwks_uri_origin.as_deref(),
        ]
        .into_iter()
        .flatten(),
    )
}

/// Lets this page connect to `origins`, such as the tenant's identity provider.
pub fn with_connect_src(mut response: Response, origins: Vec<String>) -> Response {
    if !origins.is_empty() {
        response.extensions_mut().insert(PageConnectSrc(origins));
    }

    response
}
