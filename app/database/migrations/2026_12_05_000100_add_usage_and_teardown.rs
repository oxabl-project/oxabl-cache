use laravel::db::AnyTransaction;

/// An organization's deletion and its usage. `status` is `deleting` from the owner's request until
/// the teardown sweep removes the rows; `delete_after` is when the sweep may delete the tenant.
/// `organization_usage` keeps the latest value the server gave for each organization, month and
/// metric. `deleted_organizations` outlives its organization: the audit rows go with it.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("organizations", |table| {
            table.string("status").length(16).default("active");
            table.timestamp("delete_after").nullable();

            table.index(["status", "delete_after"]);
        })
        .await?;

    tx.schema()
        .create("organization_usage", |table| {
            table.id();
            table.foreign_id("organization_id").constrained().cascade_on_delete();
            table.string("month").length(7);
            table.string("metric").length(64);
            table.big_integer("value");
            table.timestamp("read_at");
            table.timestamps();

            table.unique(["organization_id", "month", "metric"]);
        })
        .await?;

    tx.schema()
        .create("deleted_organizations", |table| {
            table.id();
            table.string("public_id").length(32);
            table.string("tenant_id").length(32).nullable();
            table.timestamp("deleted_at");

            table.index(["public_id"]);
        })
        .await
}
