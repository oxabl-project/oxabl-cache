use std::path::Path;
use std::process::{Command, Stdio};

use oxabl_cache_client::{
    Identity, SecretString, create_identity_file, join, open_identity_file, save_passphrase,
};
use serde_json::json;

use crate::cli::JoinArgs;
use crate::context::Context;
use crate::failure::Failure;
use crate::output::print_json;

/// Bytes of the random passphrase of an identity file `join` creates.
const PASSPHRASE_BYTES: usize = 32;

fn random_passphrase() -> Result<SecretString, Failure> {
    let mut bytes = [0u8; PASSPHRASE_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| Failure::refused("the random generator failed"))?;
    let text: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(SecretString::from(text))
}

/// The device identity: the existing file, unlocked, or a new one whose random passphrase goes
/// to the operating system's keyring and is never shown.
fn device_identity(context: &Context, path: &Path) -> Result<(Identity, bool), Failure> {
    if path.is_file() {
        let passphrase = match context.passphrase(Some(path))? {
            Some(passphrase) => passphrase,
            None => crate::secrets::prompt("Identity passphrase")
                .ok_or_else(|| Failure::usage("no passphrase was entered"))?,
        };
        let identity = open_identity_file(path, &passphrase)
            .map_err(|e| Failure::refused(format!("{}: {e}", path.display())))?;
        return Ok((identity, false));
    }
    let passphrase = match context.passphrase(None) {
        Ok(Some(passphrase)) => passphrase,
        _ => {
            let passphrase = random_passphrase()?;
            save_passphrase(path, &passphrase).map_err(|e| {
                Failure::refused(format!(
                    "no keyring to keep the new identity's passphrase in ({e}): pass --passphrase-file"
                ))
            })?;
            passphrase
        }
    };
    let identity = create_identity_file(path, &passphrase)
        .map_err(|e| Failure::refused(format!("{}: {e}", path.display())))?;
    Ok((identity, true))
}

/// Shows the sign-in page: the `BROWSER` program when set, else `xdg-open`, and always the
/// address on stderr.
pub fn open_page(url: &str) {
    eprintln!("Sign in at: {url}");
    let program = std::env::var("BROWSER")
        .ok()
        .filter(|program| !program.is_empty())
        .unwrap_or_else(|| "xdg-open".to_owned());
    let _ = Command::new(program)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Makes or opens the device identity, signs in through the browser with a nonce that binds
/// it, and files a join request for it.
pub async fn run(context: &Context, args: JoinArgs) -> Result<(), Failure> {
    let config = context.session_config()?;
    let path = context.identity_target()?;
    let (identity, created) = device_identity(context, &path)?;
    let descriptor = identity.descriptor_string().map_err(Failure::refused)?;
    let filed = join(
        &config,
        &descriptor,
        args.issuer.as_deref(),
        args.client_id.as_deref(),
        &|notice| eprintln!("note: {notice}"),
        &open_page,
    )
    .await
    .map_err(|error| match error {
        oxabl_cache_client::LoginError::Config(_) => Failure::usage(error),
        other => Failure::refused(other),
    })?;
    if context.json {
        print_json(&json!({
            "request": filed.request,
            "identity_file": path,
            "identity_created": created,
            "descriptor": descriptor,
            "expires_at": filed.expires_at,
        }));
    } else {
        println!(
            "asked to join as {}; an owner's approval adds this device. `oxabl-cache status` shows when it is in.",
            filed.request
        );
    }
    Ok(())
}
