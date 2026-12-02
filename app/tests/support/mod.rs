mod seed;

use app::services::caches::CacheEngine;
use laravel::testing::prelude::*;

pub use seed::Tenant;

pub async fn tenant(app: &Application) -> Tenant {
    let caches = app.resolve::<CacheEngine>().await;
    seed::seed(&caches).await
}
