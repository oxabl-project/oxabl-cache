mod accounts;
mod billing;
mod inspire;
mod operator;
mod teardown;
mod usage;

use laravel::config::Config;
use laravel::schedule::{self, Schedule};

use crate::cache::{AdminClient, Provisioning};
use crate::config::mode::AppMode;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule, config: &Config) {
    schedule.command("inspire").hourly();

    // The hosted service's daily jobs. Each runs on one runner and never twice at once.
    if config.section::<AppMode>().hosted {
        schedule
            .command("usage:read")
            .daily_at("01:00")
            .on_one_runner()
            .without_overlapping();
        schedule
            .command("teardown:sweep")
            .daily_at("02:00")
            .on_one_runner()
            .without_overlapping();
        schedule
            .command("billing:enforce")
            .daily_at("03:00")
            .on_one_runner()
            .without_overlapping();
    }
}

/// The operator client of a hosted job, or why the job cannot run here.
fn hosted_admin<'a>(mode: &AppMode, provisioning: &'a Provisioning, job: &str) -> laravel::Result<&'a AdminClient> {
    if !mode.hosted {
        return Err(laravel::Error::msg(format!(
            "{job} belongs to the hosted service (HOSTED=true)"
        )));
    }

    provisioning.client().ok_or_else(|| {
        laravel::Error::msg(format!(
            "{job} needs CACHE_SERVER_URL and OXABL_OPERATOR_TOKEN, the operator token of the hosted service"
        ))
    })
}
