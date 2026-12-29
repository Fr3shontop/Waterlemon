//! Chunks: columns of 16 × 16 blocks over the whole height of the world.

use std::collections::BTreeMap;

use waterlemon_nbt::Compound;

use crate::light::{DOWN, Light, LightKind, MAX_LIGHT, is_closed};
use crate::palette::Palette;
use crate::{BlockState, Dimension};

/// Blocks in a section of 16 × 16 × 16.
pub const SECTION_BLOCKS: usize = 4096;
/// Biomes are stored for cubes of 4 × 4 × 4 blocks.
pub const SECTION_BIOMES: usize = 64;
/// Columns in a chunk.
pub const COLUMNS: usize = 256;

/// A cube of 16 × 16 × 16 blocks. The values are ordered by Y, then Z, then X.
#[derive(Debug, Clone)]
pub struct Section {
    pub(crate) blocks: Palette<SECTION_BLOCKS>,
    /// IDs in the registry `minecraft:worldgen/biome`.
    pub(crate) biomes: Palette<SECTION_BIOMES>,
    non_air: u16,
    fluids: u16,
    pub(crate) sky_light: Light,
    pub(crate) block_light: Light,
}

impl Section {
    pub(crate) fn new(blocks: Palette<SECTION_BLOCKS>, biomes: Palette<SECTION_BIOMES>) -> Self {
        let mut section = Self {
            blocks,
            biomes,
            non_air: 0,
            fluids: 0,
            sky_light: Light::Uniform(MAX_LIGHT),
            block_light: Light::Uniform(0),
        };
        match section.blocks {
            Palette::One(id) => {
                let state = state(id);
                section.non_air = u16::from(!state.is_air()) * SECTION_BLOCKS as u16;
                section.fluids = u16::from(has_fluid(state)) * SECTION_BLOCKS as u16;
            }
            _ => {
                for state in section.blocks.iter().map(state) {
                    section.non_air += u16::from(!state.is_air());
                    section.fluids += u16::from(has_fluid(state));
                }
            }
        }
        section
    }

    pub fn blocks(&self) -> &Palette<SECTION_BLOCKS> {
        &self.blocks
    }

    pub fn biomes(&self) -> &Palette<SECTION_BIOMES> {
        &self.biomes
    }

    /// The number of blocks that are not air.
    pub fn non_air(&self) -> u16 {
        self.non_air
    }

    /// The number of blocks that contain a fluid.
    pub fn fluids(&self) -> u16 {
        self.fluids
    }

    pub fn sky_light(&self) -> &Light {
        &self.sky_light
    }

    pub fn block_light(&self) -> &Light {
        &self.block_light
    }
}

/// For every column how many layers there are from the bottom of the world up to
/// the highest block of some kind.
pub type Heights = [u16; COLUMNS];

/// The kinds of height maps that vanilla keeps for finished chunks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeightMap {
    /// Everything except for air.
    Surface,
    /// Blocks that stop movement.
    OceanFloor,
    /// Also fluids.
    MotionBlocking,
    /// Without leaves.
    MotionBlockingNoLeaves,
}

impl HeightMap {
    pub const ALL: [Self; 4] = [
        Self::Surface,
        Self::OceanFloor,
        Self::MotionBlocking,
        Self::MotionBlockingNoLeaves,
    ];

    /// Whether a block with nothing above it decides about the height
    pub(crate) fn counts(self, state: BlockState) -> bool {
        let facts = state.facts();
        match self {
            Self::Surface => !facts.is_air,
            Self::OceanFloor => facts.ocean_floor,
            Self::MotionBlocking => facts.motion_blocking,
            Self::MotionBlockingNoLeaves => facts.motion_blocking_no_leaves,
        }
    }
}

/// The additional data of a block, e.g. the text of a sign.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockEntity {
    /// ID in the registry `minecraft:block_entity_type`.
    pub kind: u16,
    /// As it is saved, without the kind and the position.
    pub data: Compound,
}

/// X, Y and Z of a block in a chunk.
pub type LocalPos = (i32, i32, i32);

/// A column of sections. X and Z of its methods go from 0 to 15, Y is the
/// coordinate in the world.
#[derive(Debug, Clone)]
pub struct Chunk {
    min_y: i32,
    /// From the bottom.
    sections: Box<[Section]>,
    /// In the order of `HeightMap::ALL`.
    heights: Box<[Heights; 4]>,
    pub(crate) block_entities: BTreeMap<LocalPos, BlockEntity>,
    /// The parts of the saved chunk that the server does not use. They are
    /// saved again, so that nothing gets lost.
    pub(crate) other: Compound,
}

impl Chunk {
    /// Without light. The number of sections must fit the dimension.
    pub(crate) fn new(dimension: Dimension, sections: Vec<Section>, other: Compound) -> Self {
        debug_assert_eq!(sections.len(), dimension.sections);
        let mut chunk = Self {
            min_y: dimension.min_y,
            sections: sections.into(),
            heights: Box::new([[0; COLUMNS]; 4]),
            block_entities: BTreeMap::new(),
            other,
        };
        for map in HeightMap::ALL {
            for column in 0..COLUMNS {
                let height = chunk.find_height(map, column, chunk.layers());
                chunk.heights[map as usize][column] = height;
            }
        }
        chunk
    }

    /// The lowest block layer.
    pub fn min_y(&self) -> i32 {
        self.min_y
    }

    /// From the bottom.
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    pub fn heights(&self, map: HeightMap) -> &Heights {
        &self.heights[map as usize]
    }

    pub fn block_entities(&self) -> &BTreeMap<LocalPos, BlockEntity> {
        &self.block_entities
    }

    /// The number of block layers.
    fn layers(&self) -> u16 {
        self.sections.len() as u16 * 16
    }

    /// Returns the section and the index in it.
    fn locate(&self, x: i32, y: i32, z: i32) -> Option<(usize, usize)> {
        let layer = usize::try_from(y - self.min_y).ok()?;
        let index = layer % 16 * COLUMNS + (z & 15) as usize * 16 + (x & 15) as usize;
        (layer / 16 < self.sections.len()).then_some((layer / 16, index))
    }

    /// `None` below and above the world.
    pub fn block(&self, x: i32, y: i32, z: i32) -> Option<BlockState> {
        let (section, index) = self.locate(x, y, z)?;
        Some(state(self.sections[section].blocks.get(index)))
    }

    /// Does not change the light. Returns the old state, or `None` below and
    /// above the world.
    pub(crate) fn set_block(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        new: BlockState,
    ) -> Option<BlockState> {
        let (section, index) = self.locate(x, y, z)?;
        let section = &mut self.sections[section];
        let old = state(section.blocks.set(index, new.id()));
        section.non_air += u16::from(!new.is_air());
        section.non_air -= u16::from(!old.is_air());
        section.fluids += u16::from(has_fluid(new));
        section.fluids -= u16::from(has_fluid(old));

        let column = index % COLUMNS;
        let above = (y - self.min_y) as u16 + 1;
        for map in HeightMap::ALL {
            let height = self.heights[map as usize][column];
            let new_height = if map.counts(new) {
                height.max(above)
            } else if height == above {
                self.find_height(map, column, above - 1)
            } else {
                height
            };
            self.heights[map as usize][column] = new_height;
        }

        let kind = new.block_facts().entity_type;
        if kind != old.block_facts().entity_type {
            let data = Compound::new();
            match kind {
                Some(kind) => {
                    let entity = BlockEntity { kind, data };
                    self.block_entities.insert((x, y, z), entity);
                }
                None => {
                    self.block_entities.remove(&(x, y, z));
                }
            }
        }
        Some(old)
    }

    /// Searches from `below` downwards.
    fn find_height(&self, map: HeightMap, column: usize, below: u16) -> u16 {
        let mut layer = usize::from(below);
        while layer > 0 {
            let section = &self.sections[(layer - 1) / 16];
            // Skips whole sections, e.g. all the air above the ground.
            if let Palette::One(id) = section.blocks {
                if map.counts(state(id)) {
                    return layer as u16;
                }
                layer = (layer - 1) / 16 * 16;
                continue;
            }
            let id = section.blocks.get((layer - 1) % 16 * COLUMNS + column);
            if map.counts(state(id)) {
                return layer as u16;
            }
            layer -= 1;
        }
        0
    }

    /// `None` below and above the world.
    pub fn light(&self, kind: LightKind, x: i32, y: i32, z: i32) -> Option<u8> {
        let (section, index) = self.locate(x, y, z)?;
        let section = &self.sections[section];
        Some(match kind {
            LightKind::Sky => section.sky_light.get(index),
            LightKind::Block => section.block_light.get(index),
        })
    }

    pub(crate) fn set_light(&mut self, kind: LightKind, x: i32, y: i32, z: i32, level: u8) {
        if let Some((section, index)) = self.locate(x, y, z) {
            let section = &mut self.sections[section];
            match kind {
                LightKind::Sky => section.sky_light.set(index, level),
                LightKind::Block => section.block_light.set(index, level),
            }
        }
    }

    /// Lights exactly the blocks that the sun reaches from above, and returns
    /// the lowest one of every column.
    pub(crate) fn fill_sunshine(&mut self) -> [i32; COLUMNS] {
        let lowest: [i32; COLUMNS] = std::array::from_fn(|column| self.sunny_from(column));
        let (min, max) = lowest.iter().fold((i32::MAX, i32::MIN), |(min, max), y| {
            (min.min(*y), max.max(*y))
        });
        let mut bottom = self.min_y;
        for section in &mut self.sections {
            section.block_light = Light::Uniform(0);
            section.sky_light = Light::Uniform(if bottom >= max { MAX_LIGHT } else { 0 });
            if bottom < max && bottom + 16 > min {
                for index in 0..SECTION_BLOCKS {
                    if bottom + (index / COLUMNS) as i32 >= lowest[index % COLUMNS] {
                        section.sky_light.set(index, MAX_LIGHT);
                    }
                }
            }
            bottom += 16;
        }
        lowest
    }

    /// The lowest block of a column that gets the full light of the sky.
    fn sunny_from(&self, column: usize) -> i32 {
        let (x, z) = ((column % 16) as i32, (column / 16) as i32);
        let mut y = self.min_y + i32::from(self.heights(HeightMap::Surface)[column]);
        let mut above = BlockState::AIR.facts();
        while let Some(state) = self.block(x, y - 1, z) {
            let facts = state.facts();
            if facts.light_dampening > 0 || is_closed(above, facts, DOWN) {
                break;
            }
            above = facts;
            y -= 1;
        }
        y
    }

    /// All blocks that emit light, with their level.
    pub(crate) fn light_sources(&self) -> Vec<((i32, i32, i32), u8)> {
        let emission = |id: u16| state(id).facts().light_emission;
        let mut sources = Vec::new();
        for (section, bottom) in self.sections.iter().zip((self.min_y..).step_by(16)) {
            if section.blocks.may_contain(|id| emission(id) > 0) {
                for (index, id) in section.blocks.iter().enumerate() {
                    if emission(id) > 0 {
                        let index = index as i32;
                        let pos = (index % 16, bottom + index / 256, index / 16 % 16);
                        sources.push((pos, emission(id)));
                    }
                }
            }
        }
        sources
    }

    /// Uses the smallest storage for the light.
    pub(crate) fn compact_light(&mut self) {
        for section in &mut self.sections {
            for light in [&mut section.sky_light, &mut section.block_light] {
                *light = std::mem::replace(light, Light::Uniform(0)).compacted();
            }
        }
    }
}

/// The IDs in chunks are always valid, because they come from states.
fn state(id: u16) -> BlockState {
    BlockState::new(id).unwrap_or(BlockState::AIR)
}

fn has_fluid(state: BlockState) -> bool {
    let facts = state.facts();
    facts.water > 0 || facts.lava > 0
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::Generator;
    use waterlemon_common::ChunkPos;

    #[test]
    fn heights_follow_every_change() {
        let mut chunk = Generator::Flat.generate(ChunkPos { x: 0, z: 0 });
        let block = |name: &str| BlockState::named(&format!("minecraft:{name}"));
        // The height above the lowest layer: surface, ocean floor, motion
        // blocking and the same without leaves.
        let mut set = |y: i32, name: &str| {
            chunk.set_block(3, y, 4, block(name));
            HeightMap::ALL.map(|map| chunk.heights(map)[4 * 16 + 3])
        };
        assert_eq!(set(-50, "stone"), [15; 4]);
        assert_eq!(set(20, "oak_leaves"), [85, 85, 85, 15]);
        // Leaves of grass do not stop anybody, water stops only light.
        assert_eq!(set(30, "short_grass"), [95, 85, 85, 15]);
        assert_eq!(set(40, "water"), [105, 85, 105, 105]);
        // Down to the next block that counts, far below.
        assert_eq!(set(40, "air"), [95, 85, 85, 15]);
        assert_eq!(set(20, "air"), [95, 15, 15, 15]);
        assert_eq!(set(30, "air"), [15; 4]);
        assert_eq!(set(-50, "air"), [4; 4]);
        for y in -64..-60 {
            set(y, "air");
        }
        assert_eq!(set(319, "stone"), [384; 4]);
        assert_eq!(set(319, "air"), [0; 4]);
    }
}
