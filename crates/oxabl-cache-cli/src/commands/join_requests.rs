use oxabl_cache_client::{JoinRequestState, OwnerError, list_join_requests};
use serde_json::json;

use crate::cli::{JoinRequestsCommand, JoinStateArg};
use crate::context::Context;
use crate::failure::Failure;
use crate::output::print_json;

pub async fn run(context: &Context, command: JoinRequestsCommand) -> Result<(), Failure> {
    let JoinRequestsCommand::List { state } = command;
    let state = match state {
        JoinStateArg::Pending => JoinRequestState::Pending,
        JoinStateArg::Approved => JoinRequestState::Approved,
        JoinStateArg::Rejected => JoinRequestState::Rejected,
    };
    let config = context
        .session_config()?
        .with_credentials(context.credentials()?);
    let requests = list_join_requests(&config, state)
        .await
        .map_err(|error| match error {
            OwnerError::Authentication => Failure::refused(
                "the server refused the credential: listing join requests needs cache:admin on this cache",
            ),
            other => other.into(),
        })?;
    if context.json {
        print_json(&json!({"requests": requests.iter().map(|request| json!({
            "id": request.id,
            "principal": request.principal,
            "label": request.label,
            "descriptor": request.descriptor,
            "created_at": request.created_at,
            "state": request.state,
            "decided_at": request.decided_at,
        })).collect::<Vec<_>>()}));
        return Ok(());
    }
    for request in &requests {
        let decided = request
            .decided_at
            .map_or_else(String::new, |at| format!(", decided at unix time {at}"));
        println!(
            "{:<30} {:<24} {} (asked at unix time {}{decided})",
            request.id, request.label, request.state, request.created_at
        );
    }
    Ok(())
}
