//! `GET /caches/{cache}`: one cache, and what the signed-in member may see of it.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::routing::Params;
use laravel::task;
use serde::Serialize;

use crate::cache::{
    ApiToken, CacheClient, CacheId, CacheInfo, CacheToml, Error, Grant, Issuer, Login, LoginConfig, Me, OwnerKey,
    PrincipalGrant, Quota, StoredVault, User, WorkloadPolicy,
};
use crate::config::mode::{AppMode, ServerUrl};
use crate::http::handlers::caches::Panel;
use crate::http::handlers::owner::CacheAddress;
use crate::http::member::{Member, refused};
use crate::http::sign_in::{login_origins, with_connect_src};

const CACHE_ADMIN: &str = "cache:admin";

/// What the connection and quota panels show, and what the member's scopes allow on this page.
#[derive(Serialize)]
struct Overview {
    /// `CACHE_SERVER_PUBLIC_URL`: the address people's clients reach.
    server: String,
    tenant: String,
    principal: String,
    id: CacheId,
    display_name: String,
    epoch: u64,
    roster_version: u64,
    dictionary_version: u64,
    store_kind: String,
    quota: Quota,
    /// Unix seconds, so a token's expiry reads the same on every panel.
    now: i64,
    /// Whether the member may register an owner key, which a new owner needs.
    tenant_admin: bool,
}

/// The tenant's sign-in issuer and the client id its join tokens carry (the loopback flow's), which
/// a new owner vault pins and an unlocked one is compared with. `None` when the tenant has none.
#[derive(Serialize)]
struct SignInView {
    issuer: String,
    client_id: String,
}

#[derive(Serialize)]
struct OwnerKeyRow {
    /// `ed25519:` and unpadded base64: the spelling of `.oxabl/cache.toml`.
    text: String,
    hex: String,
}

#[derive(Serialize)]
struct CacheTomlView {
    /// `None` when the cache has no owner key, which no client can trust.
    text: Option<String>,
    /// The same file without its `[login]` table, for clients older than 0.4.0, which refuse
    /// the table; `None` when `text` has no table.
    text_without_login: Option<String>,
    /// The first `oxabl-cache-client` release that reads the file with its `[login]` table.
    min_client: &'static str,
    /// The cache has no roster yet, so the file pins the first roster's version.
    roster_pending: bool,
}

/// The sealed vault stays on the server: the page knows only that one exists.
#[derive(Serialize)]
struct VaultView {
    version: u64,
    updated_at: u64,
}

#[derive(Serialize)]
struct TokenRow {
    id: String,
    name: String,
    principal: String,
    grants: String,
    expires_at: u64,
    revoked_at: Option<u64>,
}

#[derive(Serialize)]
struct UserRow {
    label: String,
    issuer: String,
    subject: String,
    /// `None` when the grants could not be read.
    access: Option<String>,
    disabled_at: Option<u64>,
}

#[derive(Serialize)]
struct GrantRow {
    principal: String,
    covers: String,
    scopes: String,
}

#[derive(Serialize)]
struct PolicyRow {
    name: String,
    issuer: String,
    claims: String,
    grants: String,
}

/// The panels only a tenant admin can read. A panel is `None` when the member's scopes do not
/// allow its call, so the call is not made.
struct TenantResults {
    owner_keys: Result<Vec<OwnerKey>, Error>,
    tokens: Result<Vec<ApiToken>, Error>,
    users: Result<Vec<User>, Error>,
    grants: Result<Vec<PrincipalGrant>, Error>,
    issuers: Result<Vec<Issuer>, Error>,
    policies: Result<Vec<WorkloadPolicy>, Error>,
}

struct OwnerResults {
    vault: Result<Option<StoredVault>, Error>,
    join_requests: Result<usize, Error>,
}

/// The page is fetched in two steps and rendered once. First `me`, the cache and the login
/// configuration; then, from the member's scopes, the calls they allow, all at once. A 401 from any
/// call ends the session; a call that failed otherwise leaves its panel with its message.
///
/// The page may reach the tenant's sign-in issuer, its token endpoint and its key set, where an
/// unlocked owner key reads the keys that sign join requests. A visit from another page is a full
/// page load, so the page's policy follows.
pub async fn show(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    Params(CacheAddress { cache: address }): Params<CacheAddress>,
    request: Request,
) -> laravel::Result<Response> {
    let Ok(id) = address.parse::<CacheId>() else {
        return Err(not_found());
    };
    if request.header("x-inertia").is_some() {
        return Ok(Response::new(inertia::location(
            member.place.path(&format!("/caches/{id}")),
        )?));
    }
    let (me, info, login) = task::join!(
        client.me(&member.token),
        client.cache(&member.token, &id),
        login_config(&client, &member)
    );
    let info = match info {
        Err(error) if error.is_not_found() => return Err(not_found()),
        other => other,
    };
    let connect_src = match &login {
        Ok(Some(config)) => login_origins(config),
        _ => Vec::new(),
    };
    let sign_in = Panel::from_result(login.clone().map(|config| {
        config.map(|config| SignInView {
            client_id: config.loopback_client_id().to_owned(),
            issuer: config.issuer,
        })
    }))
    .map_err(refused)?;
    let (me, info) = match (me, info) {
        (Ok(me), Ok(info)) => (me, info),
        (me, info) => {
            let failure = me.err().or(info.err()).expect("one of the two failed");
            let overview = Panel::<Overview>::from_result(Err(failure)).map_err(refused)?;
            let page = render(overview, Panels::default(), sign_in, &connect_src);

            return Ok(with_connect_src(Response::new(page), connect_src));
        }
    };
    let server = public_server()?;

    let tenant_admin = me.tenant_admin;
    let cache_admin = holds_cache_admin(&me, &info.id);
    let (tenant, owner) = task::join!(
        tenant_results(&client, &member, &info.id, tenant_admin),
        owner_results(&client, &member, &info.id, cache_admin)
    );
    let (tenant, owner) = (tenant.map_err(refused)?, owner.map_err(refused)?);

    let panels = Panels::build(&me, &info, login, tenant, owner, &server).map_err(refused)?;
    let overview = Overview {
        server: server.to_string(),
        tenant: me.tenant.to_string(),
        principal: me.principal.clone(),
        id: info.id.clone(),
        display_name: info.display_name.clone(),
        epoch: info.epoch,
        roster_version: info.roster_version,
        dictionary_version: info.dictionary_version,
        store_kind: info.store.kind.clone(),
        quota: info.quota,
        now: laravel::now().timestamp().as_second(),
        tenant_admin,
    };
    let page = render(Panel::Ready { value: overview }, panels, sign_in, &connect_src);

    Ok(with_connect_src(Response::new(page), connect_src))
}

/// The address people's clients reach, which is also the app's own server address unless the
/// environment says otherwise.
fn public_server() -> laravel::Result<ServerUrl> {
    laravel::config()
        .section::<AppMode>()
        .cache_server_public_url
        .clone()
        .ok_or_else(|| laravel::Error::msg("CACHE_SERVER_PUBLIC_URL is not set: the file has no address to name"))
}

/// The page of the server's 404: no cache of this name is visible to the member.
fn not_found() -> laravel::Error {
    laravel::abort(404)
}

fn holds_cache_admin(me: &Me, cache: &CacheId) -> bool {
    me.caches
        .iter()
        .any(|held| held.id == *cache && held.scopes.iter().any(|scope| scope == CACHE_ADMIN))
}

/// The tenant's sign-in pair, or `None` when it has none (404). A single-tenant server is asked
/// without a tenant, as the sign-in asked.
async fn login_config(client: &CacheClient, member: &Member) -> Result<Option<LoginConfig>, Error> {
    match client.login_config(member.tenant_in_address.as_ref()).await {
        Ok(config) => Ok(Some(config)),
        Err(error) if error.is_not_found() => Ok(None),
        Err(error) => Err(error),
    }
}

async fn tenant_results(
    client: &CacheClient,
    member: &Member,
    cache: &CacheId,
    tenant_admin: bool,
) -> Result<Option<TenantResults>, Error> {
    if !tenant_admin {
        return Ok(None);
    }
    let token = &member.token;
    let (owner_keys, tokens, users, grants, issuers, policies) = task::join!(
        client.owner_keys(token, cache),
        client.tokens(token),
        client.users(token),
        client.grants(token),
        client.issuers(token),
        client.workload_policies(token)
    );
    let results = TenantResults {
        owner_keys,
        tokens,
        users,
        grants,
        issuers,
        policies,
    };
    results.session_holds()?;

    Ok(Some(results))
}

impl TenantResults {
    fn session_holds(&self) -> Result<(), Error> {
        [
            self.owner_keys.as_ref().err(),
            self.tokens.as_ref().err(),
            self.users.as_ref().err(),
            self.grants.as_ref().err(),
            self.issuers.as_ref().err(),
            self.policies.as_ref().err(),
        ]
        .into_iter()
        .flatten()
        .find(|error| matches!(error, Error::Unauthenticated))
        .map_or(Ok(()), |error| Err(error.clone()))
    }
}

async fn owner_results(
    client: &CacheClient,
    member: &Member,
    cache: &CacheId,
    cache_admin: bool,
) -> Result<Option<OwnerResults>, Error> {
    if !cache_admin {
        return Ok(None);
    }
    let (vault, join_requests) = task::join!(
        client.vault(&member.token, cache),
        client.join_requests(&member.token, cache)
    );
    // A cache with no vault yet answers 404, which is a state of the cache and not a failure.
    let vault = match vault {
        Err(error) if error.is_not_found() => Ok(None),
        other => other.map(Some),
    };
    let results = OwnerResults {
        vault,
        join_requests: join_requests.map(|batch| batch.requests.len()),
    };
    for error in [results.vault.as_ref().err(), results.join_requests.as_ref().err()]
        .into_iter()
        .flatten()
    {
        if matches!(error, Error::Unauthenticated) {
            return Err(error.clone());
        }
    }

    Ok(Some(results))
}

/// Every panel of the page, in the shape its component reads.
#[derive(Default, Serialize)]
struct Panels {
    owner_keys: Option<Panel<Vec<OwnerKeyRow>>>,
    cache_toml: Option<Panel<CacheTomlView>>,
    vault: Option<Panel<Option<VaultView>>>,
    join_requests: Option<Panel<usize>>,
    tokens: Option<Panel<Vec<TokenRow>>>,
    users: Option<Panel<Vec<UserRow>>>,
    grants: Option<Panel<Vec<GrantRow>>>,
    issuers: Option<Panel<Vec<Issuer>>>,
    policies: Option<Panel<Vec<PolicyRow>>>,
}

impl Panels {
    fn build(
        me: &Me,
        info: &CacheInfo,
        login: Result<Option<LoginConfig>, Error>,
        tenant: Option<TenantResults>,
        owner: Option<OwnerResults>,
        server: &ServerUrl,
    ) -> Result<Self, Error> {
        let here = &info.id;
        let mut panels = Self::default();
        if let Some(owner) = owner {
            panels.vault = Some(Panel::from_result(owner.vault.map(|vault| {
                vault.map(|vault| VaultView {
                    version: vault.version,
                    updated_at: vault.updated_at,
                })
            }))?);
            panels.join_requests = Some(Panel::from_result(owner.join_requests)?);
        }
        let Some(tenant) = tenant else {
            return Ok(panels);
        };

        let file = match (&tenant.owner_keys, &login) {
            (Ok(keys), Ok(login)) => Ok(cache_toml(me, info, keys, login.as_ref(), server)),
            (Err(error), _) | (_, Err(error)) => Err(error.clone()),
        };
        panels.cache_toml = Some(Panel::from_result(file)?);
        panels.owner_keys = Some(Panel::from_result(tenant.owner_keys.map(|keys| {
            keys.iter()
                .map(|key| OwnerKeyRow {
                    text: key.to_cache_toml(),
                    hex: key.to_hex(),
                })
                .collect()
        }))?);
        panels.tokens = Some(Panel::from_result(tenant.tokens.map(|tokens| {
            tokens
                .into_iter()
                .filter(|token| token.grants.iter().any(|grant| touches(grant.cache.as_ref(), here)))
                .map(|token| TokenRow {
                    grants: grants_text(&token.grants, here),
                    id: token.id,
                    name: token.name,
                    principal: token.principal,
                    expires_at: token.expires_at,
                    revoked_at: token.revoked_at,
                })
                .collect()
        }))?);
        panels.users = Some(Panel::from_result(tenant.users.as_ref().map_err(Clone::clone).map(
            |users| {
                users
                    .iter()
                    .map(|user| UserRow {
                        label: if user.label.is_empty() {
                            user.subject.clone()
                        } else {
                            user.label.clone()
                        },
                        issuer: user.issuer.clone(),
                        subject: user.subject.clone(),
                        access: tenant
                            .grants
                            .as_ref()
                            .ok()
                            .map(|grants| access_here(grants, &user.id, here)),
                        disabled_at: user.disabled_at,
                    })
                    .collect()
            },
        ))?);
        panels.grants = Some(Panel::from_result(tenant.grants.map(|grants| {
            let users = tenant.users.as_ref().ok();
            grants
                .into_iter()
                .filter(|grant| touches(grant.cache.as_ref(), here))
                .map(|grant| GrantRow {
                    principal: users
                        .and_then(|users| users.iter().find(|user| user.id == grant.principal))
                        .map_or(grant.principal.clone(), |user| user.label.clone()),
                    covers: target(grant.cache.as_ref(), here),
                    scopes: grant.scopes.join(", "),
                })
                .collect()
        }))?);
        panels.issuers = Some(Panel::from_result(tenant.issuers)?);
        panels.policies = Some(Panel::from_result(tenant.policies.map(|policies| {
            policies
                .into_iter()
                .filter(|policy| policy.grants.iter().any(|grant| touches(grant.cache.as_ref(), here)))
                .map(|policy| PolicyRow {
                    grants: grants_text(&policy.grants, here),
                    name: policy.name,
                    issuer: policy.issuer,
                    claims: policy.claims.join(", "),
                })
                .collect()
        }))?);

        Ok(panels)
    }
}

/// The file with the sign-in pair of the tenant, as `oxabl-cache` reads it.
fn cache_toml(
    me: &Me,
    info: &CacheInfo,
    keys: &[OwnerKey],
    login: Option<&LoginConfig>,
    server: &ServerUrl,
) -> CacheTomlView {
    let file = CacheToml {
        server,
        tenant: &me.tenant,
        cache: &info.id,
        owner_keys: keys,
        roster_version: info.roster_version,
        login: login.map(Login::of),
    };
    let text_without_login = file
        .login
        .is_some()
        .then(|| {
            CacheToml {
                login: None,
                ..file.clone()
            }
            .render()
        })
        .flatten();

    CacheTomlView {
        text: file.render(),
        text_without_login,
        min_client: file.min_client(),
        roster_pending: info.roster_version == 0,
    }
}

/// Whether a grant on `cache` covers `here`: a tenant-wide grant (`None`) and one on this cache do.
fn touches(cache: Option<&CacheId>, here: &CacheId) -> bool {
    cache.is_none_or(|cache| cache == here)
}

fn target(cache: Option<&CacheId>, here: &CacheId) -> String {
    match cache {
        None => "every cache".to_owned(),
        Some(cache) if cache == here => "this cache".to_owned(),
        Some(cache) => cache.to_string(),
    }
}

fn grants_text(grants: &[Grant], here: &CacheId) -> String {
    let visible: Vec<String> = grants
        .iter()
        .filter(|grant| touches(grant.cache.as_ref(), here))
        .map(|grant| format!("{} on {}", grant.scopes.join(", "), target(grant.cache.as_ref(), here)))
        .collect();

    if visible.is_empty() {
        "other caches only".to_owned()
    } else {
        visible.join("; ")
    }
}

fn access_here(grants: &[PrincipalGrant], principal: &str, here: &CacheId) -> String {
    let own: Vec<String> = grants
        .iter()
        .filter(|grant| grant.principal == principal && touches(grant.cache.as_ref(), here))
        .map(|grant| grant.scopes.join(", "))
        .collect();

    if own.is_empty() {
        "none".to_owned()
    } else {
        own.join("; ")
    }
}

fn render(overview: Panel<Overview>, panels: Panels, sign_in: Panel<Option<SignInView>>, reachable: &[String]) -> Page {
    let Panels {
        owner_keys,
        cache_toml,
        vault,
        join_requests,
        tokens,
        users,
        grants,
        issuers,
        policies,
    } = panels;

    inertia::render(
        "Cache",
        props! {
            overview => overview,
            owner_keys => owner_keys,
            cache_toml => cache_toml,
            vault => vault,
            join_requests => join_requests,
            tokens => tokens,
            users => users,
            grants => grants,
            issuers => issuers,
            policies => policies,
            sign_in => sign_in,
            reachable => reachable,
        },
    )
}
