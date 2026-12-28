//! Types shared by the Waterlemon crates.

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
