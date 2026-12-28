//! The world: dimensions, chunks and blocks.
//!
//! For now there is only a small test world: the same flat ground everywhere.

mod chunk;

use std::time::{Duration, Instant};

use waterlemon_common::Vec3;

pub use chunk::{Chunk, SECTION_BLOCKS, SECTION_LIGHT_BYTES};

/// The length of a game tick.
const TICK: Duration = Duration::from_millis(50);

/// A block with its property values, identified by the numeric ID of 26.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockState(u16);

impl BlockState {
    pub const AIR: Self = Self(0);
    /// Without snow.
    pub const GRASS_BLOCK: Self = Self(9);
    pub const DIRT: Self = Self(10);
    pub const BEDROCK: Self = Self(88);

    pub fn id(self) -> u16 {
        self.0
    }
}

/// A space with its own chunks, described by a vanilla dimension type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dimension {
    pub name: &'static str,
    /// ID in the registry `minecraft:dimension_type`.
    pub type_id: u16,
    /// ID in the registry `minecraft:world_clock` of the clock that moves the
    /// sun.
    pub clock_id: u16,
    /// The lowest block layer.
    pub min_y: i32,
    /// In sections of 16 blocks.
    pub sections: usize,
}

impl Dimension {
    /// The values come from `dimension_type/overworld.json` in the official
    /// server.
    pub const OVERWORLD: Self = Self {
        name: "minecraft:overworld",
        type_id: 0,
        clock_id: 0,
        min_y: -64,
        sections: 24,
    };
}

/// A flat world for tests. It is not saved and nothing can change it.
#[derive(Debug)]
pub struct World {
    chunk: Chunk,
    created: Instant,
}

impl World {
    /// ID of `minecraft:plains` in the registry `minecraft:worldgen/biome`, the
    /// only biome.
    pub const BIOME: u16 = 41;
    /// From the bottom, like the default flat world of vanilla.
    const LAYERS: [BlockState; 4] = [
        BlockState::BEDROCK,
        BlockState::DIRT,
        BlockState::DIRT,
        BlockState::GRASS_BLOCK,
    ];

    pub fn flat() -> Self {
        Self {
            chunk: Chunk::flat(Dimension::OVERWORLD, &Self::LAYERS),
            created: Instant::now(),
        }
    }

    pub fn dimension(&self) -> Dimension {
        Dimension::OVERWORLD
    }

    /// The chunk that repeats at every position.
    pub fn chunk(&self) -> &Chunk {
        &self.chunk
    }

    /// Where players appear: in the middle of a block, on top of the ground.
    pub fn spawn(&self) -> Vec3 {
        Vec3 {
            x: 0.5,
            y: -60.0,
            z: 0.5,
        }
    }

    /// The age of the world in ticks. The first day starts at 0.
    pub fn time(&self) -> i64 {
        ticks(self.created.elapsed())
    }
}

fn ticks(age: Duration) -> i64 {
    i64::try_from(age.as_millis() / TICK.as_millis()).unwrap_or(i64::MAX)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use waterlemon_common::BlockPos;
    use waterlemon_data::{BLOCKS, synchronized};

    use super::*;

    #[test]
    fn constants_match_the_registries() {
        for (state, name) in [
            (BlockState::AIR, "minecraft:air"),
            (BlockState::BEDROCK, "minecraft:bedrock"),
            (BlockState::DIRT, "minecraft:dirt"),
            (BlockState::GRASS_BLOCK, "minecraft:grass_block"),
        ] {
            let block = BLOCKS.iter().find(|block| block.name == name);
            assert_eq!(block.expect("a known block").default_state, state.id());
        }
        let overworld = Dimension::OVERWORLD;
        assert_eq!(
            [
                synchronized::DIMENSION_TYPE.id(overworld.name),
                synchronized::WORLD_CLOCK.id(overworld.name),
                synchronized::WORLDGEN_BIOME.id("minecraft:plains"),
            ],
            [overworld.type_id, overworld.clock_id, World::BIOME].map(Some)
        );
    }

    #[test]
    fn players_appear_on_top_of_the_ground() {
        let world = World::flat();
        let feet = BlockPos::from(world.spawn());
        let below = BlockPos {
            y: feet.y - 1,
            ..feet
        };

        assert_eq!(world.chunk().block(feet), Some(BlockState::AIR));
        assert_eq!(world.chunk().block(below), Some(BlockState::GRASS_BLOCK));
    }

    #[test]
    fn a_second_has_20_ticks() {
        assert_eq!(ticks(Duration::from_millis(49)), 0);
        assert_eq!(ticks(Duration::from_secs(60)), 1200);
    }
}
