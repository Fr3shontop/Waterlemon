//! The content of a chunk packet.

use std::collections::HashMap;

use crate::writer::{EncodeError, Writer};

/// Blocks in a section: 16 layers of 16 rows with 16 blocks.
pub const SECTION_BLOCKS: usize = 4096;
/// Bytes with the light of a section, 4 bits per block.
pub const SECTION_LIGHT_BYTES: usize = 2048;

/// Bits of a block state without a palette, enough for the 35,723 states.
const STATE_BITS: u32 = 16;
/// The longest palette. Sections with more different states have none.
const MAX_PALETTE_LENGTH: usize = 256;
/// The heightmaps that vanilla sends: `WORLD_SURFACE`, `MOTION_BLOCKING` and
/// `MOTION_BLOCKING_NO_LEAVES`.
const HEIGHTMAPS: [i32; 3] = [1, 4, 5];
/// Bounds lists that the server fills itself.
const MAX_ELEMENTS: usize = 1 << 21;

/// A cube of 16 blocks in every direction.
#[derive(Debug)]
pub struct Section<'a> {
    /// IDs of the block states, ordered by Y, then Z, then X.
    pub blocks: &'a [u16; SECTION_BLOCKS],
    /// The number of blocks that are not air.
    pub non_air: u16,
    /// ID of the biome of the whole section.
    pub biome: u16,
}

/// The encoded content of a chunk. It does not depend on the position, so equal
/// chunks can share it.
#[derive(Debug)]
pub struct ChunkData(pub(crate) Vec<u8>);

impl ChunkData {
    /// `sections` go from the bottom of the world to its top.
    ///
    /// `heights` has the number of blocks from the bottom of the world up to
    /// the highest one in every column, ordered by Z, then X. It is used for
    /// all heightmaps, so the chunk must not contain blocks that only some of
    /// them count, e.g. leaves.
    ///
    /// `sky_light` starts one section below the world. `None` is complete
    /// darkness. Sections above the last one are fully lit. There is no light
    /// from blocks.
    pub fn encode(
        sections: &[Section<'_>],
        heights: &[u16; 256],
        sky_light: &[Option<[u8; SECTION_LIGHT_BYTES]>],
    ) -> Result<Self, EncodeError> {
        let mut writer = Writer::default();

        // From 0 to the height of the world, both included.
        let height_bits = bits_for(sections.len() * 16 + 1);
        let heights = pack(heights.iter().copied(), height_bits);
        writer.count(HEIGHTMAPS.len(), MAX_ELEMENTS)?;
        for heightmap in HEIGHTMAPS {
            writer.var_int(heightmap);
            writer.count(heights.len(), MAX_ELEMENTS)?;
            writer.longs(&heights);
        }

        let mut blocks = Writer::default();
        for section in sections {
            blocks.u16(section.non_air);
            // The number of blocks with a fluid. Nothing places them yet.
            blocks.u16(0);
            write_blocks(&mut blocks, section.blocks)?;
            // Zero bits per biome: a single one for the whole section.
            blocks.u8(0);
            blocks.var_int(section.biome.into());
        }
        writer.byte_array(&blocks.finish())?;
        // Block entities.
        writer.count(0, 0)?;

        let sections_with = |is_lit: bool| {
            let mut mask = vec![0; sky_light.len().div_ceil(8)];
            for (index, light) in sky_light.iter().enumerate() {
                mask[index / 8] |= u8::from(light.is_some() == is_lit) << (index % 8);
            }
            while mask.last() == Some(&0) {
                mask.pop();
            }
            mask
        };
        // Sections with sky light, with block light, without sky light and
        // without block light.
        writer.byte_array(&sections_with(true))?;
        writer.byte_array(&[])?;
        writer.byte_array(&sections_with(false))?;
        writer.byte_array(&[])?;
        writer.count(sky_light.iter().flatten().count(), MAX_ELEMENTS)?;
        for light in sky_light.iter().flatten() {
            writer.byte_array(light)?;
        }
        writer.count(0, 0)?;
        Ok(Self(writer.finish()))
    }
}

/// Writes the block states with as few bits as the format allows.
fn write_blocks(writer: &mut Writer, blocks: &[u16; SECTION_BLOCKS]) -> Result<(), EncodeError> {
    let mut palette = Vec::new();
    let mut indices = HashMap::new();
    for block in blocks {
        indices.entry(*block).or_insert_with(|| {
            palette.push(*block);
            // At most 4096 different blocks.
            (palette.len() - 1) as u16
        });
    }
    match palette[..] {
        [block] => {
            writer.u8(0);
            writer.var_int(block.into());
        }
        _ if palette.len() <= MAX_PALETTE_LENGTH => {
            let bits = bits_for(palette.len()).max(4);
            writer.u8(bits as u8);
            writer.count(palette.len(), MAX_PALETTE_LENGTH)?;
            for block in &palette {
                writer.var_int((*block).into());
            }
            writer.longs(&pack(blocks.iter().map(|block| indices[block]), bits));
        }
        _ => {
            writer.u8(STATE_BITS as u8);
            writer.longs(&pack(blocks.iter().copied(), STATE_BITS));
        }
    }
    Ok(())
}

/// The number of bits that can tell `count` values apart.
fn bits_for(count: usize) -> u32 {
    count.next_power_of_two().trailing_zeros()
}

/// Packs values into longs, starting with the lowest bits. A value never spans
/// two longs.
fn pack(values: impl IntoIterator<Item = u16>, bits: u32) -> Vec<u64> {
    let mut longs = Vec::new();
    let mut free = 0;
    for value in values {
        if free < bits {
            longs.push(0);
            free = u64::BITS;
        }
        if let Some(last) = longs.last_mut() {
            *last |= u64::from(value) << (u64::BITS - free);
        }
        free -= bits;
    }
    longs
}
