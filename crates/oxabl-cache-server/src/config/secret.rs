//! Secrets named by a `*_file` path or by a `*_env` environment variable.

use std::fmt;
use std::path::{Path, PathBuf};

/// The prefix of the configuration overlay: a secret's variable may not start with it, so
/// a type error of the overlay can never echo a secret.
const OVERLAY_PREFIX: &str = "OXABL_CACHED_";

/// A secret value. It never prints: `Debug` shows `[redacted]`, and there is no `Display`.
#[derive(Clone)]
pub(crate) struct Secret(String);

impl Secret {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    /// The value, for the one call that needs it.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// Where a secret comes from.
#[derive(Debug, Clone)]
pub(crate) enum SecretSource {
    /// A file, read when the secret is needed; the server warns when others can read it.
    File(PathBuf),
    /// An environment variable, read once at start.
    Env { name: String, value: Secret },
}

impl SecretSource {
    /// The file, for a source that is one.
    pub(crate) fn file(&self) -> Option<&Path> {
        match self {
            Self::File(path) => Some(path),
            Self::Env { .. } => None,
        }
    }

    /// Names the source in a message, never its value.
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::File(path) => format!("file {}", path.display()),
            Self::Env { name, .. } => format!("environment variable {name}"),
        }
    }

    /// The secret's text: the file read now, or the variable read at start. `what` names
    /// the secret in the error, such as `key` or `password`.
    pub(crate) fn read(&self, what: &str) -> Result<Secret, String> {
        match self {
            Self::File(path) => std::fs::read_to_string(path)
                .map(Secret::new)
                .map_err(|error| format!("cannot read {what} file {}: {error}", path.display())),
            Self::Env { value, .. } => Ok(value.clone()),
        }
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Reads the environment variable `name` that `key` names. The name must not start with
/// the overlay prefix; the variable must be set and not empty.
pub(crate) fn from_env(key: &str, name: &str) -> Result<Secret, String> {
    if !valid_name(name) {
        return Err(format!(
            "{key} `{name}` is not an environment variable name (letters, digits and `_`)"
        ));
    }
    if name.starts_with(OVERLAY_PREFIX) {
        return Err(format!(
            "{key} `{name}` starts with {OVERLAY_PREFIX}, the prefix of configuration \
             overrides: name a variable outside it"
        ));
    }
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => Ok(Secret::new(value)),
        Ok(_) => Err(format!("{key}: the environment variable {name} is empty")),
        Err(std::env::VarError::NotPresent) => {
            Err(format!("{key}: the environment variable {name} is not set"))
        }
        Err(std::env::VarError::NotUnicode(_)) => Err(format!(
            "{key}: the environment variable {name} is not UTF-8"
        )),
    }
}

/// The source of a secret named by `<key>_file` or `<key>_env`, at most one of them.
pub(crate) fn source(
    key: &str,
    file: Option<String>,
    env: Option<String>,
) -> Result<Option<SecretSource>, String> {
    match (file, env) {
        (Some(_), Some(_)) => Err(format!("{key}_file and {key}_env exclude each other")),
        (Some(path), None) => Ok(Some(SecretSource::File(path.into()))),
        (None, Some(name)) => {
            let value = from_env(&format!("{key}_env"), &name)?;
            Ok(Some(SecretSource::Env { name, value }))
        }
        (None, None) => Ok(None),
    }
}
