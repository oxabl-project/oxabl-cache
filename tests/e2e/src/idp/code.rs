//! The authorization code grant with PKCE: the provider signs the configured person in at
//! once and redirects to the client's loopback address, as a browser would after a login.

use super::keys::SigningKey;
use super::tokens;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// Who signs in, and how the provider behaves.
#[derive(Clone)]
pub struct CodeLogin {
    pub client_id: String,
    pub key: Arc<SigningKey>,
    pub subject: String,
    /// Extra claims of the ID token, such as `groups`.
    pub claims: Value,
    /// Signs the ID token with this nonce instead of the one the client sent.
    pub nonce_override: Option<String>,
}

struct Pending {
    redirect_uri: String,
    nonce: String,
    challenge: String,
}

/// A configured code grant and the codes it handed out.
pub(super) struct CodeGrant {
    login: CodeLogin,
    pending: HashMap<String, Pending>,
    pub authorizations: Vec<String>,
    issued: usize,
}

fn query(text: &str, name: &str) -> Option<String> {
    url::form_urlencoded::parse(text.as_bytes())
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}

fn refusal(error: &str) -> (&'static str, Value) {
    ("400 Bad Request", json!({ "error": error }))
}

impl CodeGrant {
    pub fn new(login: CodeLogin) -> Self {
        Self {
            login,
            pending: HashMap::new(),
            authorizations: Vec::new(),
            issued: 0,
        }
    }

    /// `GET <prefix>/authorize?…`: the `Location` to redirect to, or `None` for a bad request.
    pub fn authorize(&mut self, query_text: &str) -> Option<String> {
        self.authorizations.push(query_text.to_owned());
        let wanted = |name| query(query_text, name);
        let redirect_uri = wanted("redirect_uri")?;
        let loopback = redirect_uri.starts_with("http://127.0.0.1:");
        let pkce = wanted("code_challenge_method").as_deref() == Some("S256");
        if wanted("client_id").as_deref() != Some(&self.login.client_id)
            || wanted("response_type").as_deref() != Some("code")
            || !loopback
            || !pkce
        {
            return None;
        }
        self.issued += 1;
        let code = format!("code-{}", self.issued);
        self.pending.insert(
            code.clone(),
            Pending {
                redirect_uri: redirect_uri.clone(),
                nonce: wanted("nonce").unwrap_or_default(),
                challenge: wanted("code_challenge")?,
            },
        );
        let state =
            url::form_urlencoded::byte_serialize(wanted("state")?.as_bytes()).collect::<String>();
        Some(format!("{redirect_uri}?code={code}&state={state}"))
    }

    /// `POST <prefix>/token` with `grant_type=authorization_code`.
    pub fn token(&mut self, issuer: &str, body: &str) -> (&'static str, Value) {
        if query(body, "client_id").as_deref() != Some(&self.login.client_id) {
            return refusal("invalid_client");
        }
        let Some(pending) = query(body, "code").and_then(|code| self.pending.remove(&code)) else {
            return refusal("invalid_grant");
        };
        let verifier = query(body, "code_verifier").unwrap_or_default();
        let challenge = URL_SAFE_NO_PAD.encode(aws_lc_rs::digest::digest(
            &aws_lc_rs::digest::SHA256,
            verifier.as_bytes(),
        ));
        if challenge != pending.challenge
            || query(body, "redirect_uri").as_deref() != Some(&pending.redirect_uri)
        {
            return refusal("invalid_grant");
        }
        let mut claims = tokens::generic(issuer, &self.login.client_id, &self.login.subject);
        let object = claims.as_object_mut().expect("object");
        if let Some(extra) = self.login.claims.as_object() {
            object.extend(extra.clone());
        }
        let nonce = self.login.nonce_override.clone().unwrap_or(pending.nonce);
        object.insert("nonce".into(), json!(nonce));
        (
            "200 OK",
            json!({ "id_token": tokens::sign(&self.login.key, &claims), "token_type": "Bearer" }),
        )
    }
}
