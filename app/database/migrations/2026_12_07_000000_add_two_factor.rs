use laravel::db::AnyTransaction;

/// Two-factor sign-in for accounts of the hosted service. An account keeps its TOTP secret
/// encrypted with the app's key, the time it turned two-factor sign-in on (`None` while it is
/// being set up), and the last time step whose code it accepted, so no code works twice. Its
/// recovery codes are kept as SHA-256 hashes, each usable once. `account_audit` keeps what was
/// done to an account's sign-in, by the account or by the deployer.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("users", |table| {
            table.text("two_factor_secret").nullable();
            table.timestamp("two_factor_enabled_at").nullable();
            table.big_integer("two_factor_last_step").nullable();
        })
        .await?;

    tx.schema()
        .create("two_factor_recovery_codes", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("code_hash").length(64);
            table.timestamp("used_at").nullable();
            table.timestamp("created_at");

            table.unique(["user_id", "code_hash"]);
        })
        .await?;

    tx.schema()
        .create("account_audit", |table| {
            table.id();
            table.foreign_id("user_id").nullable().references("users").null_on_delete();
            table.string("account");
            table.string("actor");
            table.string("action").length(64);
            table.string("reason").length(500).nullable();
            table.timestamp("created_at");

            table.index(["user_id", "created_at"]);
        })
        .await
}
