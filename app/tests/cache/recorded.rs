//! Answers of a real `oxabl-cache-server`, recorded by `scripts/record-server-fixtures.sh`.

use std::path::PathBuf;

use app::cache::{CacheClient, CacheId, JoinRequestId, Limits, SessionToken, TenantId};
use app::config::mode::ServerUrl;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use laravel::http::client::{self, FakeResponse, HttpFake, Request};
use serde::Deserialize;
use serde_json::Value;

pub const SERVER: &str = "http://cache.test";

/// One recorded call: what the server was asked and what it answered.
#[derive(Debug, Clone, Deserialize)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub status: u16,
    pub headers: serde_json::Map<String, Value>,
    pub body: Option<Value>,
    pub body_base64: Option<String>,
}

impl Recorded {
    /// The recording `name`, with every time in its body moved by the age of the recording, as if
    /// the server had answered at the application's `laravel::now()`. A session issued for 12 hours
    /// is then still valid for 12 hours, on whatever day the test runs.
    pub fn load(name: &str) -> Self {
        let text = std::fs::read_to_string(directory().join(format!("{name}.json")))
            .unwrap_or_else(|error| panic!("the recording {name}: {error}"));
        let mut recorded: Self =
            serde_json::from_str(&text).unwrap_or_else(|error| panic!("the recording {name}: {error}"));
        let age = laravel::now().timestamp().as_second() - context().recorded_at;
        if let Some(body) = recorded.body.as_mut() {
            move_times(body, age);
        }

        recorded
    }

    pub fn body_bytes(&self) -> Vec<u8> {
        match (&self.body, &self.body_base64) {
            (Some(body), _) => serde_json::to_vec(body).expect("a JSON body"),
            (None, Some(encoded)) => STANDARD.decode(encoded).expect("base64"),
            (None, None) => Vec::new(),
        }
    }

    /// The same answer with its JSON body changed, as a server that broke its contract would send.
    pub fn with_body(mut self, change: impl FnOnce(&mut Value)) -> Self {
        change(self.body.as_mut().expect("a JSON body"));
        self
    }

    pub fn response(&self) -> FakeResponse {
        let mut response = client::response().status(self.status);
        for (name, value) in &self.headers {
            response = response.header(name, value.as_str().expect("a text header"));
        }

        response.body(self.body_bytes())
    }

    pub fn url(&self) -> String {
        format!("{SERVER}{}", self.path)
    }

    /// Whether `request` is the recorded call: same method, same address.
    pub fn matches(&self, request: &Request) -> bool {
        request.method().as_str() == self.method && request.url() == self.url()
    }

    /// A fake server that gives this answer to the recorded call and refuses any other.
    pub fn serve(&self) -> HttpFake {
        client::fake()
            .with(&self.url(), self.response())
            .prevent_stray_requests()
    }
}

/// The ids of the recording's tenant, cache and join request.
#[derive(Debug, Deserialize)]
pub struct Context {
    pub tenant: TenantId,
    pub cache: CacheId,
    pub issuer: String,
    /// The client id of the tenant's sign-in pair.
    pub client_id: String,
    pub join_request: JoinRequestId,
    /// The organization whose tenant the hosted wizard's recordings create, and its client id.
    pub organization: String,
    pub wizard_client_id: String,
    /// When the recording started, in Unix seconds: no time in a recorded answer is earlier.
    pub recorded_at: i64,
}

/// Whether a member holds a time in Unix seconds, as the protocol names them.
fn is_time(name: &str) -> bool {
    name.ends_with("_at")
        || name.ends_with("_until")
        || name.starts_with("expires")
        || matches!(name, "exp" | "iat" | "nbf" | "delete_after")
}

/// Adds `seconds` to every time in `value`, at any depth. A `null` time stays `null`.
fn move_times(value: &mut Value, seconds: i64) {
    match value {
        Value::Object(members) => {
            for (name, member) in members.iter_mut() {
                match member.as_i64() {
                    Some(time) if is_time(name) => *member = Value::from(time + seconds),
                    _ => move_times(member, seconds),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| move_times(item, seconds)),
        _ => {}
    }
}

pub fn context() -> Context {
    let text = std::fs::read_to_string(directory().join("context.json")).expect("context.json");
    serde_json::from_str(&text).expect("context.json")
}

pub fn cache_client() -> CacheClient {
    CacheClient::new(&server(), Limits::default())
}

pub fn server() -> ServerUrl {
    SERVER.parse().expect("a server address")
}

pub fn member() -> SessionToken {
    SessionToken::new("oxs_member_session_of_the_test")
}

fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/server")
}
