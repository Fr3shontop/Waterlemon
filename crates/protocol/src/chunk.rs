//! The content of chunks as the client gets it.

use std::ops::RangeInclusive;

use waterlemon_nbt::{Compound, Tag};

use crate::writer::{EncodeError, Writer};

/// Blocks in a section: 16 layers of 16 rows with 16 blocks.
pub const SECTION_BLOCKS: usize = 4096;
/// Biomes in a section, one for every cube with 4 blocks in each direction.
pub const SECTION_BIOMES: usize = 64;
/// Bytes with the light of a section, 4 bits per block.
pub const SECTION_LIGHT_BYTES: usize = 2048;

/// Bits of a block state without a palette, enough for the 35,723 states.
const STATE_BITS: u32 = 16;
/// Bits of a biome without a palette, enough for the 67 biomes.
const BIOME_BITS: u32 = 7;
/// Vanilla sends the heightmaps `WORLD_SURFACE`, `MOTION_BLOCKING` and
/// `MOTION_BLOCKING_NO_LEAVES`.
const HEIGHTMAPS: [i32; 3] = [1, 4, 5];
/// Bounds lists that the server fills itself.
const MAX_ELEMENTS: usize = 1 << 21;

/// `N` numeric IDs. Different forms need different amounts of work.
#[derive(Debug, Clone, Copy)]
pub enum Values<'a, const N: usize> {
    /// All IDs are equal.
    One(u16),
    /// Positions in a palette with at most 256 IDs.
    Few {
        palette: &'a [u16],
        indices: &'a [u8; N],
    },
    Many(&'a [u16; N]),
}

/// The light of a section, 4 bits per block, the first one in the lower half of
/// the first byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light<'a> {
    Uniform(u8),
    Each(&'a [u8; SECTION_LIGHT_BYTES]),
}

/// A cube of 16 blocks in every direction. Everything is ordered by Y, then Z,
/// then X.
#[derive(Debug, Clone, Copy)]
pub struct Section<'a> {
    pub blocks: Values<'a, SECTION_BLOCKS>,
    pub biomes: Values<'a, SECTION_BIOMES>,
    /// The number of blocks that are not air.
    pub non_air: u16,
    /// The number of blocks with a fluid.
    pub fluids: u16,
    pub sky_light: Light<'a>,
    pub block_light: Light<'a>,
}

/// A block with additional data, e.g. a sign.
#[derive(Debug, Clone)]
pub struct BlockEntity {
    /// From 0 to 15.
    pub x: u8,
    pub y: i16,
    /// From 0 to 15.
    pub z: u8,
    /// ID in the registry `minecraft:block_entity_type`.
    pub kind: u16,
    /// The part of the data that clients may see.
    pub data: Compound,
}

/// A chunk without its position.
#[derive(Debug, Clone, Copy)]
pub struct Chunk<'a> {
    /// From the bottom of the world to its top.
    pub sections: &'a [Section<'a>],
    /// The number of layers from the bottom of the world up to the highest block
    /// in every column, ordered by Z, then X. First of all blocks, then of those
    /// that stop movement and at last without leaves.
    pub heights: [&'a [u16; 256]; 3],
    pub block_entities: &'a [BlockEntity],
}

impl Chunk<'_> {
    pub(crate) fn write(&self, writer: &mut Writer) -> Result<(), EncodeError> {
        // From 0 to the height of the world, both included.
        let height_bits = bits_for(self.sections.len() * 16 + 1);
        writer.count(HEIGHTMAPS.len(), MAX_ELEMENTS)?;
        for (heightmap, heights) in HEIGHTMAPS.into_iter().zip(self.heights) {
            writer.var_int(heightmap);
            let heights = pack(heights.iter().copied(), height_bits);
            writer.count(heights.len(), MAX_ELEMENTS)?;
            writer.longs(&heights);
        }

        let mut blocks = Writer::default();
        for section in self.sections {
            blocks.u16(section.non_air);
            blocks.u16(section.fluids);
            // Palettes with up to 8 bits for blocks and 3 bits for biomes.
            write_values(&mut blocks, section.blocks, 4..=8, STATE_BITS)?;
            write_values(&mut blocks, section.biomes, 1..=3, BIOME_BITS)?;
        }
        writer.byte_array(&blocks.finish())?;

        writer.count(self.block_entities.len(), MAX_ELEMENTS)?;
        for entity in self.block_entities {
            writer.u8(entity.x << 4 | entity.z & 15);
            writer.u16(entity.y.cast_unsigned());
            writer.var_int(entity.kind.into());
            if entity.data.is_empty() {
                // The tag that only marks the end.
                writer.u8(0);
            } else {
                writer.nbt(&Tag::Compound(entity.data.clone()))?;
            }
        }
        self.write_light(writer)
    }

    /// Writes the light of the section below the world and all others up to the
    /// one above the highest section that is not empty. The client knows that
    /// it is bright above.
    pub(crate) fn write_light(&self, writer: &mut Writer) -> Result<(), EncodeError> {
        let is_empty = |section: &Section<'_>| {
            section.non_air == 0
                && section.sky_light == Light::Uniform(15)
                && section.block_light == Light::Uniform(0)
        };
        let used = self.sections.iter().rposition(|section| !is_empty(section));
        let used = used.map_or(0, |highest| highest + 1);
        // Below the world, inside and above the highest section.
        let mut sky = vec![Light::Uniform(0)];
        let mut lamps = vec![Light::Uniform(0)];
        for section in &self.sections[..used] {
            sky.push(section.sky_light);
            lamps.push(section.block_light);
        }
        sky.push(Light::Uniform(15));
        lamps.push(Light::Uniform(0));

        // Sections with sky light, with block light, without sky light and
        // without block light.
        for is_dark in [false, true] {
            for light in [&sky, &lamps] {
                let mut mask = vec![0; light.len().div_ceil(8)];
                for (index, light) in light.iter().enumerate() {
                    let matches = (*light == Light::Uniform(0)) == is_dark;
                    mask[index / 8] |= u8::from(matches) << (index % 8);
                }
                while mask.last() == Some(&0) {
                    mask.pop();
                }
                writer.byte_array(&mask)?;
            }
        }
        for light in [&sky, &lamps] {
            let lit = light.iter().filter(|light| **light != Light::Uniform(0));
            writer.count(lit.clone().count(), MAX_ELEMENTS)?;
            for light in lit {
                match light {
                    Light::Uniform(level) => {
                        writer.byte_array(&[level << 4 | level; SECTION_LIGHT_BYTES])?;
                    }
                    Light::Each(levels) => writer.byte_array(&levels[..])?,
                }
            }
        }
        Ok(())
    }
}

/// Writes IDs with as few bits as the format allows. `palette_bits` are the
/// sizes for which there is a palette.
fn write_values<const N: usize>(
    writer: &mut Writer,
    values: Values<'_, N>,
    palette_bits: RangeInclusive<u32>,
    direct_bits: u32,
) -> Result<(), EncodeError> {
    match values {
        Values::One(id) => {
            writer.u8(0);
            writer.var_int(id.into());
        }
        Values::Few { palette, indices } => {
            let bits = bits_for(palette.len()).max(*palette_bits.start());
            if bits <= *palette_bits.end() {
                writer.u8(bits as u8);
                writer.count(palette.len(), MAX_ELEMENTS)?;
                for id in palette {
                    writer.var_int((*id).into());
                }
                writer.longs(&pack(indices.iter().map(|index| u16::from(*index)), bits));
            } else {
                writer.u8(direct_bits as u8);
                let ids = indices.iter().map(|index| palette[usize::from(*index)]);
                writer.longs(&pack(ids, direct_bits));
            }
        }
        Values::Many(ids) => {
            writer.u8(direct_bits as u8);
            writer.longs(&pack(ids.iter().copied(), direct_bits));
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
