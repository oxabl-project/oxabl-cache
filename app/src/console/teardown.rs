use laravel::config::Section;
use laravel::console::{Console, command};
use laravel::container::Inject;

use crate::cache::Provisioning;
use crate::config::mode::AppMode;
use crate::hosted::teardown::{self, Outcome};

/// Delete the tenants of the organizations deleted more than 31 days ago, then the organizations.
#[command("teardown:sweep")]
async fn sweep(
    console: &mut Console,
    mode: Section<AppMode>,
    provisioning: Inject<Provisioning>,
) -> laravel::Result<()> {
    let admin = super::hosted_admin(&mode, &provisioning, "teardown:sweep")?;
    let sweep = teardown::sweep(admin).await?;
    console.info(format!(
        "Deleted {}, stopped {}, moved {}, held {}, failed {}.",
        sweep.count(Outcome::Deleted),
        sweep.count(Outcome::Stopped),
        sweep.count(Outcome::Moved),
        sweep.count(Outcome::Held),
        sweep.count(Outcome::Failed),
    ));
    match sweep.count(Outcome::Failed) {
        0 => Ok(()),
        failed => Err(laravel::Error::msg(format!(
            "the cache server did not delete the tenants of {failed} organizations; the sweep tries again tomorrow"
        ))),
    }
}
