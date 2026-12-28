//! The `waterlemon` binary: starts the server and composes its modules.

mod cli;

use std::error::Error;
use std::io;
use std::path::Path;
use std::process::ExitCode;

use tokio::runtime::Runtime;
use tokio::signal::ctrl_c;
use tracing::{Level, info};
use waterlemon_common::TARGET_VERSION;
use waterlemon_config::{Config, ConfigError, LogLevel};
use waterlemon_networking::{BindError, Server};
use waterlemon_protocol::status::{Players, ServerStatus, Version};

use crate::cli::Command;

const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Exit code for invalid usage, as is customary for Unix tools.
const USAGE_ERROR: u8 = 2;

/// Why the server cannot start or keep running.
#[derive(Debug, thiserror::Error)]
enum ServerError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("cannot start the async runtime")]
    Runtime(#[source] io::Error),
    #[error(transparent)]
    Bind(#[from] BindError),
    #[error("cannot listen for Ctrl+C")]
    Signal(#[source] io::Error),
}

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

/// Loads the configuration, enables logging and runs the server.
fn run(config_path: &Path) -> Result<(), ServerError> {
    let config = Config::load(config_path)?;

    tracing_subscriber::fmt()
        .with_max_level(max_level(config.logging.level))
        .init();

    info!(
        "Waterlemon {SERVER_VERSION}, target version: Minecraft Java Edition {} (protocol {})",
        TARGET_VERSION.name, TARGET_VERSION.protocol
    );
    info!(path = %config_path.display(), "configuration loaded");

    Runtime::new()
        .map_err(ServerError::Runtime)?
        .block_on(serve(config))
}

/// Serves clients until Ctrl+C.
async fn serve(config: Config) -> Result<(), ServerError> {
    let status = ServerStatus {
        version: Version {
            name: TARGET_VERSION.name.into(),
            protocol: TARGET_VERSION.protocol,
        },
        // Nobody can join before login is implemented.
        players: Players { max: 0, online: 0 },
        description: config.status.motd,
    };
    let server = Server::bind(&config.network.address, &status).await?;
    info!("listening on {}", server.local_address());

    tokio::select! {
        () = server.run() => {}
        stop = ctrl_c() => stop.map_err(ServerError::Signal)?,
    }
    info!("stopping");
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
