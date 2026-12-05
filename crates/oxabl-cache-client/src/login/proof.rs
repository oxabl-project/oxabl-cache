//! A sign-in that only fetches an ID token: the proof that the tenant owns a sign-in pair. It
//! opens no session and stores nothing.

use oxabl_cache_crypto::SecretString;
use reqwest::Client;
use url::Url;

use super::pkce::random_text;
use super::{Challenge, LoginError, browser, device, discovery, endpoint};
use crate::api::http_client;
use crate::auth::id_token::check_audience;
use crate::config::{ConfigError, check_server, roots};
use crate::tenant::TenantTarget;

/// A sign-in at `issuer` as `client_id`, whose result is the person's ID token.
pub struct ProofLogin {
    http: Client,
    issuer: Url,
    client_id: String,
    secret: Option<SecretString>,
}

impl ProofLogin {
    /// A sign-in at `issuer` for the registration `client_id`; the server of `target` is only
    /// checked for a safe address.
    pub fn new(target: &TenantTarget, issuer: &str, client_id: &str) -> Result<Self, LoginError> {
        let issuer = Url::parse(issuer).map_err(|_| LoginError::Issuer("not a URL"))?;
        endpoint::check_endpoint(&issuer)
            .map_err(|_| LoginError::Issuer("the issuer URL must be https"))?;
        check_server(target.server())?;
        if !endpoint::displayable(client_id) {
            return Err(LoginError::Config(ConfigError::Invalid("client id")));
        }
        let roots = roots::load(target.ca_file())?;
        Ok(Self {
            http: http_client(1, &roots, target.program())
                .map_err(|e| LoginError::unreachable(&e))?,
            issuer,
            client_id: client_id.to_owned(),
            secret: None,
        })
    }

    /// Signs in with the client's secret, sent only as `client_secret` in the token request.
    /// The issuer refuses a wrong one, so the sign-in also tests it.
    pub fn with_secret(mut self, secret: SecretString) -> Self {
        self.secret = Some(secret);
        self
    }

    /// Asks the issuer for a device code to show the person.
    pub async fn begin(&self) -> Result<Challenge, LoginError> {
        let endpoints = discovery::discover(&self.http, &self.issuer).await?;
        device::authorize(
            &self.http,
            &endpoints.device?,
            &endpoints.token,
            &self.client_id,
        )
        .await
    }

    /// Waits for the approval and returns the ID token, which must be issued to the client
    /// id.
    pub async fn finish(&self, challenge: &Challenge) -> Result<SecretString, LoginError> {
        let id_token =
            device::await_id_token(&self.http, challenge, &self.client_id, self.secret.as_ref())
                .await?;
        check_audience(&id_token, &[&self.client_id]).map_err(LoginError::IdToken)?;
        Ok(id_token)
    }

    /// Signs in through the browser with a loopback redirect, as `join` does, and returns the
    /// ID token, which must be issued to the client id. `open` shows the sign-in page.
    pub async fn loopback(&self, open: &dyn Fn(&str)) -> Result<SecretString, LoginError> {
        let endpoints = discovery::discover(&self.http, &self.issuer).await?;
        let nonce = random_text(16)?;
        let id_token = browser::sign_in(
            &self.http,
            browser::Request {
                authorization: &endpoints.authorization?,
                token: &endpoints.token,
                client_id: &self.client_id,
                secret: self.secret.as_ref(),
                nonce: &nonce,
            },
            open,
        )
        .await?;
        let id_token = SecretString::from(id_token);
        check_audience(&id_token, &[&self.client_id]).map_err(LoginError::IdToken)?;
        Ok(id_token)
    }
}
