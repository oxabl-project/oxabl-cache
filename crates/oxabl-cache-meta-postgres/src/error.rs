//! Mapping Postgres errors onto the core error.

use oxabl_cache_core::{Error, Result};

/// Converts a driver result: a violated constraint is an internal error (an
/// invariant the schema guards), anything else makes the store unavailable.
pub(crate) trait DbResult<T> {
    fn db(self) -> Result<T>;
}

impl<T> DbResult<T> for std::result::Result<T, tokio_postgres::Error> {
    fn db(self) -> Result<T> {
        self.map_err(|error| match error.as_db_error() {
            Some(db) if db.code().code().starts_with("23") => {
                Error::internal(format!("constraint: {}", db.message()))
            }
            Some(db) => Error::unavailable(format!("metadata store: {}", db.message())),
            None => Error::unavailable(format!("metadata store: {}", with_causes(&error))),
        })
    }
}

/// The error and each cause under it. The driver's own text names only the kind of
/// failure ("error performing TLS handshake"), not why: the certificate, the network.
fn with_causes(error: &tokio_postgres::Error) -> String {
    const CAUSES_MAX: usize = 8;
    let mut text = error.to_string();
    let mut cause = std::error::Error::source(error);
    for _ in 0..CAUSES_MAX {
        let Some(current) = cause else { break };
        let shown = current.to_string();
        if !text.ends_with(&shown) {
            text.push_str(": ");
            text.push_str(&shown);
        }
        cause = current.source();
    }
    text
}
