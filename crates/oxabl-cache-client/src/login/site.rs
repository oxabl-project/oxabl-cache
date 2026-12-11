//! Where a sign-in or a sign-out goes: a repository's tenant and server, or a tenant and server
//! that were named without one.

use std::path::PathBuf;

use oxabl_cache_format::TenantId;
use url::Url;

use crate::config::{Config, LoginPins, Program};
use crate::tenant::TenantTarget;

pub(crate) struct Site {
    pub server: Url,
    pub tenant: TenantId,
    /// The repository's `[login]` table.
    pub login: Option<LoginPins>,
    /// Whether a repository's `.oxabl/cache.toml` named the site.
    pub repository: bool,
    pub state_dir: Option<PathBuf>,
    pub ca_file: Option<PathBuf>,
    pub program: Program,
}

impl Site {
    pub fn from_config(config: &Config) -> Self {
        Self {
            server: config.server.clone(),
            tenant: config.pins.tenant,
            login: config.pins.login.clone(),
            repository: true,
            state_dir: config.state_dir.clone(),
            ca_file: config.ca_file.clone(),
            program: config.program.clone(),
        }
    }

    pub fn from_target(target: &TenantTarget) -> Self {
        Self {
            server: target.server().clone(),
            tenant: target.tenant_id(),
            login: None,
            repository: false,
            state_dir: target.state_dir().map(PathBuf::from),
            ca_file: target.ca_file().map(PathBuf::from),
            program: target.program().clone(),
        }
    }
}
