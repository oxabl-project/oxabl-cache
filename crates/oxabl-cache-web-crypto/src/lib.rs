//! The dashboard's owner cryptography, compiled to WebAssembly and run in a Web Worker: the
//! owner vault, roster checks against its pins, join approval, and the client's reading of
//! `.oxabl/cache.toml`. Secrets stay in the WebAssembly memory of the worker; calls take and
//! return bytes and JSON text.

pub mod cache_toml;
pub mod owner;

use wasm_bindgen::prelude::*;

pub use cache_toml::read_cache_toml;
pub use owner::{Approval, NewOwner, Vault, create_owner, join_nonce, new_descriptor};

fn js(error: String) -> JsError {
    JsError::new(&error)
}

/// A new six-word passphrase for an owner vault.
#[wasm_bindgen(js_name = generatePassphrase)]
pub fn generate_passphrase() -> Result<String, JsError> {
    use oxabl_cache_crypto::ExposeSecret;
    oxabl_cache_crypto::vault::generate_passphrase()
        .map(|passphrase| passphrase.expose_secret().to_owned())
        .map_err(|e| js(e.to_string()))
}

/// An opened owner vault, held by the worker.
#[wasm_bindgen(js_name = OwnerVault)]
pub struct OwnerVault(Vault);

/// The result of [`OwnerVault::approve`].
#[wasm_bindgen(js_name = ApprovalResult)]
pub struct ApprovalResult(Approval);

#[wasm_bindgen(js_class = ApprovalResult)]
impl ApprovalResult {
    /// The outcome of each request, as a JSON list.
    #[wasm_bindgen(getter)]
    pub fn outcomes(&self) -> String {
        self.0.outcomes.clone()
    }

    /// The signed roster to publish, when the pass added anyone.
    #[wasm_bindgen(getter)]
    pub fn roster(&self) -> Option<Vec<u8>> {
        self.0.roster.clone()
    }

    /// The version of that roster.
    #[wasm_bindgen(getter)]
    pub fn version(&self) -> Option<u64> {
        self.0.version
    }
}

#[wasm_bindgen(js_class = OwnerVault)]
impl OwnerVault {
    /// Opens a sealed vault with its passphrase.
    pub fn open(sealed: &[u8], passphrase: String) -> Result<OwnerVault, JsError> {
        Vault::open(sealed, passphrase).map(OwnerVault).map_err(js)
    }

    /// The vault's public part, as JSON.
    pub fn summary(&self) -> String {
        self.0.summary()
    }

    /// Verifies a roster against the vault's pins, and describes it as JSON.
    #[wasm_bindgen(js_name = verifyRoster)]
    pub fn verify_roster(&self, roster: &[u8]) -> Result<String, JsError> {
        self.0.verify_roster(roster).map_err(js)
    }

    /// Decides the pending requests and signs the next roster when anyone is admitted.
    pub fn approve(
        &self,
        roster: &[u8],
        jwks: &[u8],
        requests: &str,
        rules: &str,
        chosen: &str,
        now_secs: f64,
    ) -> Result<ApprovalResult, JsError> {
        if !now_secs.is_finite() || now_secs < 0.0 || now_secs > 1e12 {
            return Err(js("the time is not valid".to_owned()));
        }
        // The check above bounds the value, so the cast keeps every whole second.
        let now = now_secs as i64;
        self.0
            .approve(roster, jwks, requests, rules, chosen, now)
            .map(ApprovalResult)
            .map_err(js)
    }

    /// Pins `issuer` and `client_id` (an `https://` URL and a printable id the owner supplies,
    /// never the server's answer) and returns the vault sealed again under the same
    /// passphrase, with the owner keys and the high-water mark kept.
    pub fn repin(&mut self, issuer: &str, client_id: &str) -> Result<Vec<u8>, JsError> {
        self.0.repin(issuer, client_id).map_err(js)
    }

    /// Raises the high-water mark after the server accepted roster `version`, and returns the
    /// vault sealed again.
    pub fn advance(&mut self, version: u64) -> Result<Vec<u8>, JsError> {
        self.0.advance(version).map_err(js)
    }
}

/// The result of [`create_owner_js`].
#[wasm_bindgen(js_name = NewOwner)]
pub struct NewOwnerJs(NewOwner);

#[wasm_bindgen(js_class = NewOwner)]
impl NewOwnerJs {
    /// The sealed vault to store on the server.
    #[wasm_bindgen(getter)]
    pub fn vault(&self) -> Vec<u8> {
        self.0.vault.clone()
    }

    /// The vault's passphrase, to show once.
    #[wasm_bindgen(getter)]
    pub fn passphrase(&self) -> String {
        self.0.passphrase.clone()
    }

    /// Roster version 1, signed by the new owner.
    #[wasm_bindgen(getter)]
    pub fn roster(&self) -> Vec<u8> {
        self.0.roster.clone()
    }

    /// The owner's public signing key, as hex.
    #[wasm_bindgen(getter, js_name = signingKey)]
    pub fn signing_key(&self) -> String {
        self.0.signing_key.clone()
    }
}

/// Makes an owner for a new cache: its vault, passphrase and first roster. Without a
/// `client_id` the vault pins `oxabl-cache:<tenant>`.
#[wasm_bindgen(js_name = createOwner)]
pub fn create_owner_js(
    tenant: &str,
    cache: &str,
    issuer: &str,
    label: &str,
    client_id: Option<String>,
) -> Result<NewOwnerJs, JsError> {
    create_owner(tenant, cache, issuer, label, client_id.as_deref())
        .map(NewOwnerJs)
        .map_err(js)
}

/// A new device's public descriptor.
#[wasm_bindgen(js_name = newDescriptor)]
pub fn new_descriptor_js() -> Result<String, JsError> {
    new_descriptor().map_err(js)
}

/// The join nonce of `descriptor` for the cache.
#[wasm_bindgen(js_name = joinNonce)]
pub fn join_nonce_js(cache: &str, descriptor: &str) -> Result<String, JsError> {
    join_nonce(cache, descriptor).map_err(js)
}

/// The pins of a `.oxabl/cache.toml`, as JSON, read with the client's parser; the error is the
/// client's message.
#[wasm_bindgen(js_name = readCacheToml)]
pub fn read_cache_toml_js(text: &str) -> Result<String, JsError> {
    read_cache_toml(text).map_err(js)
}
