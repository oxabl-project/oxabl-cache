use oxabl_cache_client::NewAccessPolicy;
use serde_json::json;

use super::{claim, grant_text, open};
use crate::cli::{AccessPolicyCommand, TargetArgs};
use crate::context::Context;
use crate::failure::Failure;
use crate::output::print_json;

pub async fn run(
    context: &Context,
    target: &TargetArgs,
    command: AccessPolicyCommand,
) -> Result<(), Failure> {
    let (admin, site) = open(context, target).await?;
    match command {
        AccessPolicyCommand::List => {
            let policies = admin.list_access_policies().await?;
            if context.json {
                print_json(&json!({"policies": policies.iter().map(|policy| json!({
                    "name": policy.name,
                    "issuer": policy.issuer,
                    "claim": policy.claim,
                    "grants": policy.grants.iter().map(|g| json!({"cache": g.cache, "scopes": g.scopes})).collect::<Vec<_>>(),
                    "created_at": policy.created_at,
                })).collect::<Vec<_>>()}));
                return Ok(());
            }
            for policy in &policies {
                println!("{:<24} {}", policy.name, policy.issuer);
                println!("  claim  {}", policy.claim);
                for grant in &policy.grants {
                    println!("  {}", grant_text(grant.cache.as_deref(), &grant.scopes));
                }
            }
        }
        AccessPolicyCommand::Add {
            name,
            issuer,
            claim: text,
            cache,
            scopes,
        } => {
            let required = claim(&text, "--claim")?;
            let caches = if cache.is_empty() {
                vec![site.cache.clone().ok_or_else(|| {
                    Failure::usage("no cache: pass --cache or run in the repository")
                })?]
            } else {
                cache
            };
            let issuer = match issuer {
                Some(issuer) => issuer,
                None => admin
                    .sign_in()
                    .await?
                    .map(|pair| pair.issuer)
                    .ok_or_else(|| {
                        Failure::usage("the tenant has no sign-in issuer: pass --issuer")
                    })?,
            };
            let policy = NewAccessPolicy {
                name,
                issuer,
                claim: required.claim,
                value: required.value,
                caches,
                scopes,
            };
            let created = admin.add_access_policy(&policy).await?;
            if context.json {
                print_json(&json!({"name": policy.name, "created": created}));
            } else {
                println!(
                    "{} {}",
                    if created {
                        "created"
                    } else {
                        "already exists:"
                    },
                    policy.name
                );
            }
        }
        AccessPolicyCommand::Remove { name } => {
            admin.remove_access_policy(&name).await?;
            if context.json {
                print_json(&json!({"removed": name}));
            } else {
                println!("removed {name}");
            }
        }
    }
    Ok(())
}
