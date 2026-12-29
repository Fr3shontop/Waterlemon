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
    /// The version of saved worlds, called `DataVersion` in the files.
    pub data_version: i32,
}

/// The game version this server targets.
///
/// The values come from the official `server.jar`, see
/// `docs/protocol/data-sources.md`.
pub const TARGET_VERSION: GameVersion = GameVersion {
    name: "26.3",
    protocol: 777,
    data_version: 5023,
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

/// A point in the world, in blocks. Y points up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// Where an entity looks, in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rotation {
    /// 0 is south, 90 is west.
    pub yaw: f32,
    /// -90 is up, 90 is down.
    pub pitch: f32,
}

/// The position of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl From<Vec3> for BlockPos {
    /// The block that contains the point.
    fn from(point: Vec3) -> Self {
        // Coordinates outside of `i32` become its limits.
        let [x, y, z] = [point.x, point.y, point.z].map(|value| value.floor() as i32);
        Self { x, y, z }
    }
}

/// The position of a chunk: a column of 16 by 16 blocks over the whole height of
/// the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

impl From<BlockPos> for ChunkPos {
    /// The chunk that contains the block.
    fn from(block: BlockPos) -> Self {
        Self {
            x: block.x >> 4,
            z: block.z >> 4,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_coordinates_are_rounded_down() {
        let block = BlockPos::from(Vec3 {
            x: -0.5,
            y: -60.0,
            z: 31.9,
        });
        assert_eq!(
            block,
            BlockPos {
                x: -1,
                y: -60,
                z: 31
            }
        );
        assert_eq!(ChunkPos::from(block), ChunkPos { x: -1, z: 1 });

        let block = BlockPos {
            x: -17,
            y: 0,
            z: 16,
        };
        assert_eq!(ChunkPos::from(block), ChunkPos { x: -2, z: 1 });
    }
}
