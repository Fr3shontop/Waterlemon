//! Block states, sets of blocks and fluids, and sides like the data names them.

use std::sync::LazyLock;

use serde::{Deserialize, Deserializer, de::Error};
use waterlemon_common::Direction;

use crate::BlockState;
use crate::worldgen::WorldgenError;
use crate::worldgen::overworld::block_state;
use crate::worldgen::random::WorldRandom;

const BLOCKS: &str = "minecraft:block";
/// Enough numbers for every block
const WORDS: usize = waterlemon_data::BLOCKS.len().div_ceil(64);

/// A block state like `oak_log[axis=y]`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct State(pub BlockState);

impl TryFrom<String> for State {
    type Error = WorldgenError;

    fn try_from(text: String) -> Result<Self, WorldgenError> {
        block_state(&text).map(Self)
    }
}

/// The name of a side, e.g. `up`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Side(pub Direction);

impl TryFrom<String> for Side {
    type Error = WorldgenError;

    fn try_from(text: String) -> Result<Self, WorldgenError> {
        let side = Direction::from_name(&text).map(Self);
        side.ok_or_else(|| WorldgenError::Missing(format!("side {text}")))
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMore<T> {
    One(T),
    More(Vec<T>),
}

impl<T> From<OneOrMore<T>> for Vec<T> {
    fn from(value: OneOrMore<T>) -> Self {
        match value {
            OneOrMore::One(value) => vec![value],
            OneOrMore::More(values) => values,
        }
    }
}

/// Some blocks. The data gives a name, a list of names, or a tag that starts
/// with `#`.
#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "OneOrMore<String>")]
pub struct BlockSet {
    /// The order decides about random blocks.
    blocks: Vec<u16>,
    /// One bit for every block
    contained: [u64; WORDS],
}

impl TryFrom<OneOrMore<String>> for BlockSet {
    type Error = WorldgenError;

    fn try_from(names: OneOrMore<String>) -> Result<Self, WorldgenError> {
        if let OneOrMore::One(name) = &names
            && let Some(tag) = name.strip_prefix('#')
        {
            return Self::of_tag(tag);
        }
        let blocks = Vec::from(names).into_iter().map(|name| {
            let block = block_state(&name)?;
            Ok(block.block_id())
        });
        Ok(Self::new(blocks.collect::<Result<_, WorldgenError>>()?))
    }
}

impl BlockSet {
    fn new(blocks: Vec<u16>) -> Self {
        let mut contained = [0; WORDS];
        for block in &blocks {
            contained[usize::from(block / 64)] |= 1 << (block % 64);
        }
        Self { blocks, contained }
    }

    fn of_tag(name: &str) -> Result<Self, WorldgenError> {
        match waterlemon_data::tag(BLOCKS, &format!("minecraft:{name}")) {
            [] => Err(WorldgenError::Missing(format!("tag {name}"))),
            blocks => Ok(Self::new(blocks.to_vec())),
        }
    }

    /// Reads the name of a tag without `#`.
    pub fn read_tag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Self::of_tag(&name).map_err(D::Error::custom)
    }

    pub fn contains(&self, state: BlockState) -> bool {
        let block = state.block_id();
        self.contained[usize::from(block / 64)] >> (block % 64) & 1 != 0
    }

    /// The default state of a random block
    pub fn random(&self, random: &mut WorldRandom) -> Option<BlockState> {
        let count = i32::try_from(self.blocks.len()).ok()?;
        if count == 0 {
            return None;
        }
        let block = self.blocks[random.below(count) as usize];
        BlockState::new(waterlemon_data::BLOCKS[usize::from(block)].default_state)
    }
}

/// The tags that the rules of the game name and not the data
macro_rules! tags {
    ($($name:ident),* $(,)?) => {
        #[derive(Debug)]
        pub struct Tags {
            $(pub $name: BlockSet,)*
        }

        /// A tag that is missing has no blocks.
        pub static TAGS: LazyLock<Tags> = LazyLock::new(|| Tags {
            $($name: BlockSet::of_tag(stringify!($name)).unwrap_or(BlockSet::new(Vec::new())),)*
        });
    };
}

tags!(
    base_stone_overworld,
    beneath_bamboo_podzol_replaceable,
    cannot_support_snow_layer,
    features_cannot_replace,
    leaves,
    logs,
    overrides_mushroom_light_requirement,
    replaceable_by_mushrooms,
    replaceable_by_trees,
    sculk_growth_inhibitors,
    sculk_replaceable,
    sculk_replaceable_world_gen,
    snow,
    support_override_snow_layer,
    supports_small_dripleaf,
    supports_sugar_cane_adjacently,
    supports_vegetation,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fluid {
    Empty,
    /// Only water that does not flow
    Water,
    FlowingWater,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(from = "OneOrMore<Fluid>")]
pub struct FluidSet(Vec<Fluid>);

impl From<OneOrMore<Fluid>> for FluidSet {
    fn from(value: OneOrMore<Fluid>) -> Self {
        Self(value.into())
    }
}

impl FluidSet {
    pub fn contains(&self, state: BlockState) -> bool {
        self.0.iter().any(|fluid| match fluid {
            Fluid::Empty => !state.is_fluid(),
            Fluid::Water => is_water_source(state),
            Fluid::FlowingWater => state.facts().water > 0 && !is_water_source(state),
        })
    }
}

pub const WATER: BlockState = BlockState::WATER;
pub const LAVA: BlockState = BlockState::named("minecraft:lava");

/// Whether the block has water that does not flow, alone or around something.
pub fn is_water_source(state: BlockState) -> bool {
    let is_only_water = state.block_id() == WATER.block_id();
    state == WATER || (state.facts().water == 8 && !is_only_water)
}

/// Whether two states have the same block.
/// Whether no light gets through the block.
pub fn is_opaque(state: BlockState) -> bool {
    state.facts().light_dampening == 15
}

/// Whether no light gets through one side of the block.
pub fn covers(state: BlockState, side: Direction) -> bool {
    is_opaque(state) || state.facts().dark_faces & (1 << side as u8) != 0
}

pub fn is_same(state: BlockState, other: BlockState) -> bool {
    state.block_id() == other.block_id()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn set(text: &str) -> BlockSet {
        serde_json::from_str(text).expect("blocks")
    }

    fn state(text: &str) -> BlockState {
        block_state(text).expect("a state")
    }

    #[test]
    fn sets_name_blocks_and_tags() {
        let logs = set("\"#logs\"");
        assert!(logs.contains(state("oak_log[axis=x]")) && !logs.contains(state("stone")));
        let several = set("[\"stone\",\"dirt\"]");
        assert!(several.contains(state("dirt")) && !several.contains(state("sand")));
        assert!(set("\"snow\"").contains(state("snow[layers=3]")));
        for damaged in ["\"nothing\"", "\"#nothing\"", "[\"#logs\"]"] {
            assert!(
                serde_json::from_str::<BlockSet>(damaged).is_err(),
                "{damaged}"
            );
        }
    }

    #[test]
    fn a_random_block_depends_on_the_order_of_the_tag() {
        let corals = waterlemon_data::tag(BLOCKS, "minecraft:corals");
        let mut random = WorldRandom::legacy(5);
        let mut same_random = WorldRandom::legacy(5);
        for _ in 0..20 {
            let index = same_random.below(corals.len() as i32) as usize;
            let block = set("\"#corals\"").random(&mut random).expect("a coral");
            assert_eq!(block.block_id(), corals[index]);
            assert!(block.is_default());
        }
    }

    #[test]
    fn only_water_that_does_not_flow_is_a_source() {
        for source in [
            "water[level=0]",
            "seagrass",
            "oak_slab[type=top,waterlogged=true]",
        ] {
            assert!(is_water_source(state(source)), "{source}");
        }
        for other in ["water[level=3]", "water[level=8]", "air", "lava[level=0]"] {
            assert!(!is_water_source(state(other)), "{other}");
        }
        let set = |text: &str| serde_json::from_str::<FluidSet>(text).expect("fluids");
        let [still, any] = ["\"water\"", "[\"water\",\"flowing_water\"]"].map(set);
        assert!(still.contains(WATER) && !still.contains(state("water[level=8]")));
        assert!(any.contains(WATER) && any.contains(state("water[level=8]")));
        assert!(!any.contains(LAVA) && set("\"empty\"").contains(state("stone")));
    }
}
