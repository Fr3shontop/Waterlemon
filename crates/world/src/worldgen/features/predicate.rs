//! Conditions about the blocks of a place.

use serde::Deserialize;

use super::area::{Area, Pos, add};
use super::blocks::{BlockSet, FluidSet, Side, State};
use super::plants::can_stand;

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Predicate {
    True,
    MatchingBlocks {
        blocks: BlockSet,
        #[serde(default)]
        offset: [i32; 3],
    },
    MatchingBlockTag {
        #[serde(deserialize_with = "BlockSet::read_tag")]
        tag: BlockSet,
        #[serde(default)]
        offset: [i32; 3],
    },
    MatchingFluids {
        fluids: FluidSet,
        #[serde(default)]
        offset: [i32; 3],
    },
    Solid {
        #[serde(default)]
        offset: [i32; 3],
    },
    Replaceable {
        #[serde(default)]
        offset: [i32; 3],
    },
    HasSturdyFace {
        direction: Side,
        #[serde(default)]
        offset: [i32; 3],
    },
    WouldSurvive {
        state: State,
        #[serde(default)]
        offset: [i32; 3],
    },
    InsideWorldBounds {
        #[serde(default)]
        offset: [i32; 3],
    },
    AnyOf {
        predicates: Vec<Predicate>,
    },
    AllOf {
        predicates: Vec<Predicate>,
    },
    Not {
        predicate: Box<Predicate>,
    },
}

impl Predicate {
    pub fn test(&self, area: &Area<'_>, pos: Pos) -> bool {
        match self {
            Self::True => true,
            Self::MatchingBlocks { blocks, offset } => blocks.contains(area.get(add(pos, *offset))),
            Self::MatchingBlockTag { tag, offset } => tag.contains(area.get(add(pos, *offset))),
            Self::MatchingFluids { fluids, offset } => fluids.contains(area.get(add(pos, *offset))),
            Self::Solid { offset } => area.get(add(pos, *offset)).facts().is_solid,
            Self::Replaceable { offset } => area.get(add(pos, *offset)).facts().is_replaceable,
            Self::HasSturdyFace { direction, offset } => {
                area.get(add(pos, *offset)).has_sturdy_face(direction.0)
            }
            Self::WouldSurvive { state, offset } => can_stand(area, state.0, add(pos, *offset)),
            Self::InsideWorldBounds { offset } => area.is_in_height(pos[1] + offset[1]),
            Self::AnyOf { predicates } => predicates.iter().any(|other| other.test(area, pos)),
            Self::AllOf { predicates } => predicates.iter().all(|other| other.test(area, pos)),
            Self::Not { predicate } => !predicate.test(area, pos),
        }
    }
}
