//! A device sign-in that only fetches an ID token: the proof that the tenant owns a sign-in
//! pair. It opens no session and stores nothing.

use oxabl_cache_crypto::SecretString;
use reqwest::Client;
use url::Url;

use super::{Challenge, LoginError, device, discovery, endpoint};
use crate::api::http_client;
use crate::auth::id_token::check_audience;
use crate::config::{ConfigError, check_server, roots};
use crate::tenant::TenantTarget;

/// A device sign-in at `issuer` as `client_id`, whose result is the person's ID token.
pub struct ProofLogin {
    http: Client,
    issuer: Url,
    client_id: String,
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
            http: http_client(1, &roots).map_err(|e| LoginError::unreachable(&e))?,
            issuer,
            client_id: client_id.to_owned(),
        })
    }

    /// Asks the issuer for a device code to show the person.
    pub async fn begin(&self) -> Result<Challenge, LoginError> {
        let endpoints = discovery::discover(&self.http, &self.issuer).await?;
        device::authorize(
            &self.http,
            &endpoints.device?,
            &endpoints.token,
            &self.client_id,
            &self.client_id,
        )
        .await
    }

    /// Waits for the approval and returns the ID token, whose audience must be exactly the
    /// client id.
    pub async fn finish(&self, challenge: &Challenge) -> Result<SecretString, LoginError> {
        let id_token = device::await_id_token(&self.http, challenge, &self.client_id).await?;
        check_audience(&id_token, &[&self.client_id]).map_err(LoginError::IdToken)?;
        Ok(id_token)
    }
}
