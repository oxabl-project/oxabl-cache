use laravel::auth::social::Provider;
use laravel::model::model;
use laravel::time::Timestamp;

/// A provider's identity bound to one account: `subject` is the provider's stable id for the
/// person, never their email.
#[model]
pub struct SocialAccount {
    pub id: i64,
    pub user_id: i64,
    pub provider: Provider,
    pub subject: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
