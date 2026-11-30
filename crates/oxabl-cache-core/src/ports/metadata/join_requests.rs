//! Requests to join a cache's roster.

use crate::domain::join::{JoinRequest, JoinState};
use crate::error::Result;
use crate::ids::{CacheId, JoinRequestId, PrincipalId};

/// Join request rows.
pub trait JoinRequestsTx {
    /// Inserts a request; `false` if the id exists.
    fn insert_join_request(&mut self, request: &JoinRequest) -> Result<bool>;
    /// The cache's requests in `state` filed at or after `since`, oldest first, at most `limit`.
    fn join_requests_of(
        &self,
        cache: &CacheId,
        state: JoinState,
        since: i64,
        limit: usize,
    ) -> Result<Vec<JoinRequest>>;
    /// One request of the cache.
    fn join_request(&self, cache: &CacheId, id: &JoinRequestId) -> Result<Option<JoinRequest>>;
    /// Decides a pending request; `false` if it is not pending.
    fn decide_join_request(
        &mut self,
        cache: &CacheId,
        id: &JoinRequestId,
        state: JoinState,
        now: i64,
    ) -> Result<bool>;
    /// Withdraws the principal's pending requests for the cache; returns how many.
    fn withdraw_join_requests(&mut self, cache: &CacheId, principal: &PrincipalId) -> Result<u64>;
    /// The cache's pending requests filed at or after `since`.
    fn pending_join_requests(&self, cache: &CacheId, since: i64) -> Result<u64>;
}
