//! Thin plants that cover the sides of other blocks: glow lichen and sculk
//! veins.

use serde::Deserialize;
use waterlemon_common::Direction;

use super::Site;
use super::area::{Area, Pos, step};
use super::blocks::{BlockSet, State, WATER, is_same, is_water_source};
use super::plants::HORIZONTAL;
use crate::BlockState;
use crate::worldgen::random::WorldRandom;

const SCULK: BlockState = BlockState::named("minecraft:sculk");
const SCULK_CATALYST: BlockState = BlockState::named("minecraft:sculk_catalyst");
pub const SCULK_VEIN: BlockState = BlockState::named("minecraft:sculk_vein");
pub const GLOW_LICHEN: BlockState = BlockState::named("minecraft:glow_lichen");

/// Puts the values into a random order like vanilla does.
pub fn shuffle<T>(values: &mut [T], random: &mut WorldRandom) {
    for index in (1..values.len()).rev() {
        values.swap(index, random.below(index as i32 + 1) as usize);
    }
}

pub fn shuffled_sides(random: &mut WorldRandom) -> [Direction; 6] {
    let mut sides = Direction::ALL;
    shuffle(&mut sides, random);
    sides
}

pub fn has_face(state: BlockState, side: Direction) -> bool {
    state.property(side.name()) == Some("true")
}

/// The block with one more covered side. `None` if there is nothing to hold it
/// or the side is covered already.
fn with_face(area: &Area<'_>, plant: BlockState, pos: Pos, side: Direction) -> Option<BlockState> {
    let old = area.get(pos);
    let is_same_plant = is_same(old, plant);
    let holds = area.get(step(pos, side, 1)).has_full_face(side.opposite());
    if !holds || (is_same_plant && has_face(old, side)) {
        return None;
    }
    let state = if is_same_plant {
        old
    } else if is_water_source(old) {
        plant.with("waterlogged", "true")?
    } else {
        plant
    };
    state.with(side.name(), "true")
}

/// How a plant can get from one side of a block to another
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spread {
    /// To another side of the same place
    SamePlace,
    /// To the next place in the same plane
    SamePlane,
    /// Around the corner
    Around,
}

impl Spread {
    pub const ALL: [Self; 3] = [Self::SamePlace, Self::SamePlane, Self::Around];

    /// The place and the side there that is covered next
    fn target(self, pos: Pos, from: Direction, to: Direction) -> (Pos, Direction) {
        match self {
            Self::SamePlace => (pos, to),
            Self::SamePlane => (step(pos, to, 1), from),
            Self::Around => (step(step(pos, to, 1), from, 1), to.opposite()),
        }
    }
}

fn can_replace(
    area: &Area<'_>,
    plant: BlockState,
    source: Pos,
    (pos, side): (Pos, Direction),
) -> bool {
    let old = area.get(pos);
    if !is_same(plant, SCULK_VEIN) {
        return old.facts().is_air || is_same(old, plant) || old == WATER;
    }
    let ground = area.get(step(pos, side, 1));
    if is_same(ground, SCULK) || is_same(ground, SCULK_CATALYST) {
        return false;
    }
    let distance = [0, 1, 2].map(|axis| (source[axis] - pos[axis]).abs());
    if distance.iter().sum::<i32>() == 2 {
        let corner = area.get(step(source, side, -1));
        if corner.has_sturdy_face(side) {
            return false;
        }
    }
    let is_flooded = old.is_fluid() && !is_water_source(old);
    !is_flooded && (old.facts().is_replaceable || is_same(old, plant))
}

/// Lets a plant spread from one side of a place in one direction. `state` is
/// the block at the place; it can also be a block that the plant grows from.
pub fn spread(
    area: &mut Area<'_>,
    plant: BlockState,
    (pos, state): (Pos, BlockState),
    from: Direction,
    to: Direction,
    ways: &[Spread],
) -> bool {
    let is_other_source = is_same(plant, SCULK_VEIN) && !is_same(state, SCULK_VEIN);
    let can_start = is_other_source || (has_face(state, from) && !has_face(state, to));
    if from == to || from == to.opposite() || !can_start {
        return false;
    }
    for way in ways {
        let (target, side) = way.target(pos, from, to);
        if !can_replace(area, plant, pos, (target, side)) {
            continue;
        }
        if let Some(state) = with_face(area, plant, target, side) {
            area.check_later(target);
            area.set(target, state);
            return true;
        }
    }
    false
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MultifaceGrowth {
    block: State,
    can_be_placed_on: BlockSet,
    #[serde(default)]
    can_place_on_floor: bool,
    can_place_on_ceiling: bool,
    can_place_on_wall: bool,
    #[serde(default = "MultifaceGrowth::usual_chance")]
    chance_of_spreading: f32,
    /// Vanilla looks at the same place again and again, so it has no effect.
    #[serde(rename = "search_range")]
    _search_range: i32,
}

impl MultifaceGrowth {
    fn usual_chance() -> f32 {
        0.5
    }

    fn sides(&self, except: Option<Direction>, random: &mut WorldRandom) -> Vec<Direction> {
        let ceiling = self.can_place_on_ceiling.then_some(Direction::Up);
        let floor = self.can_place_on_floor.then_some(Direction::Down);
        let walls = HORIZONTAL.into_iter().filter(|_| self.can_place_on_wall);
        let sides = ceiling.into_iter().chain(floor).chain(walls);
        let mut sides = sides
            .filter(|side| Some(*side) != except)
            .collect::<Vec<_>>();
        shuffle(&mut sides, random);
        sides
    }

    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let is_open = |state: BlockState| state.facts().is_air || is_same(state, WATER);
        if !is_open(site.area.get(pos)) {
            return false;
        }
        let sides = self.sides(None, &mut site.random);
        if self.place_at(site, pos, &sides) {
            return true;
        }
        for direction in sides {
            let other_sides = self.sides(Some(direction.opposite()), &mut site.random);
            let pos = step(pos, direction, 1);
            let state = site.area.get(pos);
            let is_free = is_open(state) || is_same(state, self.block.0);
            if is_free && self.place_at(site, pos, &other_sides) {
                return true;
            }
        }
        false
    }

    fn place_at(&self, site: &mut Site<'_>, pos: Pos, sides: &[Direction]) -> bool {
        let area = &mut site.area;
        let holds = |side: &&Direction| {
            self.can_be_placed_on
                .contains(area.get(step(pos, **side, 1)))
        };
        let Some(side) = sides.iter().find(holds) else {
            return false;
        };
        let Some(state) = with_face(area, self.block.0, pos, *side) else {
            return false;
        };
        area.set(pos, state);
        area.check_later(pos);
        if site.random.float() < self.chance_of_spreading {
            let directions = shuffled_sides(&mut site.random);
            let source = (pos, state);
            directions.into_iter().any(|to| {
                spread(
                    &mut site.area,
                    self.block.0,
                    source,
                    *side,
                    to,
                    &Spread::ALL,
                )
            });
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plants_get_around_corners() {
        let pos = [0, 10, 0];
        let [from, to] = [Direction::Down, Direction::East];
        let targets = Spread::ALL.map(|way| way.target(pos, from, to));
        let expected = [
            (pos, Direction::East),
            ([1, 10, 0], Direction::Down),
            ([1, 9, 0], Direction::West),
        ];
        assert_eq!(targets, expected);
    }
}
