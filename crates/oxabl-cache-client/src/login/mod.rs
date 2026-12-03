//! The OAuth device authorization grant for humans: an ID token for the tenant's audience is
//! exchanged for a cache session that is stored for later commands.

mod browser;
mod device;
mod discovery;
mod endpoint;
mod error;
mod proof;
mod server_hint;

use std::time::Duration;

use oxabl_cache_format::TenantId;
use reqwest::Client;
use url::Url;

use crate::api::http_client;
use crate::auth::Exchange;
use crate::auth::id_token::{Audiences, audience, string_claim};
use crate::config::{Config, check_server, roots};
use crate::state::StateDirs;

pub use device::Challenge;
pub use error::LoginError;
pub use proof::ProofLogin;
pub(crate) use server_hint::{ServerLogin, fetch as fetch_server_login};

/// A person's login against one issuer for one tenant.
pub struct DeviceLogin {
    http: Client,
    issuer: Url,
    client_id: String,
    audiences: Audiences,
    server: String,
    tenant: TenantId,
    state: StateDirs,
}

/// A session the cache server opened and the client stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoginSession {
    /// Unix seconds.
    pub expires_at: u64,
}

impl DeviceLogin {
    /// A login for the tenant and server of `config`. The ID token the issuer returns must
    /// carry the audience `oxabl-cache:<tenant>` or `client_id`, and the issuer must be
    /// registered for the tenant on the server.
    pub fn new(config: &Config, issuer: &str, client_id: &str) -> Result<Self, LoginError> {
        let issuer = Url::parse(issuer).map_err(|_| LoginError::Issuer("not a URL"))?;
        endpoint::check_endpoint(&issuer)
            .map_err(|_| LoginError::Issuer("the issuer URL must be https"))?;
        check_server(&config.server)?;
        if !endpoint::displayable(client_id) {
            return Err(LoginError::Config(crate::config::ConfigError::Invalid(
                "client id",
            )));
        }
        let roots = roots::load(config.ca_file.as_deref())?;
        Ok(Self {
            http: http_client(1, &roots).map_err(|e| LoginError::unreachable(&e))?,
            issuer,
            client_id: client_id.to_owned(),
            audiences: Audiences::new(&config.pins.tenant, Some(client_id)),
            server: config.server.as_str().trim_end_matches('/').to_owned(),
            tenant: config.pins.tenant,
            state: StateDirs::new(config.state_dir.as_deref()),
        })
    }

    /// A login whose issuer and client id default to the `[login]` table of
    /// `.oxabl/cache.toml`. Without a client id there, the server's `login-config` supplies
    /// one when it names the same issuer, and else the client id is `oxabl-cache:<tenant>`.
    /// The issuer never comes from the server: the committed file is the root of trust.
    pub async fn for_repo(
        config: &Config,
        issuer: Option<&str>,
        client_id: Option<&str>,
    ) -> Result<Self, LoginError> {
        let (issuer, client_id) = sign_in_target(config, issuer, client_id).await?;
        Self::new(config, &issuer, &client_id)
    }

    /// Asks the issuer for a device code to show the person.
    pub async fn begin(&self) -> Result<Challenge, LoginError> {
        let endpoints = discovery::discover(&self.http, &self.issuer).await?;
        device::authorize(
            &self.http,
            &endpoints.device?,
            &endpoints.token,
            &self.client_id,
            &audience(&self.tenant),
        )
        .await
    }

    /// Waits for the approval, exchanges the ID token and stores the session.
    pub async fn finish(&self, challenge: &Challenge) -> Result<LoginSession, LoginError> {
        let id_token = device::await_id_token(&self.http, challenge, &self.client_id).await?;
        self.audiences
            .check(&id_token)
            .map_err(LoginError::IdToken)?;
        let opened = Exchange::new(self.http.clone(), &self.server, self.tenant)
            .open_session(&id_token)
            .await
            .map_err(LoginError::Exchange)?;
        self.state
            .session(&self.tenant.to_text())
            .save(&opened.token, opened.expires_at)
            .map_err(|e| LoginError::State(e.kind()))?;
        Ok(LoginSession {
            expires_at: opened.expires_at,
        })
    }
}

/// The issuer and client id a sign-in uses: the arguments, else the `[login]` table of
/// `.oxabl/cache.toml`; the client id then the one `login-config` names for that same issuer,
/// else `oxabl-cache:<tenant>`.
async fn sign_in_target(
    config: &Config,
    issuer: Option<&str>,
    client_id: Option<&str>,
) -> Result<(String, String), LoginError> {
    let pinned = config.pins.login.as_ref();
    let issuer = match (issuer, pinned) {
        (Some(issuer), _) => issuer.to_owned(),
        (None, Some(login)) => login.issuer.as_str().trim_end_matches('/').to_owned(),
        (None, None) => {
            return Err(LoginError::Config(crate::config::ConfigError::Invalid(
                "no issuer: pass --issuer or add [login] issuer to .oxabl/cache.toml",
            )));
        }
    };
    let known = client_id
        .map(str::to_owned)
        .or_else(|| pinned.and_then(|login| login.client_id.clone()));
    if let Some(client_id) = known {
        return Ok((issuer, client_id));
    }
    let hint = fetch_with_roots(config).await;
    let client_id = hint
        .filter(|server| {
            server.is_for(&issuer) && oxabl_cache_crypto::vault::client_id_valid(&server.client_id)
        })
        .map_or_else(|| audience(&config.pins.tenant), |server| server.client_id);
    Ok((issuer, client_id))
}

async fn fetch_with_roots(config: &Config) -> Option<ServerLogin> {
    let roots = roots::load(config.ca_file.as_deref()).ok()?;
    let http = http_client(1, &roots).ok()?;
    fetch_server_login(&http, config.server.as_str(), &config.pins.tenant).await
}

/// A join request the server filed, and the session the same sign-in opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinFiled {
    /// The request id, `j_…`.
    pub request: String,
    /// When the stored session expires, unix seconds.
    pub expires_at: u64,
}

#[derive(serde::Deserialize)]
struct Filed {
    id: String,
}

/// Signs the person in through their browser with a `nonce` that binds `descriptor` (the
/// device's public member descriptor) to this cache, stores the session the sign-in opens,
/// and files a join request for the device. `open` shows the person the sign-in page.
pub async fn join(
    config: &Config,
    descriptor: &str,
    issuer: Option<&str>,
    client_id: Option<&str>,
    open: &dyn Fn(&str),
) -> Result<JoinFiled, LoginError> {
    let (issuer, client_id) = sign_in_target(config, issuer, client_id).await?;
    let login = DeviceLogin::new(config, &issuer, &client_id)?;
    let endpoints = discovery::discover(&login.http, &login.issuer).await?;
    let nonce = crate::owner::join_nonce(&config.pins.cache, descriptor);
    let id_token = browser::sign_in(
        &login.http,
        browser::Request {
            authorization: &endpoints.authorization?,
            token: &endpoints.token,
            client_id: &client_id,
            nonce: &nonce,
        },
        open,
    )
    .await?;
    let secret = oxabl_cache_crypto::SecretString::from(id_token.clone());
    login
        .audiences
        .check(&secret)
        .map_err(LoginError::IdToken)?;
    if string_claim(&secret, "nonce")
        .map_err(LoginError::IdToken)?
        .as_deref()
        != Some(&nonce)
    {
        return Err(LoginError::Protocol(
            "the ID token does not carry this sign-in's nonce",
        ));
    }
    let opened = Exchange::new(login.http.clone(), &login.server, login.tenant)
        .open_session(&secret)
        .await
        .map_err(LoginError::Exchange)?;
    login
        .state
        .session(&login.tenant.to_text())
        .save(&opened.token, opened.expires_at)
        .map_err(|e| LoginError::State(e.kind()))?;
    let response = login
        .http
        .post(format!(
            "{}/v1/caches/{}/join-requests",
            login.server,
            config.pins.cache.to_text()
        ))
        .bearer_auth(oxabl_cache_crypto::ExposeSecret::expose_secret(
            &opened.token,
        ))
        .json(&serde_json::json!({"descriptor": descriptor, "id_token": id_token}))
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| LoginError::unreachable(&e))?;
    let status = response.status().as_u16();
    if status != 201 {
        return Err(LoginError::JoinRefused { status });
    }
    let filed: Filed = serde_json::from_slice(&discovery::read_capped(response).await?)
        .map_err(|_| LoginError::Protocol("the join answer is not valid"))?;
    Ok(JoinFiled {
        request: filed.id,
        expires_at: opened.expires_at,
    })
}

/// What `logout` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Logout {
    /// A stored session existed and its file is gone.
    pub removed: bool,
    /// The server confirmed that the session no longer opens anything. False when there was
    /// none to revoke, or the server could not be asked.
    pub revoked: bool,
}

/// Revokes the stored session at the server and deletes its file. The file goes even when
/// the server cannot be reached.
pub async fn logout(config: &Config) -> Result<Logout, LoginError> {
    check_server(&config.server)?;
    let session =
        StateDirs::new(config.state_dir.as_deref()).session(&config.pins.tenant.to_text());
    let Some(token) = session
        .load_any()
        .map_err(|e| LoginError::State(e.kind()))?
    else {
        return Ok(Logout {
            removed: false,
            revoked: false,
        });
    };
    let roots = roots::load(config.ca_file.as_deref())?;
    let http = http_client(1, &roots).map_err(|e| LoginError::unreachable(&e))?;
    let answer = http
        .delete(format!(
            "{}/v1/auth/session",
            config.server.as_str().trim_end_matches('/')
        ))
        .bearer_auth(oxabl_cache_crypto::ExposeSecret::expose_secret(&token))
        .timeout(Duration::from_secs(30))
        .send()
        .await;
    let revoked = answer.is_ok_and(|r| r.status().is_success() || r.status().as_u16() == 401);
    let removed = session.remove().map_err(|e| LoginError::State(e.kind()))?;
    Ok(Logout { removed, revoked })
}
