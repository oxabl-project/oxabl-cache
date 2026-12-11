use oxabl_cache_client::{Config, DeviceLogin, Logout, TenantTarget, logout, logout_tenant};
use serde_json::json;
use url::Url;

use crate::cli::{LoginArgs, LogoutArgs, SessionTarget};
use crate::context::{Context, PROGRAM};
use crate::failure::Failure;
use crate::output::print_json;

fn login_failure(error: oxabl_cache_client::LoginError) -> Failure {
    match error {
        oxabl_cache_client::LoginError::Config(_) => Failure::usage(error),
        other => Failure::refused(other),
    }
}

/// The tenant a session belongs to.
enum Place {
    Repository(Box<Config>),
    Named(Box<TenantTarget>),
}

fn trimmed(url: &Url) -> &str {
    url.as_str().trim_end_matches('/')
}

/// A repository's file names the tenant, and a flag may only repeat it: the session file is
/// kept per tenant, so a session for another server or tenant would sit where this
/// repository's commands read it. Without a repository, `--server` and `--tenant` name the
/// tenant, and neither has a default.
fn place(context: &Context, target: &SessionTarget) -> Result<Place, Failure> {
    let server = target
        .server
        .as_deref()
        .map(|text| Url::parse(text).map_err(|_| Failure::usage("--server is not a URL")))
        .transpose()?;
    if let Some(config) = context.session_config_if_pinned()? {
        if let Some(server) = &server
            && trimmed(server) != trimmed(config.server())
        {
            return Err(Failure::usage(format!(
                "--server {} is not the server of .oxabl/cache.toml, {}: run outside the repository to sign in elsewhere",
                trimmed(server),
                trimmed(config.server())
            )));
        }
        if let Some(tenant) = &target.tenant
            && *tenant != config.tenant()
        {
            return Err(Failure::usage(format!(
                "--tenant {tenant} is not the tenant of .oxabl/cache.toml, {}: run outside the repository to sign in elsewhere",
                config.tenant()
            )));
        }
        return Ok(Place::Repository(Box::new(config)));
    }
    let (Some(server), Some(tenant)) = (server, &target.tenant) else {
        let missing = match (&target.server, &target.tenant) {
            (None, None) => "--server and --tenant",
            (None, Some(_)) => "--server",
            _ => "--tenant",
        };
        return Err(Failure::usage(format!(
            "no .oxabl/cache.toml here or above: run in the repository, pass --repo, or pass {missing}"
        )));
    };
    let mut named = TenantTarget::new(server, tenant)?.with_program(PROGRAM);
    if let Some(dir) = context.state_dir() {
        named = named.with_state_dir(dir.to_path_buf());
    }
    if let Some(ca) = context.ca_file() {
        named = named.with_ca_file(ca.to_path_buf());
    }
    Ok(Place::Named(Box::new(named)))
}

/// Shows the person a code, waits for the approval and stores the session.
pub async fn run(context: &Context, args: LoginArgs) -> Result<(), Failure> {
    let issuer = args.issuer.as_deref();
    let client_id = args.client_id.as_deref();
    let login = match place(context, &args.target)? {
        Place::Repository(config) => DeviceLogin::for_repo(&config, issuer, client_id).await,
        Place::Named(target) => DeviceLogin::for_tenant(&target, issuer, client_id).await,
    }
    .map_err(login_failure)?;
    for notice in login.notices() {
        eprintln!("note: {notice}");
    }
    let challenge = login.begin().await.map_err(login_failure)?;
    eprintln!(
        "Open {} and enter the code {}",
        challenge.verification_uri, challenge.user_code
    );
    if let Some(complete) = &challenge.verification_uri_complete {
        eprintln!("or open {complete}");
    }
    let session = login.finish(&challenge).await.map_err(login_failure)?;
    if context.json {
        print_json(&json!({"logged_in": true, "expires_at": session.expires_at}));
    } else {
        println!(
            "logged in; the session expires at unix time {}",
            session.expires_at
        );
    }
    Ok(())
}

/// Revokes the stored session and deletes its file.
pub async fn run_logout(context: &Context, args: LogoutArgs) -> Result<(), Failure> {
    let outcome: Logout = match place(context, &args.target)? {
        Place::Repository(config) => logout(&config).await,
        Place::Named(target) => logout_tenant(&target).await,
    }
    .map_err(login_failure)?;
    if context.json {
        print_json(&json!({"removed": outcome.removed, "revoked": outcome.revoked}));
    } else if !outcome.removed {
        println!("no stored session");
    } else if outcome.revoked {
        println!("logged out; the session is revoked");
    } else {
        println!("the stored session is deleted");
    }
    if outcome.removed && !outcome.revoked {
        return Err(Failure::refused(
            "the server could not confirm the revocation: the session stays valid there until it expires",
        ));
    }
    Ok(())
}
