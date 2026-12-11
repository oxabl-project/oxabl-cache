//! The OAuth device authorization grant for humans: an ID token for the tenant's audience is
//! exchanged for a cache session that is stored for later commands.

mod browser;
mod device;
mod discovery;
mod endpoint;
mod error;
mod pkce;
mod proof;
mod server_hint;
mod site;
mod target;

use std::time::Duration;

use oxabl_cache_crypto::SecretString;
use oxabl_cache_format::TenantId;
use reqwest::Client;
use url::Url;

use crate::api::http_client;
use crate::auth::Exchange;
use crate::auth::id_token::{Audiences, string_claim};
use crate::config::{Config, check_server, roots};
use crate::state::StateDirs;
use crate::tenant::TenantTarget;
use site::Site;

pub use device::Challenge;
pub use error::LoginError;
pub use proof::ProofLogin;
pub(crate) use server_hint::fetch as fetch_server_login;
pub use target::{FlowState, IssuerSource, SignInFlow, SignInNotice};

/// A person's login against one issuer for one tenant.
pub struct DeviceLogin {
    http: Client,
    issuer: Url,
    client_id: String,
    secret: Option<SecretString>,
    audiences: Audiences,
    server: Url,
    tenant: TenantId,
    state: StateDirs,
    notices: Vec<SignInNotice>,
}

/// A session the cache server opened and the client stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoginSession {
    /// Unix seconds.
    pub expires_at: u64,
}

impl DeviceLogin {
    /// A login for the tenant and server of `config`, at `issuer` as `client_id`, with no
    /// client secret. The ID token the issuer returns must carry the audience
    /// `oxabl-cache:<tenant>` or `client_id`, and the issuer must be registered for the tenant
    /// on the server.
    pub fn new(config: &Config, issuer: &str, client_id: &str) -> Result<Self, LoginError> {
        let issuer = Url::parse(issuer).map_err(|_| LoginError::Issuer("not a URL"))?;
        endpoint::check_endpoint(&issuer)
            .map_err(|_| LoginError::Issuer("the issuer URL must be https"))?;
        Self::build(
            &Site::from_config(config),
            issuer,
            client_id,
            None,
            Vec::new(),
        )
    }

    fn build(
        site: &Site,
        issuer: Url,
        client_id: &str,
        secret: Option<SecretString>,
        notices: Vec<SignInNotice>,
    ) -> Result<Self, LoginError> {
        check_server(&site.server)?;
        if !endpoint::displayable(client_id) {
            return Err(LoginError::Config(crate::config::ConfigError::Invalid(
                "client id",
            )));
        }
        let roots = roots::load(site.ca_file.as_deref())?;
        Ok(Self {
            http: http_client(1, &roots, &site.program).map_err(|e| LoginError::unreachable(&e))?,
            issuer,
            client_id: client_id.to_owned(),
            secret,
            audiences: Audiences::new(&site.tenant, &[client_id.to_owned()]),
            server: site.server.clone(),
            tenant: site.tenant,
            state: StateDirs::new(site.state_dir.as_deref()),
            notices,
        })
    }

    /// A device login whose issuer and client id default to the `[login]` table of
    /// `.oxabl/cache.toml`. The client id is `client_id`, else the file's
    /// `device_client_id`, else its `client_id`, else the device client the server's
    /// `login-config` names for the same issuer, else `oxabl-cache:<tenant>`. The issuer never
    /// comes from the server: the committed file is the root of trust. The client secret is
    /// the one `login-config` hands out for the same issuer and client id, if any.
    pub async fn for_repo(
        config: &Config,
        issuer: Option<&str>,
        client_id: Option<&str>,
    ) -> Result<Self, LoginError> {
        Self::for_site(&Site::from_config(config), issuer, client_id).await
    }

    /// A device login for the tenant and server of `target`, which need no repository. The
    /// issuer is `issuer`, else the one the server's `login-config` names for the tenant; the
    /// server is then the only authority for it. Either way the ID token goes to the server of
    /// `target`, which [`SignInNotice::NoRepository`] says. The client id is `client_id`, else
    /// the device client the server names for the issuer, else `oxabl-cache:<tenant>`.
    pub async fn for_tenant(
        target: &TenantTarget,
        issuer: Option<&str>,
        client_id: Option<&str>,
    ) -> Result<Self, LoginError> {
        Self::for_site(&Site::from_target(target), issuer, client_id).await
    }

    async fn for_site(
        site: &Site,
        issuer: Option<&str>,
        client_id: Option<&str>,
    ) -> Result<Self, LoginError> {
        let target = target::resolve(site, SignInFlow::Device, issuer, client_id).await?;
        Self::build(
            site,
            target.issuer,
            &target.client_id,
            target.secret,
            target.notices,
        )
    }

    fn server_text(&self) -> &str {
        self.server.as_str().trim_end_matches('/')
    }

    /// The client id this login signs in as.
    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    /// What the server says about this sign-in that the person should know.
    pub fn notices(&self) -> &[SignInNotice] {
        &self.notices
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

    /// Waits for the approval, exchanges the ID token and stores the session.
    pub async fn finish(&self, challenge: &Challenge) -> Result<LoginSession, LoginError> {
        let id_token =
            device::await_id_token(&self.http, challenge, &self.client_id, self.secret.as_ref())
                .await?;
        self.audiences
            .check(&id_token)
            .map_err(LoginError::IdToken)?;
        let opened = Exchange::new(self.http.clone(), self.server_text(), self.tenant)
            .open_session(&id_token)
            .await
            .map_err(LoginError::Exchange)?;
        self.state
            .session(&self.server, self.tenant)
            .save(&opened.token, opened.expires_at)
            .map_err(|e| LoginError::State(e.kind()))?;
        Ok(LoginSession {
            expires_at: opened.expires_at,
        })
    }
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
/// and files a join request for the device. The client id is the loopback flow's, chosen as
/// [`DeviceLogin::for_repo`] chooses the device flow's, with `loopback_client_id` as the
/// file's key. `notify` hears the notices before the sign-in starts; `open` shows the person
/// the sign-in page.
pub async fn join(
    config: &Config,
    descriptor: &str,
    issuer: Option<&str>,
    client_id: Option<&str>,
    notify: &dyn Fn(&SignInNotice),
    open: &dyn Fn(&str),
) -> Result<JoinFiled, LoginError> {
    let site = Site::from_config(config);
    let target = target::resolve(&site, SignInFlow::Loopback, issuer, client_id).await?;
    for notice in &target.notices {
        notify(notice);
    }
    let client_id = target.client_id.clone();
    let login = DeviceLogin::build(
        &site,
        target.issuer,
        &target.client_id,
        target.secret,
        target.notices,
    )?;
    let endpoints = discovery::discover(&login.http, &login.issuer).await?;
    let nonce = crate::owner::join_nonce(&config.pins.cache, descriptor);
    let id_token = browser::sign_in(
        &login.http,
        browser::Request {
            authorization: &endpoints.authorization?,
            token: &endpoints.token,
            client_id: &client_id,
            secret: login.secret.as_ref(),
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
    let opened = Exchange::new(login.http.clone(), login.server_text(), login.tenant)
        .open_session(&secret)
        .await
        .map_err(LoginError::Exchange)?;
    login
        .state
        .session(&login.server, login.tenant)
        .save(&opened.token, opened.expires_at)
        .map_err(|e| LoginError::State(e.kind()))?;
    let response = login
        .http
        .post(format!(
            "{}/v1/caches/{}/join-requests",
            login.server_text(),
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
    sign_out(&Site::from_config(config)).await
}

/// [`logout`] for the tenant and server of `target`, which need no repository.
pub async fn logout_tenant(target: &TenantTarget) -> Result<Logout, LoginError> {
    sign_out(&Site::from_target(target)).await
}

async fn sign_out(site: &Site) -> Result<Logout, LoginError> {
    check_server(&site.server)?;
    let session = StateDirs::new(site.state_dir.as_deref()).session(&site.server, site.tenant);
    let Some(token) = session
        .load_any()
        .map_err(|e| LoginError::State(e.kind()))?
    else {
        return Ok(Logout {
            removed: false,
            revoked: false,
        });
    };
    let roots = roots::load(site.ca_file.as_deref())?;
    let http = http_client(1, &roots, &site.program).map_err(|e| LoginError::unreachable(&e))?;
    let answer = http
        .delete(format!(
            "{}/v1/auth/session",
            site.server.as_str().trim_end_matches('/')
        ))
        .bearer_auth(oxabl_cache_crypto::ExposeSecret::expose_secret(&token))
        .timeout(Duration::from_secs(30))
        .send()
        .await;
    let revoked = answer.is_ok_and(|r| r.status().is_success() || r.status().as_u16() == 401);
    let removed = session.remove().map_err(|e| LoginError::State(e.kind()))?;
    Ok(Logout { removed, revoked })
}
