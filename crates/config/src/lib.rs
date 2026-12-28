//! Wczytywanie i walidacja konfiguracji serwera.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::de::Error as _;
use serde::{Deserialize, Deserializer};

/// Konfiguracja serwera.
///
/// Pominięte ustawienia przyjmują wartości domyślne. Nieznane są błędem, żeby
/// literówka w nazwie nie została po cichu zignorowana.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub network: Network,
    pub logging: Logging,
}

/// Sekcja `[network]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Network {
    /// Adres IP i port, na którym serwer ma przyjmować połączenia.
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

/// Sekcja `[logging]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Logging {
    /// Najmniej ważne komunikaty, które mają trafić do logu.
    pub level: LogLevel,
}

/// Ważność komunikatów, od najważniejszych.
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

/// Powód, dla którego nie udało się wczytać konfiguracji.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("nie można odczytać pliku konfiguracji {}", path.display())]
    Read { path: PathBuf, source: io::Error },
    /// Składnia TOML, nazwa albo wartość ustawienia jest niepoprawna.
    #[error("niepoprawna konfiguracja w pliku {}", path.display())]
    Invalid {
        path: PathBuf,
        source: toml::de::Error,
    },
}

impl Config {
    /// Wczytuje i sprawdza konfigurację z pliku TOML.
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

/// Czyta adres z podpowiedzią poprawnego zapisu, której brakuje w błędzie
/// z biblioteki standardowej.
fn socket_address<'de, D: Deserializer<'de>>(deserializer: D) -> Result<SocketAddr, D::Error> {
    let text = String::deserialize(deserializer)?;
    text.parse().map_err(|_| {
        D::Error::custom(format!(
            "niepoprawny adres `{text}`: podaj adres IP i port, np. `0.0.0.0:25565`"
        ))
    })
}
