//! Audit lines of the events an operator or a tenant must be able to trace.

use crate::ctx::RequestCtx;
use crate::log::{Level, emit};
use oxabl_cache_core::domain::admin_invite::{AdminBound, AdminVia};
use serde_json::Value;

/// Writes the `admin_bound` line of a new tenant administrator. Every way a principal
/// becomes `tenant:admin` through the tenant or operator API passes here, so the notice to the
/// tenant's other administrators belongs here too, once an event sink exists.
pub(crate) fn admin_bound(ctx: &RequestCtx, bound: &AdminBound) {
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
    emit(Level::Warn, "admin_bound", fields);
}
