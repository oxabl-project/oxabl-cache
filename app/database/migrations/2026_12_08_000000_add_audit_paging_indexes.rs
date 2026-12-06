use laravel::db::AnyTransaction;

/// The audit views page by `id`, newest first, inside one organization or one tenant. These
/// indexes serve that read without a sort; the earlier `(organization_id, created_at)` and
/// `(tenant_id, created_at)` indexes cannot.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("audit_log", |table| {
            table.index(["organization_id", "id"]);
        })
        .await?;

    tx.schema()
        .alter("console_audit", |table| {
            table.index(["tenant_id", "id"]);
        })
        .await
}
