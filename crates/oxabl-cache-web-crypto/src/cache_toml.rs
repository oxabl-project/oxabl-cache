//! The dashboard's reading of a repository's `.oxabl/cache.toml`, to re-pin an owner vault from
//! it. It is the client's parser, so the browser refuses every file the client refuses, with the
//! client's message.

use oxabl_cache_format::cache_toml::RepoFile;
use serde_json::json;

/// The pins of `text` as JSON: `tenant`, `cache`, and from `[login]` the `issuer` and the
/// `client_id` join tokens carry (each `null` when the file does not name it), or the client's
/// reason to refuse the file.
pub fn read_cache_toml(text: &str) -> Result<String, String> {
    let file = RepoFile::parse(text).map_err(|error| error.to_string())?;
    let login = file.login.as_ref();
    Ok(json!({
        "tenant": file.tenant.to_text(),
        "cache": file.cache.to_text(),
        "issuer": login.map(|login| login.vault_issuer()),
        "client_id": login.and_then(|login| login.join_client_id()),
    })
    .to_string())
}
