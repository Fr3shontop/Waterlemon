//! Binarka `waterlemon`: uruchamia serwer i składa jego moduły.

mod cli;

use std::error::Error;
use std::path::Path;
use std::process::ExitCode;

use tracing::{Level, info, warn};
use waterlemon_common::TARGET_VERSION;
use waterlemon_config::{Config, ConfigError, LogLevel};

use crate::cli::Command;

const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Kod wyjścia przy błędnym wywołaniu, zgodny ze zwyczajem narzędzi uniksowych.
const USAGE_ERROR: u8 = 2;

fn main() -> ExitCode {
    match cli::parse(std::env::args_os().skip(1)) {
        Ok(Command::Help) => print!("{}", cli::HELP),
        Ok(Command::Version) => println!(
            "waterlemon {SERVER_VERSION} (wersja docelowa: Minecraft Java Edition {}, protokół {})",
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
            eprintln!("Dostępne opcje pokazuje `waterlemon --help`.");
            return ExitCode::from(USAGE_ERROR);
        }
    }
    ExitCode::SUCCESS
}

/// Wczytuje konfigurację, włącza logowanie i uruchamia serwer.
fn run(config_path: &Path) -> Result<(), ConfigError> {
    let config = Config::load(config_path)?;

    tracing_subscriber::fmt()
        .with_max_level(max_level(config.logging.level))
        .init();

    info!(
        "Waterlemon {SERVER_VERSION}, wersja docelowa: Minecraft Java Edition {} (protokół {})",
        TARGET_VERSION.name, TARGET_VERSION.protocol
    );
    info!(path = %config_path.display(), "wczytano konfigurację");
    warn!(
        address = %config.network.address,
        "serwer nie przyjmuje jeszcze połączeń i kończy pracę: sieć powstanie w Etapie 2"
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

/// Wypisuje błąd razem z jego przyczynami.
fn report(error: &dyn Error) {
    eprintln!("Błąd: {error}");
    let mut source = error.source();
    while let Some(cause) = source {
        eprintln!("Przyczyna: {cause}");
        source = cause.source();
    }
}
