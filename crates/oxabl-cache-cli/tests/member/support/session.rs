//! The login sessions a person's state directory holds, read as the files say: each records
//! the server and the tenant it belongs to.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The session file under `state` that records `tenant` at `server`.
pub fn file(state: &Path, server: &str, tenant: &str) -> Option<PathBuf> {
    let server = server.trim_end_matches('/');
    fs::read_dir(state.join("session"))
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            fs::read_to_string(path)
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .is_some_and(|stored| stored["server"] == server && stored["tenant"] == tenant)
        })
}
