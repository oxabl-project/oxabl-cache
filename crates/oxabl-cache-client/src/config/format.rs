//! The format version of `.oxabl/cache.toml`: the `format` key, absent in a format 1 file.

use super::error::ConfigError;

/// The highest format of `.oxabl/cache.toml` this client reads.
pub const CACHE_TOML_FORMAT: u64 = 1;

/// The lowest format that holds every key this client's writers write: `Invite::cache_toml`,
/// `TenantAdmin::cache_toml` and `init`.
pub(crate) const WRITTEN_FORMAT: u64 = 1;

/// Each format and the first `oxabl-cache-client` release that reads every key of it. Format 1
/// is the file without `format`; its `[login]` table came with 0.4.0.
const INTRODUCED_IN: [(u64, &str); 1] = [(1, "0.4.0")];

/// The first `oxabl-cache-client` release that reads every key of `format`, or `None` for a
/// format this client does not know.
pub fn cache_toml_min_client(format: u64) -> Option<&'static str> {
    INTRODUCED_IN
        .iter()
        .find(|(known, _)| *known == format)
        .map(|(_, release)| *release)
}

/// The line a writer puts first for `format`: none for format 1, so a format 1 file stays
/// readable by the clients that predate the key.
pub(crate) fn format_line(format: u64) -> String {
    debug_assert!((1..=CACHE_TOML_FORMAT).contains(&format));
    if format > 1 {
        format!("format = {format}\n")
    } else {
        String::new()
    }
}

/// The file's format; a format above [`CACHE_TOML_FORMAT`] is refused here, before any other
/// key is looked at, since its keys may mean something this client does not know.
pub(super) fn check_format(table: &toml::Table) -> Result<u64, ConfigError> {
    let Some(value) = table.get("format") else {
        return Ok(1);
    };
    let format = value
        .as_integer()
        .and_then(|format| u64::try_from(format).ok())
        .filter(|format| *format >= 1)
        .ok_or(ConfigError::Invalid("format"))?;
    if format > CACHE_TOML_FORMAT {
        return Err(ConfigError::NewerFormat {
            found: format,
            reads: CACHE_TOML_FORMAT,
            client: cache_toml_min_client(format),
        });
    }
    Ok(format)
}
