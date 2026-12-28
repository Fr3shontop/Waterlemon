//! The `waterlemon` binary: starts the server and composes its modules.

mod cli;

use std::error::Error;
use std::io;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use tokio::runtime::Runtime;
use tokio::signal::ctrl_c;
use tracing::{Level, info, warn};
use waterlemon_auth::{DISCOVERY_URL, KeyError, ServerKey, SessionService};
use waterlemon_common::TARGET_VERSION;
use waterlemon_config::{Config, ConfigError, LogLevel};
use waterlemon_networking::{Authentication, BindError, Server, Settings};
use waterlemon_protocol::status::{Players, ServerStatus, Version};
use waterlemon_world::World;

use crate::cli::Command;

const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Used without `--config`.
const DEFAULT_CONFIG: &str = "server.toml";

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
    Key(#[from] KeyError),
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
            if let Err(error) = run(config.as_deref()) {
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
fn run(config_path: Option<&Path>) -> Result<(), ServerError> {
    // A missing file that was named explicitly is rather a typo.
    let (config, created) = match config_path {
        Some(path) => (Config::load(path)?, false),
        None => Config::load_or_create(Path::new(DEFAULT_CONFIG))?,
    };

    tracing_subscriber::fmt()
        .with_max_level(max_level(config.logging.level))
        .init();

    info!(
        "Waterlemon {SERVER_VERSION}, target version: Minecraft Java Edition {} (protocol {})",
        TARGET_VERSION.name, TARGET_VERSION.protocol
    );
    let path = config_path.unwrap_or(Path::new(DEFAULT_CONFIG)).display();
    if created {
        info!(%path, "configuration file created with the default settings");
    } else {
        info!(%path, "configuration loaded");
    }

    Runtime::new()
        .map_err(ServerError::Runtime)?
        .block_on(serve(config))
}

fn authentication(online_mode: bool) -> Result<Authentication, KeyError> {
    if online_mode {
        Ok(Authentication::Online {
            key: Arc::new(ServerKey::generate()?),
            sessions: Arc::new(SessionService::new(DISCOVERY_URL)),
        })
    } else {
        warn!("online_mode is off: anyone can join under any name, do not make this server public");
        Ok(Authentication::Offline)
    }
}

/// Serves clients until Ctrl+C.
async fn serve(config: Config) -> Result<(), ServerError> {
    let status = ServerStatus {
        version: Version {
            name: TARGET_VERSION.name.into(),
            protocol: TARGET_VERSION.protocol,
        },
        players: Players {
            max: config.players.max,
            online: 0,
        },
        description: config.status.motd,
    };
    let settings = Settings {
        status,
        authentication: authentication(config.network.online_mode)?,
        world: World::flat(),
        view_distance: config.players.view_distance,
    };
    let server = Server::bind(&config.network.address, settings).await?;
    info!("listening on {}", server.local_address());

    let stop = async {
        let result = ctrl_c().await;
        info!("stopping");
        result
    };
    server.run(stop).await.map_err(ServerError::Signal)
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
