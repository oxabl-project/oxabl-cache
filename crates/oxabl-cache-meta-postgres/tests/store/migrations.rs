//! Versioned migrations under concurrent starts.

use crate::support::{fresh, options};
use oxabl_cache_core::Error;
use oxabl_cache_core::domain::oidc::SignIn;
use oxabl_cache_core::ids::TenantId;
use oxabl_cache_core::ports::MetadataStore;
use oxabl_cache_e2e::postgres::Postgres;
use oxabl_cache_meta_postgres::PostgresStore;

#[tokio::test(flavor = "multi_thread")]
async fn nodes_starting_together_migrate_once() {
    let database = tokio::task::spawn_blocking(Postgres::shared)
        .await
        .expect("cluster")
        .create_database()
        .await
        .expect("create database");
    let opts = options(&database);
    let starts: Vec<_> = (0..6)
        .map(|_| {
            let opts = opts.clone();
            tokio::spawn(async move { PostgresStore::connect(&opts).await.map(|_| ()) })
        })
        .collect();
    for start in starts {
        start.await.expect("task").expect("every node starts");
    }
    let client = database.connect().await.expect("sql");
    let versions: Vec<i64> = client
        .query(
            "SELECT version FROM schema_migrations ORDER BY version",
            &[],
        )
        .await
        .expect("versions")
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(versions, vec![1, 2, 3, 4, 5, 6, 7, 8]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_database_from_a_newer_release_is_refused() {
    let (_store, database) = fresh().await;
    database
        .connect()
        .await
        .expect("sql")
        .execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (99, 0)",
            &[],
        )
        .await
        .expect("record a newer version");
    let refused = PostgresStore::connect(&options(&database)).await;
    match refused {
        Err(Error::Unavailable(message)) => assert!(message.contains("newer"), "{message}"),
        other => panic!("expected a refusal, got {:?}", other.map(|_| ())),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_requires_tls_refuses_a_database_without_it() {
    let database = tokio::task::spawn_blocking(Postgres::shared)
        .await
        .expect("cluster")
        .create_database()
        .await
        .expect("create database");
    let secure = oxabl_cache_meta_postgres::PostgresOptions::new(database.url());
    assert!(
        PostgresStore::connect(&secure).await.is_err(),
        "no sslmode means TLS is required, and this server offers none"
    );
}

/// The schema of the release before per-issuer audiences.
const BEFORE_AUDIENCES: [&str; 7] = [
    include_str!("../../schema/0001_init.sql"),
    include_str!("../../schema/0002_operator_tokens.sql"),
    include_str!("../../schema/0003_oidc.sql"),
    include_str!("../../schema/0004_gc_leader.sql"),
    include_str!("../../schema/0005_tombstones.sql"),
    include_str!("../../schema/0006_telemetry.sql"),
    include_str!("../../schema/0007_sign_in.sql"),
];

#[tokio::test(flavor = "multi_thread")]
async fn an_upgrade_stores_the_default_audience_of_every_issuer_and_sign_in() {
    let database = tokio::task::spawn_blocking(Postgres::shared)
        .await
        .expect("cluster")
        .create_database()
        .await
        .expect("create database");
    let client = database.connect().await.expect("sql");
    client
        .batch_execute(
            "CREATE TABLE schema_migrations (version BIGINT PRIMARY KEY, applied_at BIGINT NOT NULL)",
        )
        .await
        .expect("migrations table");
    for (index, sql) in BEFORE_AUDIENCES.iter().enumerate() {
        client.batch_execute(sql).await.expect("old schema");
        client
            .execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES ($1, 0)",
                &[&(index as i64 + 1)],
            )
            .await
            .expect("old version");
    }
    let tenant = TenantId::random();
    let issuer = "https://sso.example.com/realms/dev";
    let id = tenant.as_bytes().as_slice();
    client
        .execute(
            "INSERT INTO tenants (tenant_id, name, status, rate, burst, created_at)
             VALUES ($1, 'acme', 0, 50, 200, 1)",
            &[&id],
        )
        .await
        .expect("tenant");
    client
        .execute(
            "INSERT INTO oidc_issuers (tenant_id, issuer, shape, created_at) VALUES ($1, $2, 2, 1)",
            &[&id, &issuer],
        )
        .await
        .expect("issuer");
    client
        .execute(
            "INSERT INTO tenant_sign_in (tenant_id, issuer) VALUES ($1, $2)",
            &[&id, &issuer],
        )
        .await
        .expect("sign-in");

    let store = PostgresStore::connect(&options(&database))
        .await
        .expect("upgrade");
    let (found, sign_in) = store
        .read(move |tx| Ok((tx.issuer(&tenant, issuer)?, tx.sign_in(&tenant)?)))
        .await
        .expect("read");
    let default = format!("oxabl-cache:{tenant}");
    assert_eq!(
        found.expect("the issuer survives").audiences,
        vec![default.clone()],
        "the issuer accepts the default audience, stored"
    );
    assert_eq!(
        sign_in,
        Some(SignIn {
            issuer: issuer.to_owned(),
            client_id: default
        }),
        "the sign-in's client id is the audience it required before"
    );
}
