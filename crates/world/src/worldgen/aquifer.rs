//! Decides where water, lava and air are in caves.
//!
//! Points lie scattered in the ground, and every one has a fluid with a level
//! of its own. The nearest point decides about a block. Rock separates two
//! points with different levels.

use std::collections::HashMap;

use super::density::{FunctionId, Sampler};
use super::random::PositionalRandom;
use super::volume::Volume;

/// Below this layer all caves are filled with lava.
const LAVA_LEVEL: i32 = -54;
/// The level of points without a fluid
const DRY: i32 = -32_512;
/// The distance between the cells that contain one point each
const SPACING: [i32; 3] = [16, 12, 16];
/// The points lie in this part of a cell.
const RANGE: [i32; 3] = [10, 9, 10];
/// A block belongs to the cell of the block at this distance.
const OFFSET: [i32; 3] = [-5, 1, -5];
/// The fluid does not reach the surface of the terrain by this distance.
const SURFACE_MARGIN: i32 = 8;
/// Fluids move when the nearest points are more similar than this.
const FLOWING_SIMILARITY: f64 = 1.0 - 44.0 / 25.0;
/// The surface is checked at these distances in chunks from a point.
#[rustfmt::skip]
const SURROUNDINGS: [[i32; 2]; 13] = [
    [0, 0], [-2, -1], [-1, -1], [0, -1], [1, -1], [-3, 0], [-2, 0],
    [-1, 0], [1, 0], [-2, 1], [-1, 1], [0, 1], [1, 1],
];

/// The functions of the data that aquifers use
#[derive(Debug, Clone, Copy)]
pub struct AquiferFunctions {
    pub barrier: FunctionId,
    pub floodedness: FunctionId,
    pub spread: FunctionId,
    pub lava: FunctionId,
    pub exclusion: FunctionId,
    pub surface_level: FunctionId,
}

/// What fills a block that is not solid
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fluid {
    Air,
    Water,
    Lava,
}

/// A block that is not solid
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Filling {
    pub fluid: Fluid,
    /// Whether the fluid moves as soon as the chunk is used
    pub flows: bool,
}

/// A fluid with its level. The block at the level is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Level {
    y: i32,
    fluid: Fluid,
}

impl Level {
    fn at(self, y: i32) -> Fluid {
        if y < self.y { self.fluid } else { Fluid::Air }
    }
}

/// The fluids in and around a chunk
#[derive(Debug)]
pub struct Aquifer {
    functions: AquiferFunctions,
    random: PositionalRandom,
    sea_level: i32,
    /// The first cell and the number of cells
    min: [i32; 3],
    size: [usize; 3],
    points: Vec<Option<[i32; 3]>>,
    levels: Vec<Option<Level>>,
    /// Heights of the terrain at every fourth block
    surface_levels: HashMap<[i32; 2], i32>,
    /// Above this layer there is only the sea.
    top: i32,
}

/// The cell to which a coordinate belongs
fn cell(axis: usize, block: i32) -> i32 {
    (block + OFFSET[axis]).div_euclid(SPACING[axis])
}

fn similarity(nearer: i32, farther: i32) -> f64 {
    1.0 - f64::from(farther - nearer) / 25.0
}

impl Aquifer {
    /// The volume contains all blocks that will be asked for.
    pub fn new(
        functions: AquiferFunctions,
        random: PositionalRandom,
        sea_level: i32,
        volume: &Volume,
        sampler: &mut Sampler,
    ) -> Self {
        let axes = [0, 1, 2];
        let lowest = [0, -1, 0];
        let min = axes.map(|axis| cell(axis, volume.min[axis]) + lowest[axis]);
        let max = axes.map(|axis| {
            let last = volume.min[axis] + (volume.size[axis] as i32 - 1) * volume.step[axis];
            cell(axis, last) + 1
        });
        let size = axes.map(|axis| (max[axis] - min[axis] + 1) as usize);
        let count = size.iter().product();
        let mut aquifer = Self {
            functions,
            random,
            sea_level,
            min,
            size,
            points: vec![None; count],
            levels: vec![None; count],
            surface_levels: HashMap::new(),
            top: 0,
        };
        let surface = aquifer.highest_surface(sampler, max) + SURFACE_MARGIN;
        let cell = (surface + SPACING[1]).div_euclid(SPACING[1]) + 1;
        aquifer.top = cell * SPACING[1] + SPACING[1] - 2;
        aquifer
    }

    /// Calculates the height of the terrain in all cells.
    fn highest_surface(&mut self, sampler: &mut Sampler, max: [i32; 3]) -> i32 {
        let first = |axis: usize| self.min[axis] * SPACING[axis];
        let last = |axis: usize| max[axis] * SPACING[axis] + RANGE[axis] - 1;
        let size = |axis| (last(axis) >> 2) - (first(axis) >> 2) + 1;
        let volume = Volume {
            size: [size(0) as usize, 1, size(2) as usize],
            min: [first(0), 0, first(2)],
            step: [4, 1, 4],
        };
        let values = sampler.volume(self.functions.surface_level, &volume);
        let mut highest = i32::MIN;
        for (place, value) in volume.columns().zip(&values) {
            let level = value.floor() as i32;
            self.surface_levels.insert(place, level);
            highest = highest.max(level);
        }
        sampler.recycle(values);
        highest
    }

    fn surface_level(&mut self, sampler: &mut Sampler, x: i32, z: i32) -> i32 {
        let place = [x & !3, z & !3];
        let function = self.functions.surface_level;
        *self.surface_levels.entry(place).or_insert_with(|| {
            let [x, z] = place;
            sampler.value(function, [x, 0, z]).floor() as i32
        })
    }

    /// The sea, or the lava at the bottom of the world
    fn ocean(&self, y: i32) -> Level {
        if y < LAVA_LEVEL.min(self.sea_level) {
            Level {
                y: LAVA_LEVEL,
                fluid: Fluid::Lava,
            }
        } else {
            Level {
                y: self.sea_level,
                fluid: Fluid::Water,
            }
        }
    }

    /// Returns `None` for a solid block. `density` is that of the terrain.
    pub fn fill(
        &mut self,
        sampler: &mut Sampler,
        block: [i32; 3],
        density: f64,
    ) -> Option<Filling> {
        let y = block[1];
        if density > 0.0 {
            return None;
        }
        let still = |fluid| {
            Some(Filling {
                fluid,
                flows: false,
            })
        };
        let ocean = self.ocean(y).at(y);
        if y > self.top || ocean == Fluid::Lava {
            return still(ocean);
        }

        let nearest = self.nearest_points(block);
        let distance = |index: usize| nearest[index].0;
        let first = self.level(sampler, nearest[0].1);
        let fluid = first.at(y);
        let similarity_12 = similarity(distance(0), distance(1));
        if similarity_12 <= 0.0 {
            let flows =
                similarity_12 >= FLOWING_SIMILARITY && first != self.level(sampler, nearest[1].1);
            return Some(Filling { fluid, flows });
        }
        if fluid == Fluid::Water && self.ocean(y - 1).at(y - 1) == Fluid::Lava {
            return Some(Filling { fluid, flows: true });
        }

        let mut barrier = None;
        let second = self.level(sampler, nearest[1].1);
        let pressure = self.pressure(sampler, block, &mut barrier, first, second);
        if density + similarity_12 * pressure > 0.0 {
            return None;
        }
        let third = self.level(sampler, nearest[2].1);
        let similarity_13 = similarity(distance(0), distance(2));
        if similarity_13 > 0.0 {
            let pressure = self.pressure(sampler, block, &mut barrier, first, third);
            if density + similarity_12 * similarity_13 * pressure > 0.0 {
                return None;
            }
        }
        let similarity_23 = similarity(distance(1), distance(2));
        if similarity_23 > 0.0 {
            let pressure = self.pressure(sampler, block, &mut barrier, second, third);
            if density + similarity_12 * similarity_23 * pressure > 0.0 {
                return None;
            }
        }

        let flows = first != second
            || similarity_23 >= FLOWING_SIMILARITY && second != third
            || similarity_13 >= FLOWING_SIMILARITY && first != third
            || similarity_13 >= FLOWING_SIMILARITY
                && similarity(distance(0), distance(3)) >= FLOWING_SIMILARITY
                && first != self.level(sampler, nearest[3].1);
        Some(Filling { fluid, flows })
    }

    /// The squares of the distances to the four nearest points, and the cells
    /// of these points. Of two points at the same distance the later one wins.
    fn nearest_points(&mut self, block: [i32; 3]) -> [(i32, usize); 4] {
        let mut nearest = [(i32::MAX, 0); 4];
        let start = [0, 1, 2].map(|axis| cell(axis, block[axis]));
        for x in 0..=1 {
            for y in -1..=1 {
                for z in 0..=1 {
                    let cell = [start[0] + x, start[1] + y, start[2] + z];
                    let index = self.index(cell);
                    let point = self.points[index].get_or_insert_with(|| {
                        let mut random = self.random.at(cell[0], cell[1], cell[2]);
                        [0, 1, 2].map(|axis| cell[axis] * SPACING[axis] + random.below(RANGE[axis]))
                    });
                    let distance = [0, 1, 2].map(|axis| point[axis] - block[axis]);
                    let distance = distance.map(|distance| distance * distance).iter().sum();
                    let worse = nearest.iter().position(|(other, _)| *other >= distance);
                    if let Some(worse) = worse {
                        nearest[worse..].rotate_right(1);
                        nearest[worse] = (distance, index);
                    }
                }
            }
        }
        nearest
    }

    fn index(&self, cell: [i32; 3]) -> usize {
        let [x, y, z] = [0, 1, 2].map(|axis| (cell[axis] - self.min[axis]) as usize);
        (y * self.size[2] + z) * self.size[0] + x
    }

    /// How strong the rock between two points is
    fn pressure(
        &self,
        sampler: &mut Sampler,
        block: [i32; 3],
        barrier: &mut Option<f64>,
        first: Level,
        second: Level,
    ) -> f64 {
        let y = block[1];
        if let (Fluid::Lava, Fluid::Water) | (Fluid::Water, Fluid::Lava) =
            (first.at(y), second.at(y))
        {
            return 2.0;
        }
        let difference = (first.y - second.y).abs();
        if difference == 0 {
            return 0.0;
        }
        let average = 0.5 * f64::from(first.y + second.y);
        let above_average = f64::from(y) + 0.5 - average;
        let inside = f64::from(difference) / 2.0 - above_average.abs();
        let gradient = if above_average > 0.0 {
            inside / if inside > 0.0 { 1.5 } else { 2.5 }
        } else {
            let inside = 3.0 + inside;
            inside / if inside > 0.0 { 3.0 } else { 10.0 }
        };
        let noise = if (-2.0..=2.0).contains(&gradient) {
            *barrier.get_or_insert_with(|| f64::from(sampler.value(self.functions.barrier, block)))
        } else {
            0.0
        };
        2.0 * (noise + gradient)
    }

    /// The fluid of the point in a cell
    fn level(&mut self, sampler: &mut Sampler, index: usize) -> Level {
        if let Some(level) = self.levels[index] {
            return level;
        }
        let point = self.points[index].unwrap_or_default();
        let level = self.find_level(sampler, point);
        self.levels[index] = Some(level);
        level
    }

    fn find_level(&mut self, sampler: &mut Sampler, point: [i32; 3]) -> Level {
        let [x, y, z] = point;
        let ocean = self.ocean(y);
        let mut lowest = i32::MAX;
        let mut is_below_the_sea = false;
        for (index, [chunk_x, chunk_z]) in SURROUNDINGS.into_iter().enumerate() {
            let level = self.surface_level(sampler, x + chunk_x * 16, z + chunk_z * 16);
            let surface = level + SURFACE_MARGIN;
            let is_center = index == 0;
            if is_center && y - SPACING[1] > surface {
                return ocean;
            }
            let reaches_surface = y + SPACING[1] > surface;
            if reaches_surface || is_center {
                let at_surface = self.ocean(surface);
                if at_surface.at(surface) != Fluid::Air {
                    is_below_the_sea |= is_center;
                    if reaches_surface {
                        return at_surface;
                    }
                }
            }
            lowest = lowest.min(level);
        }

        let level = self.flooded_level(sampler, point, ocean, lowest, is_below_the_sea);
        let mut fluid = ocean.fluid;
        if level <= -10 && level != DRY && fluid != Fluid::Lava {
            let region = [x.div_euclid(64), y.div_euclid(40), z.div_euclid(64)];
            if f64::from(sampler.value(self.functions.lava, region)).abs() > 0.3 {
                fluid = Fluid::Lava;
            }
        }
        Level { y: level, fluid }
    }

    fn flooded_level(
        &self,
        sampler: &mut Sampler,
        point: [i32; 3],
        ocean: Level,
        lowest_surface: i32,
        is_below_the_sea: bool,
    ) -> i32 {
        if sampler.value(self.functions.exclusion, point) > 0.0 {
            return DRY;
        }
        let [x, y, z] = point;
        // Near the ground of the sea more caves are flooded.
        let factor = if is_below_the_sea {
            let depth = f64::from(lowest_surface + SURFACE_MARGIN - y);
            1.0 - (depth / 64.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let floodedness = f64::from(sampler.value(self.functions.floodedness, point));
        let floodedness = floodedness.clamp(-1.0, 1.0);
        let threshold = |flooded: f64, dry: f64| flooded + (1.0 - factor) * (dry - flooded);
        if floodedness - threshold(-0.3, 0.8) > 0.0 {
            ocean.y
        } else if floodedness - threshold(-0.8, 0.4) > 0.0 {
            let region = [x.div_euclid(16), y.div_euclid(40), z.div_euclid(16)];
            let spread = f64::from(sampler.value(self.functions.spread, region) * 10.0);
            let spread = (spread / 3.0).floor() as i32 * 3;
            lowest_surface.min(region[1] * 40 + 20 + spread)
        } else {
            DRY
        }
    }
}
