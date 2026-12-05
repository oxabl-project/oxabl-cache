//! `PUT /settings/sign-in/clients/{flow}` and `DELETE /settings/sign-in/clients/{flow}`: the device
//! and loopback flows' own client ids, for a tenant admin.
//!
//! The browser cannot get a token for a device or loopback client, so the app names the id without
//! a proof: the server keeps it pending until the admin's first `oxabl-cache login` (device) or
//! `oxabl-cache join` (loopback) with it. A secret typed here goes to the server once and is kept
//! nowhere.

use laravel::inertia::HttpResponse;
use laravel::prelude::*;
use laravel::routing::Params;

use crate::cache::{CacheClient, ClientSecret, Error, Flow, FlowSet, NewFlowClient, SecretChange};
use crate::hosted::identity_provider::rules;
use crate::http::handlers::sign_in_settings::{Notice, back_to_settings};
use crate::http::member::Member;

/// The form fields that hold a client secret. They are never flashed as old input.
pub const SECRET_FIELDS: [&str; 3] = ["client_secret", "device_client_secret", "loopback_client_secret"];

const AUDIENCE_HELD: &str = "Another tenant holds this client id, or released it less than 14 days ago. Register a \
                             client of your own at the identity provider and use its client id.";
const SECRET_AND_REMOVE: &str = "Type a new secret or remove the secret, not both.";
const NO_FLOW: &str = "The flow is device or loopback.";

/// The route's `{flow}`, by name, since an organization's address has `{org}` before it.
#[derive(serde::Deserialize)]
pub struct FlowAddress {
    flow: String,
}

#[laravel::input]
#[validate(anyone)]
pub struct FlowClientForm {
    #[validate(max_length(512))]
    pub client_id: Option<String>,
    /// The installed-app secret of the client; empty keeps the stored one for the same id.
    pub client_secret: Option<String>,
    /// Removes the stored secret.
    pub remove_secret: Option<bool>,
}

fn flow_of(text: &str) -> Option<Flow> {
    text.parse().ok()
}

/// The words for a flow, as the page names it.
fn flow_name(flow: Flow) -> &'static str {
    match flow {
        Flow::Device => "CLI sign-in (device) client id",
        Flow::Loopback => "join (loopback) client id",
    }
}

/// The command whose first sign-in proves the flow's id.
fn first_command(flow: Flow) -> &'static str {
    match flow {
        Flow::Device => "oxabl-cache login",
        Flow::Loopback => "oxabl-cache join",
    }
}

impl FlowClientForm {
    fn checked(self) -> Result<NewFlowClient, &'static str> {
        let client_id = self.client_id.unwrap_or_default().trim().to_owned();
        if let Some(reason) = rules::client_id_refusal(&client_id) {
            return Err(reason);
        }
        let secret = self.client_secret.filter(|secret| !secret.is_empty());
        let secret = match (secret, self.remove_secret.unwrap_or(false)) {
            (Some(_), true) => return Err(SECRET_AND_REMOVE),
            (Some(secret), false) => match rules::client_secret_refusal(&secret) {
                Some(reason) => return Err(reason),
                None => SecretChange::Set(ClientSecret::new(secret)),
            },
            (None, true) => SecretChange::Remove,
            (None, false) => SecretChange::Keep,
        };

        Ok(NewFlowClient { client_id, secret })
    }
}

/// Names the flow's own client id. The server keeps a new id pending until the admin's first
/// sign-in with it; the same id with only a new secret, or an id the tenant holds already, is
/// taken at once.
pub async fn update(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    Params(FlowAddress { flow }): Params<FlowAddress>,
    Valid(form): Valid<FlowClientForm>,
) -> laravel::Result<HttpResponse> {
    let Some(flow) = flow_of(&flow) else {
        return back_to_settings(&member.place, Notice::error(NO_FLOW));
    };
    let wanted = match form.checked() {
        Ok(wanted) => wanted,
        Err(reason) => return back_to_settings(&member.place, Notice::error(reason)),
    };

    let notice = match client.set_flow_client(&member.token, flow, &wanted).await {
        Ok(FlowSet::Pending { .. }) => Notice::ok(format!(
            "The {} {} waits for your first {} with it, within 24 hours. Only your own sign-in \
             proves it; until then the server does not accept it.",
            flow_name(flow),
            wanted.client_id,
            first_command(flow),
        )),
        Ok(FlowSet::Done) => Notice::ok(format!("The {} is {}.", flow_name(flow), wanted.client_id)),
        Err(error) if error.is_conflict("audience_held") => Notice::error(AUDIENCE_HELD),
        Err(Error::Refused(refusal)) if refusal.status == 403 => Notice::error(format!(
            "The cache server did not let this account name a client id without a proof: {}.",
            refusal.message
        )),
        Err(error) => Notice::refused(error)?,
    };

    back_to_settings(&member.place, notice)
}

/// Clears the flow's own client id: the flow uses the sign-in's client id again. The server keeps
/// the cleared id reserved for the tenant for 14 days.
pub async fn destroy(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    Params(FlowAddress { flow }): Params<FlowAddress>,
) -> laravel::Result<HttpResponse> {
    let Some(flow) = flow_of(&flow) else {
        return back_to_settings(&member.place, Notice::error(NO_FLOW));
    };

    let notice = match client.clear_flow_client(&member.token, flow).await {
        Ok(()) => Notice::ok(format!(
            "The {} is cleared: that flow uses the sign-in's client id again.",
            flow_name(flow)
        )),
        Err(error) => Notice::refused(error)?,
    };

    back_to_settings(&member.place, notice)
}
