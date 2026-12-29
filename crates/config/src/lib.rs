//! Loading and validating the server configuration.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::de::{Error as _, Visitor};
use serde::{Deserialize, Deserializer};
use waterlemon_permissions::Roles;

/// The default settings with descriptions for the administrator.
const DEFAULT_FILE: &str = include_str!("../server.toml");

/// Server configuration.
///
/// Omitted settings use their defaults. Unknown settings are errors, so a typo
/// in a name is never silently ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub network: Network,
    pub players: Players,
    pub roles: Roles,
    pub world: World,
    pub status: Status,
    pub logging: Logging,
}

/// The `[network]` section.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Network {
    /// Host name or IP address and port the server accepts connections on.
    #[serde(deserialize_with = "address")]
    pub address: String,
    /// Whether players must prove the ownership of their Minecraft account.
    pub online_mode: bool,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            address: "0.0.0.0:25565".into(),
            online_mode: true,
        }
    }
}

/// The `[players]` section.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Players {
    /// How many players can play at the same time.
    #[serde(deserialize_with = "number::<_, _, 0, 65535>")]
    pub max: u16,

    /// How far players see, in chunks. The limits are those of vanilla.
    #[serde(deserialize_with = "number::<_, _, 2, 32>")]
    pub view_distance: u8,

    /// Only for players who join for the first time.
    pub game_mode: GameMode,
}

impl Default for Players {
    fn default() -> Self {
        Self {
            max: 100,
            view_distance: 10,
            game_mode: GameMode::Survival,
        }
    }
}

/// What a player can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}

/// The `[world]` section.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct World {
    /// Where the world is or gets created.
    #[serde(deserialize_with = "directory")]
    pub directory: PathBuf,
    /// Only for a new world.
    pub generator: Generator,
    /// Only for a new world. `None` stands for a random seed.
    #[serde(deserialize_with = "seed")]
    pub seed: Option<i64>,
}

impl Default for World {
    fn default() -> Self {
        Self {
            directory: "world".into(),
            generator: Generator::Terrain,
            seed: None,
        }
    }
}

/// How the chunks of a new world look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Generator {
    Terrain,
    Flat,
}

/// The `[status]` section: what the client's server list shows.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Status {
    /// Text under the server name.
    pub motd: String,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            motd: "A Waterlemon server".into(),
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
    #[error("cannot read configuration file {}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("cannot create configuration file {}", path.display())]
    Create { path: PathBuf, source: io::Error },
    /// The TOML syntax, a setting name or a value is invalid.
    #[error("invalid configuration in {}", path.display())]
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

    /// Like [`Self::load`], but creates a missing file with the default
    /// settings. Also returns whether it did.
    pub fn load_or_create(path: &Path) -> Result<(Self, bool), ConfigError> {
        match Self::load(path) {
            Err(ConfigError::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
                // Never overwrites a file that appeared in the meantime.
                File::create_new(path)
                    .and_then(|mut file| file.write_all(DEFAULT_FILE.as_bytes()))
                    .map_err(|source| ConfigError::Create {
                        path: path.to_owned(),
                        source,
                    })?;
                Ok((Self::load(path)?, true))
            }
            result => Ok((result?, false)),
        }
    }
}

/// Reads an address and explains the expected format if it is invalid.
///
/// Whether a host name exists is only known when the server resolves it.
fn address<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text = String::deserialize(deserializer)?;
    let is_name_and_port =
        |(name, port): (&str, &str)| !name.is_empty() && port.parse::<u16>().is_ok();
    if text.parse::<SocketAddr>().is_ok() || text.split_once(':').is_some_and(is_name_and_port) {
        Ok(text)
    } else {
        Err(D::Error::custom(format!(
            "invalid address `{text}`: expected a host name or IP address and a port, e.g. `0.0.0.0:25565`"
        )))
    }
}

fn directory<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
    let path = PathBuf::deserialize(deserializer)?;
    if path.as_os_str().is_empty() {
        return Err(D::Error::custom("the directory must not be empty"));
    }
    Ok(path)
}

/// Reads a seed. Like in vanilla, a text that is not a number stands for its
/// hash.
fn seed<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<i64>, D::Error> {
    struct Seed;

    impl Visitor<'_> for Seed {
        type Value = Option<i64>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a number or a text")
        }

        fn visit_i64<E>(self, number: i64) -> Result<Self::Value, E> {
            Ok(Some(number))
        }

        fn visit_str<E>(self, text: &str) -> Result<Self::Value, E> {
            let text = text.trim();
            if text.is_empty() {
                return Ok(None);
            }
            Ok(Some(text.parse().unwrap_or_else(|_| {
                // `String.hashCode` in Java.
                let hash = text.encode_utf16().fold(0_i32, |hash, unit| {
                    hash.wrapping_mul(31).wrapping_add(unit.into())
                });
                hash.into()
            })))
        }
    }

    deserializer.deserialize_any(Seed)
}

/// Reads a number from `MIN` to `MAX`, which must fit into `T`.
fn number<'de, D, T, const MIN: i64, const MAX: i64>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: TryFrom<i64>,
{
    let number = i64::deserialize(deserializer)?;
    T::try_from(number)
        .ok()
        .filter(|_| (MIN..=MAX).contains(&number))
        .ok_or_else(|| {
            D::Error::custom(format!(
                "invalid number `{number}`: expected {MIN} to {MAX}"
            ))
        })
}
