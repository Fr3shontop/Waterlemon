//! The `waterlemon` binary: starts the server and composes its modules.

mod cli;

use std::error::Error;
use std::path::Path;
use std::process::ExitCode;

use tracing::{Level, info, warn};
use waterlemon_common::TARGET_VERSION;
use waterlemon_config::{Config, ConfigError, LogLevel};

use crate::cli::Command;

const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Exit code for invalid usage, as is customary for Unix tools.
const USAGE_ERROR: u8 = 2;

fn main() -> ExitCode {
    match cli::parse(std::env::args_os().skip(1)) {
        Ok(Command::Help) => print!("{}", cli::HELP),
        Ok(Command::Version) => println!(
            "waterlemon {SERVER_VERSION} (target version: Minecraft Java Edition {}, protocol {})",
            TARGET_VERSION.name, TARGET_VERSION.protocol
        ),
        Ok(Command::Run { config }) => {
            if let Err(error) = run(&config) {
                report(&error);
                return ExitCode::FAILURE;
            }
        }
        Err(error) => {
            report(&error);
            eprintln!("Run `waterlemon --help` to list the options.");
            return ExitCode::from(USAGE_ERROR);
        }
    }
    ExitCode::SUCCESS
}

/// Loads the configuration, enables logging and starts the server.
fn run(config_path: &Path) -> Result<(), ConfigError> {
    let config = Config::load(config_path)?;

    tracing_subscriber::fmt()
        .with_max_level(max_level(config.logging.level))
        .init();

    info!(
        "Waterlemon {SERVER_VERSION}, target version: Minecraft Java Edition {} (protocol {})",
        TARGET_VERSION.name, TARGET_VERSION.protocol
    );
    info!(path = %config_path.display(), "configuration loaded");
    warn!(
        address = %config.network.address,
        "connections are not accepted yet, exiting: networking arrives in Stage 2"
    );
    Ok(())
}

fn max_level(level: LogLevel) -> Level {
    match level {
        LogLevel::Error => Level::ERROR,
        LogLevel::Warn => Level::WARN,
        LogLevel::Info => Level::INFO,
        LogLevel::Debug => Level::DEBUG,
        LogLevel::Trace => Level::TRACE,
    }
}

/// Prints an error together with its causes.
fn report(error: &dyn Error) {
    eprintln!("Error: {error}");
    let mut source = error.source();
    while let Some(cause) = source {
        eprintln!("Caused by: {cause}");
        source = cause.source();
    }
}
