//! `GET /console` and `GET /console/tenants/{tenant}`: the server's tenants, paged and filtered by
//! status, each with its limits and this month's usage (and, hosted, its organization); and one
//! tenant with its delete hold, its usage by metric, its billing state and the console's actions
//! on it.

use std::collections::BTreeMap;

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Operator, configured, refusal};
use crate::cache::{CreatedTenant, Provisioning, TenantId, UsageRow};
use crate::config::billing::Billing;
use crate::config::mode::AppMode;
use crate::hosted::billing::overrides;
use crate::hosted::billing::rules::{effective_plan, subscription_over, suspension};
use crate::hosted::usage;
use crate::http::cursor::{self, CursorQuery, PAGE_SIZE};
use crate::models::{BillingOverride, ConsoleAuditEntry, Organization};

/// Tenants on one page of the list.
pub const PAGE_TENANTS: usize = 50;
/// The server holds a scoped delete for 30 days of suspension by its own clock.
const DELETE_HOLD_SECONDS: i64 = 30 * 86_400;

#[laravel::query]
pub struct TenantsQuery {
    pub status: Option<String>,
    pub page: Option<String>,
}

#[derive(Deserialize)]
pub struct TenantAddress {
    tenant: String,
}

impl TenantAddress {
    pub fn tenant(&self) -> &str {
        &self.tenant
    }
}

/// A panel's value, or why the server did not give it.
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum PanelState<T> {
    Ready { value: T },
    Failed { message: String },
}

impl<T> PanelState<T> {
    fn failed(message: impl Into<String>) -> Self {
        Self::Failed {
            message: message.into(),
        }
    }
}

#[derive(Serialize)]
struct TenantRow {
    id: String,
    name: String,
    status: String,
    hard_bytes: Option<u64>,
    egress_bytes: Option<u64>,
    rate: u32,
    burst: u32,
    created_at: u64,
    suspended_at: Option<i64>,
    /// When a scoped delete may run: `suspended_at` plus 30 days, `None` while active.
    deletable_at: Option<i64>,
    organization: Option<OrganizationRef>,
}

#[derive(Serialize, Clone)]
struct OrganizationRef {
    id: String,
    name: String,
    status: String,
}

impl TenantRow {
    fn new(tenant: CreatedTenant, organization: Option<OrganizationRef>) -> Self {
        Self {
            deletable_at: tenant.suspended_at.map(|at| at + DELETE_HOLD_SECONDS),
            id: tenant.id.to_string(),
            name: tenant.name,
            status: tenant.status,
            hard_bytes: tenant.hard_bytes,
            egress_bytes: tenant.egress_bytes,
            rate: tenant.rate,
            burst: tenant.burst,
            created_at: tenant.created_at,
            suspended_at: tenant.suspended_at,
            organization,
        }
    }
}

/// This month's usage of one tenant, summed over its caches, by metric.
#[derive(Serialize, Default)]
struct TenantUsage {
    stored_byte_days: u64,
    /// The month's stored bytes on average: the byte-days over the days of the month so far.
    stored_bytes: u64,
    egress_bytes: u64,
    requests: u64,
    /// Every metric the server gave, by name.
    metrics: BTreeMap<String, u64>,
}

#[derive(Serialize)]
struct TenantMonth {
    month: String,
    usage: TenantUsage,
}

#[derive(Serialize)]
struct UsageOfMonth {
    month: String,
    by_tenant: BTreeMap<String, TenantUsage>,
}

fn usage_by_tenant(rows: &[UsageRow]) -> BTreeMap<String, TenantUsage> {
    let days = u64::from(usage::today().day().unsigned_abs()).max(1);
    let mut by_tenant: BTreeMap<String, TenantUsage> = BTreeMap::new();
    for row in rows {
        let entry = by_tenant.entry(row.tenant.to_string()).or_default();
        let total = entry.metrics.entry(row.metric.clone()).or_default();
        *total = total.saturating_add(row.value);
    }
    for entry in by_tenant.values_mut() {
        let metric = |name: &str| entry.metrics.get(name).copied().unwrap_or(0);
        entry.stored_byte_days = metric("stored_byte_days");
        entry.stored_bytes = entry.stored_byte_days / days;
        entry.egress_bytes = metric("egress_bytes");
        entry.requests = metric("requests");
    }

    by_tenant
}

async fn usage_of_month(provisioning: &Provisioning) -> PanelState<UsageOfMonth> {
    let Ok(admin) = configured(provisioning) else {
        return PanelState::failed(super::NOT_CONFIGURED);
    };
    let month = usage::month_of(usage::today());
    match admin.usage(&month).await {
        Ok(rows) => PanelState::Ready {
            value: UsageOfMonth {
                month,
                by_tenant: usage_by_tenant(&rows),
            },
        },
        Err(error) => {
            tracing::warn!(%error, "the console could not read the month's usage");
            PanelState::failed(refusal(&error, "usage"))
        }
    }
}

/// The organizations that own these tenants, in the hosted service.
async fn organizations_of(tenants: &[&str]) -> laravel::Result<BTreeMap<String, OrganizationRef>> {
    if !laravel::config().section::<AppMode>().hosted || tenants.is_empty() {
        return Ok(BTreeMap::new());
    }
    let organizations = Organization::query()
        .filter(Organization::tenant_id.is_in(tenants.iter().map(|tenant| (*tenant).to_owned())))
        .get()
        .await?;

    Ok(organizations
        .into_iter()
        .filter_map(|organization| {
            let tenant = organization.tenant_id.clone()?;
            Some((tenant, organization_ref(&organization)))
        })
        .collect())
}

fn organization_ref(organization: &Organization) -> OrganizationRef {
    OrganizationRef {
        id: organization.public_id.clone(),
        name: organization.name.clone(),
        status: serde_json::to_value(organization.status)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default(),
    }
}

#[derive(Serialize)]
struct TenantPage {
    rows: Vec<TenantRow>,
    page: usize,
    pages: usize,
    total: usize,
}

/// `active`, `suspended`, or every tenant.
fn status_filter(text: Option<&str>) -> Option<&'static str> {
    match text {
        Some("active") => Some("active"),
        Some("suspended") => Some("suspended"),
        _ => None,
    }
}

pub async fn index(
    _operator: Operator,
    provisioning: Inject<Provisioning>,
    Query(query): Query<TenantsQuery>,
) -> laravel::Result<Page> {
    let filter = status_filter(query.status.as_deref());
    let page = query
        .page
        .as_deref()
        .and_then(|page| page.parse::<usize>().ok())
        .filter(|page| *page >= 1)
        .unwrap_or(1);
    let listed = async {
        let admin = configured(&provisioning)?;
        admin.tenants().await.map_err(|error| {
            tracing::warn!(%error, "the console could not list the tenants");
            refusal(&error, "tenants:read")
        })
    };
    let (listed, month) = tokio::join!(listed, usage_of_month(&provisioning));

    let tenants = match listed {
        Ok(mut tenants) => {
            tenants.retain(|tenant| filter.is_none_or(|status| tenant.status == status));
            tenants.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
            let total = tenants.len();
            let pages = total.div_ceil(PAGE_TENANTS).max(1);
            let page = page.min(pages);
            let shown: Vec<CreatedTenant> = tenants
                .into_iter()
                .skip((page - 1) * PAGE_TENANTS)
                .take(PAGE_TENANTS)
                .collect();
            let ids: Vec<String> = shown.iter().map(|tenant| tenant.id.to_string()).collect();
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            let organizations = organizations_of(&ids).await?;
            let rows = shown
                .into_iter()
                .map(|tenant| {
                    let organization = organizations.get(tenant.id.as_str()).cloned();
                    TenantRow::new(tenant, organization)
                })
                .collect();
            PanelState::Ready {
                value: TenantPage {
                    rows,
                    page,
                    pages,
                    total,
                },
            }
        }
        Err(message) => PanelState::failed(message),
    };

    Ok(inertia::render(
        "ConsoleTenants",
        props! {
            hosted => laravel::config().section::<AppMode>().hosted,
            filter => filter,
            tenants => tenants,
            usage => month,
        },
    ))
}

#[derive(Serialize)]
struct BillingState {
    plan: Option<String>,
    subscription_status: Option<String>,
    paid_until: Option<i64>,
    over: bool,
    grace_ends_at: Option<i64>,
    billing_suspended_at: Option<i64>,
    /// Why billing suspends the tenant now: `unpaid`, `ended`, or `None`.
    wants_suspended: Option<&'static str>,
    delete_after: Option<i64>,
    overrides: Vec<OverrideRow>,
}

#[derive(Serialize)]
struct OverrideRow {
    kind: &'static str,
    value: String,
    actor: String,
    reason: String,
    at: i64,
    /// `None` when only an operator ends it.
    basis: Option<String>,
}

impl From<BillingOverride> for OverrideRow {
    fn from(held: BillingOverride) -> Self {
        Self {
            kind: held.kind.name(),
            value: held.value,
            actor: held.actor,
            reason: held.reason,
            at: held.created_at.as_second(),
            basis: held.basis,
        }
    }
}

async fn billing_state(organization: &Organization) -> laravel::Result<BillingState> {
    let billing = laravel::config().section::<Billing>().clone();
    let now = Timestamp::from(laravel::now());
    let seconds = |at: Option<Timestamp>| at.map(|at| at.as_second());

    Ok(BillingState {
        plan: effective_plan(&billing, organization, now).map(|plan| plan.title.clone()),
        subscription_status: organization.subscription_status.clone(),
        paid_until: seconds(organization.paid_until),
        over: subscription_over(organization, now),
        grace_ends_at: seconds(organization.grace_ends_at),
        billing_suspended_at: seconds(organization.billing_suspended_at),
        wants_suspended: suspension(&billing, organization, now).map(|why| why.name()),
        delete_after: seconds(organization.delete_after),
        overrides: overrides::of(organization)
            .await?
            .into_iter()
            .map(OverrideRow::from)
            .collect(),
    })
}

#[derive(Serialize)]
struct ActionRow {
    id: i64,
    at: i64,
    actor: String,
    action: String,
    before: Value,
    after: Value,
    reason: String,
}

#[derive(Serialize)]
struct Actions {
    rows: Vec<ActionRow>,
    /// The cursor of the page older than this one, when there is one.
    older: Option<String>,
    newest: bool,
}

/// One page of the console's actions on a tenant, newest first, older than `before`.
async fn actions_on(tenant: &TenantId, before: Option<i64>) -> laravel::Result<Actions> {
    let mut read = ConsoleAuditEntry::query().filter(ConsoleAuditEntry::tenant_id.eq(tenant.as_str()));
    if let Some(before) = before {
        read = read.filter(ConsoleAuditEntry::id.lt(before));
    }
    let (entries, older) = cursor::split(
        read.order_by(ConsoleAuditEntry::id.desc())
            .limit(PAGE_SIZE + 1)
            .get()
            .await?,
        |entry| entry.id,
    );
    let rows = entries
        .into_iter()
        .map(|entry| ActionRow {
            id: entry.id,
            at: entry.created_at.as_second(),
            actor: entry.actor,
            action: entry.action,
            before: entry.before,
            after: entry.after,
            reason: entry.reason,
        })
        .collect();

    Ok(Actions {
        rows,
        older,
        newest: before.is_none(),
    })
}

/// A cursor is the last row of an earlier page, so it is one of this tenant's rows.
async fn check_cursor(tenant: &TenantId, before: Option<i64>) -> laravel::Result<()> {
    let Some(before) = before else {
        return Ok(());
    };
    let found = ConsoleAuditEntry::query()
        .filter(ConsoleAuditEntry::tenant_id.eq(tenant.as_str()))
        .filter(ConsoleAuditEntry::id.eq(before))
        .first()
        .await?;

    found.map(|_| ()).ok_or_else(|| laravel::abort(404))
}

pub async fn show(
    _operator: Operator,
    provisioning: Inject<Provisioning>,
    Params(TenantAddress { tenant }): Params<TenantAddress>,
    Query(query): Query<CursorQuery>,
) -> laravel::Result<Page> {
    let Ok(tenant) = tenant.parse::<TenantId>() else {
        return Err(laravel::abort(404));
    };
    let before = cursor::parse(query.before.as_deref())?;
    check_cursor(&tenant, before).await?;
    let read = async {
        let admin = configured(&provisioning)?;
        admin.tenant(&tenant).await.map_err(|error| {
            tracing::warn!(%error, "the console could not read a tenant");
            refusal(&error, "tenants:read")
        })
    };
    let (read, month) = tokio::join!(read, usage_of_month(&provisioning));
    let hosted = laravel::config().section::<AppMode>().hosted;
    let organization = match hosted {
        true => Organization::first_where(Organization::tenant_id.eq(tenant.as_str())).await?,
        false => None,
    };
    let billing = match &organization {
        Some(organization) => Some(billing_state(organization).await?),
        None => None,
    };
    let usage = match month {
        PanelState::Ready { mut value } => PanelState::Ready {
            value: TenantMonth {
                usage: value.by_tenant.remove(tenant.as_str()).unwrap_or_default(),
                month: value.month,
            },
        },
        PanelState::Failed { message } => PanelState::failed(message),
    };
    let tenant_state = match read {
        Ok(found) => PanelState::Ready {
            value: TenantRow::new(found, organization.as_ref().map(organization_ref)),
        },
        Err(message) => PanelState::failed(message),
    };

    Ok(inertia::render(
        "ConsoleTenant",
        props! {
            id => tenant.as_str(),
            hosted => hosted,
            tenant => tenant_state,
            usage => usage,
            billing => billing,
            billing_configured => laravel::config().section::<Billing>().is_configured(),
            actions => actions_on(&tenant, before).await?,
        },
    ))
}
