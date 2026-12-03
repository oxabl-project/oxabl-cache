//! Secrets read from files or environment variables named in the configuration, never
//! from its text, and the claim key `keygen` prints.

use crate::config::{Config, Metadata, SecretSource, StoreConfig, Transport};
use nix::unistd::{Gid, getegid, getgroups};
use oxabl_cache_core::domain::claim_key::ClaimKey;
use oxabl_cache_store_s3::S3Secret;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

fn decode(text: &str) -> Option<[u8; 32]> {
    oxabl_cache_core::encoding::hex_decode(text)
}

/// Reads one or two 32-byte keys, each as 64 lowercase hex characters, one per line or
/// separated by a comma. The first signs object URLs; all verify.
pub(crate) fn read_url_keys(source: &SecretSource) -> Result<Vec<[u8; 32]>, String> {
    let text = source.read("key")?;
    let keys: Vec<[u8; 32]> = text
        .expose()
        .split(['\n', ','])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            decode(line).ok_or_else(|| {
                format!(
                    "the URL key in {}: a key is 64 lowercase hex characters",
                    source.describe()
                )
            })
        })
        .collect::<Result<_, _>>()?;
    if keys.is_empty() || keys.len() > 2 {
        return Err(format!(
            "the URL key in {}: expected one or two keys",
            source.describe()
        ));
    }
    Ok(keys)
}

/// Whether a file with this mode and group can be read by anyone but its owner, apart from
/// the group the process itself runs in: mode 0440 with `fsGroup` is how a Kubernetes Secret
/// volume reaches a non-root container.
fn exposed(mode: u32, group: u32) -> bool {
    match mode & 0o077 {
        0 => false,
        0o040 => !runs_in(group),
        _ => true,
    }
}

fn runs_in(group: u32) -> bool {
    let group = Gid::from_raw(group);
    getegid() == group || getgroups().is_ok_and(|groups| groups.contains(&group))
}

/// The secret files this configuration makes the server read; a secret from the
/// environment has none. The URL key is read only by a local-disk store; an S3 store's
/// provider signs its URLs.
pub(crate) fn secret_files(config: &Config) -> Vec<&Path> {
    let mut files = Vec::new();
    if let Transport::Tls { key, .. } = &config.transport {
        files.extend(key.file());
    }
    if let Metadata::Postgres {
        password: Some(password),
        ..
    } = &config.metadata
    {
        files.extend(password.file());
    }
    match &config.store {
        StoreConfig::Fs { .. } => {
            files.extend(config.url_key.as_ref().and_then(SecretSource::file))
        }
        StoreConfig::S3(s3) => {
            if let S3Secret::File(path) = &s3.secret_access_key {
                files.push(path.as_path());
            }
        }
    }
    files.extend(config.claim_key.as_ref().and_then(SecretSource::file));
    files.extend(
        config
            .notify
            .as_ref()
            .and_then(|notify| notify.secret.file()),
    );
    files
}

/// Warns through `warn` when a secret file can be read by users other than the process's own.
pub(crate) fn check_permissions(path: &Path, warn: impl FnOnce(String)) {
    if let Ok(meta) = fs::metadata(path)
        && exposed(meta.permissions().mode(), meta.gid())
    {
        warn(format!(
            "{} is readable by other users; chmod 600 it",
            path.display()
        ));
    }
}

/// A fresh random key as 64 lowercase hex characters and a newline: the form the key
/// files and variables hold.
pub(crate) fn fresh_key_text() -> Result<String, String> {
    let mut key = [0u8; 32];
    getrandom::fill(&mut key).map_err(|error| format!("randomness: {error}"))?;
    Ok(format!(
        "{}\n",
        oxabl_cache_core::encoding::hex_encode(&key)
    ))
}

/// Creates a key file with a fresh random key if it does not exist; returns whether it did.
pub(crate) fn create_if_missing(path: &Path) -> Result<bool, String> {
    let text = fresh_key_text()?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
    {
        Ok(mut file) => {
            file.write_all(text.as_bytes())
                .and_then(|()| file.sync_all())
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(format!("cannot create {}: {error}", path.display())),
    }
}

/// Reads the claim-hash key: 64 lowercase hex characters.
pub(crate) fn read_claim_key(source: &SecretSource) -> Result<ClaimKey, String> {
    let text = source.read("key")?;
    decode(text.expose().trim())
        .map(ClaimKey::new)
        .ok_or_else(|| {
            format!(
                "the claim key in {} is not 64 lowercase hex characters",
                source.describe()
            )
        })
}
