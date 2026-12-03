use oxabl_cache_client::{IssuerInfo, NewIssuer};
use serde_json::{Value, json};

use super::{claim, open};
use crate::cli::{IssuerCommand, ShapeArg, TargetArgs};
use crate::context::Context;
use crate::failure::Failure;
use crate::output::print_json;

fn issuer_json(issuer: &IssuerInfo) -> Value {
    json!({
        "issuer": issuer.issuer,
        "shape": issuer.shape,
        "id_claims": issuer.id_claims,
        "audiences": issuer.audiences,
        "required_claim": issuer.required_claim.as_ref().map(|claim| json!({"claim": claim})),
        "created_at": issuer.created_at,
        "token_endpoint_origin": issuer.token_endpoint_origin,
        "jwks_uri_origin": issuer.jwks_uri_origin,
    })
}

fn print_issuer(issuer: &IssuerInfo) {
    println!("{}", issuer.issuer);
    println!("  shape           {}", issuer.shape);
    if !issuer.id_claims.is_empty() {
        let sets: Vec<String> = issuer.id_claims.iter().map(|set| set.join(" + ")).collect();
        println!("  id claims       {}", sets.join(", "));
    }
    println!("  audiences       {}", issuer.audiences.join(", "));
    println!(
        "  required claim  {}",
        issuer.required_claim.as_deref().unwrap_or("none")
    );
}

pub async fn run(
    context: &Context,
    target: &TargetArgs,
    command: IssuerCommand,
) -> Result<(), Failure> {
    let (admin, _) = open(context, target).await?;
    match command {
        IssuerCommand::List => {
            let issuers = admin.list_issuers().await?;
            if context.json {
                print_json(
                    &json!({"issuers": issuers.iter().map(issuer_json).collect::<Vec<_>>()}),
                );
            } else {
                for issuer in &issuers {
                    print_issuer(issuer);
                }
            }
        }
        IssuerCommand::Add {
            issuer,
            shape,
            id_claims,
            required_claim,
        } => {
            let new = NewIssuer {
                url: issuer,
                shape: shape.map(|shape| {
                    match shape {
                        ShapeArg::Github => "github",
                        ShapeArg::Gitlab => "gitlab",
                        ShapeArg::Custom => "custom",
                    }
                    .to_owned()
                }),
                id_claims,
                required_claim: required_claim
                    .as_deref()
                    .map(|text| claim(text, "--required-claim"))
                    .transpose()?,
            };
            let (stored, created) = admin.add_issuer(&new).await?;
            if context.json {
                let mut value = issuer_json(&stored);
                value["created"] = json!(created);
                print_json(&value);
            } else {
                println!(
                    "{} {}",
                    if created {
                        "registered"
                    } else {
                        "already registered"
                    },
                    stored.issuer
                );
            }
        }
        IssuerCommand::Remove { issuer } => {
            admin.remove_issuer(&issuer).await?;
            if context.json {
                print_json(&json!({"removed": issuer}));
            } else {
                println!("removed {issuer}");
            }
        }
    }
    Ok(())
}
