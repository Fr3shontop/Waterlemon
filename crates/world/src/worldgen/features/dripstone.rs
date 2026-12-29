//! Dripstone and similar rocks that hang from the ceiling of caves or stand on
//! their ground.

use std::f32::consts::{PI, TAU};

use serde::Deserialize;
use waterlemon_common::Direction;

use super::Site;
use super::area::{Area, HeightKind, Pos, above, add, below, step};
use super::blocks::{BlockSet, LAVA, State, TAGS, WATER, is_same};
use super::plants::{HORIZONTAL, with_water};
use crate::BlockState;
use crate::worldgen::random::WorldRandom;
use crate::worldgen::values::{FloatValue, IntValue, clamped_normal, cos, sin};

const DRIPSTONE: BlockState = BlockState::named("minecraft:dripstone_block");

/// The first blocks above and below an open space, if they are near enough
#[derive(Debug, Clone, Copy)]
pub struct Column {
    pub floor: Option<i32>,
    pub ceiling: Option<i32>,
}

impl Column {
    /// Looks up and down for blocks that are not `inside`. They only count if
    /// they are an `edge`. `None` if the start is not inside.
    pub fn find(
        area: &Area<'_>,
        start: Pos,
        range: i32,
        inside: impl Fn(BlockState) -> bool,
        edge: impl Fn(BlockState) -> bool,
    ) -> Option<Self> {
        if !inside(area.get(start)) {
            return None;
        }
        let find = |direction| {
            let mut pos = start;
            for _ in 1..range {
                if !inside(area.get(pos)) {
                    break;
                }
                pos = step(pos, direction, 1);
            }
            edge(area.get(pos)).then_some(pos[1])
        };
        Some(Self {
            floor: find(Direction::Down),
            ceiling: find(Direction::Up),
        })
    }

    /// The number of open blocks, if there is a floor and a ceiling
    fn height(self) -> Option<i32> {
        Some(self.ceiling? - self.floor? - 1)
    }
}

fn is_open(state: BlockState) -> bool {
    state.facts().is_air || is_same(state, WATER)
}

fn is_open_or_lava(state: BlockState) -> bool {
    is_open(state) || is_same(state, LAVA)
}

/// The blocks of a kind of rock
#[derive(Debug, Deserialize)]
struct Rock {
    base_block: State,
    pointed_block: State,
    /// Blocks that can turn to rock
    replaceable_blocks: BlockSet,
}

impl Rock {
    fn is_base(&self, state: BlockState) -> bool {
        is_same(state, self.base_block.0) || self.replaceable_blocks.contains(state)
    }

    fn place_base(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let can_replace = self.replaceable_blocks.contains(site.area.get(pos));
        if can_replace {
            site.area.set(pos, self.base_block.0);
        }
        can_replace
    }

    /// Lets a tip grow from the block behind the start.
    fn grow(
        &self,
        site: &mut Site<'_>,
        start: Pos,
        direction: Direction,
        height: i32,
        is_merged: bool,
    ) {
        if !self.is_base(site.area.get(step(start, direction, -1))) {
            return;
        }
        for index in 0..height {
            let thickness = match height - index {
                1 if is_merged => "tip_merge",
                1 => "tip",
                2 => "frustum",
                _ if index == 0 => "base",
                _ => "middle",
            };
            let state = self.pointed_block.0;
            let state = state.with("thickness", thickness).unwrap_or(state);
            let turned = state.with("vertical_direction", direction.name());
            let pos = step(start, direction, index);
            let state = with_water(&site.area, turned.unwrap_or(state), pos);
            site.area.set(pos, state);
        }
    }
}

/// A single tip
#[derive(Debug, Deserialize)]
pub struct Speleothem {
    #[serde(flatten)]
    rock: Rock,
}

const TALLER_CHANCE: f32 = 0.2;
/// The chances that rock spreads one, two and three blocks far
const SPREAD_CHANCES: [f32; 3] = [0.7, 0.5, 0.5];

impl Speleothem {
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let rock = &self.rock;
        let hangs = rock.is_base(site.area.get(above(pos)));
        let stands = rock.is_base(site.area.get(below(pos)));
        let direction = match (hangs, stands) {
            (true, true) if site.random.bool() => Direction::Down,
            (true, true) | (false, true) => Direction::Up,
            (true, false) => Direction::Down,
            (false, false) => return false,
        };
        self.spread(site, step(pos, direction, -1));
        let is_tall =
            site.random.float() < TALLER_CHANCE && is_open(site.area.get(step(pos, direction, 1)));
        rock.grow(site, pos, direction, if is_tall { 2 } else { 1 }, false);
        true
    }

    fn spread(&self, site: &mut Site<'_>, pos: Pos) {
        self.rock.place_base(site, pos);
        for side in HORIZONTAL {
            let mut pos = pos;
            for (distance, chance) in SPREAD_CHANCES.into_iter().enumerate() {
                if site.random.float() > chance {
                    break;
                }
                let side = if distance == 0 {
                    side
                } else {
                    random_side(&mut site.random)
                };
                pos = step(pos, side, 1);
                self.rock.place_base(site, pos);
            }
        }
    }
}

pub fn random_side(random: &mut WorldRandom) -> Direction {
    Direction::ALL[random.below(6) as usize]
}

/// Many tips close to each other, some of them in water
#[derive(Debug, Deserialize)]
pub struct SpeleothemCluster {
    #[serde(flatten)]
    rock: Rock,
    floor_to_ceiling_search_range: i32,
    height: IntValue,
    radius: IntValue,
    max_stalagmite_stalactite_height_diff: i32,
    height_deviation: i32,
    speleothem_block_layer_thickness: IntValue,
    density: FloatValue,
    wetness: FloatValue,
    chance_of_speleothem_at_max_distance_from_center: f32,
    max_distance_from_edge_affecting_chance_of_speleothem: i32,
    max_distance_from_center_affecting_height_bias: i32,
}

/// What the columns of a cluster have in common
#[derive(Debug, Clone, Copy)]
struct Cluster {
    height: i32,
    wetness: f32,
    density: f32,
}

impl SpeleothemCluster {
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        if !is_open(site.area.get(pos)) {
            return false;
        }
        let random = &mut site.random;
        let cluster = Cluster {
            height: self.height.sample(random),
            wetness: self.wetness.sample(random),
            density: self.density.sample(random),
        };
        let [radius_x, radius_z] = [(); 2].map(|()| self.radius.sample(random));
        for dx in -radius_x..=radius_x {
            for dz in -radius_z..=radius_z {
                let from_edge = (radius_x - dx.abs()).min(radius_z - dz.abs());
                let max = self.max_distance_from_edge_affecting_chance_of_speleothem;
                let share = (from_edge as f32 / max as f32).clamp(0.0, 1.0);
                let min_chance = self.chance_of_speleothem_at_max_distance_from_center;
                let chance = f64::from(min_chance + share * (1.0 - min_chance));
                self.place_column(site, pos, [dx, dz], cluster, chance);
            }
        }
        true
    }

    fn place_column(
        &self,
        site: &mut Site<'_>,
        center: Pos,
        offset: [i32; 2],
        cluster: Cluster,
        chance: f64,
    ) {
        let pos = add(center, [offset[0], 0, offset[1]]);
        let at = |y| [pos[0], y, pos[2]];
        let range = self.floor_to_ceiling_search_range;
        let is_edge = |state| !is_open(state);
        let Some(mut column) = Column::find(&site.area, pos, range, is_open, is_edge) else {
            return;
        };
        if column.floor.is_none() && column.ceiling.is_none() {
            return;
        }
        let wants_water = site.random.float() < cluster.wetness;
        if let Some(floor) = column.floor
            && wants_water
            && self.can_have_water(site, at(floor))
        {
            site.area.set(at(floor), WATER);
            column.floor = Some(floor - 1);
        }

        let mut hanging = 0;
        let wants_hanging = site.random.double() < chance;
        if let Some(ceiling) = column.ceiling
            && wants_hanging
            && !is_same(site.area.get(at(ceiling)), LAVA)
        {
            self.place_layer(site, at(ceiling), Direction::Up);
            let room = column.floor.map(|floor| ceiling - floor);
            let max = room.map_or(cluster.height, |room| room.min(cluster.height));
            hanging = self.tip_height(&mut site.random, offset, cluster.density, max);
        }
        let mut standing = 0;
        let wants_standing = site.random.double() < chance;
        if let Some(floor) = column.floor
            && wants_standing
            && !is_same(site.area.get(at(floor)), LAVA)
        {
            self.place_layer(site, at(floor), Direction::Down);
            standing = if column.ceiling.is_some() {
                let max = self.max_stalagmite_stalactite_height_diff;
                (hanging + site.random.between(-max, max)).max(0)
            } else {
                self.tip_height(&mut site.random, offset, cluster.density, cluster.height)
            };
        }
        if let (Some(floor), Some(ceiling)) = (column.floor, column.ceiling)
            && ceiling - hanging <= floor + standing
        {
            // They would overlap, so they meet somewhere between.
            let lowest = (ceiling - hanging).max(floor + 1);
            let highest = (floor + standing).min(ceiling - 1);
            let bottom = site.random.between(lowest, highest + 1);
            hanging = ceiling - bottom;
            standing = bottom - 1 - floor;
        }
        let is_merged = site.random.bool()
            && hanging > 0
            && standing > 0
            && column.height() == Some(hanging + standing);
        if let Some(ceiling) = column.ceiling {
            let start = at(ceiling - 1);
            self.rock
                .grow(site, start, Direction::Down, hanging, is_merged);
        }
        if let Some(floor) = column.floor {
            let start = at(floor + 1);
            self.rock
                .grow(site, start, Direction::Up, standing, is_merged);
        }
    }

    fn place_layer(&self, site: &mut Site<'_>, start: Pos, direction: Direction) {
        let thickness = self
            .speleothem_block_layer_thickness
            .sample(&mut site.random);
        for distance in 0..thickness {
            if !self.rock.place_base(site, step(start, direction, distance)) {
                return;
            }
        }
    }

    fn tip_height(
        &self,
        random: &mut WorldRandom,
        offset: [i32; 2],
        density: f32,
        max: i32,
    ) -> i32 {
        if random.float() > density {
            return 0;
        }
        let distance = f64::from(offset[0].abs() + offset[1].abs());
        let max_distance = f64::from(self.max_distance_from_center_affecting_height_bias);
        let share = (distance / max_distance).clamp(0.0, 1.0);
        let middle = f64::from(max) / 2.0;
        let mean = (middle + share * (0.0 - middle)) as f32;
        let deviation = self.height_deviation as f32;
        clamped_normal(random, [mean, deviation], [0.0, max as f32]) as i32
    }

    fn can_have_water(&self, site: &Site<'_>, pos: Pos) -> bool {
        let area = &site.area;
        let state = area.get(pos);
        let is_unsuitable = [WATER, self.rock.base_block.0, self.rock.pointed_block.0]
            .iter()
            .any(|other| is_same(state, *other));
        let holds_water = |side| {
            let state = area.get(step(pos, side, 1));
            TAGS.base_stone_overworld.contains(state) || state.facts().water > 0
        };
        !is_unsuitable
            && area.get(above(pos)).facts().water == 0
            && HORIZONTAL
                .into_iter()
                .chain([Direction::Down])
                .all(holds_water)
    }
}

/// Thick columns that can be bent by wind
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LargeDripstone {
    replaceable_blocks: BlockSet,
    column_radius: IntValue,
    height_scale: FloatValue,
    max_column_radius_to_cave_height_ratio: f32,
    stalactite_bluntness: FloatValue,
    stalagmite_bluntness: FloatValue,
    wind_speed: FloatValue,
    min_radius_for_wind: i32,
    min_bluntness_for_wind: f32,
}

const LARGE_SEARCH_RANGE: i32 = 30;

/// Moves blocks to the side, more with a greater distance to a layer.
#[derive(Debug)]
struct Wind {
    layer: i32,
    speed: [f64; 2],
    max_offset: i32,
}

impl Wind {
    fn bend(&self, pos: Pos) -> Pos {
        let distance = f64::from(self.layer - pos[1]);
        let [dx, dz] = self.speed.map(|speed| {
            let offset = (speed * distance).floor() as i32;
            offset.clamp(-self.max_offset, self.max_offset)
        });
        add(pos, [dx, 0, dz])
    }
}

#[derive(Debug)]
struct Cone {
    root: Pos,
    points_up: bool,
    radius: i32,
    bluntness: f64,
    scale: f64,
}

impl LargeDripstone {
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let is_edge = |state| {
            is_same(state, DRIPSTONE)
                || self.replaceable_blocks.contains(state)
                || is_same(state, LAVA)
        };
        let column = Column::find(&site.area, pos, LARGE_SEARCH_RANGE, is_open, is_edge);
        let Some(Column {
            floor: Some(floor),
            ceiling: Some(ceiling),
        }) = column
        else {
            return false;
        };
        let height = ceiling - floor - 1;
        if height < 4 {
            return false;
        }
        let max_radius = (height as f32 * self.max_column_radius_to_cave_height_ratio) as i32;
        let [min, max] = self.column_radius.range();
        let radius = site.random.between(min, max_radius.clamp(min, max));
        let random = &mut site.random;
        let mut cone = |y: i32, points_up: bool, bluntness: &FloatValue| Cone {
            root: [pos[0], y, pos[2]],
            points_up,
            radius,
            bluntness: bluntness.sample(random).into(),
            scale: self.height_scale.sample(random).into(),
        };
        let mut hanging = cone(ceiling - 1, false, &self.stalactite_bluntness);
        let mut standing = cone(floor + 1, true, &self.stalagmite_bluntness);
        let min_bluntness = f64::from(self.min_bluntness_for_wind);
        let has_wind = radius >= self.min_radius_for_wind
            && hanging.bluntness >= min_bluntness
            && standing.bluntness >= min_bluntness;
        let mut wind = Wind {
            layer: pos[1],
            speed: [0.0; 2],
            max_offset: 16 - radius,
        };
        if has_wind {
            let speed = self.wind_speed.sample(&mut site.random);
            let angle = site.random.float() * PI;
            wind.speed = [cos(angle), sin(angle)].map(|part| f64::from(part * speed));
        }
        let cones = [&mut hanging, &mut standing];
        let are_held = cones.map(|cone| cone.find_root(&site.area, &wind));
        for (cone, is_held) in [&hanging, &standing].into_iter().zip(are_held) {
            if is_held {
                cone.place(site, &wind);
            }
        }
        true
    }
}

impl Cone {
    fn height(&self, distance: f32) -> i32 {
        const CUTOFF: f64 = 0.384;
        let radius = f64::from(self.radius);
        let share = f64::from(distance).max(self.bluntness) / radius * CUTOFF;
        let height = 0.75 * share.powf(4.0 / 3.0) - share.powf(2.0 / 3.0) - 1.0 / 3.0 * share.ln();
        ((self.scale * height).max(0.0) / CUTOFF * radius) as i32
    }

    /// Moves the cone back until its root is inside of stone. It gets thinner if
    /// that is not possible.
    fn find_root(&mut self, area: &Area<'_>, wind: &Wind) -> bool {
        let back = if self.points_up {
            Direction::Down
        } else {
            Direction::Up
        };
        while self.radius > 1 {
            for distance in 0..self.height(0.0).min(10) {
                let root = step(self.root, back, distance);
                if is_same(area.get(root), LAVA) {
                    return false;
                }
                if self.is_inside_stone(area, wind.bend(root)) {
                    self.root = root;
                    return true;
                }
            }
            self.radius /= 2;
        }
        false
    }

    fn is_inside_stone(&self, area: &Area<'_>, center: Pos) -> bool {
        if is_open_or_lava(area.get(center)) {
            return false;
        }
        let radius = self.radius as f32;
        let mut angle = 0.0;
        while angle < TAU {
            let offset = [cos(angle), sin(angle)].map(|part| (part * radius) as i32);
            if is_open_or_lava(area.get(add(center, [offset[0], 0, offset[1]]))) {
                return false;
            }
            angle += 6.0 / radius;
        }
        true
    }

    fn place(&self, site: &mut Site<'_>, wind: &Wind) {
        for dx in -self.radius..=self.radius {
            for dz in -self.radius..=self.radius {
                let distance = ((dx * dx + dz * dz) as f32).sqrt();
                if distance > self.radius as f32 {
                    continue;
                }
                let mut height = self.height(distance);
                if height <= 0 {
                    continue;
                }
                if f64::from(site.random.float()) < 0.2 {
                    let share = site.random.float() * (1.0 - 0.8) + 0.8;
                    height = (height as f32 * share) as i32;
                }
                let start = add(self.root, [dx, 0, dz]);
                self.place_line(site, start, height, wind);
            }
        }
    }

    fn place_line(&self, site: &mut Site<'_>, start: Pos, height: i32, wind: &Wind) {
        let [x, y, z] = start;
        let (direction, max_y) = if self.points_up {
            let ground = HeightKind::WorldSurfaceWg;
            (1, site.area.height(ground, x, z))
        } else {
            (-1, i32::MAX)
        };
        let mut was_open = false;
        for y in (0..height).map(|distance| y + distance * direction) {
            if y >= max_y {
                return;
            }
            let pos = wind.bend([x, y, z]);
            let state = site.area.get(pos);
            if is_open_or_lava(state) {
                was_open = true;
                site.area.set(pos, DRIPSTONE);
            } else if was_open && TAGS.base_stone_overworld.contains(state) {
                return;
            }
        }
    }
}
