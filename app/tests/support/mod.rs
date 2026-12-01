use app::services::caches::CacheEngine;
use ed25519_dalek::SigningKey;
use laravel::testing::prelude::*;
use oxabl_cache_core::domain::scope::{Scope, ScopeSet};
use oxabl_cache_core::usecases::{CacheSpec, TenantSpec, TokenSpec};

/// A tenant with one cache, an administrator token and a token that may read the cache.
pub struct Tenant {
    pub admin: String,
    pub reader: String,
    pub cache: String,
}

pub async fn tenant(app: &Application) -> Tenant {
    let caches = app.resolve::<CacheEngine>().await;
    let tenant = caches
        .create_tenant(TenantSpec {
            name: "acme".to_owned(),
            hard_bytes: None,
            egress_bytes: None,
            rate: 100,
            burst: 100,
        })
        .await
        .unwrap();
    let admin = caches
        .create_tenant_admin_token(tenant, "admin".to_owned(), None)
        .await
        .unwrap();
    let acting = caches.authenticate(&admin.secret).await.unwrap();
    let owner = SigningKey::from_bytes(&[7; 32]).verifying_key().to_bytes();
    let cache = caches
        .create_cache(
            &acting,
            CacheSpec {
                display_name: "erp".to_owned(),
                retention_days: None,
                hard_bytes: Some(1 << 30),
                owner_keys: vec![owner],
            },
        )
        .await
        .unwrap();
    let reader = caches
        .create_token(
            &acting,
            TokenSpec {
                name: "ci".to_owned(),
                principal: None,
                scopes: ScopeSet::EMPTY.with(Scope::Read),
                caches: vec![cache],
                expires_in_secs: None,
            },
        )
        .await
        .unwrap();

    Tenant {
        admin: admin.secret,
        reader: reader.secret,
        cache: cache.to_string(),
    }
}
