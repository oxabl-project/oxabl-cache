use laravel::db::AnyTransaction;

/// Billing. An organization keeps its plan, its Stripe customer and subscription, the state of
/// that subscription as the newest Stripe event gave it, the payment grace, and what the app set
/// on its tenant (the limits, and a suspension for billing). `stripe_events` keeps each Stripe
/// event once by its id, without its payload, so a redelivery does nothing.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("organizations", |table| {
            table.string("plan").length(32).nullable();
            table.string("stripe_customer_id").length(255).nullable().unique();
            table.string("stripe_subscription_id").length(255).nullable();
            table.string("stripe_subscription_item_id").length(255).nullable();
            table.string("subscription_status").length(32).nullable();
            table.timestamp("subscription_changed_at").nullable();
            table.timestamp("paid_until").nullable();
            table.timestamp("paid_at").nullable();
            table.timestamp("payment_failed_at").nullable();
            table.timestamp("grace_ends_at").nullable();
            table.timestamp("billing_suspended_at").nullable();
            table.string("tenant_limits").length(255).nullable();
        })
        .await?;

    tx.schema()
        .create("stripe_events", |table| {
            table.id();
            table.string("event_id").length(255).unique();
            table.string("kind").length(64);
            table
                .foreign_id("organization_id")
                .nullable()
                .references("organizations")
                .null_on_delete();
            table.timestamp("occurred_at");
            table.timestamp("received_at");

            table.index(["organization_id"]);
        })
        .await
}
