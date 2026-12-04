use laravel::db::AnyTransaction;

/// The cache server's events, each kept once by its id; each person's notice preferences in each
/// organization; and the notices mailed, one for each event and person.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("cache_events", |table| {
            table.id();
            table.string("event_id").length(32).unique();
            table.string("kind").length(64);
            table.string("tenant_id").length(32);
            // Empty for an event of a tenant that no organization owns; kept when one is deleted.
            table
                .foreign_id("organization_id")
                .nullable()
                .references("organizations")
                .null_on_delete();
            // The event's `data` as the server sent it: JSON text of ids and numbers.
            table.text("data");
            table.timestamp("occurred_at");
            table.timestamp("received_at");

            table.index(["organization_id"]);
        })
        .await?;

    tx.schema()
        .create("notice_preferences", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("organization_id").constrained().cascade_on_delete();
            table.string("kind").length(32);
            table.boolean("enabled");
            table.timestamps();

            table.unique(["user_id", "organization_id", "kind"]);
        })
        .await?;

    tx.schema()
        .create("notices", |table| {
            table.id();
            table.foreign_id("cache_event_id").constrained().cascade_on_delete();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.timestamp("created_at");

            table.unique(["cache_event_id", "user_id"]);
        })
        .await
}
