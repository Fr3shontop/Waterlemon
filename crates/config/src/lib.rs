//! Loading and validating the server configuration.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::de::Error as _;
use serde::{Deserialize, Deserializer};

/// Server configuration.
///
/// Omitted settings use their defaults. Unknown settings are errors, so a typo
/// in a name is never silently ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub network: Network,
    pub logging: Logging,
}

/// The `[network]` section.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Network {
    /// IP address and port the server accepts connections on.
    #[serde(deserialize_with = "socket_address")]
    pub address: SocketAddr,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            address: SocketAddr::from(([0, 0, 0, 0], 25565)),
        }
    }
}

/// The `[logging]` section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Logging {
    /// The least important messages that still get logged.
    pub level: LogLevel,
}

/// Message severity, most important first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

/// Why the configuration could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("nie można odczytać pliku konfiguracji {}", path.display())]
    Read { path: PathBuf, source: io::Error },
    /// The TOML syntax, a setting name or a value is invalid.
    #[error("niepoprawna konfiguracja w pliku {}", path.display())]
    Invalid {
        path: PathBuf,
        source: toml::de::Error,
    },
}

impl Config {
    /// Loads and validates the configuration from a TOML file.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_owned(),
            source,
        })?;
        toml::from_str(&text).map_err(|source| ConfigError::Invalid {
            path: path.to_owned(),
            source,
        })
    }
}

/// Reads an address and, unlike the standard library error, explains the
/// expected format.
fn socket_address<'de, D: Deserializer<'de>>(deserializer: D) -> Result<SocketAddr, D::Error> {
    let text = String::deserialize(deserializer)?;
    text.parse().map_err(|_| {
        D::Error::custom(format!(
            "niepoprawny adres `{text}`: podaj adres IP i port, np. `0.0.0.0:25565`"
        ))
    })
}
