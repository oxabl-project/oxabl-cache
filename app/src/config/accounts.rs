use laravel::config::Section;

/// How often one address may try the account forms of the hosted service.
#[derive(Debug, Clone, Section)]
pub struct AccountLimits {
    /// For each address and minute, and for each of sign-up, log-in, a reset request and a resent
    /// verification link apart.
    #[env("ACCOUNT_ATTEMPTS_PER_MINUTE", default = 10)]
    pub attempts_per_minute: u32,
}
