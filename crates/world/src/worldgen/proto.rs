//! A chunk while it is created.

use std::collections::BTreeMap;
use std::sync::Arc;

use waterlemon_common::ChunkPos;
use waterlemon_nbt::Compound;

use super::climate::Biomes;
use crate::{BlockState, Dimension, HeightMap};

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
        self.blocks[index] = state;
        if !self.contents.is_empty() {
            self.contents.remove(&block);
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
