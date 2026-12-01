use std::path::PathBuf;

use laravel::config::Section;
use oxabl_cache_core::ids::CacheId;
use oxabl_cache_core::ports::{AssembledPack, PackAssembler, PackPart, SystemClock};
use oxabl_cache_core::{Config, Engine, Error};
use oxabl_cache_meta_sqlite::SqliteStore;
use oxabl_cache_store_fs::FsStore;

pub type CacheEngine = Engine<SqliteStore, FsStore, NoCompaction, SystemClock>;

#[derive(Debug, Clone, Section)]
pub struct CacheConfig {
    #[env("OXABL_META_PATH", default = "storage/app/meta.sqlite")]
    pub meta_path: String,
    #[env("OXABL_STORE_DIR", default = "storage/app/objects")]
    pub store_dir: String,
}

pub fn open(config: &CacheConfig, public_url: &str) -> laravel::Result<CacheEngine> {
    let meta = SqliteStore::open(&PathBuf::from(&config.meta_path))?;
    let store = FsStore::open(PathBuf::from(&config.store_dir), public_url, vec![url_key()?])?;

    Ok(Engine::new(meta, store, NoCompaction, SystemClock, Config::default()))
}

// Object URLs signed with this key stop working on restart; no route in this app hands them out yet...
fn url_key() -> laravel::Result<[u8; 32]> {
    let mut key = [0u8; 32];
    getrandom::fill(&mut key).map_err(|error| Error::internal(format!("url key: {error}")))?;

    Ok(key)
}

/// Compaction stays in `oxabl-cache-server`, which owns the pack layout.
#[derive(Debug, Clone, Copy)]
pub struct NoCompaction;

impl PackAssembler for NoCompaction {
    fn assemble(&self, _cache: &CacheId, _parts: Vec<PackPart>) -> oxabl_cache_core::Result<AssembledPack> {
        Err(Error::NotConfigured("compaction"))
    }
}
