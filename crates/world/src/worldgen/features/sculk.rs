//! Patches of sculk. Charges move over the ground and turn it into sculk.

use serde::Deserialize;
use waterlemon_common::Direction;

use super::Site;
use super::area::{Area, Pos, above, add, step};
use super::blocks::{TAGS, WATER, is_same, is_water_source};
use super::ground::cube;
use super::multiface::{SCULK_VEIN, Spread, has_face, shuffle, shuffled_sides, spread};
use crate::BlockState;

const SCULK: BlockState = BlockState::named("minecraft:sculk");
const SENSOR: BlockState = BlockState::named("minecraft:sculk_sensor");
const SHRIEKER: BlockState = BlockState::named("minecraft:sculk_shrieker");

/// A charge stays within this distance.
const MAX_DISTANCE: i32 = 12;
/// One of so many updates makes a charge smaller.
const DECAY_RATE: i32 = 5;
const SLOW_DECAY_RATE: i32 = 10;
/// The part of a charge that a sensor or a shrieker needs
const GROWTH_COST: i32 = 50;
/// One of so many of them is a shrieker.
const SHRIEKER_RATE: i32 = 11;
/// So many sensors and shriekers can be close to a new one.
const MAX_GROWTHS_AROUND: usize = 2;
/// The square of the distance at which a charge gets weaker the fastest
const FAR: f32 = 529.0;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SculkPatch {
    charge_count: usize,
    amount_per_charge: i32,
    spread_attempts: usize,
    growth_rounds: usize,
    /// The rounds in which veins grow
    spread_rounds: usize,
}

#[derive(Debug, Clone)]
struct Charge {
    pos: Pos,
    amount: i32,
    /// Whether it waits until the next update.
    waits: bool,
    /// Whether it can leave the sculk for a moment.
    can_leave: bool,
    /// The sides of the last vein. `None` if it has not moved yet.
    faces: Option<Vec<Direction>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ground {
    Sculk,
    Vein,
    Other,
}

impl Ground {
    fn of(state: BlockState) -> Self {
        if is_same(state, SCULK) {
            Self::Sculk
        } else if is_same(state, SCULK_VEIN) {
            Self::Vein
        } else {
            Self::Other
        }
    }
}

impl SculkPatch {
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let start = site.area.get(pos);
        let is_open = start.facts().is_air || start == WATER;
        let has_wall = |side| site.area.get(step(pos, side, 1)).is_full();
        let can_start = Ground::of(start) != Ground::Other
            || (is_open && Direction::ALL.into_iter().any(has_wall));
        if !can_start {
            return false;
        }
        for round in 0..self.spread_rounds + self.growth_rounds {
            let charge = Charge {
                pos,
                amount: self.amount_per_charge,
                waits: false,
                can_leave: true,
                faces: None,
            };
            let mut charges = vec![charge; self.charge_count];
            for _ in 0..self.spread_attempts {
                for charge in &mut charges {
                    charge.update(site, pos, round < self.spread_rounds);
                }
                charges.retain(|charge| charge.amount > 0);
            }
        }
        true
    }
}

/// Lets veins grow from all sides of a block. Returns whether there are new ones.
fn spread_all(area: &mut Area<'_>, pos: Pos, state: BlockState, ways: &[Spread]) -> bool {
    let mut has_spread = false;
    for from in Direction::ALL {
        for to in Direction::ALL {
            has_spread |= spread(area, SCULK_VEIN, (pos, state), from, to, ways);
        }
    }
    has_spread
}

/// Removes the sides of a vein that are covered by sculk.
fn clean_vein(area: &mut Area<'_>, pos: Pos, state: BlockState) {
    if !is_same(state, SCULK_VEIN) {
        return;
    }
    let is_covered = |side: &Direction| is_same(area.get(step(pos, *side, 1)), SCULK);
    let faces = Direction::ALL
        .into_iter()
        .filter(|side| has_face(state, *side));
    let (covered, open) = faces.partition::<Vec<_>, _>(is_covered);
    let state = if open.is_empty() {
        let is_wet = area.get(pos).is_fluid();
        if is_wet { WATER } else { BlockState::AIR }
    } else {
        let without = |state: BlockState, side: Direction| state.with(side.name(), "false");
        covered
            .into_iter()
            .fold(state, |state, side| without(state, side).unwrap_or(state))
    };
    area.set(pos, state);
}

impl Charge {
    fn update(&mut self, site: &mut Site<'_>, origin: Pos, has_veins: bool) {
        if self.waits {
            self.waits = false;
            return;
        }
        let mut state = site.area.get(self.pos);
        let mut ground = Ground::of(state);
        if has_veins && self.grow_veins(&mut site.area, state, ground) && ground != Ground::Sculk {
            state = site.area.get(self.pos);
            ground = Ground::of(state);
        }
        self.amount = match ground {
            Ground::Sculk => self.use_on_sculk(site, origin),
            Ground::Vein => self.use_on_vein(site, has_veins),
            Ground::Other if self.can_leave => self.amount,
            Ground::Other => 0,
        };
        let next = if self.amount > 0 {
            next_place(site, self.pos, origin)
        } else {
            None
        };
        clean_vein(&mut site.area, self.pos, state);
        let Some(next) = next else {
            self.amount = 0;
            return;
        };
        self.pos = next;
        let state = site.area.get(next);
        if Ground::of(state) != Ground::Other {
            let faces = Direction::ALL
                .into_iter()
                .filter(|side| has_face(state, *side));
            self.faces = Some(faces.collect());
        }
        self.can_leave = ground != Ground::Other;
        self.waits = true;
    }

    fn grow_veins(&self, area: &mut Area<'_>, state: BlockState, ground: Ground) -> bool {
        match &self.faces {
            None if ground == Ground::Other => {
                spread_all(area, self.pos, state, &[Spread::SamePlace])
            }
            Some(faces) if ground == Ground::Other && !faces.is_empty() => {
                let is_open = state.facts().is_air || is_water_source(state);
                is_open && regrow(area, self.pos, state, faces)
            }
            _ => spread_all(area, self.pos, state, &Spread::ALL),
        }
    }

    /// Turns the ground into sculk. Returns the rest of the charge.
    fn use_on_vein(&self, site: &mut Site<'_>, has_veins: bool) -> i32 {
        if has_veins && place_sculk(site, self.pos) {
            self.amount - 1
        } else if site.random.below(DECAY_RATE) == 0 {
            self.amount / 2
        } else {
            self.amount
        }
    }

    /// Lets a sensor or a shrieker grow. Returns the rest of the charge.
    fn use_on_sculk(&self, site: &mut Site<'_>, origin: Pos) -> i32 {
        if site.random.below(DECAY_RATE) != 0 {
            return self.amount;
        }
        let is_at_origin = self.pos == origin;
        if !is_at_origin && can_grow(&site.area, self.pos) {
            if site.random.below(GROWTH_COST) < self.amount {
                let growth = if site.random.below(SHRIEKER_RATE) == 0 {
                    SHRIEKER.with("can_summon", "true").unwrap_or(SHRIEKER)
                } else {
                    SENSOR
                };
                let pos = above(self.pos);
                let is_wet = site.area.get(pos).is_fluid();
                let growth = if is_wet {
                    growth.with("waterlogged", "true").unwrap_or(growth)
                } else {
                    growth
                };
                site.area.set(pos, growth);
            }
            return (self.amount - GROWTH_COST).max(0);
        }
        if site.random.below(SLOW_DECAY_RATE) != 0 {
            return self.amount;
        }
        if is_at_origin {
            return self.amount - 1;
        }
        let squares = [0, 1, 2].map(|axis| (self.pos[axis] - origin[axis]).pow(2));
        let distance = f64::from(squares.iter().sum::<i32>()).sqrt() as f32 - 1.0;
        let share = (distance * distance / FAR).min(1.0);
        self.amount - ((self.amount as f32 * share * 0.5) as i32).max(1)
    }
}

/// Puts a vein back that was there before.
fn regrow(area: &mut Area<'_>, pos: Pos, old: BlockState, faces: &[Direction]) -> bool {
    let holds = |side: &&Direction| {
        area.get(step(pos, **side, 1))
            .has_full_face(side.opposite())
    };
    let mut vein = None;
    for side in faces.iter().filter(holds) {
        vein = vein.unwrap_or(SCULK_VEIN).with(side.name(), "true");
    }
    let Some(vein) = vein else {
        return false;
    };
    let wet = vein.with("waterlogged", "true").unwrap_or(vein);
    area.set(pos, if old.is_fluid() { wet } else { vein });
    true
}

/// Turns one of the blocks that hold a vein into sculk.
fn place_sculk(site: &mut Site<'_>, pos: Pos) -> bool {
    let state = site.area.get(pos);
    let sides = shuffled_sides(&mut site.random);
    let area = &mut site.area;
    let mut sides = sides.into_iter().filter(|side| has_face(state, *side));
    let is_replaceable = |side: &Direction| {
        TAGS.sculk_replaceable_world_gen
            .contains(area.get(step(pos, *side, 1)))
    };
    let Some(side) = sides.find(is_replaceable) else {
        return false;
    };
    let ground = step(pos, side, 1);
    area.set(ground, SCULK);
    spread_all(area, ground, SCULK, &Spread::ALL);
    for around in Direction::ALL {
        if around != side.opposite() {
            let pos = step(ground, around, 1);
            clean_vein(area, pos, area.get(pos));
        }
    }
    true
}

fn can_grow(area: &Area<'_>, pos: Pos) -> bool {
    let state = area.get(above(pos));
    let is_growth = |offset: &Pos| {
        TAGS.sculk_growth_inhibitors
            .contains(area.get(add(pos, *offset)))
    };
    (state.facts().is_air || state == WATER)
        && cube([-4, 0, -4], [4, 2, 4]).filter(is_growth).count() <= MAX_GROWTHS_AROUND
}

/// A random place with sculk or veins next to a charge
fn next_place(site: &mut Site<'_>, pos: Pos, origin: Pos) -> Option<Pos> {
    let offsets = cube([-1; 3], [1; 3]);
    let is_edge = |offset: &Pos| offset.contains(&0) && *offset != [0; 3];
    let mut offsets = offsets.filter(is_edge).collect::<Vec<_>>();
    shuffle(&mut offsets, &mut site.random);
    let area = &site.area;
    let mut found = None;
    for offset in offsets {
        let next = add(pos, offset);
        let [x, z] = [next[0] - origin[0], next[2] - origin[2]];
        let state = area.get(next);
        if x * x + z * z > MAX_DISTANCE * MAX_DISTANCE
            || Ground::of(state) == Ground::Other
            || !can_pass(area, pos, offset)
        {
            continue;
        }
        found = Some(next);
        let can_spread = |side: Direction| {
            has_face(state, side)
                && TAGS
                    .sculk_replaceable
                    .contains(area.get(step(next, side, 1)))
        };
        if is_same(state, SCULK_VEIN) && Direction::ALL.into_iter().any(can_spread) {
            break;
        }
    }
    found
}

/// Whether one of the two ways around the edge of a block is free.
fn can_pass(area: &Area<'_>, pos: Pos, offset: Pos) -> bool {
    let sides = [
        (offset[0], Direction::West, Direction::East),
        (offset[1], Direction::Down, Direction::Up),
        (offset[2], Direction::North, Direction::South),
    ];
    let sides = sides.iter().filter(|(distance, ..)| *distance != 0);
    let mut sides = sides.map(|(distance, back, front)| if *distance < 0 { *back } else { *front });
    offset.iter().filter(|distance| **distance != 0).count() == 1
        || sides.any(|side| {
            !area
                .get(step(pos, side, 1))
                .has_sturdy_face(side.opposite())
        })
}
