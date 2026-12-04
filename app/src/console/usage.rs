use laravel::config::Section;
use laravel::console::{Console, command};
use laravel::container::Inject;

use crate::cache::Provisioning;
use crate::config::mode::AppMode;
use crate::hosted::usage;

/// Read this month's usage of every tenant from the cache server, and keep each organization's.
#[command("usage:read")]
async fn read_usage(
    console: &mut Console,
    mode: Section<AppMode>,
    provisioning: Inject<Provisioning>,
) -> laravel::Result<()> {
    let admin = super::hosted_admin(&mode, &provisioning, "usage:read")?;
    let report = usage::read(admin).await?;
    for (month, organizations) in &report.months {
        console.info(format!("{month}: the usage of {organizations} organizations is kept."));
    }
    if report.failed.is_empty() {
        return Ok(());
    }
    let failed: Vec<String> = report
        .failed
        .iter()
        .map(|(month, why)| format!("{month}: {why}"))
        .collect();

    Err(laravel::Error::msg(format!(
        "the cache server did not give the usage of {}; nothing changed for it",
        failed.join("; ")
    )))
}
