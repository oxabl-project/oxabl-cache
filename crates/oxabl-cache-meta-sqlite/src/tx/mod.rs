//! The transaction handle and the port implementations on it.

mod accounts;
mod admin;
mod admin_invites;
mod audiences;
mod entries;
mod events;
mod fence;
mod join_requests;
mod ledger;
mod oidc;
mod operator_tokens;
mod packs;
mod roster;
mod segments;
mod sign_in;
mod teardown;
mod telemetry;
mod vaults;
mod webhooks;

use rusqlite::Connection;

/// A transaction on the writer connection; the surrounding `BEGIN`/`COMMIT` is
/// owned by the store.
pub(crate) struct SqliteTx<'c> {
    conn: &'c Connection,
}

impl<'c> SqliteTx<'c> {
    pub(crate) fn new(conn: &'c Connection) -> Self {
        Self { conn }
    }
}
