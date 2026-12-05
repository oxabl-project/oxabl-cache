use laravel::db::AnyTransaction;

/// The operator console. An account of the hosted service is an operator from `operator_since`,
/// which only the deployer's console commands set and clear. `console_audit` keeps every console
/// action, with the operator, the tenant, the before and after, and the reason; it belongs to no
/// organization, so it is kept in both modes. `billing_overrides` keeps the operator's word over
/// billing on an organization's tenant, one row for each kind, until it ends.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("users", |table| {
            table.timestamp("operator_since").nullable();
        })
        .await?;

    tx.schema()
        .create("console_audit", |table| {
            table.id();
            table.foreign_id("actor_id").nullable().references("users").null_on_delete();
            table.string("actor");
            table.string("action").length(64);
            table.string("tenant_id").length(32).nullable();
            table.string("organization").length(32).nullable();
            table.json("before");
            table.json("after");
            table.string("reason").length(500);
            table.timestamp("created_at");

            table.index(["tenant_id", "created_at"]);
        })
        .await?;

    tx.schema()
        .create("billing_overrides", |table| {
            table.id();
            table.foreign_id("organization_id").constrained().cascade_on_delete();
            table.string("kind").length(16);
            table.string("value");
            table.string("basis").length(64).nullable();
            table.foreign_id("actor_id").nullable().references("users").null_on_delete();
            table.string("actor");
            table.string("reason").length(500);
            table.timestamp("created_at");

            table.unique(["organization_id", "kind"]);
        })
        .await
}
