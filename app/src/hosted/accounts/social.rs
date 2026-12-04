//! Sign-up and log-in through Google, GitHub or Microsoft, and the way back from linking a
//! provider or confirming with one.
//!
//! The framework's social login runs the OAuth 2.0 authorization-code flow on the server, with
//! `state` and PKCE, at endpoints fixed in its drivers. A provider is offered only when its client
//! id and secret are set. A provider's subject is bound to one account in `social_accounts`; an
//! email is never enough to reach an account that exists.

use laravel::auth::Auth;
use laravel::auth::social::{self, Provider};
use laravel::db;
use laravel::hash::PasswordHash;
use laravel::inertia;
use laravel::model::create;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use super::{account, recent};
use crate::http::handlers::sign_in_settings::Notice;
use crate::models::{SocialAccount, User};

/// A provider the service may offer, as a page lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Known {
    pub id: &'static str,
    pub label: &'static str,
}

impl Known {
    pub fn provider(self) -> Provider {
        Provider::from(self.id)
    }

    /// Whether its client id and secret are set.
    pub fn is_offered(self) -> bool {
        laravel::config().social.client(self.id).is_some()
    }
}

/// The providers in the order the pages list them.
pub const PROVIDERS: [Known; 3] = [
    Known {
        id: "google",
        label: "Google",
    },
    Known {
        id: "github",
        label: "GitHub",
    },
    Known {
        id: "microsoft",
        label: "Microsoft",
    },
];

/// The providers whose client id and secret are set.
pub fn enabled() -> Vec<Known> {
    PROVIDERS.into_iter().filter(|known| known.is_offered()).collect()
}

/// A provider the service knows by this name, whether or not it is set up.
pub fn known(name: &str) -> Option<Known> {
    PROVIDERS.into_iter().find(|known| known.id == name)
}

/// A provider that is set up, or a 404 for any other name.
pub fn offered(name: &str) -> laravel::Result<Known> {
    known(name)
        .filter(|known| known.is_offered())
        .ok_or_else(|| laravel::abort(404))
}

const INTENT: &str = "social_intent";

/// What the way back from the provider does, kept in the session with the provider's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "purpose", rename_all = "snake_case")]
pub enum Purpose {
    SignIn,
    Link { user_id: i64 },
    Confirm { user_id: i64 },
}

#[derive(Serialize, Deserialize)]
struct Intent {
    provider: String,
    purpose: Purpose,
}

/// Sends the browser to the provider. A confirmation asks Google and Microsoft to sign the
/// person in again; GitHub has no such parameter.
pub fn start(session: &Session, provider: Provider, purpose: Purpose) -> laravel::Result<Redirect> {
    session.put(
        INTENT,
        Intent {
            provider: provider.as_str().to_owned(),
            purpose,
        },
    );
    let pending = social::provider(provider.clone());
    let pending = if matches!(purpose, Purpose::Confirm { .. }) && provider != Provider::GITHUB {
        pending.with([("prompt", "login")])
    } else {
        pending
    };

    pending.redirect()
}

/// `GET /auth/{provider}/redirect`: sign-up or log-in through the provider.
pub async fn redirect(session: Session, Params(name): Params<String>) -> laravel::Result<Redirect> {
    let known = offered(&name)?;

    start(&session, known.provider(), Purpose::SignIn)
}

/// `GET /auth/{provider}/callback`. The framework checks `state` against the session (once) and
/// trades the code with the PKCE verifier; then the purpose kept at the start decides.
pub async fn callback(auth: Auth<User>, session: Session, Params(name): Params<String>) -> laravel::Result<Response> {
    let known = offered(&name)?;
    let (provider, label) = (known.provider(), known.label);
    let intent = session
        .pull::<Intent>(INTENT)
        .filter(|intent| intent.provider == provider.as_str());
    let profile = match social::user(provider.clone()).await {
        Ok(profile) => profile,
        Err(social::Error::Denied) => {
            return back(
                intent.map(|intent| intent.purpose),
                format!("You cancelled at {label}."),
            );
        }
        Err(error) => return Err(error.into()),
    };
    let Some(intent) = intent else {
        return Err(social::Error::InvalidState.into());
    };

    match intent.purpose {
        Purpose::SignIn => sign_in(&auth, &session, &profile, label).await,
        Purpose::Link { user_id } => link(&auth, &session, user_id, &profile, label).await,
        Purpose::Confirm { user_id } => confirm(&auth, &session, user_id, &profile, label).await,
    }
}

/// Back to the page the purpose started from, with an error.
fn back(purpose: Option<Purpose>, message: impl Into<String>) -> laravel::Result<Response> {
    let to = match purpose {
        Some(Purpose::Link { .. }) => "/account",
        Some(Purpose::Confirm { .. }) => "/confirm-password",
        Some(Purpose::SignIn) | None => "/log-in",
    };
    inertia::flash("notice", Notice::error(message))?;

    Ok(Redirect::to(to).into_response())
}

async fn binding(provider: &Provider, subject: &str) -> laravel::Result<Option<SocialAccount>> {
    SocialAccount::first_where(SocialAccount::provider.eq(provider) & SocialAccount::subject.eq(subject)).await
}

async fn sign_in(
    auth: &Auth<User>,
    session: &Session,
    profile: &social::User,
    label: &str,
) -> laravel::Result<Response> {
    if let Some(bound) = binding(&profile.provider, &profile.id).await? {
        let user = User::find_or_fail(bound.user_id).await?;
        auth.login(&user).await?;
        session.regenerate_token()?;
        return Ok(Redirect::intended(account::show, ()).into_response());
    }

    let Some(email) = profile.verified_email().map(str::to_lowercase) else {
        return back(
            Some(Purpose::SignIn),
            format!("{label} did not confirm an email address for this account. Sign up with an email and a password."),
        );
    };
    if User::first_where(User::email.eq(&email)).await?.is_some() {
        return back(
            Some(Purpose::SignIn),
            format!(
                "An account already uses {email}. Log in to it with its password, then link {label} from your account page."
            ),
        );
    }

    let name = profile
        .name
        .clone()
        .or_else(|| profile.nickname.clone())
        .unwrap_or_else(|| email.clone());
    let user = db::transaction(async |_| {
        let user = create!(User {
            name: &name,
            email: &email,
            email_verified_at: laravel::now(),
            password: None::<PasswordHash>,
        })
        .await?;
        create!(SocialAccount {
            user_id: user.id,
            provider: &profile.provider,
            subject: &profile.id,
        })
        .await?;

        Ok(user)
    })
    .await?;
    auth.login(&user).await?;
    session.regenerate_token()?;

    Ok(Redirect::to("/account").into_response())
}

/// The account that started a link or a confirmation, if it is still the one logged in.
async fn starter(auth: &Auth<User>, user_id: i64) -> laravel::Result<Option<User>> {
    Ok(auth.user().await?.filter(|user| user.id == user_id))
}

async fn link(
    auth: &Auth<User>,
    session: &Session,
    user_id: i64,
    profile: &social::User,
    label: &str,
) -> laravel::Result<Response> {
    let Some(user) = starter(auth, user_id).await? else {
        return Err(social::Error::InvalidState.into());
    };
    if !recent::is_recent(session, &user) {
        return back(
            Some(Purpose::Link { user_id }),
            "Confirm it is you again, then link the provider.",
        );
    }

    match binding(&profile.provider, &profile.id).await? {
        Some(bound) if bound.user_id == user.id => {}
        Some(_) => {
            return back(
                Some(Purpose::Link { user_id }),
                format!("This {label} account is linked to another account."),
            );
        }
        None => {
            let other = SocialAccount::first_where(
                SocialAccount::user_id.eq(user.id) & SocialAccount::provider.eq(&profile.provider),
            )
            .await?;
            if other.is_some() {
                return back(
                    Some(Purpose::Link { user_id }),
                    format!("Another {label} account is linked to yours. Unlink it first."),
                );
            }
            create!(SocialAccount {
                user_id: user.id,
                provider: &profile.provider,
                subject: &profile.id,
            })
            .await?;
        }
    }

    Ok(Redirect::to("/account")
        .with("status", format!("{label} is linked. You can log in with it."))
        .into_response())
}

async fn confirm(
    auth: &Auth<User>,
    session: &Session,
    user_id: i64,
    profile: &social::User,
    label: &str,
) -> laravel::Result<Response> {
    let Some(user) = starter(auth, user_id).await? else {
        return Err(social::Error::InvalidState.into());
    };
    let bound = binding(&profile.provider, &profile.id).await?;
    if bound.is_none_or(|bound| bound.user_id != user.id) {
        return back(
            Some(Purpose::Confirm { user_id }),
            format!("That {label} account is not linked to yours."),
        );
    }
    recent::confirm(session, &user);

    Ok(Redirect::to(recent::take_return_to(session)).into_response())
}
