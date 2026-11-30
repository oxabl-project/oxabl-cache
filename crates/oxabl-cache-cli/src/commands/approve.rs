use std::time::Duration;

use oxabl_cache_client::{ApprovalPass, ApprovalRule, JoinDecision, Owner, Role};
use serde_json::{Value, json};

use crate::cli::ApproveArgs;
use crate::context::Context;
use crate::failure::Failure;
use crate::output::print_json;

fn rule(text: &str) -> Result<ApprovalRule, Failure> {
    let (claim, rest) = text
        .split_once('=')
        .ok_or_else(|| Failure::usage(format!("--admit {text}: write <claim>=<value>[:role]")))?;
    let (value, role) = match rest.rsplit_once(':') {
        Some((value, "reader")) => (value, Role::Reader),
        Some((value, "developer")) => (value, Role::Developer),
        _ => (rest, Role::Reader),
    };
    if claim.is_empty() || value.is_empty() {
        return Err(Failure::usage(format!(
            "--admit {text}: the claim and the value are not empty"
        )));
    }
    Ok(ApprovalRule {
        claim: claim.to_owned(),
        value: value.to_owned(),
        role,
    })
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Owner => "owner",
        Role::Ci => "ci",
        Role::Developer => "developer",
        Role::Reader => "reader",
    }
}

fn report(json: bool, pass: &ApprovalPass) {
    let outcomes: Vec<Value> = pass
        .outcomes
        .iter()
        .map(|outcome| match &outcome.decision {
            JoinDecision::Approved { label, role } => json!({
                "id": outcome.id, "label": label, "decision": "approved", "role": role_name(*role),
            }),
            JoinDecision::Waiting => json!({
                "id": outcome.id, "label": outcome.label, "decision": "waiting",
            }),
            JoinDecision::Rejected(why) => json!({
                "id": outcome.id, "label": outcome.label, "decision": "rejected", "reason": why,
            }),
        })
        .collect();
    if json {
        print_json(&json!({"requests": outcomes, "roster_version": pass.roster_version}));
        return;
    }
    for outcome in &outcomes {
        let reason = outcome["reason"]
            .as_str()
            .map_or_else(String::new, |why| format!(": {why}"));
        let role = outcome["role"]
            .as_str()
            .map_or_else(String::new, |role| format!(" as {role}"));
        println!(
            "{}  {}  {}{role}{reason}",
            outcome["id"].as_str().unwrap_or_default(),
            outcome["label"].as_str().unwrap_or_default(),
            outcome["decision"].as_str().unwrap_or_default(),
        );
    }
    if let Some(version) = pass.roster_version {
        println!("published roster version {version}");
    }
}

/// One approval pass, or one every `--interval` seconds with `--watch`.
pub async fn run(context: &Context, args: ApproveArgs) -> Result<(), Failure> {
    let rules = args
        .admit
        .iter()
        .map(|text| rule(text))
        .collect::<Result<Vec<_>, _>>()?;
    let owner = Owner::open(context.config()?).await?;
    if !args.watch {
        let pass = owner.approve_joins(&rules).await?;
        report(context.json, &pass);
        return Ok(());
    }
    loop {
        match owner.approve_joins(&rules).await {
            Ok(pass) if pass.outcomes.is_empty() => {}
            Ok(pass) => report(context.json, &pass),
            Err(error) => eprintln!("approval pass failed, trying again: {error}"),
        }
        tokio::time::sleep(Duration::from_secs(args.interval)).await;
    }
}
