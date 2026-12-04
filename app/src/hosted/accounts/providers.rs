//! `POST, DELETE /account/providers/{provider}`: link a provider to the account, or unlink it,
//! after a recent re-authentication. The account's last way to log in stays.

use laravel::db;
use laravel::inertia;
use laravel::model::update;
use laravel::prelude::*;

use super::social::{self, Purpose};
use crate::http::handlers::sign_in_settings::Notice;
use crate::models::{SocialAccount, User};

const LAST_METHOD: &str =
    "This is the only way to log in to your account. Set a password or link another provider first.";

pub async fn store(
    Authenticated(user): Authenticated<User>,
    session: Session,
    Params(name): Params<String>,
) -> laravel::Result<Redirect> {
    let known = social::offered(&name)?;

    social::start(&session, known.provider(), Purpose::Link { user_id: user.id })
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    Params(name): Params<String>,
) -> laravel::Result<Redirect> {
    let Some(known) = social::known(&name) else {
        return Err(laravel::abort(404));
    };
    let unlinked = db::transaction(async |_| {
        // Writing the account's row first makes two unlinks of one account wait for each other.
        let mut user = User::find_or_fail(user.id).await?;
        update!(user {
            updated_at: laravel::now()
        })
        .await?;
        let linked = SocialAccount::query()
            .filter(SocialAccount::user_id.eq(user.id))
            .get()
            .await?;
        let Some(account) = linked.iter().find(|account| account.provider == known.id).cloned() else {
            return Err(laravel::abort(404));
        };
        if !user.has_password() && linked.len() == 1 {
            return Ok(false);
        }
        account.delete().await?;

        Ok(true)
    })
    .await?;

    if !unlinked {
        inertia::flash("notice", Notice::error(LAST_METHOD))?;
        return Ok(Redirect::to("/account"));
    }

    Ok(Redirect::to("/account").with("status", format!("{} is unlinked.", known.label)))
}
