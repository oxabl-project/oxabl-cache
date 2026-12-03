use serde::Deserialize;

use super::{Api, ApiError};
use crate::progress::Progress;

const BODY_CAP: usize = 8 * 1024 * 1024;

/// A pending join request as the server stores it; nothing in it is trusted until the
/// approver verified the ID token.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct JoinRequestRow {
    pub id: String,
    pub principal: String,
    pub label: String,
    pub descriptor: String,
    pub id_token: String,
    pub created_at: i64,
    pub state: String,
    pub decided_at: Option<i64>,
}

#[derive(Deserialize)]
struct Listing {
    requests: Vec<JoinRequestRow>,
}

impl Api {
    /// The cache's pending join requests, oldest first.
    pub async fn pending_join_requests(&self) -> Result<Vec<JoinRequestRow>, ApiError> {
        self.join_requests("pending").await
    }

    /// The cache's join requests in `state` (`pending`, `approved` or `rejected`) from the
    /// last 14 days, oldest first.
    pub async fn join_requests(&self, state: &str) -> Result<Vec<JoinRequestRow>, ApiError> {
        let progress = Progress::new();
        let response = self
            .call(&progress, |c| {
                c.get(self.url(&format!("/join-requests?state={state}")))
            })
            .await?;
        let bytes = super::body::read_capped(response, BODY_CAP, &progress, &self.counters).await?;
        serde_json::from_slice::<Listing>(&bytes)
            .map(|listing| listing.requests)
            .map_err(|_| ApiError::Malformed)
    }

    /// Records the owner's decision on a join request.
    pub async fn decide_join_request(&self, id: &str, approved: bool) -> Result<(), ApiError> {
        let body = serde_json::json!({ "state": if approved { "approved" } else { "rejected" } });
        let progress = Progress::new();
        self.call(&progress, |c| {
            c.post(self.url(&format!("/join-requests/{id}/state")))
                .json(&body)
        })
        .await?;
        Ok(())
    }
}
