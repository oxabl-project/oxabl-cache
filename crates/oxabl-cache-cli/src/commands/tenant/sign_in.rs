use oxabl_cache_client::{
    ClaimChange, LoginError, ProofLogin, SecretString, TenantAdmin, TenantError, TenantTarget,
};
use serde_json::json;

use super::{claim, open};
use crate::cli::{SignInCommand, SignInSetArgs, TargetArgs};
use crate::context::Context;
use crate::failure::Failure;
use crate::output::{print_fields, print_json};
use crate::secrets;

const PROOF_RULES: &str = "the ID token must be signed by the issuer for exactly the client id, carry the required claim, be at most 10 minutes old and not be used before";

fn login_failure(error: LoginError) -> Failure {
    match error {
        LoginError::Config(_) => Failure::usage(error),
        other => Failure::refused(other),
    }
}

/// The proof of the new pair: the file's ID token, else one from a device sign-in at the issuer
/// as the new client id.
async fn proof(
    target: &TenantTarget,
    issuer: &str,
    args: &SignInSetArgs,
) -> Result<SecretString, Failure> {
    if let Some(path) = &args.id_token_file {
        return secrets::read_id_token_file(path);
    }
    let login = ProofLogin::new(target, issuer, &args.client_id).map_err(login_failure)?;
    let challenge = login.begin().await.map_err(login_failure)?;
    eprintln!(
        "Open {} and enter the code {}",
        challenge.verification_uri, challenge.user_code
    );
    if let Some(complete) = &challenge.verification_uri_complete {
        eprintln!("or open {complete}");
    }
    login.finish(&challenge).await.map_err(login_failure)
}

async fn set(
    context: &Context,
    admin: &TenantAdmin,
    target: &TenantTarget,
    args: SignInSetArgs,
) -> Result<(), Failure> {
    let issuer = match &args.issuer {
        Some(issuer) => issuer.clone(),
        None => admin
            .sign_in()
            .await?
            .map(|pair| pair.issuer)
            .ok_or_else(|| Failure::usage("the tenant has no sign-in yet: pass --issuer"))?,
    };
    let change = match (&args.required_claim, args.no_required_claim) {
        (Some(text), _) => ClaimChange::Set(claim(text, "--required-claim")?),
        (None, true) => ClaimChange::Clear,
        (None, false) => ClaimChange::Keep,
    };
    let id_token = proof(target, &issuer, &args).await?;
    admin
        .set_sign_in(&issuer, &args.client_id, &id_token, &change)
        .await
        .map_err(|error| match error {
            TenantError::Refused { status: 403, .. } => {
                Failure::refused(format!("{error}: {PROOF_RULES}"))
            }
            other => other.into(),
        })?;
    if context.json {
        print_json(&json!({"issuer": issuer, "client_id": args.client_id}));
    } else {
        println!("people sign in at {issuer} as {}", args.client_id);
    }
    Ok(())
}

pub async fn run(
    context: &Context,
    target: &TargetArgs,
    command: SignInCommand,
) -> Result<(), Failure> {
    let (admin, site) = open(context, target).await?;
    match command {
        SignInCommand::Show => match admin.sign_in().await? {
            Some(pair) if context.json => print_json(&json!({
                "issuer": pair.issuer,
                "client_id": pair.client_id,
                "required_claim": pair.required_claim.map(|claim| json!({"claim": claim})),
            })),
            Some(pair) => print_fields(&[
                ("issuer", pair.issuer),
                ("client id", pair.client_id),
                (
                    "required claim",
                    pair.required_claim.unwrap_or_else(|| "none".to_owned()),
                ),
            ]),
            None if context.json => print_json(&json!({"issuer": null, "client_id": null})),
            None => println!("the tenant has no sign-in"),
        },
        SignInCommand::Set(args) => set(context, &admin, &site.target, args).await?,
        SignInCommand::Clear => {
            admin.clear_sign_in().await?;
            if context.json {
                print_json(&json!({"cleared": true}));
            } else {
                println!(
                    "sign-in cleared; its client id stays reserved for this tenant for 14 days"
                );
            }
        }
    }
    Ok(())
}
