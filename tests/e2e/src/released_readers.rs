//! How released `oxabl-cache-client` versions read `.oxabl/cache.toml`, recorded from the
//! `config/repo_file.rs` of their release tags. A test reads a written file with one of them
//! to show which released client refuses it. A reader checks the keys and the types of their
//! values; the values themselves are checked by today's client.

/// The keys a released client reads, at the top level and in `[login]`.
#[derive(Debug, Clone, Copy)]
pub struct ReleasedReader {
    /// The releases that read the file this way.
    pub releases: &'static str,
    top: &'static [&'static str],
    login: &'static [&'static str],
}

/// 0.2.0 to 0.3.0: the five keys, no `[login]` and no `format`.
pub const BEFORE_LOGIN: ReleasedReader = ReleasedReader {
    releases: "0.2.0 to 0.3.0",
    top: &[
        "server",
        "tenant",
        "cache",
        "owner_keys",
        "min_roster_version",
    ],
    login: &[],
};

/// 0.4.0 to 0.5.0: the five keys and `[login]`, no `format`.
pub const WITH_LOGIN: ReleasedReader = ReleasedReader {
    releases: "0.4.0 to 0.5.0",
    top: &[
        "server",
        "tenant",
        "cache",
        "owner_keys",
        "min_roster_version",
        "login",
    ],
    login: &[
        "issuer",
        "client_id",
        "device_client_id",
        "loopback_client_id",
    ],
};

/// The oldest client the project supports: the first that reads a file with `[login]`, which
/// every writer adds for a tenant with sign-in.
pub const OLDEST_SUPPORTED: ReleasedReader = WITH_LOGIN;

fn string(table: &toml::Table, key: &str) -> Result<(), String> {
    match table.get(key) {
        Some(toml::Value::String(_)) => Ok(()),
        Some(_) => Err(format!("`{key}` is not a string")),
        None => Err(format!("`{key}` is missing")),
    }
}

impl ReleasedReader {
    /// Why this release refuses `text`, or `None` when it reads it.
    pub fn refusal(&self, text: &str) -> Option<String> {
        self.check(text).err()
    }

    fn check(&self, text: &str) -> Result<(), String> {
        let table: toml::Table = text.parse().map_err(|e| format!("not TOML: {e}"))?;
        if let Some(key) = table.keys().find(|key| !self.top.contains(&key.as_str())) {
            return Err(format!("unknown key `{key}`"));
        }
        for key in ["server", "tenant", "cache"] {
            string(&table, key)?;
        }
        let keys = table
            .get("owner_keys")
            .and_then(toml::Value::as_array)
            .ok_or("`owner_keys` is not an array")?;
        if keys.is_empty() || !keys.iter().all(toml::Value::is_str) {
            return Err("`owner_keys` is not a list of strings".to_owned());
        }
        if !table
            .get("min_roster_version")
            .and_then(toml::Value::as_integer)
            .is_some_and(|version| version >= 0)
        {
            return Err("`min_roster_version` is not a version".to_owned());
        }
        let Some(login) = table.get("login") else {
            return Ok(());
        };
        let login = login.as_table().ok_or("`login` is not a table")?;
        if let Some(key) = login.keys().find(|key| !self.login.contains(&key.as_str())) {
            return Err(format!("unknown key `login.{key}`"));
        }
        string(login, "issuer")?;
        for key in ["client_id", "device_client_id", "loopback_client_id"] {
            if login.contains_key(key) {
                string(login, key)?;
            }
        }
        Ok(())
    }
}
