//! Secrets come from a terminal, a file named by a flag or the `OXABL_CACHE_*` variables the
//! library reads, never from arguments.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use nix::sys::termios::{self, LocalFlags, SetArg, Termios};
use oxabl_cache_client::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

use crate::failure::Failure;

const MAX_FILE_BYTES: u64 = 4096;
const MAX_ID_TOKEN_BYTES: u64 = 16 * 1024;
const PASSPHRASE_VARIABLE: &str = "OXABL_CACHE_IDENTITY_PASSPHRASE";

/// The identity file's passphrase from the environment, if set and not empty.
pub fn environment_passphrase() -> Option<SecretString> {
    std::env::var(PASSPHRASE_VARIABLE)
        .ok()
        .filter(|value| !value.is_empty())
        .map(SecretString::from)
}

/// The content of a secret file: a regular file of at most 4 KiB that no group or other user
/// can access.
pub fn read_secret_file(path: &Path) -> Result<Zeroizing<String>, Failure> {
    read_secret_file_up_to(path, MAX_FILE_BYTES)
}

fn read_secret_file_up_to(path: &Path, limit: u64) -> Result<Zeroizing<String>, Failure> {
    let unusable = |why: &str| Failure::usage(format!("{}: {why}", path.display()));
    let file = File::open(path).map_err(|e| unusable(&e.to_string()))?;
    let meta = file.metadata().map_err(|e| unusable(&e.to_string()))?;
    if !meta.is_file() || meta.len() > limit {
        return Err(unusable(&format!(
            "not a regular file of at most {} KiB",
            limit / 1024
        )));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(unusable("readable by group or others; chmod 600 it"));
    }
    let mut text = Zeroizing::new(String::new());
    file.take(limit)
        .read_to_string(&mut text)
        .map_err(|_| unusable("not UTF-8 text"))?;
    Ok(text)
}

/// A passphrase file holds the passphrase and at most one trailing newline.
pub fn read_passphrase_file(path: &Path) -> Result<SecretString, Failure> {
    let text = read_secret_file(path)?;
    let passphrase = text
        .strip_suffix('\n')
        .map(|t| t.strip_suffix('\r').unwrap_or(t))
        .unwrap_or(&text);
    if passphrase.is_empty() {
        return Err(Failure::usage(format!(
            "{}: the passphrase is empty",
            path.display()
        )));
    }
    Ok(SecretString::from(passphrase.to_owned()))
}

/// A token file holds one token.
pub fn read_token_file(path: &Path) -> Result<SecretString, Failure> {
    let text = read_secret_file(path)?;
    let token = text.trim();
    if token.is_empty() || token.contains(char::is_whitespace) {
        return Err(Failure::usage(format!(
            "{}: the file must hold exactly one token",
            path.display()
        )));
    }
    Ok(SecretString::from(token.to_owned()))
}

/// An ID token file holds one JWT of at most 16 KiB; a token with many groups is long.
pub fn read_id_token_file(path: &Path) -> Result<SecretString, Failure> {
    let text = read_secret_file_up_to(path, MAX_ID_TOKEN_BYTES)?;
    let token = text.trim();
    if token.is_empty() || token.contains(char::is_whitespace) {
        return Err(Failure::usage(format!(
            "{}: the file must hold exactly one ID token",
            path.display()
        )));
    }
    Ok(SecretString::from(token.to_owned()))
}

/// A client secret file holds one secret of 1 to 256 printable ASCII characters and at most
/// one trailing newline. The message of a refusal never quotes the file.
pub fn read_client_secret_file(path: &Path) -> Result<SecretString, Failure> {
    let text = read_secret_file(path)?;
    let secret = text
        .strip_suffix('\n')
        .map(|t| t.strip_suffix('\r').unwrap_or(t))
        .unwrap_or(&text);
    let printable = secret.chars().all(|c| c == ' ' || c.is_ascii_graphic());
    if secret.is_empty() || secret.len() > 256 || !printable {
        return Err(Failure::usage(format!(
            "{}: a client secret is 1 to 256 printable ASCII characters",
            path.display()
        )));
    }
    Ok(SecretString::from(secret.to_owned()))
}

/// Writes `secret` and a newline to a new file of mode 0600, creating missing parent directories
/// with mode 0700. An existing file is refused, never overwritten.
pub fn write_new_secret_file(path: &Path, secret: &SecretString) -> Result<(), Failure> {
    let unwritable = |why: String| Failure::refused(format!("{}: {why}", path.display()));
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .map_err(|e| unwritable(e.to_string()))?;
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => {
                unwritable("exists; a secret file is never overwritten".to_owned())
            }
            _ => unwritable(e.to_string()),
        })?;
    writeln!(file, "{}", secret.expose_secret())
        .and_then(|()| file.sync_all())
        .map_err(|e| {
            let _ = std::fs::remove_file(path);
            unwritable(e.to_string())
        })
}

/// Refuses a path that exists, for a secret file that is about to be created.
pub fn ensure_absent(path: &Path) -> Result<(), Failure> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Err(Failure::refused(format!(
            "{} exists; a secret file is never overwritten",
            path.display()
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Failure::refused(format!("{}: {e}", path.display()))),
    }
}

/// Whether a controlling terminal can be prompted.
pub fn has_terminal() -> bool {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .is_ok()
}

struct Silenced<'a> {
    tty: &'a File,
    original: Termios,
}

impl Drop for Silenced<'_> {
    fn drop(&mut self) {
        let _ = termios::tcsetattr(self.tty, SetArg::TCSAFLUSH, &self.original);
    }
}

/// Reads one line from the controlling terminal with echo off.
pub fn prompt(label: &str) -> Option<SecretString> {
    let tty = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .ok()?;
    let original = termios::tcgetattr(&tty).ok()?;
    let mut silent = original.clone();
    silent.local_flags.remove(LocalFlags::ECHO);
    termios::tcsetattr(&tty, SetArg::TCSAFLUSH, &silent).ok()?;
    let _restore = Silenced {
        tty: &tty,
        original,
    };
    let mut out = &tty;
    write!(out, "{label}: ").ok()?;
    out.flush().ok()?;
    let mut line = Zeroizing::new(String::new());
    let read = BufReader::new(&tty).read_line(&mut line).ok()?;
    let _ = writeln!(out);
    let secret = line.trim_end_matches(['\n', '\r']);
    (read > 0 && !secret.is_empty()).then(|| SecretString::from(secret.to_owned()))
}

/// Prompts twice and returns the passphrase only when both entries agree.
pub fn prompt_new(label: &str) -> Option<SecretString> {
    use oxabl_cache_client::ExposeSecret;
    let first = prompt(label)?;
    let second = prompt(&format!("{label} (again)"))?;
    (first.expose_secret() == second.expose_secret()).then_some(first)
}
