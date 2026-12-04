//! `POST /orgs/{org}/identity-provider/tenant`: the owner confirms the identity the test sign-in
//! showed, and the app creates the organization's tenant with that proof.

use laravel::db;
use laravel::inertia::{self, HttpResponse};
use laravel::model::update;
use laravel::prelude::*;
use serde_json::json;

use super::{WIZARD_PATH, WIZARD_PENDING, WIZARD_PROOF, WizardPending, WizardProof};
use crate::cache::{
    AdminClient, AdminProof, CacheClient, ClaimCondition, CreatedTenant, Error, NewTenant, Provisioning,
};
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
const NEEDS_CLAIM: &str = "The cache server treats this issuer as shared by many organizations. Choose the claim that \
                           names yours.";
const NO_ANSWER: &str = "The cache server did not answer. Nothing is lost: create the tenant again within ten minutes \
                         of the test sign-in, and the server answers the same request with the same tenant.";
const OPERATOR_REFUSED: &str = "The cache server refused this service's operator token, so the tenant was not created. \
                                Nothing changed; tell the service's operators.";
const SIGN_IN_AGAIN: &str = "The tenant is created and you are its first administrator. Sign in to its caches once to \
                             start a cache session.";
const SIGNED_IN: &str = "The tenant is created. You are its first administrator and signed in to its caches.";

#[laravel::input]
#[validate(authenticated)]
pub struct Confirmation {
    /// The claim that names the organization at a shared issuer; its value comes from the token.
    #[validate(max_length(128))]
    pub required_claim: Option<String>,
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
    let request = NewTenant {
        name: organization.public_id.clone(),
        admin: AdminProof {
            issuer: proof.issuer.clone(),
            client_id: proof.client_id.clone(),
            id_token: proof.id_token.clone(),
            required_claim: required_claim.clone(),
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
        Err(error) if error.is_conflict("exists") => return test_again(&current, &session, &proof, EXISTS),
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

    record(organization, current.membership.user_id, &created, &request.admin).await?;
    super::forget(&session);
    let signed_in = start_session(&client, &session, organization, &created, &proof.id_token).await?;

    back(&current, Notice::ok(if signed_in { SIGNED_IN } else { SIGN_IN_AGAIN }))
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
    created: &CreatedTenant,
    admin: &AdminProof,
) -> laravel::Result<()> {
    let tenant = created.id.to_string();
    let stored = db::transaction(async |_| {
        let stored = update!(Organization::query()
            .filter(Organization::id.eq(organization.id))
            .filter(Organization::tenant_id.is_null()) {
            tenant_id: Some(tenant.clone()),
            updated_at: laravel::now(),
        })
        .await?;
        if stored == 1 {
            AuditEntry::record(
                organization.id,
                Some(actor),
                AuditAction::TenantCreated,
                &tenant,
                json!({
                    "issuer": admin.issuer,
                    "client_id": admin.client_id,
                    "required_claim": admin.required_claim.as_ref().map(|condition| &condition.claim),
                }),
            )
            .await?;
        }

        Ok(stored)
    })
    .await?;
    if stored == 0 {
        let now = Organization::find_or_fail(organization.id).await?;
        if now.tenant_id.as_deref() != Some(tenant.as_str()) {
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
    )?;

    Ok(true)
}
