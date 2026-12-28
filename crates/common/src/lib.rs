//! Typy współdzielone przez crate'y Waterlemon.

/// Wersja Minecraft: Java Edition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameVersion {
    /// Nazwa wydania, np. `26.3`.
    pub name: &'static str,
    /// Numer protokołu sieciowego.
    pub protocol: i32,
}

/// Wersja gry, pod którą powstaje serwer.
///
/// Wartości pochodzą z oficjalnego `server.jar`, co opisuje
/// `docs/protocol/data-sources.md`.
pub const TARGET_VERSION: GameVersion = GameVersion {
    name: "26.3",
    protocol: 777,
};
