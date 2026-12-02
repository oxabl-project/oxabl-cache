//! The owner's operations, in plain Rust: the same calls the WebAssembly bindings make.

use oxabl_cache_crypto::id_token::KeySet;
use oxabl_cache_crypto::join::{
    ApprovalRule, JoinDecision, JoinRequest, JoinScope, MAX_PER_PASS, plan_admissions,
};
use oxabl_cache_crypto::vault::{
    VaultContents, client_id_valid, default_client_id, generate_passphrase, open_vault, seal_vault,
};
use oxabl_cache_crypto::{
    ExposeSecret, Identity, MemberEntry, RosterDraft, RosterPins, SecretString, VerifiedRoster,
};
use oxabl_cache_format::{CacheId, Role, TenantId};
use serde_json::{Value, json};

/// Largest request list or rule list read, in bytes.
const MAX_INPUT_BYTES: usize = 1024 * 1024;
const MAX_RULES: usize = 64;
const MAX_ISSUER_BYTES: usize = 512;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Owner => "owner",
        Role::Ci => "ci",
        Role::Developer => "developer",
        Role::Reader => "reader",
    }
}

fn joining_role(name: &str) -> Result<Role, String> {
    match name {
        "reader" => Ok(Role::Reader),
        "developer" => Ok(Role::Developer),
        _ => Err("a joining device is a reader or a developer".to_owned()),
    }
}

fn json_list(text: &str, what: &str) -> Result<Vec<Value>, String> {
    if text.len() > MAX_INPUT_BYTES {
        return Err(format!("the {what} are too large"));
    }
    match serde_json::from_str(text) {
        Ok(Value::Array(list)) => Ok(list),
        _ => Err(format!("the {what} are not a JSON list")),
    }
}

fn field(value: &Value, name: &str, what: &str) -> Result<String, String> {
    value
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("a {what} has no `{name}`"))
}

/// What one approval made: the outcomes as JSON, and the signed roster to publish when it
/// added anyone.
#[derive(Debug)]
pub struct Approval {
    pub outcomes: String,
    pub roster: Option<Vec<u8>>,
    pub version: Option<u64>,
}

/// An opened owner vault. The identity and the passphrase stay in this value.
pub struct Vault {
    contents: VaultContents,
    passphrase: SecretString,
}

impl Vault {
    /// Opens a sealed vault; a wrong passphrase opens nothing.
    pub fn open(sealed: &[u8], passphrase: String) -> Result<Vault, String> {
        let passphrase = SecretString::from(passphrase);
        let contents = open_vault(sealed, &passphrase).map_err(|e| e.to_string())?;
        Ok(Vault {
            contents,
            passphrase,
        })
    }

    fn pins(&self) -> RosterPins {
        RosterPins {
            cache_id: self.contents.cache,
            owner_keys: self.contents.owner_keys.clone(),
            min_version: 0,
        }
    }

    /// The public part as JSON: tenant, cache, pinned owner keys (hex), the owner's own signing
    /// key, the issuer, the client id (the audience join requests must carry) and the
    /// high-water mark.
    pub fn summary(&self) -> String {
        json!({
            "tenant": self.contents.tenant.to_text(),
            "cache": self.contents.cache.to_text(),
            "owner_keys": self.contents.owner_keys.iter().map(|k| hex(k)).collect::<Vec<_>>(),
            "signing_key": hex(&self.contents.identity.signing_public()),
            "issuer": self.contents.issuer,
            "client_id": self.contents.client_id,
            "high_water": self.contents.high_water,
        })
        .to_string()
    }

    fn verified(&self, roster: &[u8]) -> Result<VerifiedRoster, String> {
        VerifiedRoster::verify(roster, &self.pins(), self.contents.high_water)
            .map_err(|e| e.to_string())
    }

    /// Verifies a roster against the vault's pins and high-water mark, as JSON: version,
    /// epoch and members with role and signing keys.
    pub fn verify_roster(&self, roster: &[u8]) -> Result<String, String> {
        let roster = self.verified(roster)?;
        let members: Vec<Value> = roster
            .members()
            .iter()
            .map(|m| {
                json!({
                    "label": m.label,
                    "role": role_name(m.role),
                    "sign_keys": m.sign_keys.iter().map(|k| hex(k)).collect::<Vec<_>>(),
                })
            })
            .collect();
        Ok(json!({
            "version": roster.version(),
            "epoch": roster.epoch(),
            "members": members,
        })
        .to_string())
    }

    /// Decides the pending `requests` (the server's list) on their own proof against the
    /// vault's issuer and `jwks`, admits the verified ones the owner `chose` (`[{id, role}]`)
    /// or a rule matches (`[{claim, value, role}]`), and signs the next roster over `roster`
    /// when anyone is added. Nothing the server says is trusted: the roster must verify
    /// against the vault's pins, and every request against the issuer.
    pub fn approve(
        &self,
        roster: &[u8],
        jwks: &[u8],
        requests: &str,
        rules: &str,
        chosen: &str,
        now: i64,
    ) -> Result<Approval, String> {
        let issuer = self
            .contents
            .issuer
            .as_deref()
            .ok_or("the vault pins no sign-in issuer")?;
        let keys = KeySet::parse(jwks).ok_or("the issuer's key set is not valid")?;
        let current = self.verified(roster)?;
        let requests = parse_requests(requests)?;
        let rules = parse_rules(rules)?;
        let chosen = parse_chosen(chosen)?;
        let scope = JoinScope {
            keys: &keys,
            issuer: issuer.trim_end_matches('/'),
            audience: &self.contents.client_id,
            cache: &self.contents.cache,
            now,
        };
        let plan = plan_admissions(current.members(), &requests, scope, &rules, &chosen);
        let outcomes = outcomes_json(&plan.outcomes);
        if plan.added.is_empty() {
            return Ok(Approval {
                outcomes,
                roster: None,
                version: None,
            });
        }
        let root = current
            .unwrap_root_key(&self.contents.identity)
            .map_err(|e| e.to_string())?;
        let draft = current
            .draft_add_members(&root, plan.added)
            .map_err(|e| e.to_string())?;
        let signed = draft
            .sign(&[&self.contents.identity])
            .map_err(|e| e.to_string())?;
        Ok(Approval {
            outcomes,
            roster: Some(signed),
            version: Some(draft.version()),
        })
    }

    /// Pins another sign-in issuer and client id, and returns the vault sealed again under the
    /// same passphrase, with the owner keys and the high-water mark kept. `issuer` is an
    /// `https://` URL and `client_id` printable; the caller takes both from the owner (a
    /// `cache.toml` or the IdP console), never from the server. Nothing changes on an error.
    pub fn repin(&mut self, issuer: &str, client_id: &str) -> Result<Vec<u8>, String> {
        let issuer = issuer.trim_end_matches('/');
        if !issuer_valid(issuer) {
            return Err("the issuer is an https URL".to_owned());
        }
        if !client_id_valid(client_id) {
            return Err("the client id is 1 to 256 printable characters".to_owned());
        }
        let contents = &mut self.contents;
        let before = (
            contents.issuer.replace(issuer.to_owned()),
            contents.client_id.clone(),
        );
        contents.client_id = client_id.to_owned();
        match seal_vault(contents, &self.passphrase) {
            Ok(sealed) => Ok(sealed),
            Err(error) => {
                contents.issuer = before.0;
                contents.client_id = before.1;
                Err(error.to_string())
            }
        }
    }

    /// Raises the high-water mark to `version` once the server accepted that roster, and
    /// returns the vault sealed again under the same passphrase. A lower version is refused.
    pub fn advance(&mut self, version: u64) -> Result<Vec<u8>, String> {
        if version < self.contents.high_water {
            return Err("the high-water mark never goes down".to_owned());
        }
        self.contents.high_water = version;
        seal_vault(&self.contents, &self.passphrase).map_err(|e| e.to_string())
    }
}

fn issuer_valid(issuer: &str) -> bool {
    issuer.starts_with("https://")
        && issuer.len() > "https://".len()
        && issuer.len() <= MAX_ISSUER_BYTES
        && issuer.bytes().all(|b| b.is_ascii_graphic())
}

fn parse_requests(text: &str) -> Result<Vec<JoinRequest>, String> {
    json_list(text, "requests")?
        .iter()
        .take(MAX_PER_PASS)
        .map(|value| {
            Ok(JoinRequest {
                id: field(value, "id", "request")?,
                label: field(value, "label", "request")?,
                descriptor: field(value, "descriptor", "request")?,
                id_token: field(value, "id_token", "request")?,
            })
        })
        .collect()
}

fn parse_rules(text: &str) -> Result<Vec<ApprovalRule>, String> {
    let list = json_list(text, "rules")?;
    if list.len() > MAX_RULES {
        return Err("at most 64 rules".to_owned());
    }
    list.iter()
        .map(|value| {
            Ok(ApprovalRule {
                claim: field(value, "claim", "rule")?,
                value: field(value, "value", "rule")?,
                role: joining_role(&field(value, "role", "rule")?)?,
            })
        })
        .collect()
}

fn parse_chosen(text: &str) -> Result<Vec<(String, Role)>, String> {
    json_list(text, "choices")?
        .iter()
        .take(MAX_PER_PASS)
        .map(|value| {
            Ok((
                field(value, "id", "choice")?,
                joining_role(&field(value, "role", "choice")?)?,
            ))
        })
        .collect()
}

fn outcomes_json(outcomes: &[oxabl_cache_crypto::join::JoinOutcome]) -> String {
    let list: Vec<Value> = outcomes
        .iter()
        .map(|outcome| match &outcome.decision {
            JoinDecision::Approved { label, role } => json!({
                "id": outcome.id, "label": outcome.label, "decision": "approved",
                "member_label": label, "role": role_name(*role),
            }),
            JoinDecision::Waiting => json!({
                "id": outcome.id, "label": outcome.label, "decision": "waiting",
            }),
            JoinDecision::Rejected(reason) => json!({
                "id": outcome.id, "label": outcome.label, "decision": "rejected",
                "reason": reason,
            }),
        })
        .collect();
    Value::Array(list).to_string()
}

/// A new owner: the vault, its passphrase (shown once), the first roster with this owner as
/// its only member, and the owner's public signing key.
pub struct NewOwner {
    pub vault: Vec<u8>,
    pub passphrase: String,
    pub roster: Vec<u8>,
    pub signing_key: String,
}

impl std::fmt::Debug for NewOwner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewOwner")
            .field("signing_key", &self.signing_key)
            .finish_non_exhaustive()
    }
}

/// Makes an owner identity for the cache, signs roster version 1 with it as the only member
/// (label `label`), and seals it in a vault under a new passphrase that pins its own key,
/// `issuer` and `client_id` (default `oxabl-cache:<tenant>`).
pub fn create_owner(
    tenant: &str,
    cache: &str,
    issuer: &str,
    label: &str,
    client_id: Option<&str>,
) -> Result<NewOwner, String> {
    let tenant = TenantId::from_text(tenant).map_err(|e| e.to_string())?;
    let cache = CacheId::from_text(cache).map_err(|e| e.to_string())?;
    if !issuer_valid(issuer.trim_end_matches('/')) {
        return Err("the issuer is an https URL".to_owned());
    }
    let client_id = client_id.map_or_else(|| default_client_id(&tenant), str::to_owned);
    if !client_id_valid(&client_id) {
        return Err("the client id is 1 to 256 printable characters".to_owned());
    }
    let identity = Identity::generate().map_err(|e| e.to_string())?;
    let descriptor = identity.descriptor().map_err(|e| e.to_string())?;
    let entry =
        MemberEntry::from_descriptor(label, Role::Owner, &descriptor).map_err(|e| e.to_string())?;
    let roster = RosterDraft::genesis(cache, vec![entry])
        .and_then(|draft| draft.sign(&[&identity]))
        .map_err(|e| e.to_string())?;
    let signing_key = hex(&identity.signing_public());
    let contents = VaultContents {
        owner_keys: vec![identity.signing_public()],
        identity,
        tenant,
        cache,
        high_water: 1,
        issuer: Some(issuer.trim_end_matches('/').to_owned()),
        client_id,
    };
    let passphrase = generate_passphrase().map_err(|e| e.to_string())?;
    let vault = seal_vault(&contents, &passphrase).map_err(|e| e.to_string())?;
    Ok(NewOwner {
        vault,
        passphrase: passphrase.expose_secret().to_owned(),
        roster,
        signing_key,
    })
}

/// A new device identity's public descriptor; the identity itself is dropped.
pub fn new_descriptor() -> Result<String, String> {
    Identity::generate()
        .and_then(|identity| identity.descriptor_string())
        .map_err(|e| e.to_string())
}

/// The join nonce of `descriptor` for the cache `cache` (a `c_` id).
pub fn join_nonce(cache: &str, descriptor: &str) -> Result<String, String> {
    let cache = CacheId::from_text(cache).map_err(|e| e.to_string())?;
    Ok(oxabl_cache_crypto::join::join_nonce(&cache, descriptor))
}
