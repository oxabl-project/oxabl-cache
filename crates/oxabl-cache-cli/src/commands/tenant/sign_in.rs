use oxabl_cache_client::{
    ClaimChange, FlowClientSet, LoginError, ProofLogin, SecretChange, SecretString, SignIn,
    SignInFlow, TenantAdmin, TenantError, TenantTarget,
};
use serde_json::json;

use super::{claim, open};
use crate::cli::{
    FlowArg, SignInClientCommand, SignInClientSetArgs, SignInCommand, SignInSetArgs, TargetArgs,
};
use crate::commands::join::open_page;
use crate::context::Context;
use crate::failure::Failure;
use crate::output::{print_fields, print_json};
use crate::secrets;

const PROOF_RULES: &str = "the ID token must be signed by the issuer for exactly the client id, carry the required claim, be at most 10 minutes old and not be used before";
const TOO_OLD: &str = "the server is too old for flow client ids: it answers no `clients` for the sign-in; upgrade it, or keep one client id for every flow";

fn login_failure(error: LoginError) -> Failure {
    match error {
        LoginError::Config(_) => Failure::usage(error),
        other => Failure::refused(other),
    }
}

fn flow_of(flow: FlowArg) -> SignInFlow {
    match flow {
        FlowArg::Device => SignInFlow::Device,
        FlowArg::Loopback => SignInFlow::Loopback,
    }
}

/// Shows the person the device code of a proof sign-in and waits for the ID token.
async fn device_proof(login: &ProofLogin) -> Result<SecretString, Failure> {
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
    device_proof(&login).await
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

/// The sign-in with its flow clients, or why a flow client cannot be changed.
async fn sign_in_with_clients(admin: &TenantAdmin) -> Result<SignIn, Failure> {
    let pair = admin
        .sign_in()
        .await?
        .ok_or_else(|| Failure::usage("the tenant has no sign-in yet: set it first"))?;
    if pair.clients.is_none() {
        return Err(Failure::refused(TOO_OLD));
    }
    Ok(pair)
}

fn flow_refusal(error: TenantError) -> Failure {
    match error {
        TenantError::Refused { status: 403, .. } => Failure::refused(format!(
            "{error}: {PROOF_RULES}; without a sign-in (`--pending`), only a person who signs in at the sign-in issuer may name a client id"
        )),
        TenantError::Refused { status: 404, .. } => Failure::refused(TOO_OLD),
        TenantError::Refused { status: 409, .. } => Failure::refused(format!(
            "{error}: another tenant holds the client id or released it less than 14 days ago"
        )),
        other => other.into(),
    }
}

async fn client_set(
    context: &Context,
    admin: &TenantAdmin,
    target: &TenantTarget,
    args: SignInClientSetArgs,
) -> Result<(), Failure> {
    let flow = flow_of(args.flow);
    let pair = sign_in_with_clients(admin).await?;
    let secret = match (&args.client_secret_file, args.no_client_secret) {
        (Some(path), _) => SecretChange::Set(secrets::read_client_secret_file(path)?),
        (None, true) => SecretChange::Clear,
        (None, false) => SecretChange::Keep,
    };
    let id_token = if args.pending {
        None
    } else {
        let mut login =
            ProofLogin::new(target, &pair.issuer, &args.client_id).map_err(login_failure)?;
        if let SecretChange::Set(secret) = &secret {
            login = login.with_secret(secret.clone());
        }
        let token = match flow {
            SignInFlow::Device => device_proof(&login).await,
            SignInFlow::Loopback => login.loopback(&open_page).await.map_err(login_failure),
        };
        Some(token.map_err(|error| {
            Failure::refused(format!(
                "{error}; the sign-in as {} failed, so nothing was sent to the server",
                args.client_id
            ))
        })?)
    };
    let outcome = admin
        .set_flow_client(flow, &args.client_id, id_token.as_ref(), &secret)
        .await
        .map_err(flow_refusal)?;
    let (state, until) = match outcome {
        FlowClientSet::Active => ("active", None),
        FlowClientSet::Pending { until } => ("pending", Some(until)),
    };
    if context.json {
        print_json(&json!({
            "flow": flow.name(),
            "client_id": args.client_id,
            "state": state,
            "pending_until": until,
        }));
        return Ok(());
    }
    match until {
        None => println!(
            "the {flow} sign-in uses client id {}; it is active",
            args.client_id
        ),
        Some(until) => println!(
            "the {flow} sign-in uses client id {}; it is pending until unix time {until}: your first `oxabl-cache {}` completes it",
            args.client_id,
            match flow {
                SignInFlow::Device => "login",
                SignInFlow::Loopback => "join",
            }
        ),
    }
    if args.client_id != pair.client_id {
        println!(
            "repositories pin it with `{} = \"{}\"` in the [login] table of .oxabl/cache.toml",
            flow.key(),
            args.client_id
        );
    }
    Ok(())
}

async fn client(
    context: &Context,
    admin: &TenantAdmin,
    target: &TenantTarget,
    command: SignInClientCommand,
) -> Result<(), Failure> {
    match command {
        SignInClientCommand::Set(args) => client_set(context, admin, target, args).await,
        SignInClientCommand::Clear { flow } => {
            let flow = flow_of(flow);
            sign_in_with_clients(admin).await?;
            admin.clear_flow_client(flow).await.map_err(flow_refusal)?;
            if context.json {
                print_json(&json!({"flow": flow.name(), "cleared": true}));
            } else {
                println!(
                    "the {flow} sign-in uses the sign-in's client id again; its own client id stays reserved for this tenant for 14 days"
                );
            }
            Ok(())
        }
    }
}

fn show(context: &Context, pair: Option<SignIn>) {
    let Some(pair) = pair else {
        if context.json {
            print_json(&json!({"issuer": null, "client_id": null}));
        } else {
            println!("the tenant has no sign-in");
        }
        return;
    };
    if context.json {
        let mut shown = json!({
            "issuer": pair.issuer,
            "client_id": pair.client_id,
            "required_claim": pair.required_claim.map(|claim| json!({"claim": claim})),
        });
        if let Some(clients) = &pair.clients {
            let flow = |flow: SignInFlow| {
                let client = clients.flow(flow);
                json!({
                    "client_id": client.client_id,
                    "state": client.state.name(),
                    "pending_until": client.pending_until,
                    "secret_set": client.secret_set,
                })
            };
            shown["clients"] = json!({
                "device": flow(SignInFlow::Device),
                "loopback": flow(SignInFlow::Loopback),
            });
        }
        return print_json(&shown);
    }
    let mut fields = vec![
        ("issuer", pair.issuer.clone()),
        ("client id", pair.client_id.clone()),
        (
            "required claim",
            pair.required_claim
                .clone()
                .unwrap_or_else(|| "none".to_owned()),
        ),
    ];
    if let Some(clients) = &pair.clients {
        for (label, flow) in [
            ("device flow", SignInFlow::Device),
            ("loopback flow", SignInFlow::Loopback),
        ] {
            let client = clients.flow(flow);
            let mut text = format!("{} ({})", client.client_id, client.state.name());
            if let Some(until) = client.pending_until {
                text.push_str(&format!(", until unix time {until}"));
            }
            if client.secret_set {
                text.push_str(", secret set");
            }
            fields.push((label, text));
        }
    }
    print_fields(&fields);
}

pub async fn run(
    context: &Context,
    target: &TargetArgs,
    command: SignInCommand,
) -> Result<(), Failure> {
    let (admin, site) = open(context, target).await?;
    match command {
        SignInCommand::Show => show(context, admin.sign_in().await?),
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
        SignInCommand::Client(command) => client(context, &admin, &site.target, command).await?,
    }
    Ok(())
}
