//! What the owner tests make outside the browser: devices that ask to join, an owner vault of
//! format version 1, a stranger's roster, and the facts of a published roster.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use oxabl_cache_crypto::roster_verify::{RosterPins, VerifiedRoster};
use oxabl_cache_crypto::vault::open_vault;
use oxabl_cache_crypto::{ExposeSecret, Identity, MemberEntry, RosterDraft, SecretString};
use oxabl_cache_format::{CacheId, PublicKey, Role};
use serde_json::{Value, json};

/// The work factor of the vaults the world seals: low, so a test opens one quickly. The owner
/// module accepts any factor up to its own.
const WORLD_WORK_FACTOR: u8 = 10;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Result<PublicKey, String> {
    let bytes: Vec<u8> = (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(text.get(index..index + 2).unwrap_or("zz"), 16))
        .collect::<Result<_, _>>()
        .map_err(|_| format!("not hex: {text}"))?;
    bytes.try_into().map_err(|_| format!("not a key: {text}"))
}

fn text<'a>(command: &'a Value, name: &str) -> Result<&'a str, String> {
    command[name]
        .as_str()
        .ok_or_else(|| format!("the command needs {name}"))
}

fn cache_of(command: &Value) -> Result<CacheId, String> {
    CacheId::from_text(text(command, "cache")?).map_err(|error| error.to_string())
}

fn bytes_of(command: &Value, name: &str) -> Result<Vec<u8>, String> {
    STANDARD
        .decode(text(command, name)?)
        .map_err(|error| format!("{name}: {error}"))
}

fn verified(command: &Value) -> Result<VerifiedRoster, String> {
    let owner_keys = command["owner_keys"]
        .as_array()
        .ok_or("the command needs owner_keys")?
        .iter()
        .map(|key| unhex(key.as_str().unwrap_or_default()))
        .collect::<Result<Vec<_>, _>>()?;
    let pins = RosterPins {
        cache_id: cache_of(command)?,
        owner_keys,
        min_version: 0,
    };
    VerifiedRoster::verify(&bytes_of(command, "roster")?, &pins, 0).map_err(|error| error.to_string())
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Owner => "owner",
        Role::Ci => "ci",
        Role::Developer => "developer",
        Role::Reader => "reader",
    }
}

/// A new device: its public descriptor and the join nonce that binds it to the cache.
pub fn device(command: &Value) -> Result<Value, String> {
    let cache = cache_of(command)?;
    let descriptor = Identity::generate()
        .and_then(|identity| identity.descriptor_string())
        .map_err(|error| error.to_string())?;
    let nonce = oxabl_cache_crypto::join::join_nonce(&cache, &descriptor);
    Ok(json!({"descriptor": descriptor, "nonce": nonce}))
}

/// The join nonce that binds `descriptor` to the cache.
pub fn join_nonce(command: &Value) -> Result<Value, String> {
    let nonce = oxabl_cache_crypto::join::join_nonce(&cache_of(command)?, text(command, "descriptor")?);
    Ok(json!({"nonce": nonce}))
}

/// A new owner whose vault has format version 1, which pins no client id: the tenant's default
/// audience. Returns the sealed vault, the first roster and the owner's public key.
pub fn version_1_owner(command: &Value) -> Result<Value, String> {
    let cache = cache_of(command)?;
    let owner = Identity::generate().map_err(|error| error.to_string())?;
    let descriptor = owner.descriptor().map_err(|error| error.to_string())?;
    let entry = MemberEntry::from_descriptor(text(command, "label")?, Role::Owner, &descriptor)
        .map_err(|error| error.to_string())?;
    let roster = RosterDraft::genesis(cache, vec![entry])
        .and_then(|draft| draft.sign(&[&owner]))
        .map_err(|error| error.to_string())?;
    let secret = owner.to_secret_string().map_err(|error| error.to_string())?;
    let document = json!({
        "identity": secret.expose_secret(),
        "version": 1,
        "tenant": text(command, "tenant")?,
        "cache": text(command, "cache")?,
        "owner_keys": [hex(&owner.signing_public())],
        "high_water": 1,
        "issuer": text(command, "issuer")?,
    });
    let mut recipient = age::scrypt::Recipient::new(SecretString::from(text(command, "passphrase")?.to_owned()));
    recipient.set_work_factor(WORLD_WORK_FACTOR);
    let sealed = age::encrypt(&recipient, document.to_string().as_bytes()).map_err(|error| error.to_string())?;
    Ok(json!({
        "vault": STANDARD.encode(sealed),
        "roster": STANDARD.encode(roster),
        "signing_key": hex(&owner.signing_public()),
    }))
}

/// The next roster after `roster`, for the same members, signed by a stranger instead of the
/// cache's owner. Returns it and the stranger's public key.
pub fn stranger_roster(command: &Value) -> Result<Value, String> {
    let current = verified(command)?;
    let stranger = Identity::generate().map_err(|error| error.to_string())?;
    let next = current
        .draft_rotate()
        .and_then(|draft| draft.sign(&[&stranger]))
        .map_err(|error| error.to_string())?;
    Ok(json!({"roster": STANDARD.encode(next), "key": hex(&stranger.signing_public())}))
}

/// The version and the members of a roster the pinned owner keys signed.
pub fn describe_roster(command: &Value) -> Result<Value, String> {
    let roster = verified(command)?;
    let members: Vec<Value> = roster
        .members()
        .iter()
        .map(|member| json!({"label": member.label, "role": role_name(member.role)}))
        .collect();
    Ok(json!({"version": roster.version(), "epoch": roster.epoch(), "members": members}))
}

/// The roster high-water mark a sealed vault holds, opened with its passphrase.
pub fn high_water(command: &Value) -> Result<Value, String> {
    let passphrase = SecretString::from(text(command, "passphrase")?.to_owned());
    let contents = open_vault(&bytes_of(command, "vault")?, &passphrase).map_err(|error| error.to_string())?;
    Ok(json!({"high_water": contents.high_water, "client_id": contents.client_id}))
}
