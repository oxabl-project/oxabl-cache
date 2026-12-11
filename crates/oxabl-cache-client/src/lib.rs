//! Public client library used by oxabl.
//!
//! Everything between a plaintext [`CompileKey`] and a verified file in oxabl's stage:
//! lookup ids, compression, encryption, signing, packing, batching, transfer, verification
//! and atomic installation. Every cache failure is a miss or "not stored"; the client never
//! fails a build.

mod activity;
mod api;
mod artifact_path;
mod auth;
mod cache;
mod compile_key;
mod config;
mod dictionary;
mod error;
mod error_log;
mod fetch;
mod identity;
mod install;
mod invite;
mod keyring;
mod login;
mod me;
mod mode;
mod owner;
mod progress;
mod roster_refresh;
mod roster_summary;
mod state;
mod stats;
mod status;
mod store;
mod tenant;

pub use activity::{Activity, ActivityKind, ActivitySummary};
pub use artifact_path::{ArtifactPath, PathError};
pub use cache::{Cache, MAX_SAMPLE, Presence};
pub use compile_key::CompileKey;
pub use config::{
    CACHE_TOML_FORMAT, Config, ConfigError, Credentials, IdentitySource, cache_toml_min_client,
};
pub use dictionary::{
    DictionaryError, DictionaryPublished, MIN_PUBLISH_GAIN, TrainError, Trained, TrainingOptions,
    train_from_outputs,
};
pub use error::{CacheError, IdTokenError, OpenError};
pub use error_log::LoggedError;
pub use fetch::{
    Fetch, FetchOptions, FetchOutcome, FetchRequest, InstalledFile, MissReason, Provenance, Tier,
};
pub use identity::{
    Identity, IdentityError, create_identity_file, default_identity_path, open_identity_file,
    signing_key_hex, signing_key_text, write_identity_secret,
};
pub use install::Durability;
pub use invite::Invite;
pub use keyring::{
    KeyringError, forget_passphrase, forget_token, save_passphrase, save_token, stored_passphrase,
    stored_token,
};
pub use login::{
    Challenge, DeviceLogin, FlowState, IssuerSource, JoinFiled, LoginError, LoginSession, Logout,
    ProofLogin, SignInFlow, SignInNotice, join, logout, logout_tenant,
};
pub use me::{Me, VisibleCache, me, round_trip, signed_in};
pub use mode::Mode;
pub use owner::{
    ApprovalPass, ApprovalRule, InitReport, InitRequest, JoinDecision, JoinOutcome,
    JoinRequestInfo, JoinRequestState, Owner, OwnerError, Published, Purge, StoredVault, init,
    join_nonce, list_join_requests,
};
pub use oxabl_cache_crypto::{ExposeSecret, SecretString};
pub use oxabl_cache_format::Role;
pub use roster_summary::{MemberSummary, RosterSummary, role_name};
pub use state::default_state_dir;
pub use stats::Stats;
pub use status::{Quota, ServerStatus, Status};
pub use store::{ArtifactFileRef, StoreFailure, StoreOutcome, StoreReport, Uploader};
pub use tenant::{
    AccessPolicyInfo, ClaimChange, CreatedToken, CreatedWebhook, FlowClientInfo, FlowClientSet,
    GrantInfo, IssuerInfo, NewAccessPolicy, NewIssuer, NewToken, PolicyInfo, RequiredClaim,
    SecretChange, SignIn, SignInClients, TenantAdmin, TenantCacheInfo, TenantError, TenantTarget,
    TokenGrant, TokenInfo, UserInfo, WebhookAdmin, WebhookInfo,
};
