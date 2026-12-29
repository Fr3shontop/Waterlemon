//! Trees: a trunk, a crown and what grows on them.

mod crown;
mod decorator;
mod edge;
mod roots;
mod trunk;

use serde::Deserialize;
use waterlemon_common::Direction;

use self::crown::Crown;
use self::decorator::{Decorated, Decorator, Parts};
use self::roots::Roots;
use self::trunk::{Trunk, axis, random_horizontal};
use super::Site;
use super::area::{Pos, above, add, below, step};
use super::blocks::{TAGS, is_same};
use super::place_set::PlaceSet;
use super::provider::StateProvider;
use crate::BlockState;
use crate::worldgen::values::IntValue;

/// Leaves with this distance to the next log or a greater one decay.
const MAX_DISTANCE: usize = 7;

/// Whether a tree can grow into the block.
fn can_grow(state: BlockState) -> bool {
    state.facts().is_air || TAGS.replaceable_by_trees.contains(state)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tree {
    trunk_provider: StateProvider,
    trunk_placer: Trunk,
    foliage_provider: StateProvider,
    foliage_placer: Crown,
    root_placer: Option<Roots>,
    minimum_size: Size,
    below_trunk_provider: StateProvider,
    decorators: Vec<Decorator>,
    ignore_vines: bool,
}

/// How much room a tree needs
#[derive(Debug, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
enum Size {
    #[serde(rename = "two_layers_feature_size")]
    TwoLayers {
        /// The first height of the upper layer
        #[serde(default = "one")]
        limit: i32,
        #[serde(default)]
        lower_size: i32,
        #[serde(default = "one")]
        upper_size: i32,
        /// A tree that is so high can be smaller than it should be.
        min_clipped_height: Option<i32>,
    },
    #[serde(rename = "three_layers_feature_size")]
    ThreeLayers {
        #[serde(default = "one")]
        limit: i32,
        /// How many layers belong to the top
        #[serde(default = "one")]
        upper_limit: i32,
        #[serde(default)]
        lower_size: i32,
        #[serde(default = "one")]
        middle_size: i32,
        #[serde(default = "one")]
        upper_size: i32,
        min_clipped_height: Option<i32>,
    },
}

fn one() -> i32 {
    1
}

impl Size {
    /// How far away from the trunk there must be room
    fn at(&self, height: i32, y: i32) -> i32 {
        match self {
            Self::TwoLayers {
                limit,
                lower_size,
                upper_size,
                ..
            } => {
                if y < *limit {
                    *lower_size
                } else {
                    *upper_size
                }
            }
            Self::ThreeLayers {
                limit,
                upper_limit,
                lower_size,
                middle_size,
                upper_size,
                ..
            } => {
                if y < *limit {
                    *lower_size
                } else if y >= height - upper_limit {
                    *upper_size
                } else {
                    *middle_size
                }
            }
        }
    }

    fn min_clipped_height(&self) -> Option<i32> {
        match self {
            Self::TwoLayers {
                min_clipped_height, ..
            }
            | Self::ThreeLayers {
                min_clipped_height, ..
            } => *min_clipped_height,
        }
    }
}

/// A tree that grows, with the places of all its parts
#[derive(Debug)]
struct Growth<'a, 'b> {
    site: &'a mut Site<'b>,
    kind: &'a Tree,
    roots: PlaceSet,
    /// Also the ground below the trunk
    logs: PlaceSet,
    leaves: PlaceSet,
}

impl Tree {
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let mut tree = Growth {
            site,
            kind: self,
            roots: PlaceSet::default(),
            logs: PlaceSet::default(),
            leaves: PlaceSet::default(),
        };
        if !self.grow(&mut tree, pos) || (tree.logs.is_empty() && tree.leaves.is_empty()) {
            return false;
        }
        let Growth {
            site,
            roots,
            logs,
            leaves,
            ..
        } = tree;
        let mut decorated = Decorated {
            site,
            decorations: PlaceSet::default(),
        };
        if !self.decorators.is_empty() {
            let parts = Parts::new(&roots, &logs, &leaves);
            for decorator in &self.decorators {
                decorator.place(&mut decorated, &parts);
            }
        }
        let decorations = decorated.decorations;
        edge::finish(&mut site.area, [&roots, &logs, &leaves, &decorations]);
        true
    }

    fn grow(&self, tree: &mut Growth<'_, '_>, pos: Pos) -> bool {
        let random = &mut tree.site.random;
        let height = self.trunk_placer.height(random);
        let crown_height = self.foliage_placer.height(random, height);
        let radius = self.foliage_placer.radius(random, height - crown_height);
        let lift = self.root_placer.as_ref().map(|roots| roots.height(random));
        let trunk = add(pos, [0, lift.unwrap_or(0), 0]);

        let layers = tree.site.world.layers;
        let top = pos[1].max(trunk[1]) + height + 1;
        if pos[1].min(trunk[1]) <= layers.bottom || top > layers.bottom + layers.count {
            return false;
        }
        let free_height = self.free_height(tree.site, trunk, height);
        let min_height = self.minimum_size.min_clipped_height().unwrap_or(height);
        if free_height < height && free_height < min_height {
            return false;
        }
        if let Some(roots) = &self.root_placer
            && !roots.place(tree, pos, trunk)
        {
            return false;
        }
        for branch in self.trunk_placer.place(tree, trunk, free_height) {
            self.foliage_placer
                .place(tree, branch, [crown_height, radius]);
        }
        true
    }

    /// How high the tree can get at a place
    fn free_height(&self, site: &Site<'_>, pos: Pos, height: i32) -> i32 {
        for y in 0..=height + 1 {
            let size = self.minimum_size.at(height, y);
            let is_free = |x, z| {
                let state = site.area.get(add(pos, [x, y, z]));
                let is_vine = is_same(state, BlockState::named("minecraft:vine"));
                self.trunk_placer.is_free(state) && (self.ignore_vines || !is_vine)
            };
            if !(-size..=size).all(|x| (-size..=size).all(|z| is_free(x, z))) {
                return y - 2;
            }
        }
        height
    }
}

/// A stump with the rest of the tree next to it
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FallenTree {
    trunk_provider: StateProvider,
    log_length: IntValue,
    stump_decorators: Vec<Decorator>,
    log_decorators: Vec<Decorator>,
}

/// The log is so much shorter than the tree.
const STUMP: i32 = 2;
/// How far down the ground below the log can be
const MAX_FALL: i32 = 5;
/// So many blocks of the log can be above a hole.
const MAX_GAP: i32 = 2;

impl FallenTree {
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) {
        self.place_log(site, pos, None);
        Self::decorate(site, vec![pos], &self.stump_decorators);

        let direction = random_horizontal(&mut site.random);
        let length = self.log_length.sample(&mut site.random) - STUMP;
        let start = step(pos, direction, 2 + site.random.below(2));
        let heights = (-MAX_FALL..=1).rev().map(|y| add(start, [0, y, 0]));
        let lies = |pos: &Pos| can_grow(site.area.get(*pos)) && has_ground(site, *pos);
        let start = { heights }
            .find(lies)
            .unwrap_or(add(start, [0, -MAX_FALL, 0]));

        let logs = (0..length).map(|index| step(start, direction, index));
        let logs = logs.collect::<Vec<_>>();
        let mut gap = 0;
        for pos in &logs {
            gap = if has_ground(site, *pos) { 0 } else { gap + 1 };
            if !can_grow(site.area.get(*pos)) || gap > MAX_GAP {
                return;
            }
        }
        for pos in &logs {
            self.place_log(site, *pos, Some(axis(direction)));
        }
        Self::decorate(site, logs, &self.log_decorators);
    }

    fn place_log(&self, site: &mut Site<'_>, pos: Pos, axis: Option<&str>) {
        let log = self.trunk_provider.state(site, pos);
        let turned = axis.and_then(|axis| log.with("axis", axis));
        site.area.set(pos, turned.unwrap_or(log));
        site.check_above_later(pos);
    }

    fn decorate(site: &mut Site<'_>, logs: Vec<Pos>, decorators: &[Decorator]) {
        let none = PlaceSet::default();
        let parts = Parts::new(&none, &logs.into_iter().collect(), &none);
        let mut tree = Decorated {
            site,
            decorations: PlaceSet::default(),
        };
        for decorator in decorators {
            decorator.place(&mut tree, &parts);
        }
    }
}

fn has_ground(site: &Site<'_>, pos: Pos) -> bool {
    site.area.get(below(pos)).has_sturdy_face(Direction::Up)
}

/// Bamboo, sometimes with podzol around it
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bamboo {
    /// How often there is podzol
    probability: f32,
}

impl Bamboo {
    pub fn place(&self, site: &mut Site<'_>, start: Pos) -> bool {
        use super::area::HeightKind;

        const BAMBOO: BlockState = BlockState::named("minecraft:bamboo");
        const PODZOL: BlockState = BlockState::named("minecraft:podzol");

        if !site.area.is_air(start) {
            return false;
        }
        if !super::plants::can_stand(&site.area, BAMBOO, start) {
            return true;
        }
        let height = site.random.below(12) + 5;
        if site.random.float() < self.probability {
            let radius = site.random.below(4) + 1;
            for x in -radius..=radius {
                for z in -radius..=radius {
                    if x * x + z * z > radius * radius {
                        continue;
                    }
                    let [x, z] = [start[0] + x, start[2] + z];
                    let ground = [x, site.area.height(HeightKind::WorldSurface, x, z) - 1, z];
                    let old = site.area.get(ground);
                    if TAGS.beneath_bamboo_podzol_replaceable.contains(old) {
                        site.area.set(ground, PODZOL);
                    }
                }
            }
        }
        let stalk = |leaves, stage| {
            let properties = [("age", "1"), ("leaves", leaves), ("stage", stage)];
            properties.iter().fold(BAMBOO, |state, (name, value)| {
                state.with(name, value).unwrap_or(state)
            })
        };
        let mut pos = start;
        for _ in 0..height {
            if !site.area.is_air(pos) {
                break;
            }
            site.area.set(pos, stalk("none", "0"));
            pos = above(pos);
        }
        if pos[1] - start[1] >= 3 {
            let top = [("large", "1"), ("large", "0"), ("small", "0")];
            for (index, (leaves, stage)) in (0..).zip(top) {
                site.area
                    .set(step(pos, Direction::Down, index), stalk(leaves, stage));
            }
        }
        true
    }
}
