use laravel::model::model;
use laravel::time::Timestamp;

/// The latest value the cache server gave for one organization, month (`YYYY-MM`, UTC) and
/// metric, summed over the tenant's caches. The daily usage job writes it; a later read replaces
/// it.
#[model(table = "organization_usage")]
pub struct OrganizationUsage {
    pub id: i64,
    pub organization_id: i64,
    pub month: String,
    pub metric: String,
    pub value: i64,
    pub read_at: Timestamp,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
