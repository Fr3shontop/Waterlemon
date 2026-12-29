//! Types shared by the Waterlemon crates.

pub mod files;
mod random;

use std::ops::{Add, Mul, Sub};

use md5::{Digest, Md5};
use serde::Deserialize;
use uuid::{Builder, Uuid};

pub use random::{Random, mix};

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

impl GameProfile {
    /// Longer names do not exist.
    pub const MAX_NAME_LENGTH: usize = 16;

    /// Whether a player can have this name. The rules are those of vanilla.
    pub fn is_valid_name(name: &str) -> bool {
        (1..=Self::MAX_NAME_LENGTH).contains(&name.len())
            && name.bytes().all(|byte| byte.is_ascii_graphic())
    }

    /// The profile of a player who is not verified. The ID depends only on the
    /// name.
    pub fn offline(name: &str) -> Self {
        let digest = Md5::digest(format!("OfflinePlayer:{name}"));
        Self {
            id: Builder::from_md5_bytes(digest.into()).into_uuid(),
            name: name.to_owned(),
            properties: Vec::new(),
        }
    }
}

/// Additional profile data from Mojang, e.g. the skin.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    /// Lets clients check that the value comes from Mojang.
    pub signature: Option<String>,
}

/// A point in the world or a movement, in blocks. Y points up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn length_squared(self) -> f64 {
        self.x * self.x + self.y * self.y + self.z * self.z
    }

    /// The square of the length without the height.
    pub fn horizontal_squared(self) -> f64 {
        self.x * self.x + self.z * self.z
    }
}

impl Add for Vec3 {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for Vec3 {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl Mul<f64> for Vec3 {
    type Output = Self;

    fn mul(self, factor: f64) -> Self {
        Self::new(self.x * factor, self.y * factor, self.z * factor)
    }
}

/// Where an entity looks, in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rotation {
    /// 0 is south, 90 is west.
    pub yaw: f32,
    /// -90 is up, 90 is down.
    pub pitch: f32,
}

impl Rotation {
    /// A vector of length 1 in the direction of the view.
    pub fn direction(self) -> Vec3 {
        let (yaw, pitch) = (
            f64::from(self.yaw).to_radians(),
            f64::from(self.pitch).to_radians(),
        );
        Vec3::new(
            -yaw.sin() * pitch.cos(),
            -pitch.sin(),
            yaw.cos() * pitch.cos(),
        )
    }
}

/// The position of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// The block next to this one.
    pub fn next(self, direction: Direction) -> Self {
        self.at(direction.offset())
    }

    /// The block at a distance along the axes X, Y and Z.
    pub fn at(self, [x, y, z]: [i32; 3]) -> Self {
        // Coordinates from a client may be at the limits of `i32`.
        Self {
            x: self.x.saturating_add(x),
            y: self.y.saturating_add(y),
            z: self.z.saturating_add(z),
        }
    }

    /// The corner with the lowest coordinates.
    pub fn corner(self) -> Vec3 {
        Vec3::new(self.x.into(), self.y.into(), self.z.into())
    }

    pub fn center(self) -> Vec3 {
        self.corner() + Vec3::new(0.5, 0.5, 0.5)
    }
}

/// One of the six sides of a block, with the numbers that the protocol uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Down,
    Up,
    /// Towards lower Z
    North,
    South,
    /// Towards lower X
    West,
    East,
}

impl Direction {
    pub const ALL: [Self; 6] = [
        Self::Down,
        Self::Up,
        Self::North,
        Self::South,
        Self::West,
        Self::East,
    ];
    /// In the order of a turn to the right, starting in the south like the yaw
    /// of an entity.
    pub const HORIZONTAL: [Self; 4] = [Self::South, Self::West, Self::North, Self::East];

    pub fn offset(self) -> [i32; 3] {
        match self {
            Self::Down => [0, -1, 0],
            Self::Up => [0, 1, 0],
            Self::North => [0, 0, -1],
            Self::South => [0, 0, 1],
            Self::West => [-1, 0, 0],
            Self::East => [1, 0, 0],
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::Down => Self::Up,
            Self::Up => Self::Down,
            Self::North => Self::South,
            Self::South => Self::North,
            Self::West => Self::East,
            Self::East => Self::West,
        }
    }

    pub fn is_horizontal(self) -> bool {
        !matches!(self, Self::Down | Self::Up)
    }

    /// Turns to the right, seen from above. Up and down stay the same.
    pub fn clockwise(self) -> Self {
        match self {
            Self::North => Self::East,
            Self::East => Self::South,
            Self::South => Self::West,
            Self::West => Self::North,
            vertical => vertical,
        }
    }

    /// The name in properties of blocks.
    pub fn name(self) -> &'static str {
        match self {
            Self::Down => "down",
            Self::Up => "up",
            Self::North => "north",
            Self::South => "south",
            Self::West => "west",
            Self::East => "east",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|direction| direction.name() == name)
    }

    /// The yaw of somebody who looks in this horizontal direction. It is 0 for
    /// up and down.
    pub fn yaw(self) -> f32 {
        match self {
            Self::West => 90.0,
            Self::North => 180.0,
            Self::East => 270.0,
            _ => 0.0,
        }
    }

    /// The horizontal direction in which somebody looks.
    pub fn from_yaw(yaw: f32) -> Self {
        // A value that is not a number becomes 0.
        let quarter = (yaw / 90.0 + 0.5).floor() as i32;
        Self::HORIZONTAL[quarter.rem_euclid(4) as usize]
    }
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
    fn directions_fit_together() {
        for (number, direction) in Direction::ALL.into_iter().enumerate() {
            assert_eq!(direction as usize, number);
            let [there, back] = [direction, direction.opposite()].map(Direction::offset);
            assert_eq!([0, 1, 2].map(|axis| there[axis] + back[axis]), [0; 3]);
            assert_eq!(Direction::from_name(direction.name()), Some(direction));
            let turned = (0..4).fold(direction, |direction, _| direction.clockwise());
            assert_eq!(turned, direction);
        }
        assert_eq!(Direction::North.clockwise(), Direction::East);
        assert_eq!(Direction::from_name("left"), None);
        for (yaw, direction) in [
            (0.0, Direction::South),
            (44.0, Direction::South),
            (46.0, Direction::West),
            (180.0, Direction::North),
            (-90.0, Direction::East),
            (-46.0, Direction::East),
            (630.0, Direction::East),
        ] {
            assert_eq!(Direction::from_yaw(yaw), direction, "{yaw}");
        }
        for direction in Direction::HORIZONTAL {
            assert_eq!(Direction::from_yaw(direction.yaw()), direction);
        }
    }

    #[test]
    fn view_has_a_direction() {
        for (yaw, pitch, expected) in [
            (0.0, 0.0, Vec3::new(0.0, 0.0, 1.0)),
            (90.0, 0.0, Vec3::new(-1.0, 0.0, 0.0)),
            (180.0, 0.0, Vec3::new(0.0, 0.0, -1.0)),
            (77.0, 90.0, Vec3::new(0.0, -1.0, 0.0)),
            (77.0, -90.0, Vec3::new(0.0, 1.0, 0.0)),
        ] {
            let direction = Rotation { yaw, pitch }.direction();
            assert!((direction - expected).length_squared() < 1.0e-12);
        }
    }

    #[test]
    fn blocks_have_neighbors_and_a_center() {
        let block = BlockPos::new(1, 2, 3);
        assert_eq!(block.next(Direction::East), BlockPos::new(2, 2, 3));
        assert_eq!(block.next(Direction::North), BlockPos::new(1, 2, 2));
        let last = BlockPos::new(i32::MAX, i32::MIN, 0);
        assert_eq!(last.next(Direction::East), last);
        assert_eq!(last.next(Direction::Down), last);
        assert_eq!(block.center(), Vec3::new(1.5, 2.5, 3.5));
    }

    #[test]
    fn vectors_can_be_calculated_with() {
        let (a, b) = (Vec3::new(1.0, 2.0, 3.0), Vec3::new(0.5, 0.0, -1.0));
        assert_eq!(a + b, Vec3::new(1.5, 2.0, 2.0));
        assert_eq!(a - b, Vec3::new(0.5, 2.0, 4.0));
        assert_eq!(a * 2.0, Vec3::new(2.0, 4.0, 6.0));
        assert_eq!(a.length_squared(), 14.0);
        assert_eq!(a.horizontal_squared(), 10.0);
    }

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

    #[test]
    fn names_have_rules() {
        for name in ["a", "Player_1", "!:~", "1234567890123456"] {
            assert!(GameProfile::is_valid_name(name), "{name}");
        }
        for name in ["", "a b", "a\n", "\u{7f}", "ż", "12345678901234567"] {
            assert!(!GameProfile::is_valid_name(name), "{name}");
        }
    }

    #[test]
    fn offline_id_matches_vanilla() {
        let profile = GameProfile::offline("Player_1");

        assert_eq!(
            profile.id.to_string(),
            "914e9094-dd43-376a-a052-b63bf94389aa"
        );
        assert_eq!(profile.name, "Player_1");
        assert_eq!(profile.properties, []);
    }
}
