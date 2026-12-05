//! `oxabl-cache-server`: one binary for every deployment shape.

mod assembler;
mod cli;
mod commands;
mod config;
mod keys;
mod listener;
mod meta;
mod migrate;
mod migrate_packs;
mod scheduler;
mod serve;
mod sink;
mod store;
mod tls;
mod webhook;
mod wiring;

use cli::Command;
use config::Config;
use std::process::ExitCode;

fn fail(message: &str) -> ExitCode {
    eprintln!("oxabl-cache-server: {message}");
    ExitCode::FAILURE
}

#[tokio::main]
async fn main() -> ExitCode {
    let invocation = match cli::parse(std::env::args().skip(1).collect()) {
        Ok(invocation) => invocation,
        Err(usage) => {
            eprintln!("{usage}");
            return ExitCode::from(2);
        }
    };
    match &invocation.command {
        Command::Help => {
            println!("{}", cli::usage());
            return ExitCode::SUCCESS;
        }
        Command::Keygen => {
            return match commands::keygen() {
                Ok(()) => ExitCode::SUCCESS,
                Err(message) => fail(&message),
            };
        }
        Command::Migrate(migration) => {
            return match migrate::run(migration).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(message) => fail(&message),
            };
        }
        _ => {}
    }
    let config = match Config::load(&invocation.config) {
        Ok(config) => config,
        Err(message) => return fail(&message),
    };
    let outcome = match invocation.command {
        Command::Serve => serve::run(config).await,
        Command::Init => commands::init(&config).await,
        Command::OperatorToken(wanted) => commands::create_operator_token(&config, &wanted).await,
        Command::Scrub { cache } => commands::scrub(&config, cache.as_deref()).await,
        Command::CheckConfig => commands::check_config(&config),
        Command::CheckStore => commands::check_store(&config).await,
        Command::Backup { to } => commands::backup(&config, &to),
        Command::Migrate(_) | Command::Help | Command::Keygen => Ok(()),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => fail(&message),
    }
}
