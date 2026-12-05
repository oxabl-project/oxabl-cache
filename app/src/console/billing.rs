use laravel::config::Section;
use laravel::console::{Console, command};
use laravel::container::Inject;

use crate::cache::Provisioning;
use crate::config::mode::AppMode;
use crate::hosted::billing::rules;

/// Apply the billing rules to every organization's tenant: the plan's limits, a suspension after
/// the grace of a failed payment or the end of a paid period, and a resume once paid.
#[command("billing:enforce")]
async fn enforce(
    console: &mut Console,
    mode: Section<AppMode>,
    provisioning: Inject<Provisioning>,
) -> laravel::Result<()> {
    let admin = super::hosted_admin(&mode, &provisioning, "billing:enforce")?;
    let enforced = rules::enforce(admin).await?;
    console.info(format!("Changed {}, failed {}.", enforced.changed, enforced.failed));
    match enforced.failed {
        0 => Ok(()),
        failed => Err(laravel::Error::msg(format!(
            "the cache server did not take the billing state of {failed} organizations; the job tries again tomorrow"
        ))),
    }
}
