use oxabl_cache_crypto::vault::{VaultContents, generate_passphrase, seal_vault};
use oxabl_cache_crypto::{ExposeSecret, Identity, SecretString};

use super::Owner;
use super::error::OwnerError;

/// An owner vault the server now keeps.
pub struct StoredVault {
    /// The vault's version on the server.
    pub version: u64,
    /// The new passphrase. It exists nowhere else: the caller shows it once.
    pub passphrase: SecretString,
}

impl Owner {
    /// Seals this owner identity with the pins of the repository (owner keys, the `[login]`
    /// issuer and the roster high-water mark) under a new generated passphrase, and stores it
    /// on the server as the next version of this principal's vault. The dashboard opens it with
    /// the passphrase to approve joins. An earlier vault's passphrase no longer opens the
    /// stored one.
    pub async fn store_vault(&self) -> Result<StoredVault, OwnerError> {
        let inner = &self.cache.inner;
        let issuer = inner
            .pins
            .login
            .as_ref()
            .map(|login| login.issuer.as_str().trim_end_matches('/').to_owned())
            .ok_or(OwnerError::Invalid(
                "an owner vault needs the [login] issuer in .oxabl/cache.toml",
            ))?;
        let high_water = inner
            .high_water
            .read()
            .map_err(|e| OwnerError::State(e.kind()))?
            .max(inner.view().roster.version());
        let secret = inner.identity.to_secret_string()?;
        let contents = VaultContents {
            identity: Identity::parse(secret.expose_secret())?,
            tenant: inner.pins.tenant,
            cache: inner.pins.cache,
            owner_keys: inner.pins.owner_keys.clone(),
            high_water,
            issuer: Some(issuer),
        };
        let passphrase = generate_passphrase()?;
        let sealed = seal_vault(&contents, &passphrase)?;
        let current = inner
            .api
            .vault_version()
            .await
            .map_err(OwnerError::from_api)?
            .unwrap_or(0);
        let version = current + 1;
        inner
            .api
            .put_vault(version, &sealed)
            .await
            .map_err(OwnerError::from_api)?;
        Ok(StoredVault {
            version,
            passphrase,
        })
    }
}
