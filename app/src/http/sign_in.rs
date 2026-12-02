//! The pending sign-in: what the app keeps between sending the browser to the identity provider
//! and taking the ID token back.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::cache::TenantId;
use crate::http::middleware::PageConnectSrc;

/// The session key of the pending sign-in.
pub const PENDING: &str = "pending_sign_in";
/// The longest ID token the app reads.
pub const ID_TOKEN_CHARS_MAX: usize = 16_384;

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
    /// Unix seconds.
    pub expires_at: i64,
}

impl Pending {
    /// Takes the pending sign-in out of the session, or `None` when there is none or it is too old.
    pub fn take(session: &Session) -> Option<Self> {
        let pending = session.pull::<Self>(PENDING)?;

        (pending.expires_at > laravel::now().timestamp().as_second()).then_some(pending)
    }

    /// The pending sign-in, left in place, for the callback page's policy.
    pub fn peek(session: &Session) -> Option<Self> {
        session.get::<Self>(PENDING)
    }
}

/// The `nonce` claim of an ID token. The signature is not checked here: the cache server checks
/// it when it exchanges the token.
pub fn nonce_claim(id_token: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Claims {
        nonce: String,
    }

    if id_token.len() > ID_TOKEN_CHARS_MAX {
        return None;
    }
    let mut parts = id_token.split('.');
    let (Some(_header), Some(payload), Some(_signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let claims: Claims = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;

    Some(claims.nonce)
}

/// Compares two secrets in time that does not depend on where they differ.
pub fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

/// Lets this page connect to `origin`, such as the tenant's identity provider.
pub fn with_connect_src(mut response: Response, origin: Option<&str>) -> Response {
    if let Some(origin) = origin {
        response
            .extensions_mut()
            .insert(PageConnectSrc(vec![origin.to_owned()]));
    }

    response
}
