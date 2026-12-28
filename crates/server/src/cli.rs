//! Command line arguments.
//!
//! Three options do not justify depending on a separate library.

use std::ffi::OsString;
use std::path::PathBuf;

pub const HELP: &str = "\
Waterlemon: a Minecraft Java Edition server (work in progress)

Usage: waterlemon [OPTIONS]

Options:
    -c, --config <FILE>    Configuration file [default: server.toml]
    -h, --help             Print this help
    -V, --version          Print the server version and the target game version
";

pub enum Command {
    Help,
    Version,
    Run { config: PathBuf },
}

#[derive(Debug, thiserror::Error)]
pub enum UsageError {
    #[error("option --config requires a file path")]
    MissingConfigPath,
    #[error("unknown argument `{}`", .0.display())]
    UnknownArgument(OsString),
}

/// Parses the arguments, without the program name.
pub fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Command, UsageError> {
    let mut config = OsString::from("server.toml");

    while let Some(arg) = args.next() {
        let path = match arg.to_str() {
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("-V" | "--version") => return Ok(Command::Version),
            Some("-c" | "--config") => args.next(),
            other => match other.and_then(|text| text.strip_prefix("--config=")) {
                Some(path) => Some(path.into()),
                None => return Err(UsageError::UnknownArgument(arg)),
            },
        };
        config = path
            .filter(|path| !path.is_empty())
            .ok_or(UsageError::MissingConfigPath)?;
    }

    Ok(Command::Run {
        config: config.into(),
    })
}
