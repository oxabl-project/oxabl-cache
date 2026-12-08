//! `GET, PUT, DELETE /settings/sign-in`: the issuer and client id people sign in with, and the
//! access policies that admit them, for a tenant admin.

use laravel::inertia::{self, HttpResponse, props};
use laravel::prelude::*;
use laravel::task;
use serde::Serialize;

use crate::cache::{CacheClient, Error, NewSignIn, SignInIssuer};
use crate::http::handlers::caches::Panel;
use crate::http::member::{Member, Place, refused};
use crate::http::sign_in::{Identity, Proof, issuer_origins, origins, with_connect_src};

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
pub fn back_to_settings(place: &Place, notice: Notice) -> laravel::Result<HttpResponse> {
    inertia::flash("notice", notice)?;

    inertia::location(place.path(SETTINGS_PATH))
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
/// issuer registered for the tenant, where a check of a new pair starts, with the token endpoint
/// and key set the server names for each.
pub async fn show(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    session: Session,
    request: Request,
) -> laravel::Result<Response> {
    if request.header("x-inertia").is_some() {
        return Ok(Response::new(inertia::location(member.place.path(SETTINGS_PATH))?));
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
        // The page's sign-in link comes back here.
        Member::return_after_sign_in(&session, &member.place, SETTINGS_PATH);
        // At the root the sign-in needs the tenant the member's address named.
        let tenant = member
            .tenant_in_address
            .as_ref()
            .filter(|_| member.place == Place::Root)
            .map(ToString::to_string);

        return Ok(Response::new(inertia::render(
            "SignInSettingsDenied",
            props! { tenant => tenant },
        )));
    }

    let (sign_in, issuers, policies) = task::join!(
        client.sign_in(&member.token),
        client.issuers(&member.token),
        client.access_policies(&member.token),
    );
    let sign_in: Result<Option<SignInIssuer>, Error> = match sign_in {
        Err(error) if error.is_not_found() => Ok(None),
        other => other.map(Some),
    };
    let reachable: Vec<String> = issuers.iter().flatten().flat_map(issuer_origins).collect();
    let connect_src = origins(reachable.iter().map(String::as_str));
    let caches: Vec<CacheChoice> = me
        .caches
        .into_iter()
        .map(|cache| CacheChoice {
            id: cache.id.to_string(),
            display_name: cache.display_name,
        })
        .collect();
    let proof = Proof::peek(&session, &member.place);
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
    let Some(proof) = Proof::take(&session, &member.place) else {
        return back_to_settings(&member.place, Notice::error(NO_PROOF));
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

    back_to_settings(&member.place, notice)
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

    back_to_settings(&member.place, notice)
}
