//! Registries and blocks of Minecraft: Java Edition 26.3.
//!
//! The tables in `src/generated` contain only names, numeric IDs and physical
//! properties of blocks from the official server. `docs/protocol/data-sources.md` describes how to regenerate
//! them.

#[rustfmt::skip]
mod generated {
    pub mod blocks;
    pub mod facts;
    pub mod registries;
    pub mod synchronized;
    pub mod tags;
}

pub use generated::blocks::BLOCKS;
use generated::facts::{BLOCK_FACTS, KINDS, STATE_KINDS};
/// Registries that are built into the game. Their IDs only change with the
/// version.
pub use generated::registries;
/// Registries that the server sends to every client that joins, in the vanilla
/// order.
pub use generated::synchronized;
/// The tags of all registries that have any.
pub use generated::tags::ALL as TAGS;

/// A list of game elements of one kind, e.g. of all items.
#[derive(Debug)]
pub struct Registry {
    /// For example `minecraft:item`.
    pub name: &'static str,
    /// The position of an entry is its numeric ID.
    pub entries: &'static [&'static str],
}

impl Registry {
    /// Returns the numeric ID of an entry.
    ///
    /// Compares the names one by one, so remember the result if you need it
    /// often.
    pub fn id(&self, entry: &str) -> Option<u16> {
        let position = self.entries.iter().position(|name| *name == entry)?;
        u16::try_from(position).ok()
    }
}

/// The tags of one registry.
#[derive(Debug)]
pub struct RegistryTags {
    pub registry: &'static str,
    /// Sorted by name.
    pub tags: &'static [Tag],
}

/// A named group of registry entries, e.g. all blocks that an axe mines.
#[derive(Debug)]
pub struct Tag {
    pub name: &'static str,
    /// Numeric IDs in the registry.
    pub entries: &'static [u16],
}

/// A block and the numeric IDs of its states.
///
/// Every combination of property values is a state. `first_state` has the first
/// value of every property. The next states count up like a number whose digits
/// are the positions of the values, with the last property as the last digit.
#[derive(Debug)]
pub struct Block {
    pub name: &'static str,
    /// Sorted by name.
    pub properties: &'static [Property],
    pub first_state: u16,
    pub default_state: u16,
}

/// A property of a block and the values that it can have.
#[derive(Debug)]
pub struct Property {
    pub name: &'static str,
    pub values: &'static [&'static str],
}

/// Physical properties of a block state.
///
/// Sets of faces have one bit for every direction in the order down, up, north,
/// south, west and east.
#[derive(Debug, PartialEq)]
pub struct StateFacts {
    pub is_air: bool,
    /// Another block can be placed here without breaking this one.
    pub is_replaceable: bool,
    /// Hurts creatures whose eyes are inside.
    pub suffocates: bool,
    /// Changes by itself from time to time, e.g. because it grows.
    pub ticks_randomly: bool,
    /// Counts for the height map `OCEAN_FLOOR`.
    pub ocean_floor: bool,
    /// Counts for the height map `MOTION_BLOCKING`.
    pub motion_blocking: bool,
    /// Counts for the height map `MOTION_BLOCKING_NO_LEAVES`.
    pub motion_blocking_no_leaves: bool,
    /// The amount of water from 0 to 8.
    pub water: u8,
    /// The amount of lava from 0 to 8.
    pub lava: u8,
    /// The light that the block emits, from 0 to 15.
    pub light_emission: u8,
    /// How much darker light gets in the block, from 0 to 15.
    pub light_dampening: u8,
    /// Faces that light cannot pass although it can be in the block.
    pub dark_faces: u8,
    /// The parts of the faces that light cannot pass. `None` if every face is
    /// covered completely or not at all. Two blocks next to each other can cover
    /// the opening between them together.
    pub partial_faces: Option<&'static [Face; 6]>,
    /// Faces that support any other block.
    pub sturdy_faces: u8,
    /// Faces that support a block that only touches their center, e.g. a torch.
    pub center_faces: u8,
    /// The parts of the block that stop entities.
    pub collision: &'static [Aabb],
}

/// The covered part of a face: 16 rows with 16 bits.
///
/// Rows go along Y, or Z for the lower and the upper face. Bits go along X, or Z
/// for the western and the eastern face.
pub type Face = [u16; 16];

/// Physical properties of a block that are the same for all its states.
#[derive(Debug)]
pub struct BlockFacts {
    /// How long it takes to break the block. Negative if it is impossible.
    pub hardness: f32,
    /// Drops nothing without the right tool.
    pub needs_tool: bool,
    pub friction: f32,
    /// ID in the registry `minecraft:item`, 0 (air) if there is no item.
    pub item: u16,
    /// ID in the registry `minecraft:block_entity_type`.
    pub entity_type: Option<u16>,
    pub sound_volume: f32,
    pub sound_pitch: f32,
    /// ID in the registry `minecraft:sound_event`.
    pub place_sound: u16,
    /// ID in the registry `minecraft:sound_event`.
    pub hit_sound: u16,
}

/// The number of block states. Their IDs start with 0.
pub const STATE_COUNT: u16 = STATE_KINDS.len() as u16;

/// Returns the properties of the block state with this ID.
pub fn state_facts(state: u16) -> Option<&'static StateFacts> {
    let kind = STATE_KINDS.get(usize::from(state))?;
    KINDS.get(usize::from(*kind))
}

/// Returns the ID of the block that this state belongs to.
pub fn block_of(state: u16) -> Option<u16> {
    if state >= STATE_COUNT {
        return None;
    }
    let after = BLOCKS.partition_point(|block| block.first_state <= state);
    u16::try_from(after.checked_sub(1)?).ok()
}

/// Returns the properties of the block with this ID.
pub fn block_facts(block: u16) -> Option<&'static BlockFacts> {
    BLOCK_FACTS.get(usize::from(block))
}

/// A box whose sides are parallel to the axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    /// The lowest X, Y and Z.
    pub min: [f64; 3],
    /// The highest X, Y and Z.
    pub max: [f64; 3],
}

impl Aabb {
    pub const fn new(min: [f64; 3], max: [f64; 3]) -> Self {
        Self { min, max }
    }
}
