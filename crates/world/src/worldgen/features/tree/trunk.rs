//! The logs of trees.

use std::f32::consts::TAU;
use std::f64::consts::PI;

use serde::Deserialize;
use waterlemon_common::Direction;

use super::{Growth, can_grow};
use crate::BlockState;
use crate::worldgen::features::area::{Pos, above, add, below, step};
use crate::worldgen::features::blocks::{BlockSet, TAGS};
use crate::worldgen::features::multiface::shuffled_sides;
use crate::worldgen::features::plants::HORIZONTAL;
use crate::worldgen::random::WorldRandom;
use crate::worldgen::values::{IntValue, cos, sin};

#[derive(Debug, Deserialize)]
pub struct Trunk {
    base_height: i32,
    height_rand_a: i32,
    height_rand_b: i32,
    #[serde(flatten)]
    shape: Shape,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
enum Shape {
    #[serde(rename = "straight_trunk_placer")]
    Straight,
    /// Two blocks thick
    #[serde(rename = "giant_trunk_placer")]
    Giant,
    /// Two blocks thick with short branches
    #[serde(rename = "mega_jungle_trunk_placer")]
    MegaJungle,
    #[serde(rename = "forking_trunk_placer")]
    Forking,
    /// A big oak with branches in all directions
    #[serde(rename = "fancy_trunk_placer")]
    Fancy,
    #[serde(rename = "dark_oak_trunk_placer")]
    DarkOak,
    #[serde(rename = "bending_trunk_placer")]
    Bending {
        min_height_for_leaves: i32,
        bend_length: IntValue,
    },
    #[serde(rename = "cherry_trunk_placer")]
    Cherry(Cherry),
    #[serde(rename = "upwards_branching_trunk_placer")]
    UpwardsBranching(UpwardsBranching),
    #[serde(rename = "poplar_trunk_placer")]
    Poplar {
        trunk_height_above_branches: IntValue,
        branch_amount: IntValue,
    },
}

#[derive(Debug, Deserialize)]
struct Cherry {
    branch_count: IntValue,
    branch_horizontal_length: IntValue,
    branch_start_offset_from_top: Range,
    branch_end_offset_from_top: IntValue,
}

#[derive(Debug, Deserialize)]
struct Range {
    min_inclusive: i32,
    max_inclusive: i32,
}

#[derive(Debug, Deserialize)]
struct UpwardsBranching {
    extra_branch_steps: IntValue,
    place_branch_per_log_probability: f32,
    extra_branch_length: IntValue,
    can_grow_through: BlockSet,
}

/// A place where leaves grow
#[derive(Debug, Clone, Copy)]
pub struct Branch {
    pub pos: Pos,
    pub extra_radius: i32,
    /// Whether the trunk below is two blocks thick
    pub is_wide: bool,
}

impl Branch {
    fn new(pos: Pos) -> Self {
        Self {
            pos,
            extra_radius: 0,
            is_wide: false,
        }
    }

    fn wide(pos: Pos) -> Self {
        Self {
            is_wide: true,
            ..Self::new(pos)
        }
    }
}

fn up(pos: Pos, count: i32) -> Pos {
    add(pos, [0, count, 0])
}

pub fn random_horizontal(random: &mut WorldRandom) -> Direction {
    HORIZONTAL[random.below(4) as usize]
}

/// The value of the property `axis` of a log
pub fn axis(direction: Direction) -> &'static str {
    match direction {
        Direction::Down | Direction::Up => "y",
        Direction::North | Direction::South => "z",
        Direction::West | Direction::East => "x",
    }
}

/// The first blocks of a trunk that is two blocks thick
const WIDE: [[i32; 2]; 4] = [[0, 0], [1, 0], [0, 1], [1, 1]];

impl Trunk {
    pub fn height(&self, random: &mut WorldRandom) -> i32 {
        self.base_height
            + random.below(self.height_rand_a + 1)
            + random.below(self.height_rand_b + 1)
    }

    /// Whether a log can replace the block.
    fn can_replace(&self, state: BlockState) -> bool {
        let through = match &self.shape {
            Shape::UpwardsBranching(shape) => shape.can_grow_through.contains(state),
            _ => false,
        };
        through || can_grow(state)
    }

    /// Whether the block leaves enough room for the tree.
    pub fn is_free(&self, state: BlockState) -> bool {
        self.can_replace(state) || TAGS.logs.contains(state)
    }

    fn place_log(&self, tree: &mut Growth<'_, '_>, pos: Pos) -> bool {
        self.place_turned_log(tree, pos, None)
    }

    fn place_turned_log(&self, tree: &mut Growth<'_, '_>, pos: Pos, axis: Option<&str>) -> bool {
        let is_free = self.can_replace(tree.site.area.get(pos));
        if is_free {
            let log = tree.kind.trunk_provider.state(tree.site, pos);
            let turned = axis.and_then(|axis| log.with("axis", axis));
            tree.logs.insert(pos);
            tree.site.area.set(pos, turned.unwrap_or(log));
        }
        is_free
    }

    /// Grass below a trunk turns to dirt.
    fn place_ground(tree: &mut Growth<'_, '_>, trunk: Pos) {
        let pos = below(trunk);
        if let Some(ground) = tree.kind.below_trunk_provider.choose(tree.site, pos) {
            tree.logs.insert(pos);
            tree.site.area.set(pos, ground);
        }
    }

    /// Returns where the leaves grow.
    pub fn place(&self, tree: &mut Growth<'_, '_>, pos: Pos, height: i32) -> Vec<Branch> {
        match &self.shape {
            Shape::UpwardsBranching(_) => {}
            Shape::Giant | Shape::MegaJungle | Shape::DarkOak => {
                for [x, z] in WIDE {
                    Self::place_ground(tree, add(pos, [x, 0, z]));
                }
            }
            _ => Self::place_ground(tree, pos),
        }
        match &self.shape {
            Shape::Straight => {
                for y in 0..height {
                    self.place_log(tree, up(pos, y));
                }
                vec![Branch::new(up(pos, height))]
            }
            Shape::Giant => vec![self.place_giant(tree, pos, height)],
            Shape::MegaJungle => {
                let top = self.place_giant(tree, pos, height);
                self.place_short_branches(tree, pos, height, top)
            }
            Shape::Forking => self.place_forking(tree, pos, height),
            Shape::Fancy => self.place_fancy(tree, pos, height + 2),
            Shape::DarkOak => self.place_dark_oak(tree, pos, height),
            Shape::Bending {
                min_height_for_leaves,
                bend_length,
            } => self.place_bending(tree, pos, height, *min_height_for_leaves, bend_length),
            Shape::Cherry(shape) => self.place_cherry(tree, pos, height, shape),
            Shape::UpwardsBranching(shape) => self.place_upwards(tree, pos, height, shape),
            Shape::Poplar {
                trunk_height_above_branches,
                branch_amount,
            } => {
                let above_branches = trunk_height_above_branches.sample(&mut tree.site.random);
                self.place_poplar(tree, pos, [height, height - above_branches], branch_amount)
            }
        }
    }

    fn place_giant(&self, tree: &mut Growth<'_, '_>, pos: Pos, height: i32) -> Branch {
        for y in 0..height {
            self.place_log(tree, up(pos, y));
            if y < height - 1 {
                for [x, z] in [[1, 0], [1, 1], [0, 1]] {
                    self.place_log(tree, add(pos, [x, y, z]));
                }
            }
        }
        Branch::wide(up(pos, height))
    }

    fn place_short_branches(
        &self,
        tree: &mut Growth<'_, '_>,
        pos: Pos,
        height: i32,
        top: Branch,
    ) -> Vec<Branch> {
        let mut branches = vec![top];
        let mut y = height - 2 - tree.site.random.below(4);
        while y > height / 2 {
            let angle = tree.site.random.float() * TAU;
            let mut end = [0; 2];
            for length in 0..5 {
                let length_f = length as f32;
                end = [cos(angle), sin(angle)].map(|part| (1.5 + part * length_f) as i32);
                let offset = [end[0], y - 3 + length / 2, end[1]];
                self.place_log(tree, add(pos, offset));
            }
            branches.push(Branch {
                extra_radius: -2,
                ..Branch::new(add(pos, [end[0], y, end[1]]))
            });
            y -= 2 + tree.site.random.below(4);
        }
        branches
    }

    fn place_forking(&self, tree: &mut Growth<'_, '_>, pos: Pos, height: i32) -> Vec<Branch> {
        let mut branches = Vec::new();
        let random = &mut tree.site.random;
        let lean = random_horizontal(random);
        let lean_height = height - random.below(4) - 1;
        let mut steps = 3 - random.below(3);
        let mut column = pos;
        let mut end = None;
        for y in 0..height {
            if y >= lean_height && steps > 0 {
                column = step(column, lean, 1);
                steps -= 1;
            }
            if self.place_log(tree, up(column, y)) {
                end = Some(y + 1);
            }
        }
        branches.extend(end.map(|y| Branch {
            extra_radius: 1,
            ..Branch::new(up(column, y))
        }));

        let random = &mut tree.site.random;
        let side = random_horizontal(random);
        if side == lean {
            return branches;
        }
        let first = lean_height - random.below(2) - 1;
        let steps = 1 + random.below(3);
        let mut column = pos;
        let mut end = None;
        for y in (first..height.min(first + steps)).filter(|y| *y >= 1) {
            column = step(column, side, 1);
            if self.place_log(tree, up(column, y)) {
                end = Some(y + 1);
            }
        }
        branches.extend(end.map(|y| Branch::new(up(column, y))));
        branches
    }

    fn place_dark_oak(&self, tree: &mut Growth<'_, '_>, pos: Pos, height: i32) -> Vec<Branch> {
        let random = &mut tree.site.random;
        let lean = random_horizontal(random);
        let lean_height = height - random.below(4);
        let mut steps = 2 - random.below(3);
        let mut column = pos;
        for y in 0..height {
            if y >= lean_height && steps > 0 {
                column = step(column, lean, 1);
                steps -= 1;
            }
            let pos = up(column, y);
            let old = tree.site.area.get(pos);
            if old.facts().is_air || TAGS.leaves.contains(old) {
                for [x, z] in WIDE {
                    self.place_log(tree, add(pos, [x, 0, z]));
                }
            }
        }
        let top = height - 1;
        let mut branches = vec![Branch::wide(up(column, top))];
        for x in -1..=2 {
            for z in -1..=2 {
                let is_trunk = (0..=1).contains(&x) && (0..=1).contains(&z);
                if is_trunk || tree.site.random.below(3) > 0 {
                    continue;
                }
                let end = add(pos, [x, top, z]);
                for length in 0..tree.site.random.below(3) + 2 {
                    self.place_log(tree, up(end, -length - 1));
                }
                branches.push(Branch::new(end));
            }
        }
        branches
    }

    fn place_bending(
        &self,
        tree: &mut Growth<'_, '_>,
        mut pos: Pos,
        height: i32,
        min_height: i32,
        length: &IntValue,
    ) -> Vec<Branch> {
        let mut branches = Vec::new();
        let direction = random_horizontal(&mut tree.site.random);
        for y in 0..height {
            if y + 1 >= height - 1 + tree.site.random.below(2) {
                pos = step(pos, direction, 1);
            }
            self.place_log(tree, pos);
            if y >= min_height {
                branches.push(Branch::new(pos));
            }
            pos = above(pos);
        }
        for _ in 0..=length.sample(&mut tree.site.random) {
            self.place_log(tree, pos);
            branches.push(Branch::new(pos));
            pos = step(pos, direction, 1);
        }
        branches
    }

    fn place_cherry(
        &self,
        tree: &mut Growth<'_, '_>,
        pos: Pos,
        height: i32,
        shape: &Cherry,
    ) -> Vec<Branch> {
        let random = &mut tree.site.random;
        let Range {
            min_inclusive: min,
            max_inclusive: max,
        } = shape.branch_start_offset_from_top;
        let first = (height - 1 + random.between(min, max)).max(0);
        let mut second = (height - 1 + random.between(min, max - 1)).max(0);
        if second >= first {
            second += 1;
        }
        let count = shape.branch_count.sample(random);
        let trunk_height = match count {
            3 => height,
            2 => first.max(second) + 1,
            _ => first + 1,
        };
        for y in 0..trunk_height {
            self.place_log(tree, up(pos, y));
        }
        let mut branches = Vec::new();
        if count == 3 {
            branches.push(Branch::new(up(pos, height)));
        }
        let direction = random_horizontal(&mut tree.site.random);
        let starts = [(direction, first), (direction.opposite(), second)];
        for (direction, start) in starts.into_iter().take(count.clamp(1, 2) as usize) {
            let goes_on = start < trunk_height - 1;
            let end = height - 1
                + shape
                    .branch_end_offset_from_top
                    .sample(&mut tree.site.random);
            let is_longer = goes_on || end < start;
            let length = shape.branch_horizontal_length.sample(&mut tree.site.random);
            let end = up(step(pos, direction, length + i32::from(is_longer)), end);
            let steps = if is_longer { 2 } else { 1 };
            branches.push(self.place_curved(tree, up(pos, start), end, direction, steps));
        }
        branches
    }

    /// A branch that goes to the side first and then in random steps to its end
    fn place_curved(
        &self,
        tree: &mut Growth<'_, '_>,
        mut pos: Pos,
        end: Pos,
        direction: Direction,
        first_steps: i32,
    ) -> Branch {
        let sideways = Some(axis(direction));
        for _ in 0..first_steps {
            pos = step(pos, direction, 1);
            self.place_turned_log(tree, pos, sideways);
        }
        let vertical = if end[1] > pos[1] {
            Direction::Up
        } else {
            Direction::Down
        };
        loop {
            let [x, y, z] = [0, 1, 2].map(|index| (end[index] - pos[index]).abs());
            let distance = x + y + z;
            if distance == 0 {
                return Branch::new(above(end));
            }
            let is_vertical = tree.site.random.float() < y as f32 / distance as f32;
            let (direction, axis) = if is_vertical {
                (vertical, None)
            } else {
                (direction, sideways)
            };
            pos = step(pos, direction, 1);
            self.place_turned_log(tree, pos, axis);
        }
    }

    fn place_upwards(
        &self,
        tree: &mut Growth<'_, '_>,
        pos: Pos,
        height: i32,
        shape: &UpwardsBranching,
    ) -> Vec<Branch> {
        let mut branches = Vec::new();
        for y in 0..height {
            let chance = shape.place_branch_per_log_probability;
            let has_branch = self.place_log(tree, up(pos, y))
                && y < height - 1
                && tree.site.random.float() < chance;
            if !has_branch {
                continue;
            }
            let random = &mut tree.site.random;
            let direction = random_horizontal(random);
            let length = shape.extra_branch_length.sample(random);
            let first = (length - shape.extra_branch_length.sample(random) - 1).max(0);
            let steps = shape.extra_branch_steps.sample(random);
            let mut column = up(pos, y);
            let mut end = first;
            for y in (first..height.min(first + steps)).filter(|y| *y >= 1) {
                column = step(column, direction, 1);
                let is_placed = self.place_log(tree, up(column, y));
                end = y + i32::from(is_placed);
                branches.push(Branch::new(up(column, y)));
            }
            if end > 1 {
                branches.push(Branch::new(up(column, end)));
                branches.push(Branch::new(up(column, end - 2)));
            }
        }
        branches.push(Branch::new(up(pos, height)));
        branches
    }

    fn place_poplar(
        &self,
        tree: &mut Growth<'_, '_>,
        pos: Pos,
        [height, branch_height]: [i32; 2],
        branch_amount: &IntValue,
    ) -> Vec<Branch> {
        for y in 0..height {
            self.place_log(tree, up(pos, y));
            let sides = shuffled_sides(&mut tree.site.random).into_iter();
            if y != branch_height - 1 {
                continue;
            }
            let count = branch_amount.sample(&mut tree.site.random) as usize;
            for side in sides.filter(|side| side.is_horizontal()).take(count) {
                self.place_turned_log(tree, step(up(pos, y), side, 1), Some(axis(side)));
            }
        }
        vec![Branch::new(up(pos, branch_height))]
    }

    fn place_fancy(&self, tree: &mut Growth<'_, '_>, pos: Pos, height: i32) -> Vec<Branch> {
        let trunk_height = (f64::from(height) * 0.618).floor() as i32;
        // The ends of the branches and the heights at which they start
        let mut branches = vec![(up(pos, height - 5), trunk_height)];
        for y in (0..=height - 5).rev() {
            let Some(size) = fancy_size(height, y) else {
                continue;
            };
            let random = &mut tree.site.random;
            let radius = f64::from(size) * (f64::from(random.float()) + 0.328);
            let angle = f64::from(random.float() * 2.0) * PI;
            let [x, z] =
                [angle.sin(), angle.cos()].map(|part| (radius * part + 0.5).floor() as i32);
            let end = add(pos, [x, y - 1, z]);
            if !self.is_line_free(tree, end, up(end, 5)) {
                continue;
            }
            let length = f64::from(x * x + z * z).sqrt();
            let start = f64::from(end[1]) - length * 0.381;
            let top = pos[1] + trunk_height;
            let start = if start > f64::from(top) {
                top
            } else {
                start as i32
            };
            if self.is_line_free(tree, [pos[0], start, pos[2]], end) {
                branches.push((end, start - pos[1]));
            }
        }
        self.place_line(tree, pos, up(pos, trunk_height));
        branches.retain(|(_, start)| f64::from(*start) >= f64::from(height) * 0.2);
        for (end, start) in &branches {
            let start = up(pos, *start);
            if start != *end {
                self.place_line(tree, start, *end);
            }
        }
        let ends = branches.into_iter().map(|(end, _)| Branch::new(end));
        ends.collect()
    }

    fn is_line_free(&self, tree: &Growth<'_, '_>, start: Pos, end: Pos) -> bool {
        start == end || line(start, end).all(|pos| self.is_free(tree.site.area.get(pos)))
    }

    fn place_line(&self, tree: &mut Growth<'_, '_>, start: Pos, end: Pos) {
        for pos in line(start, end) {
            let [x, z] = [0, 2].map(|index| (pos[index] - start[index]).abs());
            let axis = match x.max(z) {
                0 => "y",
                max if max == x => "x",
                _ => "z",
            };
            self.place_turned_log(tree, pos, Some(axis));
        }
    }
}

/// All blocks on the way from one place to another
fn line(start: Pos, end: Pos) -> impl Iterator<Item = Pos> {
    let distance = [0, 1, 2].map(|axis| end[axis] - start[axis]);
    let steps = distance.map(i32::abs).into_iter().max().unwrap_or(0);
    let slope = distance.map(|distance| distance as f32 / steps as f32);
    (0..=steps).map(move |index| {
        add(
            start,
            slope.map(|slope| (0.5 + index as f32 * slope).floor() as i32),
        )
    })
}

/// How far the branches of a big oak reach. The lowest part has none.
fn fancy_size(height: i32, y: i32) -> Option<f32> {
    let [height, y] = [height as f32, y as f32];
    if y < height * 0.3 {
        return None;
    }
    let radius = height / 2.0;
    let distance = radius - y;
    if distance == 0.0 {
        return Some(radius * 0.5);
    }
    if distance.abs() >= radius {
        return Some(0.0);
    }
    Some((radius * radius - distance * distance).sqrt() * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_has_every_step() {
        let places = line([0, 0, 0], [4, 2, -1]).collect::<Vec<_>>();
        let expected = [[0, 0, 0], [1, 1, 0], [2, 1, 0], [3, 2, -1], [4, 2, -1]];
        assert_eq!(places, expected);
        assert_eq!(line([1, 2, 3], [1, 2, 3]).collect::<Vec<_>>(), [[1, 2, 3]]);
    }
}
