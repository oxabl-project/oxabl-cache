//! `GET /console/health`: the cache server's health (`GET /admin/v1/health`, the `health` scope),
//! and in the hosted service with billing configured, the Stripe panel.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde::Serialize;

use super::{Operator, configured, refusal, stripe_health};
use crate::cache::{Provisioning, ServerHealth};
use crate::config::billing::Billing;
use crate::config::mode::AppMode;

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum ServerState {
    Ready { value: ServerHealth },
    Failed { message: String },
}

pub async fn show(_operator: Operator, provisioning: Inject<Provisioning>) -> laravel::Result<Page> {
    let hosted = laravel::config().section::<AppMode>().hosted;
    let billing = laravel::config().section::<Billing>().clone();
    let server = async {
        let admin = match configured(&provisioning) {
            Ok(admin) => admin,
            Err(message) => {
                return ServerState::Failed {
                    message: message.to_owned(),
                };
            }
        };
        match admin.health().await {
            Ok(value) => ServerState::Ready { value },
            Err(error) => {
                tracing::warn!(%error, "the console could not read the server's health");
                ServerState::Failed {
                    message: refusal(&error, "health"),
                }
            }
        }
    };
    let stripe = async {
        match hosted && billing.is_configured() {
            true => stripe_health::check(&billing, laravel::url::to("/hooks/stripe")).await,
            false => None,
        }
    };
    let (server, stripe) = tokio::join!(server, stripe);

    Ok(inertia::render(
        "ConsoleHealth",
        props! {
            hosted => hosted,
            server => server,
            billing_configured => billing.is_configured(),
            stripe => stripe,
        },
    ))
}
