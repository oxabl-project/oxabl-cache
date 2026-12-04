use laravel::db::AnyTransaction;

/// Accounts of the hosted service: a password becomes optional, since a person who signs up with
/// a provider has none, and `social_accounts` binds a provider's subject to one account.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("users", |table| {
            table.string("password").nullable().change();
        })
        .await?;

    tx.schema()
        .create("social_accounts", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("provider").length(32);
            table.string("subject");
            table.timestamps();

            table.unique(["provider", "subject"]);
            table.unique(["user_id", "provider"]);
        })
        .await
}
