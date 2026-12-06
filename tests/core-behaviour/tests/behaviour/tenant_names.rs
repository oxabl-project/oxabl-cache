//! The name of a new tenant is strict; the name of an existing one is never checked.

use crate::support::Env;
use crate::support::clock::TestClock;
use crate::support::env::open_engine;
use crate::support::scratch::Scratch;
use oxabl_cache_core::Config;
use oxabl_cache_core::Error;
use oxabl_cache_core::config::SingleTenant;
use oxabl_cache_core::domain::principal::Caller;
use oxabl_cache_core::domain::scope::{Grant, Scope, ScopeSet};
use oxabl_cache_core::domain::tenant::{Tenant, TenantStatus};
use oxabl_cache_core::ids::{PrincipalId, TenantId};
use oxabl_cache_core::ports::MetadataStore;
use oxabl_cache_core::usecases::{CacheSpec, TenantSpec};

fn spec(name: &str) -> TenantSpec {
    TenantSpec {
        name: name.into(),
        hard_bytes: None,
        egress_bytes: None,
        rate: 50,
        burst: 200,
    }
}

const LONGEST: &str = "a234567890123456789012345678901234567890123456789012345678901234";

#[tokio::test]
async fn a_new_tenant_name_is_letters_digits_and_a_little_punctuation() {
    let env = Env::new().await;
    let accepted = [
        "Initech",
        "Acme Inc.",
        "Smith & Sons, Ltd.",
        "O'Brien-Lee",
        "acme_ci",
        "o_11yhcqdfck9s9s89m0jkjq4bc9",
        "7",
        LONGEST,
    ];
    assert_eq!(LONGEST.len(), 64);
    for name in accepted {
        env.engine
            .create_tenant(spec(name))
            .await
            .unwrap_or_else(|error| panic!("{name:?} is refused: {error}"));
    }
    let too_long = format!("{LONGEST}x");
    let refused = [
        "",
        too_long.as_str(),
        " Acme",
        "Acme ",
        "Acme  Inc",
        ".acme",
        "-acme",
        "_acme",
        "&acme",
        "'acme",
        "Acme\tInc",
        "Acme\nInc",
        "Acme\u{0}",
        "Acme\u{7f}",
        "Müller GmbH",
        "Acme\u{a0}Inc",
        "Acme (Canada)",
        "acme/ci",
        "acme\\ci",
        "<b>",
        "a;b",
        "a:b",
    ];
    let before = env.engine.list_tenants().await.expect("list").len();
    for name in refused {
        let error = env
            .engine
            .create_tenant(spec(name))
            .await
            .expect_err(&format!("{name:?} is accepted"));
        match error {
            Error::BadRequest(message) => assert!(
                message.contains("1 to 64 characters"),
                "{name:?}: the error states the rule: {message}"
            ),
            other => panic!("{name:?}: {other}"),
        }
    }
    let after = env.engine.list_tenants().await.expect("list").len();
    assert_eq!(after, before, "a refused name creates nothing");
}

#[tokio::test]
async fn a_tenant_name_that_differs_only_in_ascii_case_is_taken() {
    let env = Env::new().await;
    for name in ["ACME", "Acme", "aCmE"] {
        let error = env
            .engine
            .create_tenant(spec(name))
            .await
            .expect_err(&format!("{name:?} is accepted next to acme"));
        assert!(matches!(error, Error::Conflict(_)), "{name:?}: {error}");
    }
    env.engine
        .create_tenant(spec("acme two"))
        .await
        .expect("a different name");
}

async fn store_old_name(env: &Env, name: &str) -> TenantId {
    let tenant = Tenant {
        id: TenantId::random(),
        name: name.into(),
        status: TenantStatus::Active,
        hard_bytes: None,
        egress_bytes: None,
        rate: 50,
        burst: 200,
        created_at: 1,
        suspended_at: None,
    };
    let id = tenant.id;
    env.meta
        .transact(move |tx| tx.insert_tenant(&tenant).map(|_| ()))
        .await
        .expect("store a tenant as an older version did");
    id
}

#[tokio::test]
async fn a_tenant_stored_with_a_refused_name_is_listed_read_and_served() {
    let env = Env::new().await;
    let old = "  Müller (Zürich) / old  ";
    let id = store_old_name(&env, old).await;

    let listed = env.engine.list_tenants().await.expect("list");
    assert!(
        listed
            .iter()
            .any(|tenant| tenant.id == id && tenant.name == old)
    );
    assert_eq!(env.engine.get_tenant(id).await.expect("get").name, old);

    let admin = Caller {
        tenant: id,
        principal: PrincipalId::random(),
        grants: vec![Grant {
            cache: None,
            scopes: ScopeSet::EMPTY.with(Scope::TenantAdmin),
        }],
    };
    env.engine
        .create_cache(
            &admin,
            CacheSpec {
                display_name: "codebase".into(),
                retention_days: None,
                hard_bytes: None,
                owner_keys: vec![env.keys.owner_public()],
            },
        )
        .await
        .expect("a tenant with an old name still serves");
    env.engine
        .set_tenant_status(id, TenantStatus::Suspended)
        .await
        .expect("an operator action on it");
}

fn single(name: &str) -> Config {
    Config {
        single_tenant: Some(SingleTenant {
            name: name.into(),
            admin: None,
        }),
        ..Config::default()
    }
}

#[tokio::test]
async fn a_single_tenant_name_is_checked_only_when_the_tenant_is_created() {
    let dir = Scratch::new();
    let clock = TestClock::new();
    let (engine, _) = open_engine(dir.path(), &clock, single("Bad/Name")).await;
    let error = engine
        .ensure_single_tenant()
        .await
        .expect_err("a bad name would create a tenant");
    assert!(
        matches!(&error, Error::BadRequest(message) if message.contains("1 to 64 characters")),
        "{error}"
    );
    assert!(engine.list_tenants().await.expect("list").is_empty());
    drop(engine);

    let (engine, meta) = open_engine(dir.path(), &clock, single("Old/Name")).await;
    let old = Tenant {
        id: TenantId::random(),
        name: "Old/Name".into(),
        status: TenantStatus::Active,
        hard_bytes: None,
        egress_bytes: None,
        rate: 50,
        burst: 200,
        created_at: 1,
        suspended_at: None,
    };
    let id = old.id;
    meta.transact(move |tx| tx.insert_tenant(&old).map(|_| ()))
        .await
        .expect("store");
    let found = engine.ensure_single_tenant().await.expect("start");
    assert_eq!(found, Some(id), "an existing tenant is adopted as it is");
    assert_eq!(engine.list_tenants().await.expect("list").len(), 1);

    engine
        .create_tenant(spec("legacy"))
        .await
        .expect("another tenant");
    let (other, _) = open_engine(dir.path(), &clock, single("Legacy")).await;
    let error = other
        .ensure_single_tenant()
        .await
        .expect_err("a name that differs only in case is taken");
    assert!(
        matches!(&error, Error::BadRequest(message) if message.contains("letter case")),
        "{error}"
    );
}
