//! Versioned migrations under concurrent starts.

use crate::support::{fresh, options};
use oxabl_cache_core::Error;
use oxabl_cache_core::domain::cache::Cache;
use oxabl_cache_core::domain::oidc::{ClaimCondition, ClientSecret, FlowClient, FlowState, SignIn};
use oxabl_cache_core::ids::{CacheId, TenantId};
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
    assert_eq!(
        versions,
        vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]
    );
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
        Some(SignIn::new(issuer.to_owned(), default)),
        "the sign-in's client id is the audience it required before"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upgrade_starts_the_delete_hold_of_a_suspended_tenant_and_keeps_tokens_unscoped() {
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
    let before = BEFORE_AUDIENCES
        .iter()
        .chain([&include_str!("../../schema/0008_audiences.sql")]);
    for (index, sql) in before.enumerate() {
        client.batch_execute(sql).await.expect("old schema");
        client
            .execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES ($1, 0)",
                &[&(index as i64 + 1)],
            )
            .await
            .expect("old version");
    }
    let (active, suspended) = (TenantId::random(), TenantId::random());
    for (tenant, status) in [(active, 0i64), (suspended, 1)] {
        client
            .execute(
                "INSERT INTO tenants (tenant_id, name, status, rate, burst, created_at)
                 VALUES ($1, $2, $3, 50, 200, 1)",
                &[&tenant.as_bytes().as_slice(), &tenant.to_string(), &status],
            )
            .await
            .expect("tenant");
    }
    client
        .execute(
            "INSERT INTO operator_tokens (credential_id, name, secret_hash, created_at, expires_at)
             VALUES ($1, 'bootstrap', $2, 1, 9999999999)",
            &[&[1u8; 10].as_slice(), &[2u8; 32].as_slice()],
        )
        .await
        .expect("operator token");

    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs() as i64;
    let store = PostgresStore::connect(&options(&database))
        .await
        .expect("upgrade");
    let (active, suspended, tokens) = store
        .read(move |tx| {
            Ok((
                tx.tenant(&active)?,
                tx.tenant(&suspended)?,
                tx.operator_tokens()?,
            ))
        })
        .await
        .expect("read");
    assert_eq!(active.expect("active").suspended_at, None);
    let stamped = suspended
        .expect("suspended")
        .suspended_at
        .expect("a suspended tenant gets a suspension time");
    assert!(
        stamped >= before,
        "the hold starts at the upgrade: {stamped}"
    );
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].scopes, None, "an existing token stays unscoped");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upgrade_leaves_every_issuer_without_a_required_claim_and_one_round_trips() {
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
    let before = BEFORE_AUDIENCES.iter().chain([
        &include_str!("../../schema/0008_audiences.sql"),
        &include_str!("../../schema/0009_operator_scopes.sql"),
    ]);
    for (index, sql) in before.enumerate() {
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

    let store = PostgresStore::connect(&options(&database))
        .await
        .expect("upgrade");
    let found = store
        .read(move |tx| tx.issuer(&tenant, issuer))
        .await
        .expect("read")
        .expect("the issuer survives");
    assert_eq!(
        found.required_claim, None,
        "no issuer gains a required claim"
    );
    let condition = ClaimCondition {
        claim: "hd".to_owned(),
        value_hash: [7; 32],
    };
    let wanted = condition.clone();
    let stored = store
        .transact(move |tx| {
            tx.set_required_claim(&tenant, issuer, Some(&wanted))?;
            tx.issuer(&tenant, issuer)
        })
        .await
        .expect("set");
    assert_eq!(stored.expect("issuer").required_claim, Some(condition));
    let cleared = store
        .transact(move |tx| {
            tx.set_required_claim(&tenant, issuer, None)?;
            tx.issuer(&tenant, issuer)
        })
        .await
        .expect("clear");
    assert_eq!(cleared.expect("issuer").required_claim, None);
    let half = client
        .execute(
            "UPDATE oidc_issuers SET required_claim = 'hd' WHERE tenant_id = $1",
            &[&id],
        )
        .await;
    assert!(half.is_err(), "a claim without its hash is refused");
}

/// The schema of the release before flow client ids.
const BEFORE_SIGN_IN_CLIENTS: [&str; 5] = [
    include_str!("../../schema/0008_audiences.sql"),
    include_str!("../../schema/0009_operator_scopes.sql"),
    include_str!("../../schema/0010_admin_invites.sql"),
    include_str!("../../schema/0011_event_outbox.sql"),
    include_str!("../../schema/0012_webhooks.sql"),
];

#[tokio::test(flavor = "multi_thread")]
async fn a_version_12_sign_in_upgrades_unchanged_and_its_flow_clients_round_trip() {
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
    for (index, sql) in BEFORE_AUDIENCES
        .iter()
        .chain(BEFORE_SIGN_IN_CLIENTS.iter())
        .enumerate()
    {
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
    let default = format!("oxabl-cache:{tenant}");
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
    for audience in [default.as_str(), "0oa-dashboard"] {
        client
            .execute(
                "INSERT INTO oidc_audiences (tenant_id, issuer, audience) VALUES ($1, $2, $3)",
                &[&id, &issuer, &audience],
            )
            .await
            .expect("audience");
    }
    client
        .execute(
            "INSERT INTO tenant_sign_in (tenant_id, issuer, client_id) VALUES ($1, $2, '0oa-dashboard')",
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
    assert_eq!(
        sign_in,
        Some(SignIn::new(issuer.to_owned(), "0oa-dashboard".to_owned())),
        "the sign-in is the same, and every flow uses its client id"
    );
    assert_eq!(
        found.expect("the issuer survives").audiences,
        vec!["0oa-dashboard".to_owned(), default],
        "the issuer accepts the same audiences, so the same tokens sign in"
    );

    let mut wanted = SignIn::new(issuer.to_owned(), "0oa-dashboard".to_owned());
    wanted.device = Some(FlowClient {
        client_id: "0oa-cli".to_owned(),
        secret: Some(ClientSecret::new(
            "fake-device-client-secret-for-tests".to_owned(),
        )),
        state: FlowState::Pending {
            subject: "admin-person".to_owned(),
            until: 86_401,
        },
        set_at: 1,
    });
    wanted.loopback = Some(FlowClient {
        client_id: "0oa-desktop".to_owned(),
        secret: None,
        state: FlowState::Held {
            subject: "admin-person".to_owned(),
        },
        set_at: 2,
    });
    let stored = wanted.clone();
    let read = store
        .transact(move |tx| {
            tx.set_sign_in(&tenant, Some(&stored))?;
            tx.sign_in(&tenant)
        })
        .await
        .expect("set");
    assert_eq!(read.as_ref(), Some(&wanted), "both flows round-trip");
    let gone = store
        .transact(move |tx| {
            tx.delete_issuer(&tenant, issuer)?;
            tx.sign_in(&tenant)
        })
        .await
        .expect("delete the issuer");
    assert_eq!(gone, None);
    let rows: i64 = client
        .query_one("SELECT count(*) FROM sign_in_clients", &[])
        .await
        .expect("count")
        .get(0);
    assert_eq!(
        rows, 0,
        "deleting the sign-in issuer deletes its flow clients"
    );
}

/// The shipped `[defaults] hard_quota`, 20 GiB.
const SHIPPED_DEFAULT: i64 = 20 * 1024 * 1024 * 1024;

#[tokio::test(flavor = "multi_thread")]
async fn an_upgrade_lets_a_cache_with_a_default_quota_follow_its_tenant_and_keeps_a_chosen_one() {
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
    let thirteen = BEFORE_AUDIENCES
        .iter()
        .chain(BEFORE_SIGN_IN_CLIENTS.iter())
        .chain([&include_str!("../../schema/0013_sign_in_clients.sql")]);
    for (index, sql) in thirteen.enumerate() {
        client.batch_execute(sql).await.expect("old schema");
        client
            .execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES ($1, 0)",
                &[&(index as i64 + 1)],
            )
            .await
            .expect("old version");
    }
    let (limited, open) = (TenantId::random(), TenantId::random());
    for (tenant, hard) in [(limited, Some(50_000i64)), (open, None)] {
        client
            .execute(
                "INSERT INTO tenants (tenant_id, name, status, hard_bytes, rate, burst, created_at)
                 VALUES ($1, $2, 0, $3, 50, 200, 1)",
                &[&tenant.as_bytes().as_slice(), &tenant.to_string(), &hard],
            )
            .await
            .expect("tenant");
    }
    let rows = [
        (
            limited,
            50_000i64,
            None,
            "equal to the tenant's quota: it got it by default",
        ),
        (
            limited,
            1_000_000,
            None,
            "above the tenant's quota: the smaller of the two is the tenant's",
        ),
        (limited, SHIPPED_DEFAULT, None, "the shipped default"),
        (
            limited,
            10_000,
            Some(10_000u64),
            "below the tenant's quota: chosen",
        ),
        (
            open,
            SHIPPED_DEFAULT,
            Some(SHIPPED_DEFAULT as u64),
            "the shipped default, tenant without a quota: a lower custom default would shrink it",
        ),
        (
            open,
            5_000,
            Some(5_000),
            "a chosen quota, tenant without one",
        ),
    ];
    let mut expected = Vec::new();
    for (tenant, hard, own, why) in rows {
        let id = CacheId::random();
        client
            .execute(
                "INSERT INTO caches (cache_id, tenant_id, display_name, retention_days, hard_bytes,
                                     epoch, roster_version, live_bytes, pending_bytes, created_at)
                 VALUES ($1, $2, $3, 30, $4, 0, 0, 0, 0, 1)",
                &[
                    &id.as_bytes().as_slice(),
                    &tenant.as_bytes().as_slice(),
                    &id.to_string(),
                    &hard,
                ],
            )
            .await
            .expect("cache");
        expected.push((tenant, id, own, hard, why));
    }

    let store = PostgresStore::connect(&options(&database))
        .await
        .expect("upgrade");
    let stored_hard_bytes = async |id: CacheId| -> i64 {
        client
            .query_one(
                "SELECT hard_bytes FROM caches WHERE cache_id = $1",
                &[&id.as_bytes().as_slice()],
            )
            .await
            .expect("hard_bytes")
            .get(0)
    };
    for (tenant, id, own, hard, why) in expected {
        let found = store
            .read(move |tx| tx.cache(&tenant, &id))
            .await
            .expect("read")
            .expect("the cache survives");
        assert_eq!(found.own_hard_bytes, own, "{why}");
        assert_eq!(
            stored_hard_bytes(id).await,
            hard,
            "the previous release still reads hard_bytes: {why}"
        );
    }
    let (tenant, id) = (limited, expected_first_chosen(&store, limited).await);
    let set = store
        .transact(move |tx| {
            let set = tx.set_cache_hard_bytes(&tenant, &id, Some(7), 7)?;
            Ok((set, tx.cache(&tenant, &id)?.expect("cache").own_hard_bytes))
        })
        .await
        .expect("set");
    assert_eq!((set, stored_hard_bytes(id).await), ((true, Some(7)), 7));
    let cleared = store
        .transact(move |tx| {
            let cleared = tx.set_cache_hard_bytes(&tenant, &id, None, 50_000)?;
            let elsewhere = tx.set_cache_hard_bytes(&open, &id, Some(9), 9)?;
            Ok((
                cleared,
                tx.cache(&tenant, &id)?.expect("cache").own_hard_bytes,
                elsewhere,
            ))
        })
        .await
        .expect("clear");
    assert_eq!(
        (cleared, stored_hard_bytes(id).await),
        ((true, None, false), 50_000),
        "a cache's own quota is set and cleared, with the limit in force, only within its tenant"
    );

    let made = Cache {
        id: CacheId::random(),
        tenant: open,
        display_name: "made after the upgrade".to_owned(),
        retention_days: 30,
        own_hard_bytes: None,
        epoch: 0,
        roster_version: 0,
        live_bytes: 0,
        pending_bytes: 0,
        created_at: 1,
    };
    let made_id = made.id;
    store
        .transact(move |tx| tx.insert_cache(&made, 4_242))
        .await
        .expect("insert");
    assert_eq!(
        stored_hard_bytes(made_id).await,
        4_242,
        "a new cache's row holds the limit in force for the previous release"
    );
}

async fn expected_first_chosen(store: &PostgresStore, tenant: TenantId) -> CacheId {
    store
        .read(move |tx| tx.caches_of(&tenant))
        .await
        .expect("caches")
        .into_iter()
        .find(|cache| cache.own_hard_bytes.is_some())
        .expect("a chosen quota")
        .id
}
