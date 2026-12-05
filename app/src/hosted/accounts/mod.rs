//! Accounts: sign-up with an email and a password or through a provider, email verification,
//! password reset and change, two-factor sign-in, and the recent re-authentication that guarded
//! actions need.

pub mod account;
pub mod confirm_password;
pub mod forgot_password;
pub mod limits;
pub mod log_in;
pub mod log_out;
pub mod password;
pub mod providers;
pub mod recent;
pub mod reset_password;
pub mod sign_up;
pub mod social;
pub mod two_factor;
pub mod verification;
