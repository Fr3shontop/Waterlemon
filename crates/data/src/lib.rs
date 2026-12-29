//! Registries and blocks of Minecraft: Java Edition 26.3.
//!
//! The tables in `src/generated` contain only names, numeric IDs, the
//! properties of blocks and items, and the parameters of the world generator
//! from the official server.
//! `docs/protocol/data-sources.md` describes how to regenerate them.

#[rustfmt::skip]
mod generated {
    pub mod blocks;
    pub mod drops;
    pub mod facts;
    pub mod items;
    pub mod registries;
    pub mod synchronized;
    pub mod tags;
}

pub use generated::blocks::BLOCKS;
use generated::drops::BLOCK_DROPS;
use generated::facts::{BLOCK_FACTS, KINDS, STATE_KINDS};
/// In the order of the registry `minecraft:item`.
pub use generated::items::ITEM_FACTS;
/// Registries that are built into the game. Their IDs only change with the
/// version.
pub use generated::registries;
/// Registries that the server sends to every client that joins, in the vanilla
/// order.
pub use generated::synchronized;
/// The tags of all registries that have any.
pub use generated::tags::ALL as TAGS;

/// What describes the overworld of vanilla, as JSON: density functions, noises,
/// biomes and so on by kind and name. Only the generator of worlds needs it.
pub const WORLDGEN: &str = include_str!("generated/worldgen.json");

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

/// Returns the numeric IDs in a tag, e.g. in `minecraft:walls` of the registry
/// `minecraft:block`. There are none if the tag does not exist.
pub fn tag(registry: &str, name: &str) -> &'static [u16] {
    let tags = TAGS.iter().find(|tags| tags.registry == registry);
    let tag = tags.and_then(|tags| {
        let index = tags.tags.binary_search_by(|tag| tag.name.cmp(name));
        tags.tags.get(index.ok()?)
    });
    tag.map_or(&[], |tag| tag.entries)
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
    /// Falling blocks go through it.
    pub is_replaceable: bool,
    /// Disappears when somebody places another block here.
    pub gives_way: bool,
    /// Hurts creatures whose eyes are inside.
    pub suffocates: bool,
    /// Counts as ground when the generator of worlds looks for a place.
    pub is_solid: bool,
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
    /// The states of which at least one has to be next to the block. Otherwise it
    /// breaks. `None` if it needs none, or more than this can describe.
    pub supports: Option<&'static Neighbors>,
    /// The states that break the block when one of them is next to it.
    pub conflicts: Option<&'static Neighbors>,
    /// The parts of the block that stop entities.
    pub collision: &'static [Aabb],
}

/// Block states on each of the six sides of a block, in the order of the sets of
/// faces: the first and the last ID of sorted ranges.
#[derive(Debug, PartialEq)]
pub struct Neighbors(pub [&'static [(u16, u16)]; 6]);

impl Neighbors {
    /// Whether the state on this side is one of them.
    pub fn contains(&self, side: usize, state: u16) -> bool {
        self.0.get(side).is_some_and(|ranges| {
            let next = ranges.partition_point(|(_, last)| *last < state);
            ranges.get(next).is_some_and(|(first, _)| *first <= state)
        })
    }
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
    /// Falls down like sand.
    pub falls: bool,
    /// The states that a fence, a pane or a wall connects to.
    pub connections: Option<&'static Neighbors>,
    /// The sounds of opening and closing something that opens by hand.
    pub open_sounds: Option<(u16, u16)>,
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

/// Returns the properties of the item with this ID.
pub fn item_facts(item: u16) -> Option<&'static ItemFacts> {
    ITEM_FACTS.get(usize::from(item))
}

/// Returns what the block with this ID leaves behind when it is broken.
pub fn block_drops(block: u16) -> &'static [Pool] {
    BLOCK_DROPS.get(usize::from(block)).copied().unwrap_or(&[])
}

/// What an item can do in its default state.
#[derive(Debug)]
pub struct ItemFacts {
    /// Clients know its name as `block.minecraft.…` and not as `item.minecraft.…`.
    pub is_named_like_block: bool,
    pub max_count: u8,
    /// How much an item can be used until it breaks, 0 for ever.
    pub max_damage: u16,
    /// The block that it places.
    pub block: Option<u16>,
    /// Another block that it can place, e.g. a torch on a wall.
    pub other_block: Option<u16>,
    /// `None` if it always places the default state.
    pub placement: Option<&'static Placement>,
    /// Holds on to another block next to it if the clicked one is not suitable.
    pub tries_all_sides: bool,
    /// Cannot be placed in water.
    pub needs_dry_place: bool,
    /// Where a player can wear it.
    pub slot: Option<EquipmentSlot>,
    pub armor: f32,
    pub toughness: f32,
    /// Added to the values of an empty hand.
    pub attack_damage: f32,
    pub attack_speed: f32,
    pub damage_per_attack: u16,
    pub tool: Option<Tool>,
}

/// The parts of the body with armor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipmentSlot {
    Head,
    Chest,
    Legs,
    Feet,
    OffHand,
}

/// How an item breaks blocks.
#[derive(Debug)]
pub struct Tool {
    /// For all blocks without a rule.
    pub speed: f32,
    pub damage_per_block: u16,
    /// Swords break nothing in creative mode.
    pub breaks_in_creative: bool,
    /// The first one with a value counts.
    pub rules: &'static [ToolRule],
}

#[derive(Debug)]
pub struct ToolRule {
    /// Sorted IDs.
    pub blocks: &'static [u16],
    pub speed: Option<f32>,
    /// Whether blocks that need a tool drop something.
    pub is_correct: Option<bool>,
}

/// The states of a placed block in all situations: positions in the states of
/// the block, negative ones starting at -1 in those of the other block.
#[derive(Debug, PartialEq)]
pub struct Placement(pub [i16; 384]);

/// A situation in which an item places nothing.
pub(crate) const NOWHERE: i16 = i16::MIN;

/// How a player places a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Situation {
    /// The side of the clicked block, in the order of the sets of faces.
    pub side: usize,
    /// The horizontal direction in which the player looks: 0 to 3 for south,
    /// west, north and east.
    pub turn: usize,
    pub tilt: Tilt,
    /// The player clicks on the upper half of the block.
    pub is_upper_half: bool,
    /// The clicked block makes room for the new one.
    pub replaces_clicked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tilt {
    /// More up than in any horizontal direction
    Up,
    SlightlyUp,
    SlightlyDown,
    Down,
}

impl ItemFacts {
    /// The block state that the item places. `None` if it cannot be placed like
    /// this. The neighbours may still forbid or change it.
    pub fn placed_state(&self, situation: Situation) -> Option<u16> {
        let block = BLOCKS.get(usize::from(self.block?))?;
        let Some(Placement(states)) = self.placement else {
            return Some(block.default_state);
        };
        let Situation {
            side,
            turn,
            tilt,
            is_upper_half,
            replaces_clicked,
        } = situation;
        let side = side + if replaces_clicked { 6 } else { 0 };
        let index = ((side * 4 + turn) * 4 + tilt as usize) * 2 + usize::from(is_upper_half);
        let position = *states.get(index)?;
        if position == NOWHERE {
            None
        } else if position < 0 {
            let other = BLOCKS.get(usize::from(self.other_block?))?;
            other.first_state.checked_add_signed(-1 - position)
        } else {
            block.first_state.checked_add_signed(position)
        }
    }
}

impl Tool {
    pub fn speed(&self, block: u16) -> f32 {
        self.rule(block, |rule| rule.speed).unwrap_or(self.speed)
    }

    pub fn is_correct(&self, block: u16) -> bool {
        self.rule(block, |rule| rule.is_correct).unwrap_or(false)
    }

    fn rule<T>(&self, block: u16, value: impl Fn(&ToolRule) -> Option<T>) -> Option<T> {
        let mut rules = self.rules.iter();
        rules.find_map(|rule| value(rule).filter(|_| rule.blocks.binary_search(&block).is_ok()))
    }
}

/// Items of which only the first possible one is dropped.
pub type Pool = &'static [Drop];

/// An item that a block can drop.
#[derive(Debug)]
pub struct Drop {
    pub item: u16,
    pub conditions: &'static [Condition],
    /// Changes of the count, which starts at 1, if their conditions are met.
    pub counts: &'static [(&'static [Condition], Count)],
}

#[derive(Debug)]
pub enum Condition {
    /// Needs something that this server does not support, e.g. an enchantment.
    Never,
    /// The block has this value of a property.
    State(&'static str, &'static str),
    Chance(f64),
    /// One of the items is used. Sorted IDs.
    Tool(&'static [u16]),
    Not(&'static [Condition]),
    /// All conditions of at least one list are met.
    Any(&'static [&'static [Condition]]),
}

#[derive(Debug)]
pub enum Count {
    Set(Amount),
    Add(Amount),
    /// The lowest and the highest possible number.
    Limit(i32, i32),
}

#[derive(Debug)]
pub enum Amount {
    Fixed(i32),
    /// Every whole number from the first to the second with the same chance.
    Uniform(i32, i32),
    /// The number of hits in this many tries with this chance.
    Binomial(u32, f64),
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
