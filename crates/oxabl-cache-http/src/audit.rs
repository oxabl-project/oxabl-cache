//! Audit lines of the events an operator or a tenant must be able to trace.

use crate::ctx::RequestCtx;
use crate::log::{Level, emit};
use oxabl_cache_core::domain::admin_invite::{AdminBound, AdminVia};
use oxabl_cache_core::usecases::NamedClients;
use serde_json::Value;

/// Writes the `admin_bound` line of a new tenant administrator. Every way a principal
/// becomes `tenant:admin` through the tenant or operator API passes here; the core raises the
/// matching `admin.bound` event in the transaction of the binding.
pub(crate) fn admin_bound(ctx: &RequestCtx, bound: &AdminBound) {
    emit(Level::Warn, "admin_bound", admin_bound_fields(ctx, bound));
}

/// [`admin_bound`] for an administrator named with flow client ids, which the line lists;
/// never their secrets.
pub(crate) fn admin_bound_with_clients(
    ctx: &RequestCtx,
    bound: &AdminBound,
    clients: &NamedClients,
) {
    let mut fields = admin_bound_fields(ctx, bound);
    for (name, client) in [
        ("device_client_id", &clients.device),
        ("loopback_client_id", &clients.loopback),
    ] {
        if let Some(client) = client {
            fields.push((name, Value::from(client.client_id.as_str())));
        }
    }
    emit(Level::Warn, "admin_bound", fields);
}

fn admin_bound_fields(ctx: &RequestCtx, bound: &AdminBound) -> Vec<(&'static str, Value)> {
    let mut fields = vec![
        ("request_id", Value::from(ctx.id.as_str())),
        ("tenant", Value::from(bound.tenant.to_string())),
        ("principal", Value::from(bound.principal.to_string())),
    ];
    match bound.via {
        AdminVia::Invite { invite, created_by } => {
            fields.push(("via", Value::from("invite")));
            fields.push(("invite", Value::from(invite.to_string())));
            fields.push(("invited_by", Value::from(created_by.to_string())));
        }
        AdminVia::Promotion { by } => {
            fields.push(("via", Value::from("promotion")));
            fields.push(("by", Value::from(by.to_string())));
        }
        AdminVia::TenantCreation { operator } => {
            fields.push(("via", Value::from("tenant_creation")));
            fields.push(("operator", Value::from(operator.to_string())));
        }
        AdminVia::Operator { operator } => {
            fields.push(("via", Value::from("operator")));
            fields.push(("operator", Value::from(operator.to_string())));
        }
    }
    fields
}
