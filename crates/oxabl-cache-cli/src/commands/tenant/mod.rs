//! `tenant …`: the tenant administrator's commands.

mod access_policy;
mod cache;
mod issuer;
mod reads;
mod sign_in;

use oxabl_cache_client::{Credentials, RequiredClaim, TenantAdmin, TenantError, TenantTarget};
use url::Url;

use crate::cli::{TargetArgs, TenantArgs, TenantCommand};
use crate::context::{Context, PROGRAM};
use crate::failure::Failure;
use crate::secrets;

/// The tenant a command is about and, when a repository pins one, its cache.
pub struct Site {
    pub target: TenantTarget,
    pub cache: Option<String>,
}

fn url(text: &str, flag: &str) -> Result<Url, Failure> {
    Url::parse(text).map_err(|_| Failure::usage(format!("{flag} is not a URL")))
}

/// The tenant, server and credential of a tenant command. `--tenant` and `--server` name them
/// without a repository; else the repository's `.oxabl/cache.toml` does, and `--server`
/// replaces its server.
pub fn site(context: &Context, args: &TargetArgs) -> Result<Site, Failure> {
    let config = context.session_config_if_pinned()?;
    let server_flag = args
        .server
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| url(s, "--server"))
        .transpose()?;
    let (mut target, pinned) = match (&args.tenant, config) {
        (Some(tenant), config) => {
            let server = server_flag
                .or_else(|| config.as_ref().map(|c| c.server().clone()))
                .ok_or_else(|| Failure::usage("--tenant needs --server or a repository"))?;
            let target = TenantTarget::new(server, tenant)
                .map_err(Failure::from)?
                .with_program(PROGRAM);
            let same = config.filter(|c| c.tenant() == target.tenant());
            (target, same)
        }
        (None, Some(config)) => {
            let config = match server_flag {
                Some(server) => config.with_server(server),
                None => config,
            };
            (TenantTarget::from_config(&config), Some(config))
        }
        (None, None) => {
            return Err(Failure::usage(
                "no .oxabl/cache.toml here or above: run in the repository, pass --repo, or pass --server and --tenant",
            ));
        }
    };
    target = target.with_credentials(match &args.admin_token_file {
        Some(path) => Credentials::Token(secrets::read_token_file(path)?),
        None => context.credentials()?,
    });
    if let Some(dir) = context.state_dir() {
        target = target.with_state_dir(dir.to_path_buf());
    }
    if let Some(ca) = context.ca_file() {
        target = target.with_ca_file(ca.to_path_buf());
    }
    Ok(Site {
        target,
        cache: pinned.map(|config| config.cache()),
    })
}

/// Opens the tenant API as a `tenant:admin` credential. A member, an expired session or a
/// token of another tenant is refused with the reason.
pub async fn open(context: &Context, args: &TargetArgs) -> Result<(TenantAdmin, Site), Failure> {
    let site = site(context, args)?;
    let admin = TenantAdmin::open_as(&site.target)
        .await
        .map_err(|error| refusal(error, args))?;
    Ok((admin, site))
}

fn refusal(error: TenantError, args: &TargetArgs) -> Failure {
    match (&error, &args.admin_token_file) {
        (
            TenantError::Authentication | TenantError::NotTenantAdmin | TenantError::WrongTenant,
            Some(path),
        ) => Failure::refused(format!("admin token {}: {error}", path.display())),
        (
            TenantError::Authentication | TenantError::NotTenantAdmin | TenantError::WrongTenant,
            None,
        ) => Failure::refused(format!(
            "{error}: tenant commands need a tenant:admin credential; sign in as a tenant administrator (`oxabl-cache login`) or pass --admin-token-file"
        )),
        _ => error.into(),
    }
}

/// `<claim>=<value>`, both not empty.
pub fn claim(text: &str, flag: &str) -> Result<RequiredClaim, Failure> {
    match text.split_once('=') {
        Some((claim, value)) if !claim.is_empty() && !value.is_empty() => Ok(RequiredClaim {
            claim: claim.to_owned(),
            value: value.to_owned(),
        }),
        _ => Err(Failure::usage(format!(
            "{flag} {text}: write <claim>=<value>, both not empty"
        ))),
    }
}

/// The protocol's spelling of a grant: `<cache or tenant>: <scopes>`.
pub fn grant_text(cache: Option<&str>, scopes: &[String]) -> String {
    format!(
        "{}: {}",
        cache.unwrap_or("tenant"),
        super::token::scope_list(scopes)
    )
}

pub async fn run(context: &Context, args: TenantArgs) -> Result<(), Failure> {
    let target = &args.target;
    match args.command {
        TenantCommand::Issuer(command) => issuer::run(context, target, command).await,
        TenantCommand::SignIn(command) => sign_in::run(context, target, command).await,
        TenantCommand::AccessPolicy(command) => access_policy::run(context, target, command).await,
        TenantCommand::Cache(command) => cache::run(context, target, command).await,
        TenantCommand::Users => reads::users(context, target).await,
        TenantCommand::Grants => reads::grants(context, target).await,
        TenantCommand::Policies => reads::policies(context, target).await,
    }
}
