//! An issuer with a list of clients, as an issuer that needs one client per kind of app
//! has: each client allows the code grant, the device grant or both, may have a secret, and
//! lists its redirect addresses. One person signs in, with the same subject at every client
//! unless the issuer gives pairwise subjects. An issuer may mint as Zitadel does: `aud` lists
//! every client of the issuer and a project id, and `azp` names the client. Every request to the authorization, device and
//! token endpoints is recorded as it came, with whether it carried a `client_secret`.

use super::keys::SigningKey;
use super::tokens;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// One client registration at the issuer.
#[derive(Clone, Debug)]
pub struct Client {
    pub id: String,
    /// Allows the authorization code grant.
    pub code: bool,
    /// Allows the device authorization grant.
    pub device: bool,
    /// The token endpoint requires exactly this `client_secret`.
    pub secret: Option<String>,
    /// The redirect addresses the code grant accepts, each matched as a prefix; empty
    /// accepts any `http://127.0.0.1:` address.
    pub redirects: Vec<String>,
}

/// The person who signs in, at every client.
#[derive(Clone)]
pub struct Person {
    pub key: Arc<SigningKey>,
    pub subject: String,
    /// Extra claims of every ID token, such as `groups`. They replace the minted ones, and a
    /// `null` removes one, such as `azp`.
    pub claims: Value,
    /// Gives each client its own subject, `<subject>.<client id>`, as an issuer with
    /// pairwise subjects does.
    pub pairwise: bool,
    /// Mints as Zitadel does for one project with this id: `aud` is the id of every client,
    /// then the project id, and `azp` is the client the token is for. `None` mints `aud` as
    /// the client id and no `azp`.
    pub project: Option<String>,
}

/// One request to the authorization, device or token endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientRequest {
    /// `authorize`, `device` or `token`.
    pub endpoint: &'static str,
    pub client_id: Option<String>,
    /// Whether the request carried a `client_secret`.
    pub secret: bool,
    /// The query string or form body as it came, so that a test can search it for a value.
    pub text: String,
}

struct Started {
    client: String,
    challenge: String,
    redirect_uri: String,
    nonce: Option<String>,
}

/// The clients of one issuer and the sign-ins they are serving.
pub(super) struct ClientGrants {
    person: Person,
    clients: Vec<Client>,
    pub requests: Vec<ClientRequest>,
    started: HashMap<String, Started>,
    issued: usize,
}

fn field(text: &str, name: &str) -> Option<String> {
    url::form_urlencoded::parse(text.as_bytes())
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}

fn refusal(status: &'static str, error: &str) -> (&'static str, Value) {
    (status, json!({ "error": error }))
}

const BAD: &str = "400 Bad Request";
const UNAUTHORIZED: &str = "401 Unauthorized";

impl ClientGrants {
    pub fn new(person: Person, clients: Vec<Client>) -> Self {
        Self {
            person,
            clients,
            requests: Vec::new(),
            started: HashMap::new(),
            issued: 0,
        }
    }

    fn record(&mut self, endpoint: &'static str, text: &str) -> Option<Client> {
        let client_id = field(text, "client_id");
        self.requests.push(ClientRequest {
            endpoint,
            client_id: client_id.clone(),
            secret: field(text, "client_secret").is_some(),
            text: text.to_owned(),
        });
        self.clients
            .iter()
            .find(|client| Some(&client.id) == client_id.as_ref())
            .cloned()
    }

    fn next(&mut self, kind: &str) -> String {
        self.issued += 1;
        format!("{kind}-{}", self.issued)
    }

    /// `GET <prefix>/authorize?…`: the `Location` to redirect to, or `None` for a bad request.
    pub fn authorize(&mut self, query: &str) -> Option<String> {
        let client = self.record("authorize", query)?;
        let wanted = |name| field(query, name);
        let redirect_uri = wanted("redirect_uri")?;
        let allowed = if client.redirects.is_empty() {
            redirect_uri.starts_with("http://127.0.0.1:")
        } else {
            client
                .redirects
                .iter()
                .any(|prefix| redirect_uri.starts_with(prefix))
        };
        if !client.code
            || !allowed
            || wanted("response_type").as_deref() != Some("code")
            || wanted("code_challenge_method").as_deref() != Some("S256")
        {
            return None;
        }
        let code = self.next("code");
        self.started.insert(
            code.clone(),
            Started {
                client: client.id,
                challenge: wanted("code_challenge")?,
                redirect_uri: redirect_uri.clone(),
                nonce: wanted("nonce"),
            },
        );
        let state =
            url::form_urlencoded::byte_serialize(wanted("state")?.as_bytes()).collect::<String>();
        Some(format!("{redirect_uri}?code={code}&state={state}"))
    }

    /// `POST <prefix>/device`.
    pub fn device(&mut self, base: &str, body: &str) -> (&'static str, Value) {
        let Some(client) = self.record("device", body) else {
            return refusal(UNAUTHORIZED, "invalid_client");
        };
        if !client.device {
            return refusal(BAD, "unauthorized_client");
        }
        if field(body, "code_challenge_method").as_deref() != Some("S256") {
            return refusal(BAD, "invalid_request");
        }
        let Some(challenge) = field(body, "code_challenge").filter(|c| !c.is_empty()) else {
            return refusal(BAD, "invalid_request");
        };
        let device_code = self.next("device-code");
        self.started.insert(
            device_code.clone(),
            Started {
                client: client.id,
                challenge,
                redirect_uri: String::new(),
                nonce: None,
            },
        );
        (
            "200 OK",
            json!({
                "device_code": device_code,
                "user_code": "WDJB-MJHT",
                "verification_uri": format!("{base}/activate"),
                "verification_uri_complete": format!("{base}/activate?user_code=WDJB-MJHT"),
                "expires_in": 600,
                "interval": 1,
            }),
        )
    }

    /// `POST <prefix>/token`, for either grant; the user approves a device sign-in at once.
    pub fn token(&mut self, issuer: &str, body: &str) -> (&'static str, Value) {
        let Some(client) = self.record("token", body) else {
            return refusal(UNAUTHORIZED, "invalid_client");
        };
        if let Some(secret) = &client.secret
            && field(body, "client_secret").as_ref() != Some(secret)
        {
            return refusal(UNAUTHORIZED, "invalid_client");
        }
        let (allowed, key) = match field(body, "grant_type").as_deref() {
            Some("urn:ietf:params:oauth:grant-type:device_code") => {
                (client.device, field(body, "device_code"))
            }
            Some("authorization_code") => (client.code, field(body, "code")),
            _ => return refusal(BAD, "unsupported_grant_type"),
        };
        if !allowed {
            return refusal(BAD, "unauthorized_client");
        }
        let Some(started) = key.and_then(|key| self.started.remove(&key)) else {
            return refusal(BAD, "invalid_grant");
        };
        let verifier = field(body, "code_verifier").unwrap_or_default();
        let proven = URL_SAFE_NO_PAD.encode(aws_lc_rs::digest::digest(
            &aws_lc_rs::digest::SHA256,
            verifier.as_bytes(),
        ));
        let code_grant = !started.redirect_uri.is_empty();
        if started.client != client.id
            || proven != started.challenge
            || (code_grant && field(body, "redirect_uri").as_deref() != Some(&started.redirect_uri))
        {
            return refusal(BAD, "invalid_grant");
        }
        let subject = if self.person.pairwise {
            format!("{}.{}", self.person.subject, client.id)
        } else {
            self.person.subject.clone()
        };
        let mut claims = tokens::generic(issuer, &client.id, &subject);
        let object = claims.as_object_mut().expect("object");
        if let Some(project) = &self.person.project {
            let mut audience: Vec<Value> = self.clients.iter().map(|c| json!(c.id)).collect();
            audience.push(json!(project));
            object.insert("aud".into(), Value::Array(audience));
            object.insert("azp".into(), json!(client.id));
        }
        if let Some(extra) = self.person.claims.as_object() {
            object.extend(extra.clone());
        }
        object.retain(|_, value| !value.is_null());
        object.insert("jti".into(), json!(crate::random::hex(16)));
        if let Some(nonce) = started.nonce {
            object.insert("nonce".into(), json!(nonce));
        }
        (
            "200 OK",
            json!({ "id_token": tokens::sign(&self.person.key, &claims), "token_type": "Bearer" }),
        )
    }
}
