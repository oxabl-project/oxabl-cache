use laravel::config::Section;

/// How many invitations one account may send in the hosted service.
#[derive(Debug, Clone, Section)]
pub struct OrganizationLimits {
    /// For each account and hour, new invitations and resends together.
    #[env("INVITATIONS_PER_HOUR", default = 20)]
    pub invitations_per_hour: u32,
}
