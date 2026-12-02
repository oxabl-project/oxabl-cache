//! `GET, PUT, DELETE /settings/sign-in`: the issuer and client id people sign in with, and the
//! access policies that admit them, for a tenant admin.

use laravel::inertia::{self, HttpResponse, props};
use laravel::prelude::*;
use laravel::task;
use serde::Serialize;

use crate::cache::{CacheClient, Error, NewSignIn, SignInIssuer};
use crate::http::handlers::caches::Panel;
use crate::http::member::{Member, refused};
use crate::http::sign_in::{Identity, Proof, origins, with_connect_src};

pub const SETTINGS_PATH: &str = "/settings/sign-in";

pub const NEEDS_TENANT_ADMIN: &str = "This needs a tenant admin. Your account is not one.";
const NO_PROOF: &str = "No checked sign-in pair is waiting, or it took longer than ten minutes. Check the pair again.";
const AUDIENCE_HELD: &str = "Another tenant holds this issuer and client id, or released it less than 14 days ago. \
                             Register a client of your own at the identity provider and use its client id.";
const PROOF_REFUSED: &str = "The cache server did not accept the identity provider's token as proof of this pair";

/// A one-time message about what an action did, shown above the panels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notice {
    kind: NoticeKind,
    message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum NoticeKind {
    Ok,
    Error,
}

impl Notice {
    pub fn ok(message: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Ok,
            message: message.into(),
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Error,
            message: message.into(),
        }
    }

    /// The words for a call the server refused. A 401 ends the member's session instead.
    pub fn refused(error: Error) -> laravel::Result<Self> {
        match error {
            Error::Unauthenticated => Err(refused(error)),
            Error::Refused(refusal) if refusal.status == 403 => Ok(Self::error(NEEDS_TENANT_ADMIN)),
            Error::Refused(refusal) if matches!(refusal.status, 400 | 404 | 409 | 422) => Ok(Self::error(format!(
                "The cache server refused it: {}.",
                refusal.message
            ))),
            error => {
                tracing::warn!(%error, "a sign-in settings call failed");
                Ok(Self::error(format!(
                    "The change did not reach the cache server: {error}."
                )))
            }
        }
    }
}

/// Shows the notice on the settings page, after a full page load: the page's `connect-src` names
/// the tenant's issuers, which a client-side visit from another page would not carry.
pub fn back_to_settings(notice: Notice) -> laravel::Result<HttpResponse> {
    inertia::flash("notice", notice)?;

    inertia::location(SETTINGS_PATH)
}

#[derive(Serialize)]
struct CacheChoice {
    id: String,
    display_name: String,
}

#[derive(Serialize)]
struct WaitingProof<'a> {
    issuer: &'a str,
    client_id: &'a str,
    identity: &'a Identity,
}

fn panel<T>(result: Result<T, Error>) -> laravel::Result<Panel<T>> {
    match result {
        Ok(value) => Ok(Panel::Ready { value }),
        Err(Error::Unauthenticated) => Err(refused(Error::Unauthenticated)),
        Err(error) => Ok(Panel::Failed {
            message: error.to_string(),
        }),
    }
}

/// The settings page. Its panels are fetched together and rendered once. The page may reach every
/// issuer registered for the tenant, where a check of a new pair starts, and the token endpoint
/// and key set of the current sign-in issuer.
pub async fn show(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    session: Session,
    request: Request,
) -> laravel::Result<Response> {
    if request.header("x-inertia").is_some() {
        return Ok(Response::new(inertia::location(SETTINGS_PATH)?));
    }
    let me = match client.me(&member.token).await {
        Ok(me) => me,
        Err(Error::Unauthenticated) => return Err(refused(Error::Unauthenticated)),
        Err(error) => {
            tracing::warn!(%error, "the member could not be read for the sign-in settings");
            return Err(laravel::abort_with(502, "The cache server could not say who you are."));
        }
    };
    if !me.tenant_admin {
        return Err(laravel::abort_with(403, NEEDS_TENANT_ADMIN));
    }

    let (sign_in, issuers, policies, login) = task::join!(
        client.sign_in(&member.token),
        client.issuers(&member.token),
        client.access_policies(&member.token),
        client.login_config(Some(&me.tenant)),
    );
    let sign_in: Result<Option<SignInIssuer>, Error> = match sign_in {
        Err(error) if error.is_not_found() => Ok(None),
        other => other.map(Some),
    };
    let mut reachable: Vec<&str> = Vec::new();
    if let Ok(issuers) = &issuers {
        reachable.extend(issuers.iter().map(|issuer| issuer.issuer.as_str()));
    }
    if let Ok(login) = &login {
        reachable.extend(
            [login.token_endpoint_origin.as_deref(), login.jwks_uri_origin.as_deref()]
                .into_iter()
                .flatten(),
        );
    }
    let connect_src = origins(reachable);
    let caches: Vec<CacheChoice> = me
        .caches
        .into_iter()
        .map(|cache| CacheChoice {
            id: cache.id.to_string(),
            display_name: cache.display_name,
        })
        .collect();
    let proof = Proof::peek(&session);
    let proof = proof.as_ref().map(|proof| WaitingProof {
        issuer: &proof.issuer,
        client_id: &proof.client_id,
        identity: &proof.identity,
    });

    let page = inertia::render(
        "SignInSettings",
        props! {
            tenant => me.tenant.to_string(),
            sign_in => panel(sign_in)?,
            issuers => panel(issuers)?,
            policies => panel(policies)?,
            caches => caches,
            proof => proof,
        },
    );

    Ok(with_connect_src(Response::new(page), connect_src))
}

/// Sets the pair the waiting proof was made for. The proof leaves the session first, so it is
/// sent once whatever the server answers.
pub async fn update(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    session: Session,
) -> laravel::Result<HttpResponse> {
    let Some(proof) = Proof::take(&session) else {
        return back_to_settings(Notice::error(NO_PROOF));
    };
    let sign_in = NewSignIn {
        issuer: proof.issuer,
        client_id: proof.client_id,
        id_token: proof.id_token,
    };

    let notice = match client.set_sign_in(&member.token, &sign_in).await {
        Ok(()) => Notice::ok(format!(
            "People now sign in with {} and the client id {}.",
            sign_in.issuer, sign_in.client_id
        )),
        Err(error) if error.is_conflict("audience_held") => Notice::error(AUDIENCE_HELD),
        Err(Error::Refused(refusal)) if refusal.status == 403 => {
            Notice::error(format!("{PROOF_REFUSED}: {}.", refusal.message))
        }
        Err(error) => Notice::refused(error)?,
    };

    back_to_settings(notice)
}

/// Clears the pair. The server keeps its client id reserved for the tenant for 14 days.
pub async fn destroy(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
) -> laravel::Result<HttpResponse> {
    let notice = match client.clear_sign_in(&member.token).await {
        Ok(()) => Notice::ok(
            "The sign-in pair is cleared. Nobody can sign in to the dashboard until a tenant admin sets one.",
        ),
        Err(error) => Notice::refused(error)?,
    };

    back_to_settings(notice)
}
