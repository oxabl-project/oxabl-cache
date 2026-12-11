use oxabl_cache_client::{
    Config, DeviceLogin, IssuerSource, Logout, SignInNotice, TenantTarget, logout, logout_tenant,
};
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
    Named(Box<TenantTarget>, ServerSource),
}

/// Where the server of a session without a repository came from.
#[derive(Clone, Copy)]
enum ServerSource {
    Flag,
    Environment,
}

fn trimmed(url: &Url) -> &str {
    url.as_str().trim_end_matches('/')
}

const SERVER_VARIABLE: &str = "OXABL_CACHE_SERVER";

/// `OXABL_CACHE_SERVER`; empty is unset.
fn environment_server() -> Result<Option<Url>, Failure> {
    std::env::var(SERVER_VARIABLE)
        .ok()
        .filter(|text| !text.is_empty())
        .map(|text| {
            Url::parse(&text).map_err(|_| Failure::usage(format!("{SERVER_VARIABLE} is not a URL")))
        })
        .transpose()
}

/// A repository's file names the tenant and the server, and a flag may only repeat them:
/// the repository's commands read the session of that tenant at that server. When
/// `OXABL_CACHE_SERVER` replaces the file's server, every repository command talks to that
/// server, so its session is stored and revoked there; a note says so. Without a repository,
/// `--server` (else `OXABL_CACHE_SERVER`) and `--tenant` name the tenant, and neither has a
/// default.
fn place(context: &Context, target: &SessionTarget) -> Result<Place, Failure> {
    let flag = target
        .server
        .as_deref()
        .map(|text| Url::parse(text).map_err(|_| Failure::usage("--server is not a URL")))
        .transpose()?;
    if let Some(config) = context.session_config_if_pinned()? {
        let file = config.repo_server().clone();
        if let Some(tenant) = &target.tenant
            && *tenant != config.tenant()
        {
            return Err(Failure::usage(format!(
                "--tenant {tenant} is not the tenant of .oxabl/cache.toml, {}: run outside the repository to sign in elsewhere",
                config.tenant()
            )));
        }
        let config = match flag {
            Some(server) if trimmed(&server) != trimmed(&file) => {
                return Err(Failure::usage(format!(
                    "--server {} is not the server of .oxabl/cache.toml, {}: run outside the repository to sign in elsewhere",
                    trimmed(&server),
                    trimmed(&file)
                )));
            }
            Some(server) => config.with_server(server),
            None => config,
        };
        if trimmed(config.server()) != trimmed(&file) {
            eprintln!(
                "note: {SERVER_VARIABLE} replaces the server of .oxabl/cache.toml, {}, with {}: the session is for {}, which the repository's commands use while the variable is set",
                trimmed(&file),
                trimmed(config.server()),
                trimmed(config.server())
            );
        }
        return Ok(Place::Repository(Box::new(config)));
    }
    let (server, source) = match flag {
        Some(server) => (Some(server), ServerSource::Flag),
        None => (environment_server()?, ServerSource::Environment),
    };
    let (Some(server), Some(tenant)) = (server, &target.tenant) else {
        let missing = match (server_named(target)?, &target.tenant) {
            (false, None) => "--server and --tenant",
            (false, Some(_)) => "--server",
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
    Ok(Place::Named(Box::new(named), source))
}

fn server_named(target: &SessionTarget) -> Result<bool, Failure> {
    Ok(target.server.is_some() || environment_server()?.is_some())
}

/// The note of a sign-in without a repository: who receives the ID token and why the person
/// should check the address, and where the server and the issuer came from.
fn no_repository_note(
    server: &str,
    issuer: &str,
    from: ServerSource,
    issuer_source: IssuerSource,
) -> String {
    let server_from = match from {
        ServerSource::Flag => "--server".to_owned(),
        ServerSource::Environment => SERVER_VARIABLE.to_owned(),
    };
    let issuer_from = match issuer_source {
        IssuerSource::Argument => "--issuer".to_owned(),
        IssuerSource::Server => format!("the login-config of {server}"),
    };
    format!(
        "no .oxabl/cache.toml names this server: the ID token goes to {server} (from {server_from}), signed by the issuer {issuer} (from {issuer_from}). Whoever runs {server} can use the token at any cache server that trusts this issuer, so check the address"
    )
}

/// Shows the person a code, waits for the approval and stores the session.
pub async fn run(context: &Context, args: LoginArgs) -> Result<(), Failure> {
    let issuer = args.issuer.as_deref();
    let client_id = args.client_id.as_deref();
    let (login, source) = match place(context, &args.target)? {
        Place::Repository(config) => (
            DeviceLogin::for_repo(&config, issuer, client_id).await,
            None,
        ),
        Place::Named(target, source) => (
            DeviceLogin::for_tenant(&target, issuer, client_id).await,
            Some(source),
        ),
    };
    let login = login.map_err(login_failure)?;
    for notice in login.notices() {
        match (notice, source) {
            (
                SignInNotice::NoRepository {
                    server,
                    issuer,
                    issuer_source,
                },
                Some(source),
            ) => eprintln!(
                "note: {}",
                no_repository_note(server, issuer, source, *issuer_source)
            ),
            _ => eprintln!("note: {notice}"),
        }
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
        Place::Named(target, _) => logout_tenant(&target).await,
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
