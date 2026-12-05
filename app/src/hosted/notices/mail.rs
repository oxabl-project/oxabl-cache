//! A notice's mail: short and plain. It names the organization, ids and numbers from the event's
//! data, and a link to the page where someone acts. Only the fields named here reach the text, and
//! each only when it has the exact shape of a server id, a number or a time, so nothing else an
//! event carries reaches a mail.

use laravel::mail::{Mailable, Message};
use laravel::time::Timestamp;
use serde_json::{Map, Value};

use crate::models::{NoticeKind, Organization};

const SERVER_ID_CHARS: usize = 26;
const CREDENTIAL_ID_CHARS: usize = 16;

pub struct NoticeMail {
    pub kind: NoticeKind,
    pub subject: String,
    pub body: String,
}

impl NoticeMail {
    pub fn new(kind: NoticeKind, organization: &Organization, data: &Map<String, Value>) -> Self {
        let app = laravel::config().app.name.clone();
        let fields = Fields { data };
        let name = organization.name.as_str();
        let home = laravel::url::to(&organization.path());
        let (subject, text) = match kind {
            NoticeKind::JoinRequest => {
                let cache = fields.id("cache").unwrap_or("of the organization");
                (
                    format!("Someone asked to join cache {cache} of {name}"),
                    format!(
                        "Someone asked to join cache {cache} of {name}. An owner of the cache approves or \
                         declines the request on the cache's page:\n\n{}\n",
                        laravel::url::to(&format!("{}/caches/{cache}", organization.path())),
                    ),
                )
            }
            NoticeKind::TokenExpiring => {
                let token = fields.credential("token").unwrap_or("of the organization");
                let days = fields
                    .number("days")
                    .map_or_else(|| "a few".to_owned(), |days| days.to_string());
                let at = fields
                    .time("expires_at")
                    .map(|at| format!(", at {at}"))
                    .unwrap_or_default();
                (
                    format!("An API token of {name} expires in {days} days"),
                    format!(
                        "The API token {token} of {name} expires in {days} days{at}. The clients that use it \
                         stop working then: make a new token before. The tokens are on each cache's page:\n\n\
                         {}\n",
                        laravel::url::to(&format!("{}/caches", organization.path())),
                    ),
                )
            }
            NoticeKind::QuotaWarning | NoticeKind::QuotaFull => quota(kind, name, &fields, &home),
            NoticeKind::TenantSuspended => {
                let at = fields
                    .time("suspended_at")
                    .map(|at| format!(" at {at}"))
                    .unwrap_or_default();
                (
                    format!("{name} is suspended"),
                    format!(
                        "The cache server suspended {name}{at}. Its people cannot sign in to its caches and \
                         its tokens do not work until it is resumed. The organization's pages on {app} still \
                         work:\n\n{home}\n"
                    ),
                )
            }
            NoticeKind::AdminBound => {
                let principal = fields.id("principal").unwrap_or("someone");
                (
                    format!("A new tenant administrator in {name}"),
                    format!(
                        "{principal} became a tenant administrator of {name} on the cache server, {}. A tenant \
                         administrator manages the tenant's sign-in, tokens, grants and access policies. If you \
                         did not expect this, check the organization:\n\n{home}\n",
                        how_bound(&fields),
                    ),
                )
            }
            NoticeKind::PaymentFailed => {
                let until = fields
                    .time("grace_ends_at")
                    .map(|at| format!(" by {at}"))
                    .unwrap_or_default();
                (
                    format!("A payment of {name} failed"),
                    format!(
                        "A payment of {name}'s subscription failed. Stripe tries the payment again. If no \
                         payment succeeds{until}, the organization's tenant is suspended: nobody can sign in \
                         to its caches until a payment succeeds. Check the payment method on the billing \
                         page:\n\n{}\n",
                        laravel::url::to(&format!("{}/billing", organization.path())),
                    ),
                )
            }
        };

        Self {
            kind,
            subject,
            body: format!("{text}\nYou can turn this kind of notice off on {}/notices.\n", home),
        }
    }
}

impl Mailable for NoticeMail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new().subject(self.subject.clone()).text(self.body.clone()))
    }
}

fn quota(kind: NoticeKind, name: &str, fields: &Fields<'_>, home: &str) -> (String, String) {
    let what = match fields.id("cache") {
        Some(cache) => format!("Cache {cache} of {name}"),
        None => format!("The storage of {name}"),
    };
    let used = fields.number("used_bytes");
    let quota = fields.number("quota_bytes");
    let usage = match (used, quota) {
        (Some(used), Some(quota)) => format!(" It uses {} of its {} quota.", bytes(used), bytes(quota)),
        _ => String::new(),
    };
    if kind == NoticeKind::QuotaFull {
        (
            format!("{what} is full"),
            format!(
                "{what} reached its quota.{usage} Writes to it fail until space is freed or the quota is \
                 raised.\n\n{home}\n"
            ),
        )
    } else {
        (
            format!("{what} is nearly full"),
            format!("{what} is nearly full.{usage} Writes fail once it is full.\n\n{home}\n"),
        )
    }
}

/// How the server says the administrator was bound (`data.via`).
fn how_bound(fields: &Fields<'_>) -> String {
    match fields.text("via") {
        Some("invite") => match fields.id("invited_by") {
            Some(by) => format!("by an invitation from {by}"),
            None => "by an invitation".to_owned(),
        },
        Some("promotion") => match fields.id("by") {
            Some(by) => format!("granted by {by}"),
            None => "by a grant of another administrator".to_owned(),
        },
        Some("tenant_creation") => "when the tenant was created".to_owned(),
        Some("operator") => "by an operator of the cache server".to_owned(),
        _ => "by a route of the server".to_owned(),
    }
}

/// `n` bytes in binary units, such as `1.5 GiB`.
fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KiB", "MiB", "GiB", "TiB"];
    let mut value = n as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} bytes")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// The event's data, read field by field, each only in the shape it should have.
struct Fields<'a> {
    data: &'a Map<String, Value>,
}

impl Fields<'_> {
    /// An id of the server, such as `c_…` or `p_…`: one lowercase letter, `_`, and 26 base32
    /// characters.
    fn id(&self, name: &str) -> Option<&str> {
        self.text(name).filter(|text| {
            let bytes = text.as_bytes();
            bytes.len() == 2 + SERVER_ID_CHARS
                && bytes[0].is_ascii_lowercase()
                && bytes[1] == b'_'
                && bytes[2..].iter().copied().all(is_base32)
        })
    }

    /// The public id of a token: 16 base32 characters.
    fn credential(&self, name: &str) -> Option<&str> {
        self.text(name)
            .filter(|text| text.len() == CREDENTIAL_ID_CHARS && text.bytes().all(is_base32))
    }

    fn text(&self, name: &str) -> Option<&str> {
        self.data.get(name).and_then(Value::as_str)
    }

    fn number(&self, name: &str) -> Option<u64> {
        self.data.get(name).and_then(Value::as_u64)
    }

    /// A time in unix seconds, written in UTC.
    fn time(&self, name: &str) -> Option<String> {
        let seconds = self.data.get(name).and_then(Value::as_i64)?;
        Timestamp::from_second(seconds)
            .ok()
            .map(|at| format!("{} UTC", at.strftime("%Y-%m-%d %H:%M")))
    }
}

/// Lowercase Crockford base32, the alphabet of the server's ids.
fn is_base32(byte: u8) -> bool {
    matches!(byte, b'0'..=b'9' | b'a'..=b'h' | b'j' | b'k' | b'm' | b'n' | b'p'..=b't' | b'v'..=b'z')
}
