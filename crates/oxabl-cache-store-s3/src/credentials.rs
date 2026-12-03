//! Credentials read from files named in the configuration, or given as values.

use crate::config::S3Secret;
use oxabl_cache_core::{Error, Result};
use rusty_s3::Credentials;
use std::fs;

fn read(secret: &S3Secret, what: &str) -> Result<String> {
    let (text, source) = match secret {
        S3Secret::File(path) => {
            let text = fs::read_to_string(path).map_err(|error| {
                Error::bad_request(format!(
                    "cannot read {what} file {}: {error}",
                    path.display()
                ))
            })?;
            (text, format!("file {}", path.display()))
        }
        S3Secret::Value { source, value } => (value.clone(), source.clone()),
    };
    let value = text.trim();
    if value.is_empty() {
        return Err(Error::bad_request(format!("{what} {source} is empty")));
    }
    Ok(value.to_owned())
}

/// Reads the key id and the secret, each trimmed of surrounding whitespace.
pub(crate) fn read_both(key_id: &S3Secret, secret: &S3Secret) -> Result<Credentials> {
    Ok(Credentials::new(
        read(key_id, "access key id")?,
        read(secret, "secret access key")?,
    ))
}
