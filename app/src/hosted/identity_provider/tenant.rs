//! `POST /orgs/{org}/identity-provider/tenant`: the owner confirms the identity the test sign-in
//! showed, and the app creates the organization's tenant with that proof.

use laravel::db;
use laravel::inertia::{self, HttpResponse};
use laravel::model::update;
use laravel::prelude::*;
use serde_json::json;

use super::{WIZARD_PATH, WIZARD_PENDING, WIZARD_PROOF, WizardPending, WizardProof};
use crate::cache::{
    AdminClient, AdminProof, CacheClient, ClaimCondition, ClientSecret, CreatedTenant, Error, NamedClient,
    NamedClients, NewTenant, Provisioning,
};
use crate::config::billing::Billing;
use crate::hosted::organizations::Current;
use crate::http::handlers::sign_in_settings::Notice;
use crate::http::member::{Member, OrgPlace, Place};
use crate::http::sign_in::Claims;
use crate::models::{AuditAction, AuditEntry, Organization};

const NO_PROOF: &str = "No test sign-in is waiting, or it took longer than ten minutes. Run the test sign-in again.";
const CHOOSE_CLAIM: &str = "This identity provider signs in people of many organizations. Choose the claim that names \
                            yours, so only its people can sign in.";
const CLAIM_MISSING: &str = "The token has no such claim with a text value. Choose one of the claims shown.";
const PROOF_REFUSED: &str = "The cache server did not accept the test sign-in as proof. The token may be older than ten \
                             minutes, used before, or not for this client id. Run the test sign-in again.";
const AUDIENCE_HELD: &str = "Another organization uses this issuer and client id, or released it less than 14 days \
                             ago. Register a client of your own at the identity provider, then start again with its \
                             client id.";
const EXISTS: &str = "The cache server already has a tenant under this organization's name, made by an earlier \
                      attempt with another sign-in. Run the test sign-in again; if this stays, contact support.";
const ADOPTED: &str = "The cache server already had this organization's tenant, made by an earlier attempt whose answer \
                       never reached this app. It is linked now. Its first administrator is the owner who signed in \
                       for that attempt. Sign in to the tenant's caches with the identity provider of that attempt.";
const NO_READ_SCOPE: &str = "The cache server already has a tenant under this organization's name, but this service's \
                             operator token lacks the scope tenants:read, so the tenant cannot be linked. Nothing \
                             changed; tell the service's operators.";
const NEEDS_CLAIM: &str = "The cache server treats this issuer as shared by many organizations. Choose the claim that \
                           names yours.";
const NO_ANSWER: &str = "The cache server did not answer. Nothing is lost: create the tenant again within ten minutes \
                         of the test sign-in, and the server answers the same request with the same tenant.";
const OPERATOR_REFUSED: &str = "The cache server refused this service's operator token, so the tenant was not created. \
                                Nothing changed; tell the service's operators.";
const SIGN_IN_AGAIN: &str = "The tenant is created and you are its first administrator. Sign in to its caches once to \
                             start a cache session.";
const SIGNED_IN: &str = "The tenant is created. You are its first administrator and signed in to its caches.";

const SECRET_SHAPE: &str = "A client secret is 1 to 256 printable ASCII characters, without spaces. Nothing was sent: \
                            type the secrets again.";
const SECRET_WITHOUT_CLIENT: &str = "A client secret belongs to a flow with its own client id, and this sign-in has \
                                     none for that flow. Nothing was sent.";

#[laravel::input]
#[validate(authenticated)]
pub struct Confirmation {
    /// The claim that names the organization at a shared issuer; its value comes from the token.
    #[validate(max_length(128))]
    pub required_claim: Option<String>,
    /// The installed-app secret of the device flow's own client, when the provider gives one. It
    /// goes to the cache server with the tenant and is kept nowhere: never flashed (`app.rs`),
    /// never in the session.
    pub device_client_secret: Option<String>,
    /// The same for the loopback flow's own client.
    pub loopback_client_secret: Option<String>,
}

/// The flows' own client ids with the secrets the owner typed now, or why they cannot go.
fn named_clients(proof: &WizardProof, confirmation: &Confirmation) -> Result<NamedClients, &'static str> {
    let named = |id: &Option<String>, secret: Option<&str>| -> Result<Option<NamedClient>, &'static str> {
        let secret = secret.filter(|secret| !secret.is_empty());
        let Some(client_id) = id else {
            return match secret {
                Some(_) => Err(SECRET_WITHOUT_CLIENT),
                None => Ok(None),
            };
        };
        let client_secret = match secret {
            Some(secret) if super::rules::client_secret_refusal(secret).is_some() => return Err(SECRET_SHAPE),
            other => other.map(ClientSecret::new),
        };

        Ok(Some(NamedClient {
            client_id: client_id.clone(),
            client_secret,
        }))
    };

    Ok(NamedClients {
        device: named(&proof.flows.device, confirmation.device_client_secret.as_deref())?,
        loopback: named(&proof.flows.loopback, confirmation.loopback_client_secret.as_deref())?,
    })
}

fn back(current: &Current, notice: Notice) -> laravel::Result<HttpResponse> {
    inertia::flash("notice", notice)?;

    inertia::location(current.organization.path() + WIZARD_PATH)
}

/// Back to the test sign-in with the same pair, after the server refused the proof.
fn test_again(
    current: &Current,
    session: &Session,
    proof: &WizardProof,
    message: &str,
) -> laravel::Result<HttpResponse> {
    session.put(
        WIZARD_PENDING,
        WizardPending::new(
            &proof.organization,
            proof.user_id,
            proof.issuer.clone(),
            proof.client_id.clone(),
            proof.flows.clone(),
        ),
    );

    back(current, Notice::error(message))
}

/// Creates the tenant once the owner confirms. The proof leaves the session first; it goes back
/// only when the server may still take the identical request, so the owner can send it again.
pub async fn store(
    current: Current,
    session: Session,
    provisioning: Inject<Provisioning>,
    client: Inject<CacheClient>,
    Valid(confirmation): Valid<Confirmation>,
) -> laravel::Result<HttpResponse> {
    if current.organization.tenant_id.is_some() {
        return back(&current, Notice::error("This organization has its tenant already."));
    }
    let Some(admin) = provisioning.client() else {
        return back(&current, Notice::error(super::wizard::NOT_CONFIGURED));
    };
    let organization = &current.organization;
    let Some(mut proof) = WizardProof::take(&session, &organization.public_id, current.membership.user_id) else {
        return back(&current, Notice::error(NO_PROOF));
    };
    let required_claim = match (proof.needs_claim(), confirmation.required_claim.as_deref()) {
        (false, _) => None,
        (true, None | Some("")) => {
            session.put(WIZARD_PROOF, &proof);
            return back(&current, Notice::error(CHOOSE_CLAIM));
        }
        (true, Some(claim)) => match claim_value(&proof.id_token, claim) {
            Some(value) => Some(ClaimCondition {
                claim: claim.to_owned(),
                value,
            }),
            None => {
                session.put(WIZARD_PROOF, &proof);
                return back(&current, Notice::error(CLAIM_MISSING));
            }
        },
    };
    let clients = match named_clients(&proof, &confirmation) {
        Ok(clients) => clients,
        Err(message) => {
            session.put(WIZARD_PROOF, &proof);
            return back(&current, Notice::error(message));
        }
    };
    // The organization's plan's limits; without plans configured, the server's defaults.
    let limits = laravel::config()
        .section::<Billing>()
        .plan_of(organization.plan.as_deref())
        .map(|plan| plan.limits);
    let request = NewTenant {
        name: organization.public_id.clone(),
        limits,
        admin: AdminProof {
            issuer: proof.issuer.clone(),
            client_id: proof.client_id.clone(),
            id_token: proof.id_token.clone(),
            required_claim: required_claim.clone(),
            clients,
        },
    };

    let created = match create_with_one_retry(admin, &request).await {
        Ok(created) => created,
        Err(error) if error.is_transient() => {
            tracing::warn!(%error, "the cache server did not create the tenant");
            session.put(WIZARD_PROOF, &proof);
            return back(&current, Notice::error(NO_ANSWER));
        }
        Err(error) if error.is_bad_request("required_claim_needed") => {
            proof.needs_claim = true;
            session.put(WIZARD_PROOF, &proof);
            return back(&current, Notice::error(NEEDS_CLAIM));
        }
        Err(error) if error.is_forbidden() => return test_again(&current, &session, &proof, PROOF_REFUSED),
        Err(error) if error.is_conflict("audience_held") => {
            return test_again(&current, &session, &proof, AUDIENCE_HELD);
        }
        Err(error) if error.is_conflict("exists") => return adopt(admin, &current, &session, &proof).await,
        Err(Error::Unauthenticated) => {
            tracing::error!("the cache server refused the operator token");
            return back(&current, Notice::error(OPERATOR_REFUSED));
        }
        Err(Error::Refused(refusal)) if refusal.status == 400 => {
            return back(
                &current,
                Notice::error(format!(
                    "The cache server refused the issuer or the client id: {}. Start again with another.",
                    refusal.message
                )),
            );
        }
        Err(error) => {
            tracing::warn!(%error, "the cache server did not create the tenant");
            session.put(WIZARD_PROOF, &proof);
            return back(&current, Notice::error(format!("The tenant was not created: {error}.")));
        }
    };

    let details = json!({
        "issuer": request.admin.issuer,
        "client_id": request.admin.client_id,
        "required_claim": request.admin.required_claim.as_ref().map(|condition| &condition.claim),
        "device_client_id": proof.flows.device,
        "loopback_client_id": proof.flows.loopback,
    });
    let set_limits = request.limits.as_ref().map(serde_json::to_string).transpose()?;
    record(
        organization,
        current.membership.user_id,
        &created.id.to_string(),
        AuditAction::TenantCreated,
        details,
        set_limits,
    )
    .await?;
    super::forget(&session);
    let signed_in = start_session(&client, &session, organization, &created, &proof.id_token).await?;

    back(&current, Notice::ok(if signed_in { SIGNED_IN } else { SIGN_IN_AGAIN }))
}

/// `409 exists`: the tenant's name is this organization's random public id, which only this
/// app's operator token uses, so a tenant under it was made for this organization by an earlier
/// request whose answers were lost. An active one is linked; anything else changes nothing.
async fn adopt(
    admin: &AdminClient,
    current: &Current,
    session: &Session,
    proof: &WizardProof,
) -> laravel::Result<HttpResponse> {
    let organization = &current.organization;
    match admin.tenant_named(&organization.public_id).await {
        Ok(Some(tenant)) if tenant.status == "active" => {
            record(
                organization,
                current.membership.user_id,
                &tenant.id.to_string(),
                AuditAction::TenantAdopted,
                json!({}),
                None,
            )
            .await?;
            back(current, Notice::ok(ADOPTED))
        }
        Ok(found) => {
            tracing::warn!(
                found = found.is_some(),
                "the tenant under the organization's name is not adopted"
            );
            test_again(current, session, proof, EXISTS)
        }
        Err(error) if error.is_forbidden() => {
            tracing::error!("the cache server refused the operator token the scope tenants:read");
            test_again(current, session, proof, NO_READ_SCOPE)
        }
        Err(error) => {
            tracing::warn!(%error, "the tenant under the organization's name could not be read");
            test_again(current, session, proof, EXISTS)
        }
    }
}

/// A timeout, no connection or a 5xx sends the identical request once more: the server answers
/// it with the tenant the first one made, if it made one.
async fn create_with_one_retry(admin: &AdminClient, request: &NewTenant) -> Result<CreatedTenant, Error> {
    match admin.create_tenant(request).await {
        Err(error) if error.is_transient() => {
            tracing::warn!(%error, "creating the tenant is sent again once");
            admin.create_tenant(request).await
        }
        other => other,
    }
}

/// The value of a top-level text claim of the token.
fn claim_value(id_token: &str, claim: &str) -> Option<String> {
    Claims::object_of(id_token)?
        .get(claim)?
        .as_str()
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// Stores the tenant on the organization, once, with its audit row, in one transaction.
async fn record(
    organization: &Organization,
    actor: i64,
    tenant: &str,
    action: AuditAction,
    details: serde_json::Value,
    limits: Option<String>,
) -> laravel::Result<()> {
    let stored = db::transaction(async |_| {
        let stored = update!(Organization::query()
            .filter(Organization::id.eq(organization.id))
            .filter(Organization::tenant_id.is_null()) {
            tenant_id: Some(tenant.to_owned()),
            // The limits the tenant was made with; `None` (unknown) makes billing set them.
            tenant_limits: limits.clone(),
            updated_at: laravel::now(),
        })
        .await?;
        if stored == 1 {
            AuditEntry::record(organization.id, Some(actor), action, tenant, details).await?;
        }

        Ok(stored)
    })
    .await?;
    if stored == 0 {
        let now = Organization::find_or_fail(organization.id).await?;
        if now.tenant_id.as_deref() != Some(tenant) {
            tracing::error!(organization = %organization.public_id, "the organization has another tenant already");
            return Err(laravel::abort_with(
                409,
                "This organization has another tenant already.",
            ));
        }
    }

    Ok(())
}

/// Starts the owner's cache session in the new tenant from the same ID token, as a sign-in
/// would. When the server does not take it, the owner signs in once more.
async fn start_session(
    client: &CacheClient,
    session: &Session,
    organization: &Organization,
    created: &CreatedTenant,
    id_token: &str,
) -> laravel::Result<bool> {
    let exchanged = match client.exchange(Some(&created.id), id_token).await {
        Ok(exchanged) => exchanged,
        Err(error) => {
            tracing::warn!(%error, "the new tenant's first cache session could not start");
            return Ok(false);
        }
    };
    let expires_at = i64::try_from(exchanged.expires_at).unwrap_or(i64::MAX);
    if expires_at <= laravel::now().timestamp().as_second() {
        return Ok(false);
    }
    let place = Place::Organization(OrgPlace {
        public_id: organization.public_id.clone(),
        tenant: Some(created.id.clone()),
    });
    Member::start(
        session,
        &place,
        &exchanged.token,
        created.id.clone(),
        Some(created.id.clone()),
        expires_at,
        &exchanged.grants,
    )?;

    Ok(true)
}
