//! Block states and what is known about them.

use std::fmt;

use waterlemon_common::Direction;
use waterlemon_data::{BLOCKS, Block, BlockFacts, STATE_COUNT, StateFacts};

/// A block with its property values, identified by the numeric ID of 26.3.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockState(u16);

impl BlockState {
    pub const AIR: Self = Self::named("minecraft:air");
    pub const STONE: Self = Self::named("minecraft:stone");
    pub const DEEPSLATE: Self = Self::named("minecraft:deepslate");
    pub const BEDROCK: Self = Self::named("minecraft:bedrock");
    pub const DIRT: Self = Self::named("minecraft:dirt");
    /// Without snow.
    pub const GRASS_BLOCK: Self = Self::named("minecraft:grass_block");
    pub const SAND: Self = Self::named("minecraft:sand");
    pub const GRAVEL: Self = Self::named("minecraft:gravel");
    pub const WATER: Self = Self::named("minecraft:water");

    /// Returns `None` if 26.3 has no such state.
    pub const fn new(id: u16) -> Option<Self> {
        if id < STATE_COUNT {
            Some(Self(id))
        } else {
            None
        }
    }

    /// The default state of a block. Meant for constants: a wrong name stops
    /// the compiler.
    ///
    /// # Panics
    ///
    /// If there is no such block.
    pub const fn named(name: &str) -> Self {
        let mut index = 0;
        while index < BLOCKS.len() {
            if is_equal(BLOCKS[index].name.as_bytes(), name.as_bytes()) {
                return Self(BLOCKS[index].default_state);
            }
            index += 1;
        }
        panic!("unknown block");
    }

    pub fn id(self) -> u16 {
        self.0
    }

    pub fn is_air(self) -> bool {
        self.facts().is_air
    }

    /// Whether there is water or lava in the block
    pub fn is_fluid(self) -> bool {
        let facts = self.facts();
        facts.water > 0 || facts.lava > 0
    }

    pub fn facts(self) -> &'static StateFacts {
        // `new` and `named` only return known states.
        waterlemon_data::state_facts(self.0).unwrap_or_else(|| Self::AIR.facts())
    }

    /// ID in the block registry.
    pub fn block_id(self) -> u16 {
        waterlemon_data::block_of(self.0).unwrap_or(0)
    }

    pub fn block(self) -> &'static Block {
        &BLOCKS[usize::from(self.block_id())]
    }

    pub fn block_facts(self) -> &'static BlockFacts {
        // The table has an entry for every block.
        waterlemon_data::block_facts(self.block_id()).unwrap_or_else(|| Self::AIR.block_facts())
    }

    /// Whether this side holds any other block.
    pub fn has_sturdy_face(self, side: Direction) -> bool {
        self.facts().sturdy_faces & (1 << side as u8) != 0
    }

    pub fn is_default(self) -> bool {
        self.block().default_state == self.0
    }

    /// The names and values of all properties, in the order of the names.
    pub fn properties(self) -> impl Iterator<Item = (&'static str, &'static str)> {
        let block = self.block();
        // The number of states that share the values up to this property.
        let mut repeats: usize = block.properties.iter().map(|p| p.values.len()).product();
        let mut rest = usize::from(self.0 - block.first_state);
        block.properties.iter().map(move |property| {
            repeats /= property.values.len();
            let value = property.values[rest / repeats];
            rest %= repeats;
            (property.name, value)
        })
    }

    pub fn property(self, name: &str) -> Option<&'static str> {
        self.properties()
            .find_map(|(property, value)| (property == name).then_some(value))
    }

    /// The same block with another value of a property. `None` if the block does
    /// not have the property or the value.
    pub fn with(self, name: &str, value: &str) -> Option<Self> {
        let block = self.block();
        let position = block.properties.iter().position(|p| p.name == name)?;
        let values = block.properties[position].values;
        let new = values.iter().position(|other| *other == value)?;
        let old = values.iter().position(|v| self.property(name) == Some(v))?;
        let repeats: usize = block.properties[position + 1..]
            .iter()
            .map(|property| property.values.len())
            .product();
        let id = usize::from(self.0) + new * repeats - old * repeats;
        u16::try_from(id).ok().and_then(Self::new)
    }

    /// The state with this block name and the given properties. The others have
    /// their default values.
    pub fn parse<'a>(
        name: &str,
        properties: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Option<Self> {
        let block = BLOCKS.get(usize::from(block_id(name)?))?;
        properties
            .into_iter()
            .try_fold(Self(block.default_state), |state, (name, value)| {
                state.with(name, value)
            })
    }
}

impl fmt::Debug for BlockState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

/// Like in commands: `minecraft:oak_log[axis=y]`.
impl fmt::Display for BlockState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.block().name)?;
        for (index, (name, value)) in self.properties().enumerate() {
            let separator = if index == 0 { '[' } else { ',' };
            write!(f, "{separator}{name}={value}")?;
        }
        if !self.block().properties.is_empty() {
            f.write_str("]")?;
        }
        Ok(())
    }
}

/// ID in the block registry.
fn block_id(name: &str) -> Option<u16> {
    use std::collections::HashMap;
    use std::sync::LazyLock;

    static IDS: LazyLock<HashMap<&str, u16>> =
        LazyLock::new(|| BLOCKS.iter().map(|block| block.name).zip(0..).collect());
    IDS.get(name).copied()
}

/// `==` for slices is not available in constants.
const fn is_equal(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut index = 0;
    while index < a.len() {
        if a[index] != b[index] {
            return false;
        }
        index += 1;
    }
    true
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn every_state_can_be_written_and_read() {
        for id in 0..STATE_COUNT {
            let state = BlockState::new(id).expect("a known state");
            let properties: Vec<_> = state.properties().collect();
            assert_eq!(
                BlockState::parse(state.block().name, properties),
                Some(state)
            );
        }
        assert_eq!(BlockState::new(STATE_COUNT), None);
    }

    #[test]
    fn properties_match_the_official_report() {
        // From `blocks.json`.
        let stairs = BlockState::parse(
            "minecraft:oak_stairs",
            [
                ("facing", "west"),
                ("half", "bottom"),
                ("waterlogged", "true"),
            ],
        )
        .expect("a valid state");
        assert_eq!(
            stairs.to_string(),
            "minecraft:oak_stairs[facing=west,half=bottom,shape=straight,waterlogged=true]"
        );
        assert_eq!(BlockState::GRASS_BLOCK.id(), 9);
        assert_eq!(BlockState::GRASS_BLOCK.property("snowy"), Some("false"));
        assert_eq!(BlockState::STONE.to_string(), "minecraft:stone");
        assert!(BlockState::STONE.is_default() && !stairs.is_default());
    }

    #[test]
    fn unknown_names_are_rejected() {
        assert_eq!(BlockState::parse("minecraft:nothing", []), None);
        assert_eq!(BlockState::parse("minecraft:stone", [("a", "b")]), None);
        assert_eq!(BlockState::GRASS_BLOCK.with("snowy", "maybe"), None);
    }
}
