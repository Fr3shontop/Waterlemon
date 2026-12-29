//! The leaves of trees.

use serde::Deserialize;
use waterlemon_common::Direction;

use super::trunk::{Branch, axis};
use super::{Growth, can_grow};
use crate::worldgen::features::area::{Pos, above, add, below, step};
use crate::worldgen::features::blocks::is_water_source;
use crate::worldgen::features::plants::HORIZONTAL;
use crate::worldgen::random::WorldRandom;
use crate::worldgen::values::IntValue;

#[derive(Debug, Deserialize)]
pub struct Crown {
    radius: IntValue,
    offset: IntValue,
    #[serde(flatten)]
    shape: Shape,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
enum Shape {
    #[serde(rename = "blob_foliage_placer")]
    Blob { height: i32 },
    #[serde(rename = "fancy_foliage_placer")]
    Fancy { height: i32 },
    #[serde(rename = "bush_foliage_placer")]
    Bush { height: i32 },
    #[serde(rename = "jungle_foliage_placer")]
    Jungle { height: i32 },
    #[serde(rename = "mega_pine_foliage_placer")]
    MegaPine { crown_height: IntValue },
    #[serde(rename = "pine_foliage_placer")]
    Pine { height: IntValue },
    #[serde(rename = "spruce_foliage_placer")]
    Spruce { trunk_height: IntValue },
    #[serde(rename = "acacia_foliage_placer")]
    Acacia,
    #[serde(rename = "dark_oak_foliage_placer")]
    DarkOak,
    #[serde(rename = "random_spread_foliage_placer")]
    RandomSpread {
        foliage_height: IntValue,
        leaf_placement_attempts: usize,
    },
    #[serde(rename = "cherry_foliage_placer")]
    Cherry(Cherry),
    #[serde(rename = "poplar_foliage_placer")]
    Poplar {
        height: IntValue,
        side_hole_chance: f32,
    },
}

#[derive(Debug, Deserialize)]
struct Cherry {
    height: IntValue,
    wide_bottom_layer_hole_chance: f32,
    corner_hole_chance: f32,
    hanging_leaves_chance: f32,
    hanging_leaves_extension_chance: f32,
}

/// Leaves do not hang further away from the trunk.
const MAX_HANGING_DISTANCE: i32 = 7;
/// Branches in the crown of a poplar begin this far away from its border.
const POPLAR_BRANCH: i32 = 4;

/// One layer of leaves
#[derive(Debug, Clone, Copy)]
struct Layer {
    /// The place that all offsets start from
    center: Pos,
    y: i32,
    radius: i32,
    /// Whether the crown is around a trunk that is two blocks thick
    is_wide: bool,
}

impl Layer {
    fn offsets(self) -> impl Iterator<Item = [i32; 2]> {
        let range = -self.radius..=self.radius + i32::from(self.is_wide);
        let rows = range.clone();
        rows.flat_map(move |x| range.clone().map(move |z| [x, z]))
    }
}

/// How a poplar is cut
#[derive(Debug, Clone, Copy)]
struct Rhombus {
    height: i32,
    is_flipped: bool,
}

impl Rhombus {
    /// The two layers at the top are smaller.
    fn is_top(self, y: i32) -> bool {
        y == self.height - 1 || y == self.height - 2
    }

    fn contains(self, layer: Layer, [x, z]: [i32; 2], removed: i32) -> bool {
        let is_small_corner = if self.is_flipped {
            x * z > 0
        } else {
            x * z < 0
        };
        let cut = if is_small_corner {
            layer.radius - 1
        } else {
            layer.radius + i32::from(self.is_top(layer.y))
        };
        x.abs() + z.abs() <= layer.radius * 2 - cut - removed
    }
}

impl Crown {
    /// The height of the crown of a tree with a trunk of this height
    pub fn height(&self, random: &mut WorldRandom, tree_height: i32) -> i32 {
        match &self.shape {
            Shape::Blob { height }
            | Shape::Fancy { height }
            | Shape::Bush { height }
            | Shape::Jungle { height } => *height,
            Shape::MegaPine {
                crown_height: height,
            }
            | Shape::Pine { height }
            | Shape::RandomSpread {
                foliage_height: height,
                ..
            }
            | Shape::Cherry(Cherry { height, .. })
            | Shape::Poplar { height, .. } => height.sample(random),
            Shape::Spruce { trunk_height } => (tree_height - trunk_height.sample(random)).max(4),
            Shape::Acacia => 0,
            Shape::DarkOak => 4,
        }
    }

    /// `trunk_height` is the height of the trunk below the crown.
    pub fn radius(&self, random: &mut WorldRandom, trunk_height: i32) -> i32 {
        let radius = self.radius.sample(random);
        match self.shape {
            Shape::Pine { .. } => radius + random.below((trunk_height + 1).max(1)),
            _ => radius,
        }
    }

    pub fn place(&self, tree: &mut Growth<'_, '_>, branch: Branch, [height, radius]: [i32; 2]) {
        let top = self.offset.sample(&mut tree.site.random);
        let bottom = top - height;
        let layer = |y, radius| Layer {
            center: branch.pos,
            y,
            radius,
            is_wide: branch.is_wide,
        };
        let raised = |y, radius| Layer {
            center: add(branch.pos, [0, top, 0]),
            ..layer(y, radius)
        };
        let full_radius = radius + branch.extra_radius;
        match &self.shape {
            Shape::Blob { .. } => {
                for y in (bottom..=top).rev() {
                    self.place_layer(tree, layer(y, (full_radius - 1 - y / 2).max(0)));
                }
            }
            Shape::Fancy { .. } => {
                for y in (bottom..=top).rev() {
                    let is_inner = y != top && y != bottom;
                    self.place_layer(tree, layer(y, radius + i32::from(is_inner)));
                }
            }
            Shape::Bush { .. } => {
                for y in (bottom..=top).rev() {
                    self.place_layer(tree, layer(y, full_radius - 1 - y));
                }
            }
            Shape::Jungle { .. } => {
                let height = if branch.is_wide {
                    height
                } else {
                    1 + tree.site.random.below(2)
                };
                for y in (top - height..=top).rev() {
                    self.place_layer(tree, layer(y, full_radius + 1 - y));
                }
            }
            Shape::MegaPine { .. } => {
                let mut previous = 0;
                for y in bottom..=top {
                    let share = -y as f32 / height as f32;
                    let radius = full_radius + (share * 3.5).floor() as i32;
                    let is_even = (branch.pos[1] + y) % 2 == 0;
                    let is_wider = y < 0 && radius == previous && is_even;
                    self.place_layer(tree, layer(y, radius + i32::from(is_wider)));
                    previous = radius;
                }
            }
            Shape::Pine { .. } => {
                let mut radius = 0;
                for y in (bottom..=top).rev() {
                    self.place_layer(tree, layer(y, radius));
                    if radius >= 1 && y == bottom + 1 {
                        radius -= 1;
                    } else if radius < full_radius {
                        radius += 1;
                    }
                }
            }
            Shape::Spruce { .. } => {
                let mut radius = tree.site.random.below(2);
                let [mut min, mut max] = [0, 1];
                for y in (-height..=top).rev() {
                    self.place_layer(tree, layer(y, radius));
                    if radius >= max {
                        radius = min;
                        min = 1;
                        max = (max + 1).min(full_radius);
                    } else {
                        radius += 1;
                    }
                }
            }
            Shape::Acacia => {
                self.place_layer(tree, raised(-1 - height, full_radius));
                self.place_layer(tree, raised(-height, radius - 1));
                self.place_layer(tree, raised(0, full_radius - 1));
            }
            Shape::DarkOak if branch.is_wide => {
                self.place_layer(tree, raised(-1, radius + 2));
                self.place_layer(tree, raised(0, radius + 3));
                self.place_layer(tree, raised(1, radius + 2));
                if tree.site.random.bool() {
                    self.place_layer(tree, raised(2, radius));
                }
            }
            Shape::DarkOak => {
                self.place_layer(tree, raised(-1, radius + 2));
                self.place_layer(tree, raised(0, radius + 1));
            }
            Shape::RandomSpread {
                leaf_placement_attempts,
                ..
            } => {
                for _ in 0..*leaf_placement_attempts {
                    let sizes = [radius, height, radius];
                    let random = &mut tree.site.random;
                    let offset = sizes.map(|size| random.below(size) - random.below(size));
                    place_leaf(tree, add(branch.pos, offset));
                }
            }
            Shape::Cherry(shape) => {
                let radius = full_radius - 1;
                self.place_layer(tree, raised(height - 3, radius - 2));
                self.place_layer(tree, raised(height - 4, radius - 1));
                for y in (0..=height - 5).rev() {
                    self.place_layer(tree, raised(y, radius));
                }
                for layer in [raised(-1, radius), raised(-2, radius - 1)] {
                    self.place_layer(tree, layer);
                    place_hanging_leaves(tree, layer, shape);
                }
            }
            Shape::Poplar {
                side_hole_chance, ..
            } => {
                let radius = full_radius - 1;
                let rhombus = Rhombus {
                    height,
                    is_flipped: tree.site.random.bool(),
                };
                let mut place = |layer| place_rhombus(tree, layer, rhombus, *side_hole_chance);
                place(raised(height - 1, radius - 2));
                place(raised(height - 2, radius - 1));
                place(raised(height - 3, radius - 1));
                for y in (1..=height - 4).rev() {
                    place(raised(y, radius));
                }
                place_inner_logs(tree, raised(height - 4, radius), rhombus);
                let mut place = |layer| place_rhombus(tree, layer, rhombus, *side_hole_chance);
                place(raised(0, radius - 1));
                place(raised(-1, (radius - 2).clamp(1, 2)));
            }
        }
    }

    fn place_layer(&self, tree: &mut Growth<'_, '_>, layer: Layer) {
        for [x, z] in layer.offsets() {
            if !self.has_hole(&mut tree.site.random, layer, [x, z]) {
                place_leaf(tree, add(layer.center, [x, layer.y, z]));
            }
        }
    }

    fn has_hole(&self, random: &mut WorldRandom, layer: Layer, offset: [i32; 2]) -> bool {
        let Layer {
            y, radius, is_wide, ..
        } = layer;
        if matches!(self.shape, Shape::DarkOak) && y == 0 && is_wide {
            let is_border = |value| value == -radius || value >= radius;
            if offset.into_iter().all(is_border) {
                return true;
            }
        }
        // The distance to the next part of the trunk
        let [x, z] = offset.map(|value| {
            if is_wide {
                value.abs().min((value - 1).abs())
            } else {
                value.abs()
            }
        });
        let is_corner = x == radius && z == radius;
        match &self.shape {
            Shape::Blob { .. } => is_corner && (random.below(2) == 0 || y == 0),
            Shape::Bush { .. } => is_corner && random.below(2) == 0,
            Shape::Fancy { .. } => {
                let [x, z] = [x, z].map(|value| value as f32 + 0.5);
                x * x + z * z > (radius * radius) as f32
            }
            Shape::Jungle { .. } | Shape::MegaPine { .. } => {
                x + z >= 7 || x * x + z * z > radius * radius
            }
            Shape::Pine { .. } | Shape::Spruce { .. } => is_corner && radius > 0,
            Shape::Acacia if y == 0 => (x > 1 || z > 1) && x != 0 && z != 0,
            Shape::Acacia => is_corner && radius > 0,
            Shape::DarkOak if y == -1 && !is_wide => is_corner,
            Shape::DarkOak => y == 1 && x + z > radius * 2 - 2,
            Shape::Cherry(shape) => {
                let is_border = x == radius || z == radius;
                if y == -1 && is_border && random.float() < shape.wide_bottom_layer_hole_chance {
                    return true;
                }
                if radius > 2 {
                    is_corner
                        || (x + z > radius * 2 - 2 && random.float() < shape.corner_hole_chance)
                } else {
                    is_corner && random.float() < shape.corner_hole_chance
                }
            }
            Shape::RandomSpread { .. } | Shape::Poplar { .. } => false,
        }
    }
}

fn place_leaf(tree: &mut Growth<'_, '_>, pos: Pos) -> bool {
    let old = tree.site.area.get(pos);
    if old.property("persistent") == Some("true") || !can_grow(old) {
        return false;
    }
    let leaf = tree.kind.foliage_provider.state(tree.site, pos);
    let is_wet = if is_water_source(old) {
        "true"
    } else {
        "false"
    };
    tree.leaves.insert(pos);
    let leaf = leaf.with("waterlogged", is_wet).unwrap_or(leaf);
    tree.site.area.set(pos, leaf);
    true
}

/// Lets leaves hang down from the border of a layer.
fn place_hanging_leaves(tree: &mut Growth<'_, '_>, layer: Layer, shape: &Cherry) {
    let trunk = below(layer.center);
    let wide = i32::from(layer.is_wide);
    let hang = |tree: &mut Growth<'_, '_>, pos: Pos, chance: f32| {
        let distance = [0, 1, 2].map(|axis| (pos[axis] - trunk[axis]).abs());
        distance.iter().sum::<i32>() < MAX_HANGING_DISTANCE
            && tree.site.random.float() <= chance
            && place_leaf(tree, pos)
    };
    for along in HORIZONTAL {
        let side = along.clockwise();
        let is_far_side = matches!(side, Direction::East | Direction::South);
        let border = layer.radius + if is_far_side { wide } else { 0 };
        let start = add(layer.center, [0, layer.y - 1, 0]);
        let start = step(step(start, side, border), along, -layer.radius);
        for index in 0..layer.radius * 2 + wide {
            let pos = step(start, along, index);
            if tree.leaves.contains(above(pos)) && hang(tree, pos, shape.hanging_leaves_chance) {
                hang(tree, below(pos), shape.hanging_leaves_extension_chance);
            }
        }
    }
}

fn place_rhombus(tree: &mut Growth<'_, '_>, layer: Layer, rhombus: Rhombus, hole_chance: f32) {
    for [x, z] in layer.offsets() {
        let is_border = x.abs() == layer.radius || z.abs() == layer.radius;
        if rhombus.is_top(layer.y) && is_border {
            continue;
        }
        let removed = i32::from(tree.site.random.float() <= hole_chance);
        if rhombus.contains(layer, [x, z], removed) {
            place_leaf(tree, add(layer.center, [x, layer.y, z]));
        }
    }
}

/// Replaces some leaves inside of a poplar with logs.
fn place_inner_logs(tree: &mut Growth<'_, '_>, layer: Layer, rhombus: Rhombus) {
    for [x, z] in layer.offsets() {
        let direction = if z == 0 && layer.radius - x.abs() >= POPLAR_BRANCH {
            Direction::East
        } else if x == 0 && layer.radius - z.abs() >= POPLAR_BRANCH {
            Direction::South
        } else {
            continue;
        };
        if !rhombus.contains(layer, [x, z], 2) {
            continue;
        }
        let pos = add(layer.center, [x, layer.y, z]);
        let leaf = tree.kind.foliage_provider.state(tree.site, pos);
        if tree.site.area.get(pos) == leaf {
            let log = tree.kind.trunk_provider.state(tree.site, pos);
            // Vanilla counts them as leaves.
            tree.leaves.insert(pos);
            tree.site
                .area
                .set(pos, log.with("axis", axis(direction)).unwrap_or(log));
        }
    }
}
