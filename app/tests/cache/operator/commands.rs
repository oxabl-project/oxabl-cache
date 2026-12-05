//! The deployer's commands for the operator role: grant, revoke and list, each change in the
//! console audit; refused self-hosted, and for an account whose email is not verified.

use app::models::User;
use laravel::model::update;
use laravel::testing::prelude::*;

use super::{console_audit, hosted_console, self_hosted_console};
use crate::hosted::account;

async fn reread(user: &User) -> User {
    User::find(user.id).await.expect("a query").expect("the account")
}

#[laravel::test(app = hosted_console)]
async fn grant_and_revoke_change_the_role_and_write_the_audit(app: Application) {
    let ada = account("ada@example.test").await;

    app.command("operator:grant ada@example.test --reason 'on call this quarter'")
        .await
        .assert_successful()
        .assert_error_output_contains(
            "ada@example.test has no two-factor sign-in: the console refuses it until it turns it on at /account/two-factor",
        );
    assert!(reread(&ada).await.operator_since.is_some());
    app.get("/console")
        .acting_as(&reread(&ada).await)
        .await
        .assert_status(403);
    let ada = crate::two_factor::turned_on(&ada).await;
    app.get("/console").acting_as(&ada).await.assert_status(200);

    app.command("operator:list")
        .await
        .assert_successful()
        .assert_error_output_contains("ada@example.test since");
    let repeated = app.command("operator:grant ada@example.test").await;
    repeated
        .assert_successful()
        .assert_error_output_contains("is an operator already");
    assert!(
        !repeated.error_output().contains("two-factor"),
        "no warning for an account with two-factor sign-in"
    );

    app.command("operator:revoke ada@example.test")
        .await
        .assert_successful();
    let revoked = reread(&ada).await;
    assert_eq!(revoked.operator_since, None);
    app.get("/console").acting_as(&revoked).await.assert_status(403);

    let audit = console_audit().await;
    let rows: Vec<(&str, &str, Option<&str>, &str)> = audit
        .iter()
        .map(|row| {
            (
                row.action.as_str(),
                row.actor.as_str(),
                row.tenant_id.as_deref(),
                row.reason.as_str(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("operator.granted", "console", None, "on call this quarter"),
            ("operator.revoked", "console", None, "revoked with operator:revoke"),
        ],
        "a repeated grant writes nothing"
    );
    assert_eq!(
        audit[0].before,
        serde_json::json!({"account": "ada@example.test", "operator": false})
    );
    assert_eq!(
        audit[0].after,
        serde_json::json!({"account": "ada@example.test", "operator": true})
    );
    assert_eq!(audit[1].after["operator"], false);
}

#[laravel::test(app = hosted_console)]
async fn an_unverified_or_unknown_account_is_refused(app: Application) {
    let ada = account("ada@example.test").await;
    update!(User::query().filter(User::id.eq(ada.id)) {
        email_verified_at: None::<laravel::time::Timestamp>,
    })
    .await
    .expect("unverified");

    app.command("operator:grant ada@example.test")
        .await
        .assert_failed()
        .assert_error_output_contains("has not verified its email");
    app.command("operator:grant nobody@example.test")
        .await
        .assert_failed()
        .assert_error_output_contains("no account has the email nobody@example.test");
    assert_eq!(reread(&ada).await.operator_since, None);
    assert!(console_audit().await.is_empty());
}

#[laravel::test(app = self_hosted_console)]
async fn self_hosted_the_role_does_not_exist(app: Application) {
    for command in [
        "operator:grant ada@example.test",
        "operator:revoke ada@example.test",
        "operator:list",
    ] {
        app.command(command)
            .await
            .assert_failed()
            .assert_error_output_contains("OPERATOR_TENANT");
    }
}
