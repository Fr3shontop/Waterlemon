//! A chunk while it is created.

use std::collections::BTreeMap;
use std::sync::Arc;

use waterlemon_common::ChunkPos;
use waterlemon_nbt::Compound;

use super::climate::Biomes;
use crate::chunk::{SECTION_BIOMES, SECTION_BLOCKS, Section};
use crate::palette::Palette;
use crate::{BlockEntity, BlockState, Chunk, Dimension, HeightMap};

const WIDTH: i32 = 16;
const COLUMNS: usize = 256;
/// The biomes of a chunk are stored in cubes with sides of four blocks.
pub const BIOME_WIDTH: usize = 4;

/// Blocks with coordinates of the whole world. Those outside of the chunk do
/// not exist.
#[derive(Debug, Clone)]
pub struct ProtoChunk {
    pub pos: ChunkPos,
    dimension: Dimension,
    blocks: Vec<BlockState>,
    /// For every map in the order of [`HeightMap::ALL`] and every column the
    /// layer above the highest block that counts
    heights: [Vec<i32>; HeightMap::ALL.len()],
    /// The surface and the ocean floor before anything was added to the ground
    ground: [Vec<i32>; 2],
    pub biomes: Arc<Biomes>,
    /// What blocks contain, e.g. the bees in a nest
    pub contents: BTreeMap<[i32; 3], Compound>,
    /// Blocks that can change as soon as the chunk is used, e.g. water that
    /// flows
    unstable: Vec<[i32; 3]>,
}

impl ProtoChunk {
    pub fn new(pos: ChunkPos, dimension: Dimension, biomes: Arc<Biomes>) -> Self {
        let layers = (dimension.top() - dimension.min_y) as usize;
        Self {
            pos,
            dimension,
            blocks: vec![BlockState::AIR; layers * COLUMNS],
            heights: [(); HeightMap::ALL.len()].map(|()| vec![dimension.min_y; COLUMNS]),
            ground: [Vec::new(), Vec::new()],
            biomes,
            contents: BTreeMap::new(),
            unstable: Vec::new(),
        }
    }

    /// Takes over the blocks of a chunk. Its heights count as those of the
    /// ground.
    pub fn from_chunk(pos: ChunkPos, chunk: &Chunk, biomes: Arc<Biomes>) -> Self {
        let mut proto = Self::new(pos, Dimension::OVERWORLD, biomes);
        let blocks = chunk
            .sections()
            .iter()
            .flat_map(|section| section.blocks().iter());
        for (block, id) in proto.blocks.iter_mut().zip(blocks) {
            *block = BlockState::new(id).unwrap_or(BlockState::AIR);
        }
        proto.heights = HeightMap::ALL.map(|map| {
            let heights = chunk.heights(map).iter();
            heights
                .map(|height| chunk.min_y() + i32::from(*height))
                .collect()
        });
        let [min_x, min_z] = proto.start();
        let contents = chunk.block_entities().iter();
        let contents = contents.filter(|(_, entity)| !entity.data.is_empty());
        proto.contents = contents
            .map(|((x, y, z), entity)| ([min_x + x, *y, min_z + z], entity.data.clone()))
            .collect();
        proto.finish_ground();
        proto
    }

    /// The form for the game, without light. `biome_ids` are the IDs in the
    /// registry `minecraft:worldgen/biome`.
    pub fn to_chunk(&self, biome_ids: &[u16]) -> Chunk {
        let [min_x, min_z] = self.start();
        let min_cube = [min_x / 4, self.bottom() / 4, min_z / 4];
        let sections = self.blocks.as_chunks::<SECTION_BLOCKS>().0.iter();
        let sections = (0..).zip(sections).map(|(number, blocks)| {
            let biomes = (0..SECTION_BIOMES as i32).map(|index| {
                let [x, y, z] = min_cube;
                let cube = [
                    x + index % 4,
                    y + number * 4 + index / 16,
                    z + index / 4 % 4,
                ];
                let biome = usize::from(self.biomes.of_cube(cube));
                biome_ids.get(biome).copied().unwrap_or(0)
            });
            let blocks = blocks.iter().map(|block| block.id());
            Section::new(Palette::new(blocks), Palette::new(biomes))
        });
        let sections: Vec<_> = sections.collect();
        let entity = |block| BlockState::new(block)?.block_facts().entity_type;
        let with_entities = sections.iter().enumerate();
        let with_entities = with_entities
            .filter(|(_, section)| section.blocks.may_contain(|block| entity(block).is_some()));
        let mut entities = BTreeMap::new();
        for (number, section) in with_entities {
            for (index, block) in section.blocks.iter().enumerate() {
                let Some(kind) = entity(block) else {
                    continue;
                };
                let layer = (number * WIDTH as usize + index / COLUMNS) as i32;
                let column = (index % COLUMNS) as i32;
                let pos = (column % 16, self.bottom() + layer, column / 16);
                let data = self.contents.get(&[min_x + pos.0, pos.1, min_z + pos.2]);
                let data = data.cloned().unwrap_or_default();
                entities.insert(pos, BlockEntity { kind, data });
            }
        }
        let mut chunk = Chunk::new(self.dimension, sections, Compound::new());
        chunk.block_entities = entities;
        chunk
    }

    /// The smallest x and z
    pub fn start(&self) -> [i32; 2] {
        [self.pos.x * WIDTH, self.pos.z * WIDTH]
    }

    /// The lowest layer
    pub fn bottom(&self) -> i32 {
        self.dimension.min_y
    }

    pub fn is_in_height(&self, y: i32) -> bool {
        (self.dimension.min_y..self.dimension.top()).contains(&y)
    }

    /// The number of layers up to the last section that is not empty
    pub fn filled_layers(&self) -> i32 {
        let surface = &self.heights[0];
        let highest = surface.iter().max().map_or(0, |y| y - self.bottom());
        (highest + WIDTH - 1) / WIDTH * WIDTH
    }

    /// The blocks from the bottom to the top, in the order y, z, x
    #[cfg(test)]
    pub fn blocks(&self) -> &[BlockState] {
        &self.blocks
    }

    fn column([x, z]: [i32; 2]) -> usize {
        (z & 15) as usize * 16 + (x & 15) as usize
    }

    fn index(&self, [x, y, z]: [i32; 3]) -> Option<usize> {
        let is_inside = [x >> 4, z >> 4] == [self.pos.x, self.pos.z] && self.is_in_height(y);
        is_inside.then(|| {
            let layer = (y - self.dimension.min_y) as usize;
            layer * COLUMNS + Self::column([x, z])
        })
    }

    /// Air outside of the chunk
    pub fn get(&self, block: [i32; 3]) -> BlockState {
        self.index(block)
            .map_or(BlockState::AIR, |index| self.blocks[index])
    }

    pub fn set(&mut self, block: [i32; 3], state: BlockState) {
        let Some(index) = self.index(block) else {
            return;
        };
        let old = std::mem::replace(&mut self.blocks[index], state);
        if !self.contents.is_empty() {
            self.contents.remove(&block);
        }
        if old == state {
            return;
        }
        let [x, y, z] = block;
        let column = Self::column([x, z]);
        for (map, kind) in HeightMap::ALL.into_iter().enumerate() {
            let height = self.heights[map][column];
            if y + 1 < height {
                continue;
            }
            if kind.counts(state) {
                self.heights[map][column] = y + 1;
            } else if y + 1 == height {
                let below = (self.dimension.min_y..y).rev();
                let highest = below
                    .into_iter()
                    .find(|y| kind.counts(self.get([x, *y, z])));
                self.heights[map][column] = highest.map_or(self.dimension.min_y, |y| y + 1);
            }
        }
    }

    /// The layer above the highest block that counts for the map
    pub fn height(&self, map: HeightMap, column: [i32; 2]) -> i32 {
        let map = HeightMap::ALL.iter().position(|other| *other == map);
        self.heights[map.unwrap_or(0)][Self::column(column)]
    }

    /// Remembers the heights before anything is added to the ground.
    pub fn finish_ground(&mut self) {
        self.ground = [self.heights[0].clone(), self.heights[1].clone()];
    }

    /// The heights before anything was added to the ground
    pub fn ground(&self) -> &[Vec<i32>; 2] {
        &self.ground
    }

    pub fn set_ground(&mut self, ground: [Vec<i32>; 2]) {
        self.ground = ground;
    }

    #[cfg(test)]
    pub fn has_same_heights(&self, other: &Self) -> bool {
        self.heights == other.heights
    }

    /// The layer above the ground or the water on it
    pub fn ground_height(&self, column: [i32; 2]) -> i32 {
        let heights = self.ground[0].get(Self::column(column));
        heights.copied().unwrap_or_else(|| self.bottom())
    }

    /// The layer above the ground, also below water
    pub fn ocean_floor_height(&self, column: [i32; 2]) -> i32 {
        let heights = self.ground[1].get(Self::column(column));
        heights.copied().unwrap_or_else(|| self.bottom())
    }

    /// Remembers that the block can change as soon as the chunk is used.
    pub fn check_later(&mut self, block: [i32; 3]) {
        self.unstable.push(block);
    }
}
