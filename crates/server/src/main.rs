//! The `waterlemon` binary: starts the server and composes its modules.

mod cli;
mod console;

use std::error::Error;
use std::io;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use tokio::runtime::Runtime;
use tracing::{error, info, warn};
use waterlemon_auth::{DISCOVERY_URL, KeyError, ServerKey, SessionService};
use waterlemon_common::TARGET_VERSION;
use waterlemon_config::{Config, ConfigError, LogLevel};
use waterlemon_gameplay::{GameError, GameLink, GameThread};
use waterlemon_networking::{Authentication, BindError, Server, Settings};
use waterlemon_permissions::{LoadError, Permissions};
use waterlemon_protocol::play::GameMode;
use waterlemon_protocol::status::{Players, ServerStatus, Version};
use waterlemon_world::{Generator, Level, Storage, StorageError};

use crate::cli::Command;

const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Used without `--config`.
const DEFAULT_CONFIG: &str = "server.toml";

/// The roles and bans of players, beside the configuration
const PLAYERS_FILE: &str = "players.toml";

/// Exit code for invalid usage, as is customary for Unix tools.
const USAGE_ERROR: u8 = 2;

/// Why the server cannot start or keep running.
#[derive(Debug, thiserror::Error)]
enum ServerError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Players(#[from] LoadError),
    #[error("the system does not provide random numbers")]
    Random(#[from] getrandom::Error),
    #[error("cannot open the world")]
    World(#[from] StorageError),
    #[error(transparent)]
    Game(#[from] GameError),
    #[error("cannot start the async runtime")]
    Runtime(#[source] io::Error),
    #[error(transparent)]
    Key(#[from] KeyError),
    #[error(transparent)]
    Bind(#[from] BindError),
    #[error("cannot start the thread for the console")]
    Console(#[source] io::Error),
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

    let permissions = Permissions::load(PLAYERS_FILE.into(), config.roles.clone())?;
    let (storage, level) = open_world(&config.world)?;
    let settings = waterlemon_gameplay::Settings {
        view_distance: config.players.view_distance,
        max_players: config.players.max,
        online_mode: config.network.online_mode,
        game_mode: game_mode(config.players.game_mode),
    };
    let (game, link) = GameThread::start(storage, level, settings, permissions)?;
    let served = Runtime::new()
        .map_err(ServerError::Runtime)
        .and_then(|runtime| runtime.block_on(serve(config, link)));
    // Saves the world in any case.
    let stopped = game.stop();
    if let (Err(_), Err(error)) = (&served, &stopped) {
        // Only the first error is returned.
        error!(%error, "the game did not end correctly");
    }
    served?;
    stopped?;
    info!("stopped");
    Ok(())
}

/// Opens the configured world or creates it.
fn open_world(config: &waterlemon_config::World) -> Result<(Storage, Level), ServerError> {
    let seed = match config.seed {
        Some(seed) => seed,
        None => getrandom::u64()?.cast_signed(),
    };
    let generator = match config.generator {
        waterlemon_config::Generator::Terrain => Generator::Terrain { seed },
        waterlemon_config::Generator::Flat => Generator::Flat,
    };
    let (storage, level) = Storage::open(&config.directory, generator)?;
    let path = config.directory.display();
    info!(%path, generator = ?level.generator, "world opened");
    Ok((storage, level))
}

fn game_mode(game_mode: waterlemon_config::GameMode) -> GameMode {
    match game_mode {
        waterlemon_config::GameMode::Survival => GameMode::Survival,
        waterlemon_config::GameMode::Creative => GameMode::Creative,
        waterlemon_config::GameMode::Adventure => GameMode::Adventure,
        waterlemon_config::GameMode::Spectator => GameMode::Spectator,
    }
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

/// Serves clients until somebody stops the server or the game ends.
async fn serve(config: Config, link: GameLink) -> Result<(), ServerError> {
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
        game: link.players.clone(),
    };
    let server = Server::bind(&config.network.address, settings).await?;
    info!("listening on {}", server.local_address());
    console::read_commands(link.console).map_err(ServerError::Console)?;

    let stop = async {
        let result = tokio::select! {
            result = stop_signal() => result,
            // The command `/stop`, or a mistake in the server.
            () = link.players.closed() => Ok(()),
        };
        info!("stopping");
        result
    };
    server.run(stop).await.map_err(ServerError::Signal)
}

/// Waits until somebody presses Ctrl+C or a service manager ends the server.
#[cfg(unix)]
async fn stop_signal() -> io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};

    let mut terminate = signal(SignalKind::terminate())?;
    tokio::select! {
        result = tokio::signal::ctrl_c() => result,
        _ = terminate.recv() => Ok(()),
    }
}

/// Waits until somebody presses Ctrl+C or closes the window of the console.
/// Windows gives the server a few seconds then.
#[cfg(windows)]
async fn stop_signal() -> io::Result<()> {
    use tokio::signal::windows::{ctrl_break, ctrl_close};

    let (mut ctrl_break, mut close) = (ctrl_break()?, ctrl_close()?);
    tokio::select! {
        result = tokio::signal::ctrl_c() => result,
        _ = ctrl_break.recv() => Ok(()),
        _ = close.recv() => Ok(()),
    }
}

fn max_level(level: LogLevel) -> tracing::Level {
    use tracing::Level;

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
