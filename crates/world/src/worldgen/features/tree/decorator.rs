//! Bees, vines, mushrooms and other things on trees and below them.

use std::collections::HashSet;

use serde::Deserialize;
use waterlemon_common::Direction;
use waterlemon_nbt::{Compound, Tag};

use super::trunk::random_horizontal;
use crate::BlockState;
use crate::worldgen::features::Site;
use crate::worldgen::features::area::{HeightKind, Pos, above, add, below, step};
use crate::worldgen::features::blocks::{Side, TAGS, WATER, is_opaque, is_same};
use crate::worldgen::features::ground::cube;
use crate::worldgen::features::multiface::shuffle;
use crate::worldgen::features::place_set::PlaceSet;
use crate::worldgen::features::plants::HORIZONTAL;
use crate::worldgen::features::provider::StateProvider;

const VINE: BlockState = BlockState::named("minecraft:vine");
const BEE_NEST: BlockState = BlockState::named("minecraft:bee_nest");
const SHELF_MUSHROOM: BlockState = BlockState::named("minecraft:shelf_mushroom");
const HANGING_MOSS: BlockState = BlockState::named("minecraft:pale_hanging_moss");
const COCOA: BlockState = BlockState::named("minecraft:cocoa");
const CREAKING_HEART: BlockState = BlockState::named("minecraft:creaking_heart");

/// The side of a tree on which bees live
const BEE_SIDE: Direction = Direction::South;
/// How many ticks a bee stays in its nest
const BEE_TICKS: i32 = 600;
/// The longest vine below a leaf that has one
const VINE_LENGTH: i32 = 4;
const MUSHROOM_CHANCE: f32 = 0.25;
/// Mushrooms grow between these heights above the lowest log.
const MUSHROOM_HEIGHTS: [i32; 2] = [1, 4];
const COCOA_CHANCE: f32 = 0.25;
/// Cocoa grows up to this height above the lowest log.
const COCOA_HEIGHT: i32 = 2;

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Decorator {
    Beehive {
        probability: f32,
    },
    LeaveVine {
        probability: f32,
    },
    TrunkVine,
    /// Something next to logs, e.g. a mushroom on a fallen tree
    AttachedToLogs {
        probability: f32,
        block_provider: StateProvider,
        directions: Vec<Side>,
    },
    AttachedToLeaves {
        probability: f32,
        /// No others of them are so close.
        exclusion_radius_xz: i32,
        exclusion_radius_y: i32,
        block_provider: StateProvider,
        required_empty_blocks: i32,
        directions: Vec<Side>,
    },
    PlaceOnGround(PlaceOnGround),
    /// Replaces the ground around the trunk, e.g. with podzol.
    AlterGround {
        provider: StateProvider,
    },
    ShelfMushroom {
        probability: f32,
    },
    PaleMoss {
        leaves_probability: f32,
        trunk_probability: f32,
        ground_probability: f32,
    },
    Cocoa {
        probability: f32,
    },
    CreakingHeart {
        probability: f32,
    },
}

/// Leaves on the ground
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceOnGround {
    #[serde(default = "PlaceOnGround::usual_tries")]
    tries: usize,
    #[serde(default = "PlaceOnGround::usual_radius")]
    radius: i32,
    #[serde(default = "PlaceOnGround::usual_height")]
    height: i32,
    block_state_provider: StateProvider,
}

/// A tree that is complete except for its decoration. The places of every part
/// are sorted by height.
#[derive(Debug)]
pub struct Decorated<'a, 'b> {
    pub site: &'a mut Site<'b>,
    pub decorations: PlaceSet,
}

#[derive(Debug)]
pub struct Parts {
    pub roots: Vec<Pos>,
    pub logs: Vec<Pos>,
    pub leaves: Vec<Pos>,
}

impl Parts {
    pub fn new(roots: &PlaceSet, logs: &PlaceSet, leaves: &PlaceSet) -> Self {
        let sorted = |set: &PlaceSet| {
            let mut places = set.iter().collect::<Vec<_>>();
            places.sort_by_key(|pos| pos[1]);
            places
        };
        Self {
            roots: sorted(roots),
            logs: sorted(logs),
            leaves: sorted(leaves),
        }
    }

    /// The lowest place of the logs and the roots comes first.
    fn lowest(&self) -> Vec<Pos> {
        let height = |places: &[Pos]| places.first().map(|pos| pos[1]);
        if self.roots.is_empty() {
            self.logs.clone()
        } else if height(&self.roots) == height(&self.logs) {
            [&self.logs[..], &self.roots].concat()
        } else {
            self.roots.clone()
        }
    }
}

impl Decorated<'_, '_> {
    fn is_air(&self, pos: Pos) -> bool {
        self.site.area.is_air(pos)
    }

    fn is_block(&self, pos: Pos, block: BlockState) -> bool {
        is_same(self.site.area.get(pos), block)
    }

    fn set(&mut self, pos: Pos, state: BlockState) {
        self.decorations.insert(pos);
        self.site.area.set(pos, state);
    }

    fn set_with(&mut self, pos: Pos, block: BlockState, properties: &[(&str, &str)]) {
        let state = properties.iter().fold(block, |state, (name, value)| {
            state.with(name, value).unwrap_or(state)
        });
        self.set(pos, state);
    }

    fn float(&mut self) -> f32 {
        self.site.random.float()
    }

    fn shuffled(&mut self, places: &[Pos]) -> Vec<Pos> {
        let mut places = places.to_vec();
        shuffle(&mut places, &mut self.site.random);
        places
    }

    fn random_side(&mut self, sides: &[Side]) -> Direction {
        let index = self.site.random.below(sides.len() as i32);
        sides[index as usize].0
    }

    /// Lets a vine hang on the side of a block.
    fn place_vine(&mut self, block: Pos, side: Direction, length: i32) {
        let mut pos = step(block, side, 1);
        for _ in 0..length {
            if !self.is_air(pos) {
                return;
            }
            self.set_with(pos, VINE, &[(side.opposite().name(), "true")]);
            pos = below(pos);
        }
    }

    fn place_mushroom(&mut self, pos: Pos, side: Direction) {
        let age = self.site.random.below(2).to_string();
        self.set_with(
            pos,
            SHELF_MUSHROOM,
            &[("age", &age), ("facing", side.name())],
        );
    }

    fn can_have_mushroom(&self, pos: Pos) -> bool {
        let sides = HORIZONTAL.map(|side| step(pos, side, 1));
        self.site.area.get(pos).facts().is_replaceable
            && !self.is_block(pos, WATER)
            && !sides.into_iter().any(|pos| self.is_block(pos, WATER))
    }

    fn has_mushroom_around(&self, pos: Pos) -> bool {
        let mut sides = HORIZONTAL.into_iter();
        sides.any(|side| self.is_block(step(pos, side, 1), SHELF_MUSHROOM))
    }

    fn place_moss(&mut self, mut pos: Pos) {
        while self.is_air(below(pos)) && self.float() >= 0.5 {
            self.set_with(pos, HANGING_MOSS, &[("tip", "false")]);
            pos = below(pos);
        }
        self.set_with(pos, HANGING_MOSS, &[("tip", "true")]);
    }
}

impl Decorator {
    pub fn place(&self, tree: &mut Decorated<'_, '_>, parts: &Parts) {
        let Parts { logs, leaves, .. } = parts;
        match self {
            Self::Beehive { probability } => {
                if !logs.is_empty() && tree.float() < *probability {
                    place_bee_nest(tree, parts);
                }
            }
            Self::LeaveVine { probability } => {
                for pos in leaves {
                    for side in SIDES {
                        if tree.float() < *probability {
                            tree.place_vine(*pos, side, VINE_LENGTH + 1);
                        }
                    }
                }
            }
            Self::TrunkVine => {
                for pos in logs {
                    for side in SIDES {
                        if tree.site.random.below(3) > 0 {
                            tree.place_vine(*pos, side, 1);
                        }
                    }
                }
            }
            Self::AttachedToLogs {
                probability,
                block_provider,
                directions,
            } => {
                for log in tree.shuffled(logs) {
                    let pos = step(log, tree.random_side(directions), 1);
                    if tree.float() <= *probability && tree.is_air(pos) {
                        let state = block_provider.state(tree.site, pos);
                        tree.set(pos, state);
                    }
                }
            }
            Self::AttachedToLeaves {
                probability,
                exclusion_radius_xz,
                exclusion_radius_y,
                block_provider,
                required_empty_blocks,
                directions,
            } => {
                let radius = [
                    *exclusion_radius_xz,
                    *exclusion_radius_y,
                    *exclusion_radius_xz,
                ];
                let mut excluded = HashSet::new();
                for leaf in tree.shuffled(leaves) {
                    let side = tree.random_side(directions);
                    let pos = step(leaf, side, 1);
                    if excluded.contains(&pos) || tree.float() >= *probability {
                        continue;
                    }
                    let is_air = |distance| tree.is_air(step(leaf, side, distance));
                    if (1..=*required_empty_blocks).all(is_air) {
                        let around = cube(radius.map(|value| -value), radius);
                        excluded.extend(around.map(|offset| add(pos, offset)));
                        let state = block_provider.state(tree.site, pos);
                        tree.set(pos, state);
                    }
                }
            }
            Self::PlaceOnGround(decorator) => decorator.place(tree, &parts.lowest()),
            Self::AlterGround { provider } => alter_ground(tree, &parts.lowest(), provider),
            Self::ShelfMushroom { probability } => {
                if tree.float() < *probability {
                    place_mushrooms(tree, logs);
                }
            }
            Self::PaleMoss {
                leaves_probability,
                trunk_probability,
                ground_probability,
            } => {
                let shuffled = tree.shuffled(logs);
                let Some(lowest) = shuffled.into_iter().min_by_key(|pos| pos[1]) else {
                    return;
                };
                if tree.float() < *ground_probability {
                    let features = &tree.site.world.parameters.feature;
                    if let Some(moss) = features.get("pale_moss_patch") {
                        moss.place(tree.site, above(lowest));
                    }
                }
                for (places, chance) in [(logs, trunk_probability), (leaves, leaves_probability)] {
                    for pos in places {
                        if tree.float() < *chance && tree.is_air(below(*pos)) {
                            tree.place_moss(below(*pos));
                        }
                    }
                }
            }
            Self::Cocoa { probability } => {
                if tree.float() < *probability {
                    place_cocoa(tree, logs);
                }
            }
            Self::CreakingHeart { probability } => {
                if logs.is_empty() || tree.float() >= *probability {
                    return;
                }
                let is_inside = |pos: &Pos| {
                    let mut sides = Direction::ALL.into_iter();
                    sides.all(|side| TAGS.logs.contains(tree.site.area.get(step(*pos, side, 1))))
                };
                let mut places = logs.clone();
                shuffle(&mut places, &mut tree.site.random);
                if let Some(pos) = places.into_iter().find(is_inside) {
                    let properties = [("creaking_heart_state", "dormant"), ("natural", "true")];
                    tree.set_with(pos, CREAKING_HEART, &properties);
                }
            }
        }
    }
}

/// The order in which vines grow around a block
const SIDES: [Direction; 4] = [
    Direction::West,
    Direction::East,
    Direction::North,
    Direction::South,
];

fn place_bee_nest(tree: &mut Decorated<'_, '_>, parts: &Parts) {
    let (Some(lowest), Some(highest)) = (parts.logs.first(), parts.logs.last()) else {
        return;
    };
    let y = match parts.leaves.first() {
        Some(leaf) => (leaf[1] - 1).max(lowest[1] + 1),
        None => (lowest[1] + 1 + tree.site.random.below(3)).min(highest[1]),
    };
    let sides = HORIZONTAL
        .into_iter()
        .filter(|side| *side != BEE_SIDE.opposite());
    let logs = parts.logs.iter().filter(|pos| pos[1] == y);
    let places = logs.flat_map(|pos| sides.clone().map(|side| step(*pos, side, 1)));
    let places = tree.shuffled(&places.collect::<Vec<_>>());
    let is_free = |pos: &Pos| tree.is_air(*pos) && tree.is_air(step(*pos, BEE_SIDE, 1));
    if let Some(pos) = places.into_iter().find(is_free) {
        tree.set_with(pos, BEE_NEST, &[("facing", BEE_SIDE.name())]);
        let bees = (0..2 + tree.site.random.below(2)).map(|_| {
            let kind = Compound::from([("id".into(), Tag::String("minecraft:bee".into()))]);
            let ticks = tree.site.random.below(BEE_TICKS - 1);
            Tag::Compound(Compound::from([
                ("entity_data".into(), Tag::Compound(kind)),
                ("min_ticks_in_hive".into(), Tag::Int(BEE_TICKS)),
                ("ticks_in_hive".into(), Tag::Int(ticks)),
            ]))
        });
        let bees = Tag::List(bees.collect());
        tree.site.area.set_contents(pos, [("bees", bees)]);
    }
}

fn place_mushrooms(tree: &mut Decorated<'_, '_>, logs: &[Pos]) {
    let (Some(first), Some(last)) = (logs.first(), logs.last()) else {
        return;
    };
    if first[1] == last[1] {
        // The tree lies on the ground.
        let sides = if first[0] == last[0] {
            [Direction::East, Direction::West]
        } else {
            [Direction::North, Direction::South]
        };
        for log in logs {
            for side in sides {
                let pos = step(*log, side, 1);
                if tree.float() <= MUSHROOM_CHANCE
                    && tree.can_have_mushroom(pos)
                    && !tree.has_mushroom_around(pos)
                    && !tree.has_mushroom_around(*log)
                {
                    tree.place_mushroom(pos, side);
                }
            }
        }
        return;
    }
    let side = random_horizontal(&mut tree.site.random);
    let sides = [side, side.clockwise()];
    let [min, max] = MUSHROOM_HEIGHTS.map(|height| first[1] + height);
    for log in logs.iter().filter(|log| (min..=max).contains(&log[1])) {
        for side in sides {
            let pos = step(*log, side, 1);
            if tree.float() <= MUSHROOM_CHANCE
                && tree.can_have_mushroom(pos)
                && !tree.is_block(below(pos), SHELF_MUSHROOM)
            {
                tree.place_mushroom(pos, side);
                break;
            }
        }
    }
}

fn place_cocoa(tree: &mut Decorated<'_, '_>, logs: &[Pos]) {
    let highest = logs.first().map_or(0, |pos| pos[1]) + COCOA_HEIGHT;
    for log in logs.iter().filter(|pos| pos[1] <= highest) {
        for side in HORIZONTAL {
            let pos = step(*log, side, -1);
            if tree.float() <= COCOA_CHANCE && tree.is_air(pos) {
                let age = tree.site.random.below(3).to_string();
                tree.set_with(pos, COCOA, &[("age", &age), ("facing", side.name())]);
            }
        }
    }
}

fn alter_ground(tree: &mut Decorated<'_, '_>, places: &[Pos], provider: &StateProvider) {
    let Some(lowest) = places.first().map(|pos| pos[1]) else {
        return;
    };
    for pos in places.iter().filter(|pos| pos[1] == lowest) {
        for [x, z] in [[-1, -1], [2, -1], [-1, 2], [2, 2]] {
            alter_circle(tree, add(*pos, [x, 0, z]), provider);
        }
        for _ in 0..5 {
            let place = tree.site.random.below(64);
            let [x, z] = [place % 8, place / 8];
            if [x, z].iter().any(|value| [0, 7].contains(value)) {
                alter_circle(tree, add(*pos, [x - 3, 0, z - 3]), provider);
            }
        }
    }
}

fn alter_circle(tree: &mut Decorated<'_, '_>, center: Pos, provider: &StateProvider) {
    for x in -2..=2_i32 {
        for z in -2..=2_i32 {
            if x.abs() == 2 && z.abs() == 2 {
                continue;
            }
            for y in (-3..=2).rev() {
                let pos = add(center, [x, y, z]);
                if let Some(state) = provider.choose(tree.site, pos) {
                    tree.set(pos, state);
                    break;
                }
                if y < 0 && !tree.is_air(pos) {
                    break;
                }
            }
        }
    }
}

impl PlaceOnGround {
    fn usual_tries() -> usize {
        128
    }

    fn usual_radius() -> i32 {
        2
    }

    fn usual_height() -> i32 {
        1
    }

    fn place(&self, tree: &mut Decorated<'_, '_>, places: &[Pos]) {
        let Some(lowest) = places.first() else {
            return;
        };
        let places = places.iter().filter(|pos| pos[1] == lowest[1]);
        let [min, max] = places.fold([*lowest; 2], |[min, max], pos| {
            let axes = [0, 1, 2];
            [
                axes.map(|axis| min[axis].min(pos[axis])),
                axes.map(|axis| max[axis].max(pos[axis])),
            ]
        });
        let radius = [self.radius, self.height, self.radius];
        for _ in 0..self.tries {
            let random = &mut tree.site.random;
            let pos = [0, 1, 2]
                .map(|axis| random.between(min[axis] - radius[axis], max[axis] + radius[axis]));
            let top = above(pos);
            let area = &tree.site.area;
            let height = HeightKind::MotionBlockingNoLeaves;
            if (area.is_air(top) || is_same(area.get(top), VINE))
                && is_opaque(area.get(pos))
                && area.height(height, pos[0], pos[2]) <= top[1]
            {
                let state = self.block_state_provider.state(tree.site, top);
                tree.set(top, state);
            }
        }
    }
}
