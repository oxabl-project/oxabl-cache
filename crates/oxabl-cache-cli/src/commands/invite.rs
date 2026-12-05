use oxabl_cache_client::Invite;
use serde_json::json;

use crate::cli::InviteArgs;
use crate::context::Context;
use crate::failure::Failure;
use crate::output::print_json;

/// Prints the invite for the repository's cache; it holds no secret.
pub fn run(context: &Context, args: InviteArgs) -> Result<(), Failure> {
    let config = context.session_config()?;
    let sign_in = args.issuer.as_deref().zip(args.client_id.as_deref());
    let mut invite = Invite::new(&config, &args.name, sign_in).map_err(Failure::usage)?;
    if args.device_client_id.is_some() || args.loopback_client_id.is_some() {
        invite = invite
            .with_flow_clients(
                args.device_client_id.as_deref(),
                args.loopback_client_id.as_deref(),
            )
            .map_err(Failure::usage)?;
    }
    if context.json {
        print_json(&json!({"invite": invite.to_text()}));
    } else {
        println!("{}", invite.to_text());
    }
    Ok(())
}
