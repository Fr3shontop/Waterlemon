//! Chunks and the blocks inside of them.

use waterlemon_common::BlockPos;

use crate::{BlockState, Dimension};

/// Blocks in a section: 16 layers of 16 rows with 16 blocks.
pub const SECTION_BLOCKS: usize = 4096;
/// Bytes with the light of a section, 4 bits per block.
pub const SECTION_LIGHT_BYTES: usize = SECTION_BLOCKS / 2;

const LAYER_BLOCKS: usize = 256;

/// A column of 16 by 16 blocks over the whole height of a dimension.
#[derive(Debug)]
pub struct Chunk {
    min_y: i32,
    /// From the bottom to the top. Blocks are ordered by Y, then Z, then X.
    sections: Vec<Box<[BlockState; SECTION_BLOCKS]>>,
}

impl Chunk {
    /// Fills whole layers from the bottom of the dimension. The rest is air.
    pub fn flat(dimension: Dimension, layers: &[BlockState]) -> Self {
        let mut layers = layers.iter();
        let mut section = || {
            let mut blocks = Box::new([BlockState::AIR; SECTION_BLOCKS]);
            for (layer, block) in blocks.chunks_mut(LAYER_BLOCKS).zip(&mut layers) {
                layer.fill(*block);
            }
            blocks
        };
        Self {
            min_y: dimension.min_y,
            sections: (0..dimension.sections).map(|_| section()).collect(),
        }
    }

    pub fn sections(&self) -> &[Box<[BlockState; SECTION_BLOCKS]>] {
        &self.sections
    }

    /// Returns a block of the chunk that has this position, or `None` above and
    /// below the world.
    pub fn block(&self, position: BlockPos) -> Option<BlockState> {
        let y = usize::try_from(position.y.checked_sub(self.min_y)?).ok()?;
        // The remainder is never negative.
        let [x, z] = [position.x, position.z].map(|value| value.rem_euclid(16) as usize);
        let section = self.sections.get(y / 16)?;
        section.get(y % 16 * LAYER_BLOCKS + z * 16 + x).copied()
    }

    /// The number of blocks from the bottom of the world up to the highest
    /// block that is not air, for every column ordered by Z, then X.
    pub fn heights(&self) -> [u16; LAYER_BLOCKS] {
        let mut heights = [0; LAYER_BLOCKS];
        let layers = self
            .sections
            .iter()
            .flat_map(|section| section.chunks(LAYER_BLOCKS));
        for (layer, height) in layers.zip(1..) {
            for (column, block) in heights.iter_mut().zip(layer) {
                if *block != BlockState::AIR {
                    *column = height;
                }
            }
        }
        heights
    }

    /// The light of the sky, starting one section below the world and ending
    /// one section above the highest block. `None` is complete darkness.
    ///
    /// Only blocks under the open sky are lit, so the result is right for flat
    /// ground without holes or transparent blocks.
    pub fn sky_light(&self) -> Vec<Option<[u8; SECTION_LIGHT_BYTES]>> {
        let heights = self.heights().map(usize::from);
        let top = heights.iter().max().copied().unwrap_or(0);
        let mut light = vec![None];
        for section in 0..=top.div_ceil(16) {
            let mut bytes = [0; SECTION_LIGHT_BYTES];
            for index in 0..SECTION_BLOCKS {
                let y = section * 16 + index / LAYER_BLOCKS;
                if y >= heights[index % LAYER_BLOCKS] {
                    bytes[index / 2] |= 0xF << (index % 2 * 4);
                }
            }
            light.push((bytes != [0; SECTION_LIGHT_BYTES]).then_some(bytes));
        }
        light
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUND: BlockState = BlockState::DIRT;

    fn chunk(layers: usize) -> Chunk {
        Chunk::flat(Dimension::OVERWORLD, &vec![GROUND; layers])
    }

    #[test]
    fn layers_start_at_the_bottom_and_continue_in_the_next_section() {
        let chunk = chunk(17);
        let block = |y| chunk.block(BlockPos { x: -1, y, z: 300 });

        assert_eq!(chunk.sections().len(), 24);
        assert_eq!(block(-65), None);
        assert_eq!(block(-64), Some(GROUND));
        assert_eq!(block(-48), Some(GROUND));
        assert_eq!(block(-47), Some(BlockState::AIR));
        assert_eq!(block(319), Some(BlockState::AIR));
        assert_eq!(block(320), None);
        assert_eq!(block(i32::MIN), None);
        assert_eq!(block(i32::MAX), None);
        assert_eq!(chunk.heights(), [17; 256]);
    }

    #[test]
    fn only_blocks_above_the_ground_are_lit() {
        let mut above_4_layers = [0xFF; SECTION_LIGHT_BYTES];
        above_4_layers[..4 * 128].fill(0);
        let lit = [0xFF; SECTION_LIGHT_BYTES];
        assert_eq!(
            chunk(4).sky_light(),
            [None, Some(above_4_layers), Some(lit)]
        );

        // The first section is completely filled.
        let light = chunk(16).sky_light();
        assert_eq!(light, [None, None, Some(lit)]);
        assert_eq!(chunk(0).sky_light(), [None, Some(lit)]);
    }
}
