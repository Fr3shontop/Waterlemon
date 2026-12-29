//! Decides which biome is where.
//!
//! Six numbers describe the climate of a place. Every biome has ranges of these
//! numbers, and the biome with the nearest ranges wins. Vanilla looks for it in
//! a tree. If two biomes are equally near, the order in the tree decides, so
//! this builds exactly the same tree.

use std::sync::Arc;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use waterlemon_common::ChunkPos;

use super::WorldgenError;
use super::density::{FunctionId, Sampler};
use super::volume::Volume;

/// Temperature, humidity, continentalness, erosion, depth and weirdness
const DIMENSIONS: usize = 6;
/// Climates are compared as whole numbers of this fraction.
const SCALE: f32 = 10_000.0;
const MAX_CHILDREN: usize = 19;

/// The table from the data: every point contains the position of a biome and
/// those of six ranges.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClimateTable {
    pub biomes: Vec<String>,
    ranges: Vec<(i64, i64)>,
    points: Vec<[usize; DIMENSIONS + 1]>,
}

type Climate = [i64; DIMENSIONS];
type Ranges = [(i64, i64); DIMENSIONS];

/// The functions for the climate of a place, in the order of the table
pub type ClimateFunctions = [FunctionId; DIMENSIONS];

/// Finds the biome for a climate.
#[derive(Debug)]
pub struct BiomeMap {
    root: Node,
    leaves: Vec<Leaf>,
}

#[derive(Debug)]
struct Leaf {
    ranges: Ranges,
    /// The position of the biome in the table
    biome: usize,
}

#[derive(Debug, Clone)]
struct Node {
    ranges: Ranges,
    content: Content,
}

#[derive(Debug, Clone)]
enum Content {
    /// The position of the leaf
    Leaf(usize),
    Children(Vec<Node>),
}

fn distance(ranges: &Ranges, climate: &Climate) -> i64 {
    let distances = ranges.iter().zip(climate).map(|((min, max), value)| {
        let distance = (value - max).max(min - value).max(0);
        distance * distance
    });
    distances.sum()
}

fn center((min, max): (i64, i64)) -> i64 {
    // Like in Java, this rounds towards zero.
    (min + max) / 2
}

impl BiomeMap {
    pub fn new(table: &ClimateTable) -> Result<Self, WorldgenError> {
        let mut leaves = Vec::with_capacity(table.points.len());
        for [biome, ranges @ ..] in &table.points {
            let damaged = WorldgenError::Invalid("a climate without a range");
            let ranges = ranges.map(|range| table.ranges.get(range).copied());
            let [Some(a), Some(b), Some(c), Some(d), Some(e), Some(f)] = ranges else {
                return Err(damaged);
            };
            if *biome >= table.biomes.len() {
                return Err(damaged);
            }
            leaves.push(Leaf {
                ranges: [a, b, c, d, e, f],
                biome: *biome,
            });
        }
        if leaves.is_empty() {
            return Err(WorldgenError::Invalid("no climates"));
        }
        let nodes = leaves.iter().enumerate().map(|(index, leaf)| Node {
            ranges: leaf.ranges,
            content: Content::Leaf(index),
        });
        Ok(Self {
            root: Node::build(nodes.collect()),
            leaves,
        })
    }

    /// Returns the position of the biome in the table. Of two equally near ones
    /// it prefers that of the search before, whose leaf is in `last`.
    fn find(&self, climate: &Climate, last: &mut Option<usize>) -> usize {
        let nearest = self.root.search(climate, *last, &self.leaves);
        *last = nearest;
        nearest.map_or(0, |leaf| self.leaves[leaf].biome)
    }
}

impl Node {
    fn parent(children: Vec<Self>) -> Self {
        let mut ranges = [(i64::MAX, i64::MIN); DIMENSIONS];
        for child in &children {
            for (range, (min, max)) in ranges.iter_mut().zip(child.ranges) {
                *range = (range.0.min(min), range.1.max(max));
            }
        }
        Self {
            ranges,
            content: Content::Children(children),
        }
    }

    fn children(self) -> Vec<Self> {
        match self.content {
            Content::Leaf(_) => vec![self],
            Content::Children(children) => children,
        }
    }

    fn build(mut nodes: Vec<Self>) -> Self {
        if nodes.len() == 1 {
            return nodes.remove(0);
        }
        if nodes.len() <= MAX_CHILDREN {
            nodes.sort_by_key(|node| {
                let centers = node.ranges.iter().map(|range| center(*range).abs());
                centers.sum::<i64>()
            });
            return Self::parent(nodes);
        }
        let mut best: Option<(i64, usize, Vec<Self>)> = None;
        for dimension in 0..DIMENSIONS {
            sort(&mut nodes, dimension, |center| center);
            let buckets = bucketize(&nodes);
            let ranges = buckets.iter().flat_map(|bucket| bucket.ranges);
            let cost = ranges.map(|(min, max)| (max - min).abs()).sum();
            if best.as_ref().is_none_or(|(least, ..)| *least > cost) {
                best = Some((cost, dimension, buckets));
            }
        }
        let (_, dimension, mut buckets) = best.unwrap_or_default();
        sort(&mut buckets, dimension, i64::abs);
        let children = buckets.into_iter();
        Self::parent(
            children
                .map(|bucket| Self::build(bucket.children()))
                .collect(),
        )
    }

    /// Returns the nearest leaf. Only a leaf that is really nearer replaces the
    /// best one so far.
    fn search(&self, climate: &Climate, best: Option<usize>, leaves: &[Leaf]) -> Option<usize> {
        let children = match &self.content {
            Content::Leaf(leaf) => return Some(*leaf),
            Content::Children(children) => children,
        };
        let distance_to = |leaf: usize| distance(&leaves[leaf].ranges, climate);
        let mut best = best;
        let mut least = best.map_or(i64::MAX, distance_to);
        for child in children {
            if least > distance(&child.ranges, climate)
                && let Some(leaf) = child.search(climate, best, leaves)
            {
                let distance = distance_to(leaf);
                if least > distance {
                    least = distance;
                    best = Some(leaf);
                }
            }
        }
        best
    }
}

/// Sorts by the centers of the ranges, first by those of one dimension.
fn sort(nodes: &mut [Node], dimension: usize, order: fn(i64) -> i64) {
    nodes.sort_by_cached_key(|node| {
        let mut centers = node.ranges.map(|range| order(center(range)));
        centers.rotate_left(dimension);
        centers
    });
}

fn bucketize(nodes: &[Node]) -> Vec<Node> {
    let children = MAX_CHILDREN as f64;
    let levels = ((nodes.len() as f64 - 0.01).ln() / children.ln()).floor();
    let size = children.powf(levels) as usize;
    let buckets = nodes.chunks(size.max(1));
    buckets.map(|nodes| Node::parent(nodes.to_vec())).collect()
}

/// The biomes of a region. Each belongs to a cube with sides of four blocks.
#[derive(Debug, Clone)]
pub struct Biomes {
    /// In units of four blocks
    volume: Volume,
    biomes: Vec<u16>,
    /// One bit for every biome that the region has
    present: u64,
}

/// Climates are compared as whole numbers.
pub fn quantize(value: f32) -> i64 {
    (value * SCALE) as i64
}

fn climate_of(values: [f32; DIMENSIONS]) -> Climate {
    values.map(quantize)
}

impl Biomes {
    /// `min` and `size` are in units of four blocks.
    pub fn new(
        map: &BiomeMap,
        functions: &ClimateFunctions,
        sampler: &mut Sampler,
        min: [i32; 3],
        size: [usize; 3],
    ) -> Self {
        let blocks = Volume {
            size,
            min: min.map(|coordinate| coordinate * 4),
            step: [4; 3],
        };
        let values = functions.map(|function| sampler.volume(function, &blocks));
        let mut biomes = vec![0; blocks.len()];
        // If several biomes fit equally well, the one that was found last wins.
        // So the order matters: one section after the other, like in vanilla.
        let mut last = None;
        for bottom in (0..size[1]).step_by(4) {
            for x in 0..size[0] {
                for y in bottom..size[1].min(bottom + 4) {
                    for z in 0..size[2] {
                        let index = blocks.index([x, y, z]);
                        let climate = values.each_ref().map(|values| values[index]);
                        biomes[index] = map.find(&climate_of(climate), &mut last) as u16;
                    }
                }
            }
        }
        values
            .into_iter()
            .for_each(|values| sampler.recycle(values));
        Self {
            volume: Volume {
                size,
                min,
                step: [1; 3],
            },
            present: biomes.iter().fold(0, |all, biome| all | 1 << biome),
            biomes,
        }
    }

    /// The biomes that the region has: the bit with the number of each is set.
    pub fn present(&self) -> u64 {
        self.present
    }

    /// The biome of a cube. Places outside of the region have that of the
    /// nearest cube inside.
    pub fn of_cube(&self, cube: [i32; 3]) -> u16 {
        let index = [0, 1, 2].map(|axis| {
            let last = self.volume.size[axis] as i32 - 1;
            (cube[axis] - self.volume.min[axis]).clamp(0, last) as usize
        });
        self.biomes[self.volume.index(index)]
    }
}

/// The biomes of a chunk and those around it
#[derive(Debug, Clone, Copy)]
pub struct BiomeArea<'a> {
    pub center: ChunkPos,
    /// The distance in chunks from the center to the border
    pub radius: i32,
    /// First all chunks along x, then the next z
    pub chunks: &'a [Arc<Biomes>],
    /// Decides how the borders between the cubes are blurred.
    pub blur_seed: i64,
}

impl BiomeArea<'_> {
    fn of_cube(&self, cube: [i32; 3]) -> u16 {
        let width = 2 * self.radius + 1;
        let index = |cube: i32, center: i32| {
            ((cube >> 2) - center + self.radius).clamp(0, width - 1) as usize
        };
        let (x, z) = (index(cube[0], self.center.x), index(cube[2], self.center.z));
        self.chunks[z * width as usize + x].of_cube(cube)
    }

    /// The biome of a block, for which the borders are blurred
    pub fn of_block(&self, block: [i32; 3]) -> u16 {
        self.corners(cube_of(block)).nearest(block)
    }

    fn corners(&self, cube: [i32; 3]) -> Corners {
        let places = CORNERS.map(|step| [0, 1, 2].map(|axis| cube[axis] + step[axis]));
        let biomes = places.map(|place| self.of_cube(place));
        let is_uniform = biomes.iter().all(|biome| *biome == biomes[0]);
        Corners {
            cube,
            biomes,
            shifts: (!is_uniform).then(|| places.map(|place| self.shift(place))),
        }
    }

    /// How far the center of a cube is moved
    fn shift(&self, cube: [i32; 3]) -> [f64; 3] {
        let mut state = self.blur_seed;
        for value in cube.iter().chain(&cube) {
            state = scramble(state, i64::from(*value));
        }
        [(); 3].map(|()| {
            let share = (state >> 24).rem_euclid(1024) as f64 / 1024.0;
            state = scramble(state, self.blur_seed);
            (share - 0.5) * 0.9
        })
    }
}

/// The distances to the cubes whose centers are around a block
const CORNERS: [[i32; 3]; 8] = [
    [0, 0, 0],
    [0, 0, 1],
    [0, 1, 0],
    [0, 1, 1],
    [1, 0, 0],
    [1, 0, 1],
    [1, 1, 0],
    [1, 1, 1],
];

/// The first of the eight cubes whose centers are around a block
fn cube_of(block: [i32; 3]) -> [i32; 3] {
    block.map(|coordinate| (coordinate - 2) >> 2)
}

#[derive(Debug)]
struct Corners {
    cube: [i32; 3],
    biomes: [u16; 8],
    /// `None` if all biomes are equal
    shifts: Option<[[f64; 3]; 8]>,
}

impl Corners {
    fn nearest(&self, block: [i32; 3]) -> u16 {
        let Some(shifts) = &self.shifts else {
            return self.biomes[0];
        };
        let inside = block.map(|coordinate| f64::from((coordinate - 2) & 3) / 4.0);
        let mut nearest = (f64::INFINITY, self.biomes[0]);
        for ((step, shift), biome) in CORNERS.iter().zip(shifts).zip(self.biomes) {
            let [x, y, z] = [0, 1, 2].map(|axis| {
                let distance = inside[axis] - f64::from(step[axis]) + shift[axis];
                distance * distance
            });
            let distance = z + y + x;
            if distance < nearest.0 {
                nearest = (distance, biome);
            }
        }
        nearest.1
    }
}

/// Finds the biomes of many blocks. Is fast if each one is near the one before.
pub struct BiomeFinder<'a> {
    area: BiomeArea<'a>,
    /// The biomes that the area has, see [`Biomes::present`]
    pub present: u64,
    last: Option<Corners>,
}

impl<'a> BiomeFinder<'a> {
    pub fn new(area: BiomeArea<'a>) -> Self {
        let chunks = area.chunks.iter();
        Self {
            present: chunks.fold(0, |all, chunk| all | chunk.present),
            area,
            last: None,
        }
    }

    /// The same as [`BiomeArea::of_block`]
    pub fn of_block(&mut self, block: [i32; 3]) -> u16 {
        let cube = cube_of(block);
        let last = self.last.take().filter(|last| last.cube == cube);
        let corners = last.unwrap_or_else(|| self.area.corners(cube));
        self.last.insert(corners).nearest(block)
    }
}

/// Mixes the seed of a world so that clients can know the result.
pub fn blur_seed(seed: i64) -> i64 {
    let hash = Sha256::digest(seed.to_le_bytes());
    let mut start = [0; 8];
    start.copy_from_slice(&hash[..8]);
    i64::from_le_bytes(start)
}

fn scramble(state: i64, value: i64) -> i64 {
    let factor = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    state.wrapping_mul(factor).wrapping_add(value)
}
