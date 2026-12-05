//! The `oidc` scenarios on Postgres metadata.

use oxabl_cache_e2e::cache_server::Metadata;

/// The metadata database this target runs on.
pub const BACKEND: Metadata = Metadata::Postgres;

#[path = "../oidc/admin_invites.rs"]
mod admin_invites;
#[path = "../oidc/audiences.rs"]
mod audiences;
#[path = "../oidc/bootstrap_cli.rs"]
mod bootstrap_cli;
#[path = "../oidc/dispute.rs"]
mod dispute;
#[path = "../oidc/events.rs"]
mod events;
#[path = "../oidc/exchange.rs"]
mod exchange;
#[path = "../oidc/first_admin.rs"]
mod first_admin;
#[path = "../oidc/flow_clients.rs"]
mod flow_clients;
#[path = "../oidc/join.rs"]
mod join;
#[path = "../oidc/logs.rs"]
mod logs;
#[path = "../oidc/policies.rs"]
mod policies;
#[path = "../oidc/rebinding.rs"]
mod rebinding;
#[path = "../oidc/rejections.rs"]
mod rejections;
#[path = "../oidc/required_claim.rs"]
mod required_claim;
#[path = "../oidc/sign_in.rs"]
mod sign_in;
#[path = "../oidc/ssrf.rs"]
mod ssrf;
#[path = "../oidc/support.rs"]
mod support;
#[path = "../oidc/webhooks.rs"]
mod webhooks;

mod scenario_list;
