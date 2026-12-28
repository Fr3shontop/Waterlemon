//! Types shared by the Waterlemon crates.

use serde::Deserialize;
use uuid::Uuid;

/// A Minecraft: Java Edition version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameVersion {
    /// Release name, e.g. `26.3`.
    pub name: &'static str,
    /// Network protocol number.
    pub protocol: i32,
}

/// The game version this server targets.
///
/// The values come from the official `server.jar`, see
/// `docs/protocol/data-sources.md`.
pub const TARGET_VERSION: GameVersion = GameVersion {
    name: "26.3",
    protocol: 777,
};

/// A player's identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameProfile {
    pub id: Uuid,
    pub name: String,
    pub properties: Vec<ProfileProperty>,
}

/// Additional profile data from Mojang, e.g. the skin.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    /// Lets clients check that the value comes from Mojang.
    pub signature: Option<String>,
}
