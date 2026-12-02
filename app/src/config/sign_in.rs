use laravel::config::Section;

/// How often one address may start or finish a sign-in.
#[derive(Debug, Clone, Section)]
pub struct SignInLimits {
    /// `POST /sign-in/start` and `POST /sign-in/callback` together, for each address and minute.
    #[env("SIGN_IN_ATTEMPTS_PER_MINUTE", default = 10)]
    pub attempts_per_minute: u32,
}
