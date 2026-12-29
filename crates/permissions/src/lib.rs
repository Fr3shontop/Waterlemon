//! Who may do what: roles with permissions, the roles of the players and bans.
//!
//! A permission is a name like `command.kick`. Roles only give permissions, so
//! the order of a player's roles does not matter.

mod roles;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use waterlemon_common::files;

pub use roles::Roles;

/// The start of the file with the players.
const HEADER: &str = "\
# The roles and bans of players. The server writes this file after every change.
# Edit it only while the server is stopped.

";

/// Why the players cannot be loaded.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("cannot read the players from `{path}`")]
    Read { path: PathBuf, source: io::Error },
    #[error("invalid list of players `{path}`")]
    Invalid {
        path: PathBuf,
        source: toml::de::Error,
    },
}

/// The changes count until the server stops, but they are not in the file.
#[derive(Debug, thiserror::Error)]
#[error("cannot save the players to `{path}`: {source}")]
pub struct SaveError {
    path: PathBuf,
    source: io::Error,
}

/// The roles and bans of all players.
#[derive(Debug)]
pub struct Permissions {
    roles: Roles,
    path: PathBuf,
    /// Something is not in the file yet.
    is_changed: bool,
    /// Without players who have neither a role nor a ban.
    players: BTreeMap<Uuid, Player>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    players: BTreeMap<Uuid, Player>,
}

/// A [`File`] to write.
#[derive(Serialize)]
struct NewFile<'a> {
    players: &'a BTreeMap<Uuid, Player>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Player {
    /// The last known one
    name: String,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    roles: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ban: Option<Ban>,
}

/// Why a player may not join.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ban {
    /// Who banned the player.
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Permissions {
    /// Reads the players from a file, which does not have to exist.
    pub fn load(path: PathBuf, roles: Roles) -> Result<Self, LoadError> {
        let file = match fs::read_to_string(&path) {
            Ok(text) => match toml::from_str(&text) {
                Ok(file) => file,
                Err(source) => return Err(LoadError::Invalid { path, source }),
            },
            Err(source) if source.kind() == ErrorKind::NotFound => File::default(),
            Err(source) => return Err(LoadError::Read { path, source }),
        };
        Ok(Self {
            roles,
            path,
            is_changed: false,
            players: file.players,
        })
    }

    pub fn roles(&self) -> &Roles {
        &self.roles
    }

    pub fn allows(&self, player: Uuid, permission: &str) -> bool {
        self.roles.everybody_may(permission)
            || self
                .roles_of(player)
                .any(|role| self.roles.allows(role, permission))
    }

    /// Whether a player has everything that a role gives.
    pub fn covers(&self, player: Uuid, role: &str) -> bool {
        // A group like `command.*` is only a part of the same or a larger group.
        let mut rules = self.roles.rules().filter(|(other, _)| *other == role);
        rules.all(|(_, rule)| self.allows(player, rule))
    }

    /// The names of the players who have an additional role.
    pub fn with_role(&self, role: &str) -> impl Iterator<Item = &str> {
        let players = self.players.values();
        let players = players.filter(move |player| player.roles.contains(role));
        players.map(|player| player.name.as_str())
    }

    /// The additional roles of a player, in alphabetical order.
    pub fn roles_of(&self, player: Uuid) -> impl Iterator<Item = &str> {
        let player = self.players.get(&player);
        player
            .into_iter()
            .flat_map(|player| player.roles.iter().map(String::as_str))
    }

    /// Returns whether the player did not have the role before.
    pub fn add_role(&mut self, player: Uuid, name: &str, role: &str) -> bool {
        let is_new = self.entry(player, name).roles.insert(role.into());
        self.is_changed |= is_new;
        is_new
    }

    /// Returns whether the player had the role.
    pub fn remove_role(&mut self, player: Uuid, role: &str) -> bool {
        let entry = self.players.get_mut(&player);
        let had_it = entry.is_some_and(|entry| entry.roles.remove(role));
        self.has_removed(had_it)
    }

    /// Returns whether the player was not banned before. An older ban stays as
    /// it is.
    pub fn ban(&mut self, player: Uuid, name: &str, ban: Ban) -> bool {
        let entry = self.entry(player, name);
        let is_new = entry.ban.is_none();
        entry.ban.get_or_insert(ban);
        self.is_changed |= is_new;
        is_new
    }

    /// Returns whether the player was banned.
    pub fn pardon(&mut self, player: Uuid) -> bool {
        let entry = self.players.get_mut(&player);
        let was_banned = entry.is_some_and(|entry| entry.ban.take().is_some());
        self.has_removed(was_banned)
    }

    /// Remembers the present name of a player with a role or a ban.
    pub fn rename(&mut self, player: Uuid, name: &str) {
        if let Some(player) = self.players.get_mut(&player)
            && player.name != name
        {
            player.name = name.into();
            self.is_changed = true;
        }
    }

    /// Forgets players about whom nothing is left to say.
    fn has_removed(&mut self, something: bool) -> bool {
        if something {
            self.players
                .retain(|_, player| !player.roles.is_empty() || player.ban.is_some());
            self.is_changed = true;
        }
        something
    }

    pub fn ban_of(&self, player: Uuid) -> Option<&Ban> {
        self.players.get(&player)?.ban.as_ref()
    }

    /// The names and bans of all banned players.
    pub fn banned(&self) -> impl Iterator<Item = (&str, &Ban)> {
        let players = self.players.values();
        players.filter_map(|player| Some((player.name.as_str(), player.ban.as_ref()?)))
    }

    /// Finds a player with a role or a ban. Upper and lower case do not matter.
    pub fn find(&self, name: &str) -> Option<(Uuid, &str)> {
        let mut players = self.players.iter();
        let (id, player) = players.find(|(_, player)| player.name.eq_ignore_ascii_case(name))?;
        Some((*id, &player.name))
    }

    /// The name of a player with a role or a ban.
    pub fn name(&self, player: Uuid) -> Option<&str> {
        Some(&self.players.get(&player)?.name)
    }

    fn entry(&mut self, player: Uuid, name: &str) -> &mut Player {
        self.players.entry(player).or_insert_with(|| Player {
            name: name.into(),
            roles: BTreeSet::new(),
            ban: None,
        })
    }

    /// Writes the players to the file if something changed since the last time.
    /// Waits for the disk.
    pub fn save(&mut self) -> Result<(), SaveError> {
        if !self.is_changed {
            return Ok(());
        }
        let players = &self.players;
        toml::to_string_pretty(&NewFile { players })
            .map_err(io::Error::other)
            .and_then(|text| files::replace(&self.path, format!("{HEADER}{text}").as_bytes()))
            .map_err(|source| SaveError {
                path: self.path.clone(),
                source,
            })?;
        self.is_changed = false;
        Ok(())
    }
}
