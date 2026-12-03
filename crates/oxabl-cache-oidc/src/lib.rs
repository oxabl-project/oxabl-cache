//! `IdentityVerifier` adapter: ID-token validation (RS256, ES256, EdDSA), issuer key
//! sets and the guard that keeps every issuer fetch away from internal addresses.

mod fetch;
mod jwk;
mod keyset;
mod settings;
mod token;
mod verifier;

pub use oxabl_cache_egress::{Cidr, Resolver};
pub use settings::OidcSettings;
pub use verifier::OidcVerifier;
