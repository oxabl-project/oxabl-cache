//! The format version of `.oxabl/cache.toml`: the `format` key, absent in a format 1 file. The
//! table and the check live in `oxabl_cache_format::cache_toml`, which every reader shares.

pub(crate) use oxabl_cache_format::cache_toml::format_line;
pub use oxabl_cache_format::cache_toml::{CACHE_TOML_FORMAT, min_client as cache_toml_min_client};

/// The lowest format that holds every key this client's writers write: `Invite::cache_toml`,
/// `TenantAdmin::cache_toml` and `init`.
pub(crate) const WRITTEN_FORMAT: u64 = 1;
