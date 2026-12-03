use laravel::db::AnyTransaction;

/// Organizations of the hosted service, their members and invitations, and the audit log of what
/// was done in them. `tenant_id` stays empty until the organization's tenant is provisioned.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("organizations", |table| {
            table.id();
            table.string("public_id").length(32).unique();
            table.string("name");
            table.string("tenant_id").length(32).nullable().unique();
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("memberships", |table| {
            table.id();
            table.foreign_id("organization_id").constrained().cascade_on_delete();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("role").length(16);
            table.timestamps();

            table.unique(["organization_id", "user_id"]);
            table.index(["user_id"]);
        })
        .await?;

    tx.schema()
        .create("invitations", |table| {
            table.id();
            table.foreign_id("organization_id").constrained().cascade_on_delete();
            table.string("email");
            table.string("role").length(16);
            table.string("token_hash").length(64).unique();
            table.foreign_id("invited_by").nullable().references("users").null_on_delete();
            table.timestamp("expires_at");
            table.timestamp("sent_at");
            table.timestamp("accepted_at").nullable();
            table.timestamp("revoked_at").nullable();
            table.timestamps();

            table.index(["organization_id", "email"]);
        })
        .await?;

    tx.schema()
        .create("audit_log", |table| {
            table.id();
            table.foreign_id("organization_id").constrained().cascade_on_delete();
            table.foreign_id("actor_id").nullable().references("users").null_on_delete();
            table.string("action").length(64);
            table.string("target");
            table.json("details");
            table.timestamp("created_at");

            table.index(["organization_id", "created_at"]);
        })
        .await
}
