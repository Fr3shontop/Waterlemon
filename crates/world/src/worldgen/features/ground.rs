//! Features that change the ground: ores, disks, lakes, ice and rocks.

use std::f32::consts::PI;

use serde::Deserialize;
use waterlemon_common::Direction;

use super::Site;
use super::area::{Area, HeightKind, Pos, above, add, below, step};
use super::blocks::{BlockSet, LAVA, Side, State, TAGS, WATER, covers, is_same};
use super::dripstone::Column;
use super::plants::HORIZONTAL;
use super::predicate::Predicate;
use super::provider::StateProvider;
use crate::BlockState;
use crate::worldgen::values::{IntValue, sin};

const ICE: BlockState = BlockState::named("minecraft:ice");
const PACKED_ICE: BlockState = BlockState::named("minecraft:packed_ice");
const BLUE_ICE: BlockState = BlockState::named("minecraft:blue_ice");
const SNOW: BlockState = BlockState::named("minecraft:snow");

/// A line of overlapping balls of ore
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ore {
    size: i32,
    /// How often ore is left out that would touch air
    discard_chance_on_air_exposure: f32,
    targets: Vec<OreTarget>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OreTarget {
    state: State,
    target: OreRule,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "predicate_type", rename_all = "snake_case", deny_unknown_fields)]
enum OreRule {
    TagMatch {
        #[serde(deserialize_with = "BlockSet::read_tag")]
        tag: BlockSet,
    },
    HeightMatch {
        min_inclusive: i32,
        max_inclusive: i32,
    },
    AnyOf {
        rules: Vec<OreRule>,
    },
    AllOf {
        rules: Vec<OreRule>,
    },
    Not {
        rule: Box<OreRule>,
    },
}

impl OreRule {
    fn test(&self, state: BlockState, y: i32) -> bool {
        match self {
            Self::TagMatch { tag } => tag.contains(state),
            Self::HeightMatch {
                min_inclusive,
                max_inclusive,
            } => (*min_inclusive..=*max_inclusive).contains(&y),
            Self::AnyOf { rules } => rules.iter().any(|rule| rule.test(state, y)),
            Self::AllOf { rules } => rules.iter().all(|rule| rule.test(state, y)),
            Self::Not { rule } => !rule.test(state, y),
        }
    }
}

/// A ball with its center and its radius. Those inside of others have none.
#[derive(Debug, Clone, Copy)]
struct Ball {
    center: [f64; 3],
    radius: f64,
}

impl Ore {
    pub fn place(&self, site: &mut Site<'_>, [x, y, z]: Pos) -> bool {
        let angle = f64::from(site.random.float() * PI);
        let size = self.size as f32;
        let spread = size / 8.0;
        let radius = ((size / 16.0 * 2.0 + 1.0) / 2.0).ceil() as i32;
        let ends = |middle: i32, offset: f64| {
            let offset = offset * f64::from(spread);
            [f64::from(middle) + offset, f64::from(middle) - offset]
        };
        let ends_x = ends(x, angle.sin());
        let ends_z = ends(z, angle.cos());
        let ends_y = [(); 2].map(|()| f64::from(y + site.random.below(3) - 2));

        let reach = spread.ceil() as i32 + radius;
        let start = [x - reach, y - 2 - radius, z - reach];
        let [width, height] = [2 * reach, 2 * (2 + radius)];
        let is_below_ground = (0..=width).any(|dx| {
            let mut columns = 0..=width;
            columns.any(|dz| {
                let ground = HeightKind::OceanFloorWg;
                start[1] <= site.area.height(ground, start[0] + dx, start[2] + dz)
            })
        });
        if !is_below_ground {
            return false;
        }
        let balls = self.balls(site, [ends_x, ends_y, ends_z]);
        self.fill(site, &balls, start, [width, height])
    }

    fn balls(&self, site: &mut Site<'_>, ends: [[f64; 2]; 3]) -> Vec<Ball> {
        let balls = (0..self.size).map(|index| {
            let share = index as f32 / self.size as f32;
            let strength = site.random.double() * f64::from(self.size) / 16.0;
            Ball {
                center: ends.map(|[from, to]| from + f64::from(share) * (to - from)),
                radius: (f64::from(sin(PI * share) + 1.0) * strength + 1.0) / 2.0,
            }
        });
        let mut balls = balls.collect::<Vec<_>>();
        for first in 0..balls.len() {
            for second in first + 1..balls.len() {
                let [a, b] = [balls[first], balls[second]];
                if a.radius <= 0.0 {
                    break;
                }
                if b.radius <= 0.0 {
                    continue;
                }
                let [dx, dy, dz] = [0, 1, 2].map(|axis| a.center[axis] - b.center[axis]);
                let difference = a.radius - b.radius;
                if difference * difference > dx * dx + dy * dy + dz * dz {
                    let inner = if difference > 0.0 { second } else { first };
                    balls[inner].radius = -1.0;
                }
            }
        }
        balls
    }

    fn fill(
        &self,
        site: &mut Site<'_>,
        balls: &[Ball],
        start: Pos,
        [width, height]: [i32; 2],
    ) -> bool {
        let mut has_placed = false;
        // Blocks at the end of a row share the number of the next row.
        let size = (width + height * width + width * width * height) as usize + 1;
        let mut seen = vec![0_u64; size.div_ceil(64)];
        for Ball { center, radius } in balls.iter().filter(|ball| ball.radius >= 0.0) {
            let ranges = [0, 1, 2].map(|axis| {
                let min = ((center[axis] - radius).floor() as i32).max(start[axis]);
                let max = ((center[axis] + radius).floor() as i32).max(min);
                min..=max
            });
            let square = |axis: usize, at: i32| {
                let distance = (f64::from(at) + 0.5 - center[axis]) / radius;
                distance * distance
            };
            let [range_x, range_y, range_z] = ranges;
            for x in range_x {
                let distance_x = square(0, x);
                if distance_x >= 1.0 {
                    continue;
                }
                for y in range_y.clone() {
                    let distance_xy = distance_x + square(1, y);
                    if distance_xy >= 1.0 {
                        continue;
                    }
                    for z in range_z.clone() {
                        let is_inside = distance_xy + square(2, z) < 1.0;
                        if !is_inside || !site.area.is_in_height(y) {
                            continue;
                        }
                        let [dx, dy, dz] = [x - start[0], y - start[1], z - start[2]];
                        let index = (dx + dy * width + dz * width * height) as usize;
                        let bit = 1 << (index % 64);
                        if seen[index / 64] & bit == 0 {
                            seen[index / 64] |= bit;
                            has_placed |= self.replace(site, [x, y, z]);
                        }
                    }
                }
            }
        }
        has_placed
    }

    fn replace(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let old = site.area.get(pos);
        for target in &self.targets {
            if !target.target.test(old, pos[1]) {
                continue;
            }
            let chance = self.discard_chance_on_air_exposure;
            let is_always_kept = chance <= 0.0 || (chance < 1.0 && site.random.float() >= chance);
            let mut sides = Direction::ALL.into_iter();
            if is_always_kept || !sides.any(|side| site.area.is_air(step(pos, side, 1))) {
                site.area.set(pos, target.state.0);
                return true;
            }
        }
        false
    }
}

/// Replaces the ground in a circle.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Disk {
    state_provider: StateProvider,
    target: Predicate,
    radius: IntValue,
    half_height: i32,
}

impl Disk {
    pub fn place(&self, site: &mut Site<'_>, [x, y, z]: Pos) -> bool {
        let radius = self.radius.sample(&mut site.random);
        let mut has_placed = false;
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dz * dz > radius * radius {
                    continue;
                }
                let mut has_placed_above = false;
                for dy in (-self.half_height..=self.half_height).rev() {
                    let pos = [x + dx, y + dy, z + dz];
                    if !self.target.test(&site.area, pos) {
                        has_placed_above = false;
                        continue;
                    }
                    if let Some(state) = self.state_provider.choose(site, pos) {
                        site.area.set(pos, state);
                        if !has_placed_above {
                            site.check_above_later(pos);
                        }
                        has_placed_above = true;
                        has_placed = true;
                    }
                }
            }
        }
        has_placed
    }
}

/// Water or lava that comes out of a wall
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spring {
    state: String,
    valid_blocks: BlockSet,
}

/// How many solid blocks and how many openings have to be around a spring
const SPRING_SIDES: [usize; 2] = [4, 1];

impl Spring {
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let area = &site.area;
        let is_valid = |pos| self.valid_blocks.contains(area.get(pos));
        let old = area.get(pos);
        let can_replace = old.facts().is_air || self.valid_blocks.contains(old);
        if !is_valid(above(pos)) || !is_valid(below(pos)) || !can_replace {
            return false;
        }
        let sides = HORIZONTAL.into_iter().chain([Direction::Down]);
        let sides = sides.map(|side| step(pos, side, 1)).collect::<Vec<_>>();
        let solid = sides.iter().filter(|side| is_valid(**side)).count();
        let open = sides.iter().filter(|side| area.is_air(**side)).count();
        if [solid, open] != SPRING_SIDES {
            return false;
        }
        let is_lava = self.state.starts_with("lava");
        site.area.set(pos, if is_lava { LAVA } else { WATER });
        site.area.check_later(pos);
        true
    }
}

/// A pond, below the ground or on it
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lake {
    fluid: StateProvider,
    barrier: StateProvider,
    can_place_feature: Predicate,
    can_replace_with_air_or_fluid: Predicate,
    can_replace_with_barrier: Predicate,
}

/// The blocks of a lake: 16 x 8 x 16
#[derive(Debug)]
struct Hollow([bool; 2048]);

impl Hollow {
    fn index([x, y, z]: Pos) -> Option<usize> {
        let is_inside = (0..16).contains(&x) && (0..8).contains(&y) && (0..16).contains(&z);
        is_inside.then_some(((x * 16 + z) * 8 + y) as usize)
    }

    fn contains(&self, pos: Pos) -> bool {
        Self::index(pos).is_some_and(|index| self.0[index])
    }

    fn is_wall(&self, pos: Pos) -> bool {
        let mut sides = Direction::ALL.into_iter();
        !self.contains(pos) && sides.any(|side| self.contains(step(pos, side, 1)))
    }

    fn positions() -> impl Iterator<Item = Pos> {
        let columns = (0..16).flat_map(|x| (0..16).map(move |z| [x, z]));
        columns.flat_map(|[x, z]| (0..8).map(move |y| [x, y, z]))
    }
}

/// Everything above it in a lake is air.
const LAKE_SURFACE: i32 = 4;

impl Lake {
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        if pos[1] <= site.world.layers.bottom + LAKE_SURFACE {
            return false;
        }
        let start = add(pos, [-8, -4, -8]);
        let hollow = Self::hollow(site);
        let fluid = self.fluid.state(site, start);

        for offset in Hollow::positions().filter(|pos| hollow.is_wall(*pos)) {
            let pos = add(start, offset);
            let state = site.area.get(pos);
            let is_open = if offset[1] >= LAKE_SURFACE {
                is_same(state, WATER) || is_same(state, LAVA)
            } else {
                !state.facts().is_solid && state != fluid
            };
            if is_open || !self.can_place_feature.test(&site.area, pos) {
                return false;
            }
        }
        for offset in Hollow::positions().filter(|pos| hollow.contains(*pos)) {
            let pos = add(start, offset);
            if !self.can_replace_with_air_or_fluid.test(&site.area, pos) {
                continue;
            }
            if offset[1] >= LAKE_SURFACE {
                site.area.set(pos, BlockState::named("minecraft:cave_air"));
                site.check_above_later(pos);
            } else {
                site.area.set(pos, fluid);
            }
        }
        let barrier = self.barrier.state(site, start);
        if !barrier.facts().is_air {
            for offset in Hollow::positions().filter(|pos| hollow.is_wall(*pos)) {
                if offset[1] >= LAKE_SURFACE && site.random.below(2) == 0 {
                    continue;
                }
                let pos = add(start, offset);
                if site.area.get(pos).facts().is_solid
                    && self.can_replace_with_barrier.test(&site.area, pos)
                {
                    site.area.set(pos, barrier);
                    site.check_above_later(pos);
                }
            }
        }
        if fluid.facts().water > 0 {
            for x in 0..16 {
                for z in 0..16 {
                    let pos = add(start, [x, LAKE_SURFACE, z]);
                    if freezes(site, pos)
                        && self.can_replace_with_air_or_fluid.test(&site.area, pos)
                    {
                        site.area.set(pos, ICE);
                    }
                }
            }
        }
        true
    }

    fn hollow(site: &mut Site<'_>) -> Hollow {
        let random = &mut site.random;
        let mut hollow = Hollow([false; 2048]);
        for _ in 0..random.below(4) + 4 {
            let [width, height, length] = [(6.0, 3.0), (4.0, 2.0), (6.0, 3.0)]
                .map(|(spread, min)| random.double() * spread + min);
            let mut middle = |space: f64, border: f64, size: f64| {
                random.double() * (space - size - border * 2.0) + border + size / 2.0
            };
            let center = [
                middle(16.0, 1.0, width),
                middle(8.0, 2.0, height),
                middle(16.0, 1.0, length),
            ];
            let radius = [width, height, length].map(|size| size / 2.0);
            for pos in Hollow::positions() {
                let is_border = [0, 2].iter().any(|axis| [0, 15].contains(&pos[*axis]))
                    || [0, 7].contains(&pos[1]);
                let [x, y, z] =
                    [0, 1, 2].map(|axis| (f64::from(pos[axis]) - center[axis]) / radius[axis]);
                if !is_border
                    && x * x + y * y + z * z < 1.0
                    && let Some(index) = Hollow::index(pos)
                {
                    hollow.0[index] = true;
                }
            }
        }
        hollow
    }
}

/// Magma in the ground below water
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnderwaterMagma {
    floor_search_range: i32,
    placement_radius_around_floor: i32,
    placement_probability_per_valid_position: f32,
}

impl UnderwaterMagma {
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let is_water = |state| is_same(state, WATER);
        let range = self.floor_search_range;
        let column = Column::find(&site.area, pos, range, is_water, |state| !is_water(state));
        let Some(floor) = column.and_then(|column| column.floor) else {
            return false;
        };
        let radius = self.placement_radius_around_floor;
        let mut has_placed = false;
        for offset in cube([-radius; 3], [radius; 3]) {
            let pos = add([pos[0], floor, pos[2]], offset);
            let is_chosen = site.random.float() < self.placement_probability_per_valid_position;
            if is_chosen && Self::can_replace(&site.area, pos) {
                site.area
                    .set(pos, BlockState::named("minecraft:magma_block"));
                has_placed = true;
            }
        }
        has_placed
    }

    /// Only the top of the magma can be open.
    fn can_replace(area: &Area<'_>, pos: Pos) -> bool {
        let state = area.get(pos);
        let mut sides = HORIZONTAL.into_iter().chain([Direction::Down]);
        !state.facts().is_air
            && !is_same(state, WATER)
            && sides.all(|side| covers(area.get(step(pos, side, 1)), side.opposite()))
    }
}

/// A column with several kinds of blocks, e.g. a cactus with a flower
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockColumn {
    layers: Vec<ColumnLayer>,
    direction: Side,
    allowed_placement: Predicate,
    /// Whether the first layers get shorter if there is not enough room.
    prioritize_tip: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ColumnLayer {
    height: IntValue,
    provider: StateProvider,
}

impl BlockColumn {
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let random = &mut site.random;
        let heights = self.layers.iter().map(|layer| layer.height.sample(random));
        let mut heights = heights.collect::<Vec<_>>();
        let total = heights.iter().sum::<i32>();
        if total == 0 {
            return false;
        }
        let is_free = |count: &i32| {
            let next = step(pos, self.direction.0, count + 1);
            self.allowed_placement.test(&site.area, next)
        };
        let mut missing = (0..total)
            .find(|count| !is_free(count))
            .map_or(0, |free| total - free);
        let mut shorten = |height: &mut i32| {
            let removed = missing.min(*height);
            missing -= removed;
            *height -= removed;
        };
        if self.prioritize_tip {
            heights.iter_mut().for_each(&mut shorten);
        } else {
            heights.iter_mut().rev().for_each(&mut shorten);
        }
        let mut pos = pos;
        for (layer, height) in self.layers.iter().zip(heights) {
            for _ in 0..height {
                let state = layer.provider.state(site, pos);
                site.area.set(pos, state);
                pos = step(pos, self.direction.0, 1);
            }
        }
        true
    }
}

/// Three heaps of the same block, e.g. mossy cobblestone in a taiga
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockBlob {
    state: State,
    can_place_on: Predicate,
}

impl BlockBlob {
    pub fn place(&self, site: &mut Site<'_>, mut pos: Pos) -> bool {
        let lowest = site.world.layers.bottom + 3;
        while pos[1] > lowest && !self.can_place_on.test(&site.area, below(pos)) {
            pos = below(pos);
        }
        if pos[1] <= lowest {
            return false;
        }
        for _ in 0..3 {
            let [x, y, z] = [(); 3].map(|()| site.random.below(2));
            let radius = (x + y + z) as f32 * 0.333 + 0.5;
            for offset in cube([-x, -y, -z], [x, y, z]) {
                let distance = offset.iter().map(|value| value * value).sum::<i32>();
                if f64::from(distance) <= f64::from(radius * radius) {
                    site.area.set(add(pos, offset), self.state.0);
                }
            }
            let [x, y, z] = [(); 3].map(|()| site.random.below(2));
            pos = add(pos, [x - 1, -y, z - 1]);
        }
        true
    }
}

/// All offsets between two corners: first along x, then the next y, then the
/// next z
pub fn cube([x1, y1, z1]: Pos, [x2, y2, z2]: Pos) -> impl Iterator<Item = Pos> {
    let rows = (z1..=z2).flat_map(move |z| (y1..=y2).map(move |y| [y, z]));
    rows.flat_map(move |[y, z]| (x1..=x2).map(move |x| [x, y, z]))
}

/// A tall spike of ice
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spike {
    state: State,
    can_place_on: Predicate,
    can_replace: Predicate,
}

/// The foot of a spike does not go below this layer.
const SPIKE_BOTTOM: i32 = 50;

impl Spike {
    pub fn place(&self, site: &mut Site<'_>, mut pos: Pos) -> bool {
        while site.area.is_air(pos) && pos[1] > site.world.layers.bottom + 2 {
            pos = below(pos);
        }
        if !self.can_place_on.test(&site.area, pos) {
            return false;
        }
        pos[1] += site.random.below(4);
        let height = site.random.below(4) + 7;
        let width = height / 4 + site.random.below(2);
        if width > 1 && site.random.below(60) == 0 {
            pos[1] += 10 + site.random.below(30);
        }
        for dy in 0..height {
            let scale = (1.0 - dy as f32 / height as f32) * width as f32;
            let radius = scale.ceil() as i32;
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    let [x, z] = [dx, dz].map(|value: i32| value.abs() as f32 - 0.25);
                    let is_outside = (dx != 0 || dz != 0) && x * x + z * z > scale * scale;
                    let is_edge = dx.abs() == radius || dz.abs() == radius;
                    if is_outside || (is_edge && site.random.float() > 0.75) {
                        continue;
                    }
                    self.replace(site, add(pos, [dx, dy, dz]));
                    if dy != 0 && radius > 1 {
                        self.replace(site, add(pos, [dx, -dy, dz]));
                    }
                }
            }
        }
        let foot = (width - 1).clamp(0, 1);
        for dx in -foot..=foot {
            for dz in -foot..=foot {
                let mut pos = add(pos, [dx, -1, dz]);
                let is_corner = dx != 0 && dz != 0;
                let mut run = if is_corner { site.random.below(5) } else { 50 };
                while pos[1] > SPIKE_BOTTOM {
                    let is_done = site.area.get(pos) == self.state.0;
                    if !is_done && !self.can_replace(site, pos) {
                        break;
                    }
                    site.area.set(pos, self.state.0);
                    pos = below(pos);
                    run -= 1;
                    if run <= 0 {
                        pos[1] -= site.random.below(5) + 1;
                        run = site.random.below(5);
                    }
                }
            }
        }
        true
    }

    fn can_replace(&self, site: &Site<'_>, pos: Pos) -> bool {
        site.area.is_air(pos) || self.can_replace.test(&site.area, pos)
    }

    fn replace(&self, site: &mut Site<'_>, pos: Pos) {
        if self.can_replace(site, pos) {
            site.area.set(pos, self.state.0);
        }
    }
}

/// Blue ice that grows from packed ice below the sea
pub fn place_blue_ice(site: &mut Site<'_>, pos: Pos) -> bool {
    let area = &site.area;
    let is_wet = is_same(area.get(pos), WATER) || is_same(area.get(below(pos)), WATER);
    let mut sides = Direction::ALL[1..].iter();
    let touches_ice = sides.any(|side| is_same(area.get(step(pos, *side, 1)), PACKED_ICE));
    if pos[1] > site.world.sea_level - 1 || !is_wet || !touches_ice {
        return false;
    }
    site.area.set(pos, BLUE_ICE);
    for _ in 0..200 {
        let random = &mut site.random;
        let y = random.below(5) - random.below(6);
        let reach = if y < 2 { 3 + y / 2 } else { 3 };
        if reach < 1 {
            continue;
        }
        let x = random.below(reach) - random.below(reach);
        let z = random.below(reach) - random.below(reach);
        let pos = add(pos, [x, y, z]);
        let old = site.area.get(pos);
        let can_freeze = old.facts().is_air
            || [WATER, PACKED_ICE, ICE]
                .iter()
                .any(|ice| is_same(old, *ice));
        let touches_ice = |side: Direction| is_same(site.area.get(step(pos, side, 1)), BLUE_ICE);
        if can_freeze && Direction::ALL.into_iter().any(touches_ice) {
            site.area.set(pos, BLUE_ICE);
        }
    }
    true
}

/// Whether still water at the place turns to ice.
fn freezes(site: &Site<'_>, pos: Pos) -> bool {
    site.is_cold(pos) && site.area.get(pos) == WATER
}

fn can_have_snow(site: &Site<'_>, pos: Pos) -> bool {
    let state = site.area.get(pos);
    let is_free = state.facts().is_air || is_same(state, SNOW);
    if !is_free || !site.area.is_in_height(pos[1]) {
        return false;
    }
    let ground = site.area.get(below(pos));
    if TAGS.cannot_support_snow_layer.contains(ground) {
        return false;
    }
    TAGS.support_override_snow_layer.contains(ground)
        || ground.has_full_face(Direction::Up)
        || (is_same(ground, SNOW) && ground.property("layers") == Some("8"))
}

/// Puts snow and ice on the whole chunk where it is cold.
pub fn freeze_surface(site: &mut Site<'_>, [x, _, z]: Pos) -> bool {
    for x in x..x + 16 {
        for z in z..z + 16 {
            let y = site.area.height(HeightKind::MotionBlocking, x, z);
            let pos = [x, y, z];
            if freezes_at(site, pos, below(pos)) {
                site.area.set(below(pos), ICE);
            }
            if site.has_snowfall(pos) && can_have_snow(site, pos) {
                site.area.set(pos, SNOW);
                let ground = site.area.get(below(pos));
                if let Some(ground) = ground.with("snowy", "true") {
                    site.area.set(below(pos), ground);
                }
            }
        }
    }
    true
}

/// Like `freezes`, but with the biome of another place
fn freezes_at(site: &Site<'_>, biome_at: Pos, pos: Pos) -> bool {
    let biome = site.biome(biome_at);
    biome.is_cold(pos, site.world.sea_level) && site.area.get(pos) == WATER
}

/// A single vine at the first wall
pub fn place_vine(site: &mut Site<'_>, pos: Pos) -> bool {
    if !site.area.is_air(pos) {
        return false;
    }
    let sides = Direction::ALL[1..].iter();
    let mut walls = sides.filter(|side| super::plants::can_attach(&site.area, pos, **side));
    let vine = walls
        .next()
        .and_then(|side| BlockState::named("minecraft:vine").with(side.name(), "true"));
    if let Some(vine) = vine {
        site.area.set(pos, vine);
    }
    vine.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cube_goes_along_x_first() {
        let positions = cube([0, 0, 0], [1, 1, 0]).collect::<Vec<_>>();
        assert_eq!(positions, [[0, 0, 0], [1, 0, 0], [0, 1, 0], [1, 1, 0]]);
    }

    #[test]
    fn walls_are_next_to_the_hollow() {
        let mut hollow = Hollow([false; 2048]);
        let middle = [5, 3, 7];
        hollow.0[Hollow::index(middle).unwrap_or(0)] = true;
        assert!(!hollow.is_wall(middle));
        assert_eq!(
            Hollow::positions()
                .filter(|pos| hollow.is_wall(*pos))
                .count(),
            6
        );
    }
}
