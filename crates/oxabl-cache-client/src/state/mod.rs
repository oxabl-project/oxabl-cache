//! Local state under `$XDG_STATE_HOME/oxabl-cache`: per-cache roster state, the failure log and
//! the stored login sessions.

pub(crate) mod bounded_log;
mod high_water;
mod session_file;

use std::path::{Path, PathBuf};

use oxabl_cache_format::TenantId;
use url::Url;

use crate::activity::Journal;
use crate::error_log::ErrorLog;
pub(crate) use high_water::HighWater;
pub(crate) use session_file::StoredSession;

fn root(override_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = override_dir {
        return Some(dir.to_path_buf());
    }
    let base = match std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME").filter(|v| !v.is_empty())?)
            .join(".local")
            .join("state"),
    };
    Some(base.join("oxabl-cache"))
}

/// `$XDG_STATE_HOME/oxabl-cache`, or `~/.local/state/oxabl-cache`.
pub fn default_state_dir() -> Option<PathBuf> {
    root(None)
}

/// The state directories of one client.
#[derive(Debug, Clone)]
pub(crate) struct StateDirs {
    root: Option<PathBuf>,
}

impl StateDirs {
    pub fn new(override_dir: Option<&Path>) -> Self {
        Self {
            root: root(override_dir),
        }
    }

    pub fn high_water(&self, cache: &str) -> HighWater {
        HighWater::new(self.root.as_ref().map(|root| root.join(cache)))
    }

    /// The failure log of one cache of one tenant.
    pub fn error_log(&self, tenant: &str, cache: &str) -> ErrorLog {
        ErrorLog::new(
            self.root
                .as_ref()
                .map(|root| root.join("errors").join(format!("{tenant}-{cache}.jsonl"))),
        )
    }

    /// The activity journal of one cache of one tenant.
    pub fn journal(&self, tenant: &str, cache: &str) -> Journal {
        Journal::new(
            self.root
                .as_ref()
                .map(|root| root.join("journal").join(format!("{tenant}-{cache}.jsonl"))),
        )
    }

    /// The login session of `tenant` at `server`. Sessions of one tenant at two servers sit in
    /// two files.
    pub fn session(&self, server: &Url, tenant: TenantId) -> StoredSession {
        let server = session_server(server);
        let tenant = tenant.to_text();
        StoredSession::new(
            self.root.as_ref().map(|root| {
                root.join("session")
                    .join(session_file_name(&tenant, &server))
            }),
            server,
            tenant,
        )
    }
}

/// The server a session records: the URL as the `--server` check compares it, which
/// lower-cases the host, drops a default port and the trailing slash.
fn session_server(server: &Url) -> String {
    server.as_str().trim_end_matches('/').to_owned()
}

/// `<tenant>@<server>`, with every character of the server but letters, digits, `.` and `-`
/// spelt `_`. Two servers that map to one name share a file; the server the file records
/// still decides whose session it holds.
fn session_file_name(tenant: &str, server: &str) -> String {
    let spelt: String = server
        .chars()
        .take(200)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{tenant}@{spelt}")
}
