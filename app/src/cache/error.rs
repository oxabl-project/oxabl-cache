use serde::Deserialize;

/// Why a call to the cache server gave no value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// 401: the session is missing, expired or revoked. The member session drops its token.
    #[error("the cache server does not accept this session")]
    Unauthenticated,
    /// Any other non-2xx answer, with the server's error envelope.
    #[error("the cache server answered {}: {}", .0.status, .0.message)]
    Refused(Refusal),
    #[error("the cache server did not answer in time")]
    Timeout,
    #[error("the cache server could not be reached")]
    Unreachable,
    /// The request could not be sent, such as a header that is not valid.
    #[error("the request to the cache server could not be sent: {0}")]
    Invalid(String),
    #[error("the cache server's answer is larger than {0} bytes")]
    TooLarge(usize),
    #[error("the cache server's answer has an unexpected shape: {0}")]
    Malformed(String),
}

impl Error {
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Unauthenticated => Some(401),
            Self::Refused(refusal) => Some(refusal.status),
            _ => None,
        }
    }

    pub fn is_not_found(&self) -> bool {
        self.status() == Some(404)
    }

    pub fn is_forbidden(&self) -> bool {
        self.status() == Some(403)
    }

    /// 409 with this `reason`, such as `vault_version`.
    pub fn is_conflict(&self, reason: &str) -> bool {
        matches!(self, Self::Refused(refusal) if refusal.status == 409 && refusal.reason.as_deref() == Some(reason))
    }

    /// A failure that the identical request may not meet again: no answer in time, no connection,
    /// or a 5xx.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Timeout | Self::Unreachable => true,
            Self::Refused(refusal) => refusal.status >= 500,
            _ => false,
        }
    }

    /// 400 with this `reason`, such as `required_claim_needed`.
    pub fn is_bad_request(&self, reason: &str) -> bool {
        matches!(self, Self::Refused(refusal) if refusal.status == 400 && refusal.reason.as_deref() == Some(reason))
    }

    /// 412: the `If-Match` version is stale; read again and retry.
    pub fn is_stale(&self) -> bool {
        self.status() == Some(412)
    }
}

/// A refusal as the server's error envelope states it (protocol.md, "Error envelope").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    /// `None` when the body was not the envelope, such as a proxy's error page.
    pub code: Option<String>,
    /// Names a 409's conflict. Clients act on it, never on `message`.
    pub reason: Option<String>,
    pub message: String,
    pub retryable: bool,
    pub request_id: Option<String>,
}

#[derive(Deserialize)]
struct Envelope {
    error: EnvelopeBody,
}

#[derive(Deserialize)]
struct EnvelopeBody {
    code: String,
    message: String,
    #[serde(default)]
    retryable: bool,
    request_id: Option<String>,
    reason: Option<String>,
}

impl Refusal {
    pub(super) fn from_response(status: u16, body: &[u8]) -> Self {
        match serde_json::from_slice::<Envelope>(body) {
            Ok(Envelope { error }) => Self {
                status,
                code: Some(error.code),
                reason: error.reason,
                message: error.message,
                retryable: error.retryable,
                request_id: error.request_id,
            },
            Err(_) => Self {
                status,
                code: None,
                reason: None,
                message: canonical_reason(status),
                retryable: status >= 500,
                request_id: None,
            },
        }
    }
}

fn canonical_reason(status: u16) -> String {
    laravel::http::StatusCode::from_u16(status)
        .ok()
        .and_then(|status| status.canonical_reason())
        .unwrap_or("unexpected status")
        .to_owned()
}
