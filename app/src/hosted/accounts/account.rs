//! `GET, PUT /account`: the account's page (profile, password, linked providers, organizations)
//! and its name. The IdP wizard and the account's deletion come later and add their panels here.

use laravel::inertia::{self, Page, props};
use laravel::model::update;
use laravel::prelude::*;
use serde::Serialize;

use super::{recent, social};
use crate::hosted::organizations::list::rows_of;
use crate::models::{SocialAccount, User};

/// A provider on the account page: linked or not, and whether the service offers it now.
#[derive(Serialize)]
struct ProviderRow {
    id: &'static str,
    label: &'static str,
    linked: bool,
    offered: bool,
}

pub async fn show(Authenticated(user): Authenticated<User>, session: Session) -> laravel::Result<Page> {
    let linked = SocialAccount::query()
        .filter(SocialAccount::user_id.eq(user.id))
        .get()
        .await?;
    let providers: Vec<ProviderRow> = social::PROVIDERS
        .into_iter()
        .map(|known| ProviderRow {
            id: known.id,
            label: known.label,
            linked: linked.iter().any(|account| account.provider == known.id),
            offered: known.is_offered(),
        })
        .filter(|row| row.linked || row.offered)
        .collect();

    Ok(inertia::render(
        "Account",
        props! {
            account => props! {
                name => &user.name,
                email => &user.email,
                has_password => user.has_password(),
                two_factor => user.has_two_factor(),
            },
            providers => providers,
            recently_confirmed => recent::is_recent(&session, &user),
            organizations => rows_of(&user).await?,
        },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct Profile {
    #[validate(required, max_length(255))]
    name: String,
}

pub async fn update(
    Authenticated(mut user): Authenticated<User>,
    Valid(form): Valid<Profile>,
) -> laravel::Result<Redirect> {
    update!(user { name: &form.name }).await?;

    Ok(Redirect::to("/account").with("status", "Your name is saved."))
}
