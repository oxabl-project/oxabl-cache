//! Seeds the metadata store named by `OXABL_META_PATH` with a tenant, one cache, an
//! administrator token and a reader token, and prints them with the cache id as JSON.
//! The browser tests sign in with them.

use app::services::caches::{self, CacheConfig};

#[path = "../tests/support/seed.rs"]
mod seed;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let config = CacheConfig {
        meta_path: std::env::var("OXABL_META_PATH").expect("OXABL_META_PATH is not set"),
        store_dir: std::env::var("OXABL_STORE_DIR").expect("OXABL_STORE_DIR is not set"),
    };
    let engine = caches::open(&config, "http://localhost").expect("the cache engine opens");
    let tenant = seed::seed(&engine).await;
    let json = serde_json::json!({ "admin": tenant.admin, "reader": tenant.reader, "cache": tenant.cache });
    println!("{json}");
}
