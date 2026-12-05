//! The daily usage job: it reads `GET /admin/v1/usage?month=` with the operator token and keeps
//! each organization's totals per month and metric (`organization_usage`), the latest value
//! winning. The organization's home shows this month's to owners, admins and billing.

use std::collections::{BTreeMap, HashMap};

use laravel::model::row;
use laravel::time::{Timestamp, civil, tz};

use crate::cache::{AdminClient, UsageRow};
use crate::models::{Organization, OrganizationUsage};

/// During the first days of a month the job reads the previous month too, so the ledger's last
/// rows of that month, written after it ended, are kept.
pub const PREVIOUS_MONTH_DAYS: i8 = 3;

/// The metrics the organization's page shows, in its order. Each is kept, as zero when the server
/// has no row for it, so a read without usage still says when it was made.
pub const SHOWN_METRICS: [&str; 3] = ["stored_byte_days", "egress_bytes", "requests"];

/// Rows written in one statement, well below every database's limit on bound values.
const ROWS_PER_STATEMENT: usize = 200;

/// What one run did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct UsageRead {
    /// The months read, and how many organizations each kept.
    pub months: Vec<(String, usize)>,
    /// The months the server did not give, each with why.
    pub failed: Vec<(String, String)>,
}

/// `YYYY-MM` of a date.
pub fn month_of(date: civil::Date) -> String {
    format!("{:04}-{:02}", date.year(), date.month())
}

/// Today's month in UTC, as the server counts months, and the previous one during its first days.
pub fn months_to_read(today: civil::Date) -> Vec<String> {
    let mut months = vec![month_of(today)];
    if today.day() <= PREVIOUS_MONTH_DAYS
        && let Ok(previous) = today.first_of_month().yesterday()
    {
        months.push(month_of(previous));
    }

    months
}

pub fn today() -> civil::Date {
    laravel::now().timestamp().to_zoned_datetime(tz::TimeZone::UTC).date()
}

/// Reads the months to read now and keeps each organization's totals. A month the server does not
/// give (a refusal such as a missing `usage` scope, a 5xx, no answer) changes nothing and is
/// logged, without the token.
pub async fn read(admin: &AdminClient) -> laravel::Result<UsageRead> {
    let organizations = Organization::query()
        .filter(Organization::tenant_id.is_not_null())
        .get()
        .await?;
    let by_tenant: HashMap<&str, i64> = organizations
        .iter()
        .filter_map(|organization| Some((organization.tenant_id.as_deref()?, organization.id)))
        .collect();

    let mut report = UsageRead::default();
    for month in months_to_read(today()) {
        match admin.usage(&month).await {
            Ok(rows) => {
                let kept = keep(&month, &by_tenant, &rows).await?;
                report.months.push((month, kept));
            }
            Err(error) => {
                tracing::warn!(%error, %month, "the cache server did not give the month's usage; nothing changed");
                report.failed.push((month, error.to_string()));
            }
        }
    }

    Ok(report)
}

/// Sums the rows of each organization's tenant over its caches and writes them. A tenant of no
/// organization is left out. Returns how many organizations were written.
async fn keep(month: &str, by_tenant: &HashMap<&str, i64>, rows: &[UsageRow]) -> laravel::Result<usize> {
    let mut totals: BTreeMap<(i64, &str), u64> = BTreeMap::new();
    for organization in by_tenant.values() {
        for metric in SHOWN_METRICS {
            totals.insert((*organization, metric), 0);
        }
    }
    for row in rows {
        if let Some(organization) = by_tenant.get(row.tenant.as_str()) {
            let total = totals.entry((*organization, row.metric.as_str())).or_default();
            *total = total.saturating_add(row.value);
        }
    }

    let read_at = Timestamp::from(laravel::now());
    let written: Vec<_> = totals
        .into_iter()
        .map(|((organization_id, metric), value)| {
            row!(OrganizationUsage {
                organization_id: organization_id,
                month: month,
                metric: metric,
                value: i64::try_from(value).unwrap_or(i64::MAX),
                read_at: read_at,
            })
        })
        .collect();
    let mut chunks = written.into_iter().peekable();
    while chunks.peek().is_some() {
        let chunk: Vec<_> = chunks.by_ref().take(ROWS_PER_STATEMENT).collect();
        OrganizationUsage::upsert(
            chunk,
            (
                OrganizationUsage::organization_id,
                OrganizationUsage::month,
                OrganizationUsage::metric,
            ),
            (OrganizationUsage::value, OrganizationUsage::read_at),
        )
        .await?;
    }

    Ok(by_tenant.len())
}

/// The usage of one organization in `month`: the shown metrics in their order, and when they were
/// read; `None` before the first read.
pub async fn of(organization: &Organization, month: &str) -> laravel::Result<Option<(Vec<(String, i64)>, Timestamp)>> {
    let rows = OrganizationUsage::query()
        .filter(OrganizationUsage::organization_id.eq(organization.id))
        .filter(OrganizationUsage::month.eq(month))
        .get()
        .await?;
    let Some(read_at) = rows.iter().map(|row| row.read_at).max() else {
        return Ok(None);
    };
    let metrics = SHOWN_METRICS
        .iter()
        .map(|metric| {
            let value = rows.iter().find(|row| row.metric == *metric).map_or(0, |row| row.value);
            ((*metric).to_owned(), value)
        })
        .collect();

    Ok(Some((metrics, read_at)))
}
