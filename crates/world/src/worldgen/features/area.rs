//! The blocks that the decorations of a chunk can see and change.

use serde::Deserialize;
use waterlemon_common::{ChunkPos, Direction};
use waterlemon_nbt::Tag;

use crate::worldgen::climate::BiomeArea;
use crate::worldgen::proto::ProtoChunk;
use crate::{BlockState, HeightMap};

const VOID_AIR: BlockState = BlockState::named("minecraft:void_air");

/// The place of a block in the world: x, y and z
pub type Pos = [i32; 3];

pub fn add([x, y, z]: Pos, [dx, dy, dz]: [i32; 3]) -> Pos {
    [x + dx, y + dy, z + dz]
}

/// The place that many blocks away in a direction
pub fn step(pos: Pos, direction: Direction, count: i32) -> Pos {
    add(pos, direction.offset().map(|value| value * count))
}

pub fn above(pos: Pos) -> Pos {
    add(pos, [0, 1, 0])
}

pub fn below(pos: Pos) -> Pos {
    add(pos, [0, -1, 0])
}

/// A height map by its name in the data. Those that end with `Wg` only know the
/// ground, without anything that was added to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum HeightKind {
    WorldSurface,
    WorldSurfaceWg,
    OceanFloor,
    OceanFloorWg,
    MotionBlocking,
    MotionBlockingNoLeaves,
}

/// A chunk and the eight around it. All of them have their ground.
#[derive(Debug)]
pub struct Area<'a> {
    /// First all chunks along x, then the next z
    pub chunks: [&'a mut ProtoChunk; 9],
    pub biomes: BiomeArea<'a>,
}

impl Area<'_> {
    pub fn center(&self) -> ChunkPos {
        self.chunks[4].pos
    }

    fn index(&self, x: i32, z: i32) -> Option<usize> {
        let center = self.center();
        let [x, z] = [(x >> 4) - center.x + 1, (z >> 4) - center.z + 1];
        let is_inside = (0..3).contains(&x) && (0..3).contains(&z);
        is_inside.then_some((z * 3 + x) as usize)
    }

    pub fn is_in_height(&self, y: i32) -> bool {
        self.chunks[4].is_in_height(y)
    }

    /// Air outside of the nine chunks
    pub fn get(&self, pos: Pos) -> BlockState {
        if !self.is_in_height(pos[1]) {
            return VOID_AIR;
        }
        self.index(pos[0], pos[2])
            .map_or(BlockState::AIR, |index| self.chunks[index].get(pos))
    }

    pub fn is_air(&self, pos: Pos) -> bool {
        self.get(pos).facts().is_air
    }

    /// Fills a block with something, e.g. a chest with its loot.
    pub fn set_contents<const N: usize>(&mut self, pos: Pos, contents: [(&str, Tag); N]) {
        if let Some(index) = self.index(pos[0], pos[2]) {
            let contents = contents.map(|(name, tag)| (name.into(), tag));
            self.chunks[index].contents.insert(pos, contents.into());
        }
    }

    /// Does nothing outside of the nine chunks.
    pub fn set(&mut self, pos: Pos, state: BlockState) {
        if let Some(index) = self.index(pos[0], pos[2]) {
            self.chunks[index].set(pos, state);
        }
    }

    /// Remembers to check the block when the chunk is finished.
    pub fn check_later(&mut self, pos: Pos) {
        if let Some(index) = self.index(pos[0], pos[2]) {
            self.chunks[index].check_later(pos);
        }
    }

    /// The layer above the highest block that counts for the map
    pub fn height(&self, kind: HeightKind, x: i32, z: i32) -> i32 {
        let Some(index) = self.index(x, z) else {
            return self.chunks[4].bottom();
        };
        let chunk = &self.chunks[index];
        match kind {
            HeightKind::WorldSurface => chunk.height(HeightMap::Surface, [x, z]),
            HeightKind::OceanFloor => chunk.height(HeightMap::OceanFloor, [x, z]),
            HeightKind::MotionBlocking => chunk.height(HeightMap::MotionBlocking, [x, z]),
            HeightKind::MotionBlockingNoLeaves => {
                chunk.height(HeightMap::MotionBlockingNoLeaves, [x, z])
            }
            HeightKind::WorldSurfaceWg => chunk.ground_height([x, z]),
            HeightKind::OceanFloorWg => chunk.ocean_floor_height([x, z]),
        }
    }

    /// Whether the state has around it what it needs at this place.
    pub fn is_supported(&self, state: BlockState, pos: Pos) -> bool {
        state.is_supported(|offset| self.get(add(pos, offset)))
    }
}
