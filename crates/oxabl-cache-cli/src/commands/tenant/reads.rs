use serde_json::json;

use super::{grant_text, open};
use crate::cli::TargetArgs;
use crate::context::Context;
use crate::failure::Failure;
use crate::output::print_json;

pub async fn users(context: &Context, target: &TargetArgs) -> Result<(), Failure> {
    let (admin, _) = open(context, target).await?;
    let users = admin.list_users().await?;
    if context.json {
        print_json(&json!({"users": users.iter().map(|user| json!({
            "id": user.id,
            "issuer": user.issuer,
            "subject": user.subject,
            "label": user.label,
            "created_at": user.created_at,
            "disabled_at": user.disabled_at,
        })).collect::<Vec<_>>()}));
        return Ok(());
    }
    for user in &users {
        let state = match user.disabled_at {
            Some(at) => format!("disabled at unix time {at}"),
            None => "active".to_owned(),
        };
        println!(
            "{:<28} {:<24} {state}",
            user.id,
            if user.label.is_empty() {
                &user.subject
            } else {
                &user.label
            }
        );
        println!("  {} {}", user.issuer, user.subject);
    }
    Ok(())
}

pub async fn grants(context: &Context, target: &TargetArgs) -> Result<(), Failure> {
    let (admin, _) = open(context, target).await?;
    let grants = admin.list_grants().await?;
    if context.json {
        print_json(&json!({"grants": grants.iter().map(|grant| json!({
            "principal": grant.principal,
            "cache": grant.cache,
            "scopes": grant.scopes,
        })).collect::<Vec<_>>()}));
        return Ok(());
    }
    for grant in &grants {
        println!(
            "{:<28} {}",
            grant.principal,
            grant_text(grant.cache.as_deref(), &grant.scopes)
        );
    }
    Ok(())
}

pub async fn policies(context: &Context, target: &TargetArgs) -> Result<(), Failure> {
    let (admin, _) = open(context, target).await?;
    let policies = admin.list_policies().await?;
    if context.json {
        print_json(&json!({"policies": policies.iter().map(|policy| json!({
            "id": policy.id,
            "name": policy.name,
            "issuer": policy.issuer,
            "claims": policy.claims,
            "grants": policy.grants.iter().map(|g| json!({"cache": g.cache, "scopes": g.scopes})).collect::<Vec<_>>(),
            "created_at": policy.created_at,
        })).collect::<Vec<_>>()}));
        return Ok(());
    }
    for policy in &policies {
        println!("{:<24} {}", policy.name, policy.issuer);
        println!("  claims  {}", policy.claims.join(", "));
        for grant in &policy.grants {
            println!("  {}", grant_text(grant.cache.as_deref(), &grant.scopes));
        }
    }
    Ok(())
}
