//! `.oxabl/cache.toml`, the file a repository commits to pin its cache. The format table is always
//! here; the parser, [`RepoFile::parse`], comes with the `cache-toml` feature. The client, the
//! desktop app and the dashboard's WebAssembly build read the file through it, so they refuse the
//! same files with the same message, and the web app names the minimum client from the same table.

#[cfg(feature = "cache-toml")]
mod repo_file;

#[cfg(feature = "cache-toml")]
pub use repo_file::{
    LoginPins, MAX_BYTES, RepoFile, RepoFileError, owner_key_text, parse_owner_key,
};

/// The highest format of `.oxabl/cache.toml` this release reads.
pub const CACHE_TOML_FORMAT: u64 = 1;

/// Each format and the first `oxabl-cache-client` release that reads every key of it. Format 1
/// is the file without `format`; its `[login]` table came with 0.4.0.
const INTRODUCED_IN: [(u64, &str); 1] = [(1, "0.4.0")];

/// The first `oxabl-cache-client` release that reads every key of `format`, or `None` for a
/// format this release does not know.
pub fn min_client(format: u64) -> Option<&'static str> {
    INTRODUCED_IN
        .iter()
        .find(|(known, _)| *known == format)
        .map(|(_, release)| *release)
}

/// The line a writer puts first for `format`: none for format 1, so a format 1 file stays
/// readable by the clients that predate the key.
pub fn format_line(format: u64) -> String {
    debug_assert!((1..=CACHE_TOML_FORMAT).contains(&format));
    if format > 1 {
        format!("format = {format}\n")
    } else {
        String::new()
    }
}
