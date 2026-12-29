//! What new worlds look like.

use std::sync::{Arc, LazyLock};

use waterlemon_common::BlockPos;
use waterlemon_data::synchronized::WORLDGEN_BIOME;
use waterlemon_nbt::Compound;

use crate::chunk::{SECTION_BLOCKS, Section};
use crate::light::light_chunk;
use crate::palette::Palette;
use crate::worldgen::blur_seed;
use crate::{BlockState, Chunk, Dimension};

const DIMENSION: Dimension = Dimension::OVERWORLD;
/// The first layer above the water in the terrain.
const SEA_LEVEL: i32 = 63;
/// The layers of a flat world from the bottom
const FLAT_LAYERS: [BlockState; 4] = [
    BlockState::BEDROCK,
    BlockState::DIRT,
    BlockState::DIRT,
    BlockState::GRASS_BLOCK,
];

/// What new chunks look like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generator {
    /// The default flat world of vanilla: bedrock, two layers of dirt, grass.
    Flat,
    /// The overworld of vanilla without structures.
    Terrain { seed: i64 },
}

impl Generator {
    /// A chunk of the flat world. All of them are the same.
    pub fn flat_chunk() -> Arc<Chunk> {
        static CHUNK: LazyLock<Arc<Chunk>> = LazyLock::new(|| {
            let layer = |block: BlockState| std::iter::repeat_n(block.id(), 256);
            let blocks = FLAT_LAYERS.into_iter().flat_map(layer);
            let blocks = blocks.chain(std::iter::repeat(BlockState::AIR.id()));
            let biome = WORLDGEN_BIOME.id("minecraft:plains").unwrap_or(0);
            let ground = Palette::new(blocks.take(SECTION_BLOCKS));
            let mut sections = vec![Section::new(ground, Palette::One(biome))];
            sections.resize_with(DIMENSION.sections, || {
                Section::new(Palette::One(BlockState::AIR.id()), Palette::One(biome))
            });
            let mut chunk = Chunk::new(DIMENSION, sections, Compound::new());
            light_chunk(&mut chunk);
            Arc::new(chunk)
        });
        Arc::clone(&CHUNK)
    }

    /// The terrain depends on it, a flat world does not.
    pub fn seed(self) -> i64 {
        match self {
            Self::Flat => 0,
            Self::Terrain { seed } => seed,
        }
    }

    /// What clients get to know about the seed. They need it to blur the borders
    /// between biomes in the same way.
    pub fn hashed_seed(self) -> i64 {
        blur_seed(self.seed())
    }

    /// The first layer above the water. The client draws the horizon there.
    pub fn sea_level(self) -> i32 {
        match self {
            Self::Flat => DIMENSION.min_y + 1,
            Self::Terrain { .. } => SEA_LEVEL,
        }
    }

    /// Where players appear as long as no better place is known: the block for
    /// their feet
    pub(crate) fn provisional_spawn(self) -> BlockPos {
        let y = match self {
            Self::Flat => DIMENSION.min_y + FLAT_LAYERS.len() as i32,
            Self::Terrain { .. } => SEA_LEVEL,
        };
        BlockPos { x: 0, y, z: 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HeightMap;

    #[test]
    fn flat_world_has_four_layers() {
        let chunk = Generator::flat_chunk();
        for (y, block) in (-64..).zip(FLAT_LAYERS) {
            assert_eq!(chunk.block(15, y, 15), Some(block));
        }
        assert_eq!(chunk.block(3, -60, 3), Some(BlockState::AIR));
        assert_eq!(chunk.heights(HeightMap::Surface), &[4; 256]);
        assert_eq!(Generator::Flat.provisional_spawn().y, -60);
    }

    #[test]
    fn clients_only_get_a_hash_of_the_seed() {
        // The first 8 bytes of the SHA-256 hash
        let hash = Generator::Terrain { seed: 42 }.hashed_seed();
        assert_eq!(hash, -4_111_196_313_959_201_555);
    }
}
