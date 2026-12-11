//! The SQLite store through the metadata port: durability, rollback, guards and migrations.

use oxabl_cache_core::Error;
use oxabl_cache_core::domain::cache::Cache;
use oxabl_cache_core::domain::entry::Entry;
use oxabl_cache_core::domain::oidc::{ClaimCondition, ClientSecret, FlowClient, FlowState, SignIn};
use oxabl_cache_core::domain::pack::{Pack, PackState};
use oxabl_cache_core::domain::segment::{Segment, SegmentKind};
use oxabl_cache_core::domain::tenant::{Tenant, TenantStatus};
use oxabl_cache_core::ids::{
    CacheId, ClientRef, LookupId, NodeId, PackId, PrincipalId, SegmentId, TenantId,
};
use oxabl_cache_core::ports::MetadataStore;
use oxabl_cache_meta_sqlite::SqliteStore;
use std::path::{Path, PathBuf};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(NodeId::random().to_string());
        std::fs::create_dir_all(&path).expect("scratch");
        Self(path)
    }

    fn db(&self) -> PathBuf {
        self.0.join("meta.db")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tenant() -> Tenant {
    Tenant {
        id: TenantId::random(),
        name: "acme".into(),
        status: TenantStatus::Active,
        hard_bytes: None,
        egress_bytes: None,
        rate: 50,
        burst: 200,
        created_at: 1,
        suspended_at: None,
    }
}

fn cache(tenant: TenantId) -> Cache {
    Cache {
        id: CacheId::random(),
        tenant,
        display_name: "c".into(),
        retention_days: 30,
        own_hard_bytes: Some(1000),
        epoch: 0,
        roster_version: 0,
        live_bytes: 0,
        pending_bytes: 0,
        created_at: 1,
    }
}

fn pack(cache: CacheId) -> Pack {
    Pack {
        cache,
        id: PackId::random(),
        namespace: [0; 16],
        uploader: PrincipalId::random(),
        client_ref: ClientRef::random(),
        size: 100,
        etag: None,
        live_bytes: 0,
        state: PackState::Pending,
        lease_until: 10,
        created_at: 1,
        dead_since: None,
        commit_digest: None,
        commit_statuses: None,
    }
}

#[tokio::test]
async fn committed_work_survives_reopening_and_failed_work_leaves_no_trace() {
    let dir = Scratch::new();
    let store = SqliteStore::open(&dir.db()).expect("open");
    let kept = tenant();
    let discarded = tenant();
    let (kept_row, discarded_row) = (kept.clone(), discarded.clone());
    store
        .transact(move |tx| {
            tx.insert_tenant(&kept_row)?;
            Ok(())
        })
        .await
        .expect("commit");
    let failed: Result<(), Error> = store
        .transact(move |tx| {
            tx.insert_tenant(&discarded_row)?;
            Err(Error::NotFound)
        })
        .await;
    assert_eq!(failed, Err(Error::NotFound));
    drop(store);

    let reopened = SqliteStore::open(&dir.db()).expect("reopen");
    let (kept_id, discarded_id) = (kept.id, discarded.id);
    let found = reopened
        .transact(move |tx| Ok((tx.tenant(&kept_id)?, tx.tenant(&discarded_id)?)))
        .await
        .expect("read");
    assert_eq!(found.0, Some(kept));
    assert_eq!(
        found.1, None,
        "a transaction that returned an error was rolled back"
    );
}

#[tokio::test]
async fn a_panic_inside_a_transaction_rolls_it_back_and_the_store_keeps_working() {
    let dir = Scratch::new();
    let store = SqliteStore::open(&dir.db()).expect("open");
    let doomed = tenant();
    let doomed_row = doomed.clone();
    let crashed = store
        .transact(move |tx| -> Result<(), Error> {
            tx.insert_tenant(&doomed_row)?;
            panic!("worker dies mid-transaction")
        })
        .await;
    assert!(
        matches!(crashed, Err(Error::Internal(_))),
        "the panic is reported, not swallowed"
    );
    let doomed_id = doomed.id;
    let present = store
        .transact(move |tx| tx.tenant(&doomed_id))
        .await
        .expect("the store still works");
    assert_eq!(present, None);
}

#[tokio::test]
async fn the_schema_refuses_rows_that_break_its_invariants() {
    let dir = Scratch::new();
    let store = SqliteStore::open(&dir.db()).expect("open");
    let owner = tenant();
    let owned = cache(owner.id);
    let row = pack(owned.id);
    let (owner_row, owned_row, pack_row) = (owner.clone(), owned.clone(), row.clone());
    store
        .transact(move |tx| {
            tx.insert_tenant(&owner_row)?;
            tx.insert_cache(&owned_row, 1_000)?;
            tx.insert_pack(&pack_row)
        })
        .await
        .expect("setup");

    let segment = |pack: PackId| Segment {
        cache: owned.id,
        id: SegmentId::random(),
        pack,
        offset: 24,
        length: 10,
        kind: SegmentKind::Artifact,
        created_at: 1,
        dead_since: None,
    };
    let dangling = segment(PackId::random());
    let refused = store.transact(move |tx| tx.insert_segment(&dangling)).await;
    assert!(
        matches!(refused, Err(Error::Internal(_))),
        "a segment must name an existing pack: {refused:?}"
    );

    let (cache_id, pack_id) = (owned.id, row.id);
    let overdrawn = store
        .transact(move |tx| tx.adjust_pack_live(&cache_id, &pack_id, 101))
        .await;
    assert!(
        matches!(overdrawn, Err(Error::Internal(_))),
        "live bytes cannot exceed the pack size"
    );
    let negative = store
        .transact(move |tx| tx.adjust_cache_bytes(&cache_id, -1, 0))
        .await;
    assert!(
        matches!(negative, Err(Error::Internal(_))),
        "byte counters cannot go negative"
    );

    let twin = Pack {
        id: PackId::random(),
        ..row.clone()
    };
    let duplicate = store.transact(move |tx| tx.insert_pack(&twin)).await;
    assert!(
        matches!(duplicate, Err(Error::Internal(_))),
        "one reservation per client_ref"
    );
}

#[tokio::test]
async fn a_database_written_by_a_newer_release_is_refused() {
    let dir = Scratch::new();
    drop(SqliteStore::open(&dir.db()).expect("open"));
    let raw = rusqlite::Connection::open(dir.db()).expect("raw");
    raw.execute(
        "INSERT INTO schema_migrations (version, applied_at) VALUES (999, 0)",
        [],
    )
    .expect("pretend");
    drop(raw);
    let refused = SqliteStore::open(&dir.db());
    assert!(matches!(refused, Err(Error::Unavailable(message)) if message.contains("newer")));
}

#[tokio::test]
async fn the_database_runs_in_wal_mode() {
    let dir = Scratch::new();
    let _store = SqliteStore::open(&dir.db()).expect("open");
    let raw = rusqlite::Connection::open(dir.db()).expect("raw");
    let mode: String = raw
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .expect("mode");
    assert_eq!(mode, "wal");
}

/// The schema of the release before per-issuer audiences.
const BEFORE_AUDIENCES: [&str; 7] = [
    include_str!("../schema/0001_init.sql"),
    include_str!("../schema/0002_operator_tokens.sql"),
    include_str!("../schema/0003_oidc.sql"),
    include_str!("../schema/0004_gc_leader.sql"),
    include_str!("../schema/0005_tombstones.sql"),
    include_str!("../schema/0006_telemetry.sql"),
    include_str!("../schema/0007_sign_in.sql"),
];

#[tokio::test]
async fn an_upgrade_stores_the_default_audience_of_every_issuer_and_sign_in() {
    let dir = Scratch::new();
    let tenant = TenantId::random();
    let issuer = "https://sso.example.com/realms/dev";
    let raw = rusqlite::Connection::open(dir.db()).expect("raw");
    raw.execute_batch(
        "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at INTEGER NOT NULL)",
    )
    .expect("migrations table");
    for (index, sql) in BEFORE_AUDIENCES.iter().enumerate() {
        raw.execute_batch(sql).expect("old schema");
        raw.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, 0)",
            [index as i64 + 1],
        )
        .expect("old version");
    }
    let id = tenant.as_bytes().as_slice();
    raw.execute(
        "INSERT INTO tenants (tenant_id, name, status, rate, burst, created_at)
         VALUES (?1, 'acme', 0, 50, 200, 1)",
        [id],
    )
    .expect("tenant");
    raw.execute(
        "INSERT INTO oidc_issuers (tenant_id, issuer, shape, created_at) VALUES (?1, ?2, 2, 1)",
        rusqlite::params![id, issuer],
    )
    .expect("issuer");
    raw.execute(
        "INSERT INTO tenant_sign_in (tenant_id, issuer) VALUES (?1, ?2)",
        rusqlite::params![id, issuer],
    )
    .expect("sign-in");
    drop(raw);

    let store = SqliteStore::open(&dir.db()).expect("upgrade");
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

#[tokio::test]
async fn an_upgrade_starts_the_delete_hold_of_a_suspended_tenant_and_keeps_tokens_unscoped() {
    let dir = Scratch::new();
    let raw = rusqlite::Connection::open(dir.db()).expect("raw");
    raw.execute_batch(
        "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at INTEGER NOT NULL)",
    )
    .expect("migrations table");
    let before = BEFORE_AUDIENCES
        .iter()
        .chain([&include_str!("../schema/0008_audiences.sql")]);
    for (index, sql) in before.enumerate() {
        raw.execute_batch(sql).expect("old schema");
        raw.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, 0)",
            [index as i64 + 1],
        )
        .expect("old version");
    }
    let (active, suspended) = (TenantId::random(), TenantId::random());
    for (tenant, status) in [(active, 0), (suspended, 1)] {
        raw.execute(
            "INSERT INTO tenants (tenant_id, name, status, rate, burst, created_at)
             VALUES (?1, ?2, ?3, 50, 200, 1)",
            rusqlite::params![tenant.as_bytes().as_slice(), tenant.to_string(), status],
        )
        .expect("tenant");
    }
    raw.execute(
        "INSERT INTO operator_tokens (credential_id, name, secret_hash, created_at, expires_at)
         VALUES (?1, 'bootstrap', ?2, 1, 9999999999)",
        rusqlite::params![[1u8; 10].as_slice(), [2u8; 32].as_slice()],
    )
    .expect("operator token");
    drop(raw);

    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs() as i64;
    let store = SqliteStore::open(&dir.db()).expect("upgrade");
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

#[tokio::test]
async fn an_upgrade_leaves_every_issuer_without_a_required_claim_and_one_round_trips() {
    let dir = Scratch::new();
    let raw = rusqlite::Connection::open(dir.db()).expect("raw");
    raw.execute_batch(
        "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at INTEGER NOT NULL)",
    )
    .expect("migrations table");
    let before = BEFORE_AUDIENCES.iter().chain([
        &include_str!("../schema/0008_audiences.sql"),
        &include_str!("../schema/0009_operator_scopes.sql"),
    ]);
    for (index, sql) in before.enumerate() {
        raw.execute_batch(sql).expect("old schema");
        raw.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, 0)",
            [index as i64 + 1],
        )
        .expect("old version");
    }
    let tenant = TenantId::random();
    let issuer = "https://sso.example.com/realms/dev";
    let id = tenant.as_bytes().as_slice();
    raw.execute(
        "INSERT INTO tenants (tenant_id, name, status, rate, burst, created_at)
         VALUES (?1, 'acme', 0, 50, 200, 1)",
        [id],
    )
    .expect("tenant");
    raw.execute(
        "INSERT INTO oidc_issuers (tenant_id, issuer, shape, created_at) VALUES (?1, ?2, 2, 1)",
        rusqlite::params![id, issuer],
    )
    .expect("issuer");
    drop(raw);

    let store = SqliteStore::open(&dir.db()).expect("upgrade");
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
}

/// The schema of the release before flow client ids.
const BEFORE_SIGN_IN_CLIENTS: [&str; 5] = [
    include_str!("../schema/0008_audiences.sql"),
    include_str!("../schema/0009_operator_scopes.sql"),
    include_str!("../schema/0010_admin_invites.sql"),
    include_str!("../schema/0011_event_outbox.sql"),
    include_str!("../schema/0012_webhooks.sql"),
];

#[tokio::test]
async fn a_version_12_sign_in_upgrades_unchanged_and_its_flow_clients_round_trip() {
    let dir = Scratch::new();
    let raw = rusqlite::Connection::open(dir.db()).expect("raw");
    raw.execute_batch(
        "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at INTEGER NOT NULL)",
    )
    .expect("migrations table");
    for (index, sql) in BEFORE_AUDIENCES
        .iter()
        .chain(BEFORE_SIGN_IN_CLIENTS.iter())
        .enumerate()
    {
        raw.execute_batch(sql).expect("old schema");
        raw.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, 0)",
            [index as i64 + 1],
        )
        .expect("old version");
    }
    let tenant = TenantId::random();
    let issuer = "https://sso.example.com/realms/dev";
    let id = tenant.as_bytes().as_slice();
    let default = format!("oxabl-cache:{tenant}");
    raw.execute(
        "INSERT INTO tenants (tenant_id, name, status, rate, burst, created_at)
         VALUES (?1, 'acme', 0, 50, 200, 1)",
        [id],
    )
    .expect("tenant");
    raw.execute(
        "INSERT INTO oidc_issuers (tenant_id, issuer, shape, created_at) VALUES (?1, ?2, 2, 1)",
        rusqlite::params![id, issuer],
    )
    .expect("issuer");
    for audience in [default.as_str(), "0oa-dashboard"] {
        raw.execute(
            "INSERT INTO oidc_audiences (tenant_id, issuer, audience) VALUES (?1, ?2, ?3)",
            rusqlite::params![id, issuer, audience],
        )
        .expect("audience");
    }
    raw.execute(
        "INSERT INTO tenant_sign_in (tenant_id, issuer, client_id) VALUES (?1, ?2, '0oa-dashboard')",
        rusqlite::params![id, issuer],
    )
    .expect("sign-in");
    drop(raw);

    let store = SqliteStore::open(&dir.db()).expect("upgrade");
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

    let secret = "fake-device-client-secret-for-tests";
    let mut wanted = SignIn::new(issuer.to_owned(), "0oa-dashboard".to_owned());
    wanted.device = Some(FlowClient {
        client_id: "0oa-cli".to_owned(),
        secret: Some(ClientSecret::new(secret.to_owned())),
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
    assert!(
        !format!("{wanted:?}").contains(secret),
        "Debug output never holds a client secret"
    );
    let stored = wanted.clone();
    let read = store
        .transact(move |tx| {
            tx.set_sign_in(&tenant, Some(&stored))?;
            tx.sign_in(&tenant)
        })
        .await
        .expect("set");
    assert_eq!(read.as_ref(), Some(&wanted), "both flows round-trip");

    let mut fewer = wanted.clone();
    fewer.device = None;
    fewer.loopback.as_mut().expect("loopback").state = FlowState::Active;
    let stored = fewer.clone();
    let read = store
        .transact(move |tx| {
            tx.set_sign_in(&tenant, Some(&stored))?;
            tx.sign_in(&tenant)
        })
        .await
        .expect("replace");
    assert_eq!(
        read,
        Some(fewer),
        "the stored flows become exactly the given ones"
    );

    let gone = store
        .transact(move |tx| {
            tx.delete_issuer(&tenant, issuer)?;
            tx.sign_in(&tenant)
        })
        .await
        .expect("delete the issuer");
    assert_eq!(gone, None);
    let rows: i64 = rusqlite::Connection::open(dir.db())
        .expect("raw")
        .query_row("SELECT count(*) FROM sign_in_clients", [], |row| row.get(0))
        .expect("count");
    assert_eq!(
        rows, 0,
        "deleting the sign-in issuer deletes its flow clients"
    );
}

/// The shipped `[defaults] hard_quota`, 20 GiB.
const SHIPPED_DEFAULT: i64 = 20 * 1024 * 1024 * 1024;

#[tokio::test]
async fn an_upgrade_lets_a_cache_with_a_default_quota_follow_its_tenant_and_keeps_a_chosen_one() {
    let dir = Scratch::new();
    let raw = rusqlite::Connection::open(dir.db()).expect("raw");
    raw.execute_batch(
        "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at INTEGER NOT NULL)",
    )
    .expect("migrations table");
    let thirteen = BEFORE_AUDIENCES
        .iter()
        .chain(BEFORE_SIGN_IN_CLIENTS.iter())
        .chain([&include_str!("../schema/0013_sign_in_clients.sql")]);
    for (index, sql) in thirteen.enumerate() {
        raw.execute_batch(sql).expect("old schema");
        raw.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, 0)",
            [index as i64 + 1],
        )
        .expect("old version");
    }
    let (limited, open) = (TenantId::random(), TenantId::random());
    for (tenant, hard) in [(limited, Some(50_000i64)), (open, None)] {
        raw.execute(
            "INSERT INTO tenants (tenant_id, name, status, hard_bytes, rate, burst, created_at)
             VALUES (?1, ?2, 0, ?3, 50, 200, 1)",
            rusqlite::params![tenant.as_bytes().as_slice(), tenant.to_string(), hard],
        )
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
        raw.execute(
            "INSERT INTO caches (cache_id, tenant_id, display_name, retention_days, hard_bytes,
                                 epoch, roster_version, live_bytes, pending_bytes, created_at)
             VALUES (?1, ?2, ?3, 30, ?4, 0, 0, 0, 0, 1)",
            rusqlite::params![
                id.as_bytes().as_slice(),
                tenant.as_bytes().as_slice(),
                id.to_string(),
                hard
            ],
        )
        .expect("cache");
        expected.push((tenant, id, own, hard, why));
    }
    drop(raw);

    let store = SqliteStore::open(&dir.db()).expect("upgrade");
    let stored_hard_bytes = |id: CacheId| -> i64 {
        rusqlite::Connection::open(dir.db())
            .expect("raw")
            .query_row(
                "SELECT hard_bytes FROM caches WHERE cache_id = ?1",
                [id.as_bytes().as_slice()],
                |row| row.get(0),
            )
            .expect("hard_bytes")
    };
    for (tenant, id, own, hard, why) in expected {
        let found = store
            .read(move |tx| tx.cache(&tenant, &id))
            .await
            .expect("read")
            .expect("the cache survives");
        assert_eq!(found.own_hard_bytes, own, "{why}");
        assert_eq!(
            stored_hard_bytes(id),
            hard,
            "the previous release still reads hard_bytes: {why}"
        );
    }

    let (tenant, id) = (open, CacheId::random());
    let mut made = cache(tenant);
    made.id = id;
    made.own_hard_bytes = None;
    store
        .transact(move |tx| tx.insert_cache(&made, 4_242))
        .await
        .expect("insert");
    assert_eq!(
        stored_hard_bytes(id),
        4_242,
        "a new cache's row holds the limit in force for the previous release"
    );
    let set = store
        .transact(move |tx| {
            let set = tx.set_cache_hard_bytes(&tenant, &id, Some(7), 7)?;
            Ok((set, tx.cache(&tenant, &id)?.expect("cache").own_hard_bytes))
        })
        .await
        .expect("set");
    assert_eq!((set, stored_hard_bytes(id)), ((true, Some(7)), 7));
    let cleared = store
        .transact(move |tx| {
            let cleared = tx.set_cache_hard_bytes(&tenant, &id, None, 4_242)?;
            let elsewhere = tx.set_cache_hard_bytes(&limited, &id, Some(9), 9)?;
            Ok((
                cleared,
                tx.cache(&tenant, &id)?.expect("cache").own_hard_bytes,
                elsewhere,
            ))
        })
        .await
        .expect("clear");
    assert_eq!(
        (cleared, stored_hard_bytes(id)),
        ((true, None, false), 4_242),
        "a cache's own quota is set and cleared, with the limit in force, only within its tenant"
    );
}

#[tokio::test]
async fn deleting_an_entry_by_a_stale_segment_removes_nothing() {
    let owner = tenant();
    let owned = cache(owner.id);
    let row = pack(owned.id);
    let segment = |id: SegmentId| Segment {
        cache: owned.id,
        id,
        pack: row.id,
        offset: 24,
        length: 10,
        kind: SegmentKind::Artifact,
        created_at: 1,
        dead_since: None,
    };
    let (old, current) = (SegmentId::random(), SegmentId::random());
    let (namespace, lookup_id) = ([7u8; 16], LookupId::random());
    let entry = Entry {
        cache: owned.id,
        namespace,
        lookup_id,
        segment_id: current,
        dict_id: None,
        epoch: 0,
        record: vec![1, 2, 3],
        created_at: 1,
    };
    let (owner_row, owned_row, pack_row) = (owner.clone(), owned.clone(), row.clone());
    let (old_row, current_row) = (segment(old), segment(current));
    let dir = Scratch::new();
    let store = SqliteStore::open(&dir.db()).expect("open");
    store
        .transact(move |tx| {
            tx.insert_tenant(&owner_row)?;
            tx.insert_cache(&owned_row, 1_000)?;
            tx.insert_pack(&pack_row)?;
            tx.insert_segment(&old_row)?;
            tx.insert_segment(&current_row)?;
            tx.insert_entry(&entry, 1)
        })
        .await
        .expect("setup");
    let cache_id = owned.id;
    let delete = |segment: SegmentId| {
        store.transact(move |tx| tx.delete_entry(&cache_id, &namespace, &lookup_id, &segment))
    };
    let exists = || {
        store.read(move |tx| {
            Ok(tx
                .entries_naming_segment(&cache_id, &current)?
                .iter()
                .any(|found| found.lookup_id == lookup_id))
        })
    };

    assert_eq!(
        delete(old).await,
        Ok(false),
        "an entry created again under another segment is not the one that was read"
    );
    assert_eq!(exists().await, Ok(true), "the stale delete changed nothing");
    assert_eq!(
        delete(current).await,
        Ok(true),
        "the current segment deletes it"
    );
    assert_eq!(exists().await, Ok(false));
    assert_eq!(
        delete(current).await,
        Ok(false),
        "a second delete finds nothing"
    );
}
