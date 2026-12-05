//! Accounts of the hosted service: sign-up, verification, log-in and log-out, password reset and
//! change, social login, two-factor sign-in, and the recent re-authentication. Self-hosted, none
//! of it exists.

mod log_in;
mod modes;
mod password_reset;
mod sign_up;
mod social;
mod support;
#[path = "../shared/two_factor.rs"]
mod totp;
mod two_factor;
