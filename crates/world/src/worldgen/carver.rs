//! Digs caves and canyons.
//!
//! A tunnel starts in one chunk and can lead into others. That is why the
//! generator follows all tunnels from the chunks around a chunk and digs where
//! they pass through it.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use serde::Deserialize;
use waterlemon_common::ChunkPos;

use super::random::WorldRandom;
use super::values::{FloatValue, HeightValue, IntValue, Layers, cos, sin};

/// Tunnels start at most this many chunks away.
const RANGE: i32 = 8;
/// The most steps of a tunnel. Every step is one block long.
const MAX_LENGTH: i32 = 112;
/// Nothing is dug in these layers at the top of the world.
const PROTECTED_LAYERS: i32 = 7;

/// A cave or canyon like in the data
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Carver {
    Cave(Cave),
    Canyon(Canyon),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cave {
    /// How often one starts in a chunk
    probability: f32,
    y: HeightValue,
    count: IntValue,
    horizontal_radius_multiplier: FloatValue,
    vertical_radius_multiplier: FloatValue,
    /// Compared to the radius, below the middle of the tunnel
    floor_level: FloatValue,
    room_vertical_radius_multiplier: FloatValue,
    thickness: FloatValue,
    weird_thickness_bias: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Canyon {
    probability: f32,
    y: HeightValue,
    vertical_rotation: FloatValue,
    shape: CanyonShape,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CanyonShape {
    distance_factor: FloatValue,
    thickness: FloatValue,
    /// The walls change less often with a higher number.
    width_smoothness: i32,
    horizontal_radius_factor: FloatValue,
    vertical_radius_default_factor: f32,
    vertical_radius_center_factor: f32,
    y_scale: FloatValue,
}

/// The blocks of a chunk that are dug out
#[derive(Debug)]
pub struct Mask {
    start: [i32; 2],
    layers: Layers,
    /// First all blocks of a column from the bottom to the top, then the next z
    /// and then the next x
    blocks: Vec<bool>,
}

impl Mask {
    /// Digs everything that passes through a chunk of the world.
    pub fn dig(carvers: &[&Carver], seed: i64, chunk: ChunkPos, layers: Layers) -> Self {
        let mut mask = Self {
            start: [chunk.x * 16, chunk.z * 16],
            layers,
            blocks: vec![false; 256 * layers.count as usize],
        };
        let mut random = WorldRandom::legacy(0);
        for x in chunk.x - RANGE..=chunk.x + RANGE {
            for z in chunk.z - RANGE..=chunk.z + RANGE {
                for (index, carver) in (0..).zip(carvers) {
                    random.seed_for_carver(seed.wrapping_add(index), [x, z]);
                    let start = [x * 16, z * 16];
                    match carver {
                        Carver::Cave(cave) => cave.dig(&mut mask, &mut random, start),
                        Carver::Canyon(canyon) => canyon.dig(&mut mask, &mut random, start),
                    }
                }
            }
        }
        mask
    }

    /// The connected parts of a column that are dug out, from the bottom to the
    /// top, as their lowest and highest layers
    pub fn parts(&self, [x, z]: [i32; 2]) -> impl Iterator<Item = [i32; 2]> {
        let height = self.layers.count as usize;
        let column = (x * 16 + z) as usize * height;
        let mut layers = (self.layers.bottom..).zip(&self.blocks[column..column + height]);
        std::iter::from_fn(move || {
            let (bottom, _) = layers.by_ref().find(|(_, is_dug)| **is_dug)?;
            let part = layers.by_ref().take_while(|(_, is_dug)| **is_dug);
            let top = part.last().map_or(bottom, |(y, _)| y);
            Some([bottom, top])
        })
    }

    fn center(&self) -> [f64; 2] {
        self.start.map(|start| f64::from(start + 8))
    }

    /// Digs a rounded hole. `is_inside` gets the distance to its middle, compared
    /// to its radius, and the layer.
    fn dig_hole(
        &mut self,
        [x, y, z]: [f64; 3],
        [width, height]: [f64; 2],
        is_inside: impl Fn([f64; 3], i32) -> bool,
    ) {
        let [center_x, center_z] = self.center();
        let reach = 16.0 + width * 2.0;
        if (x - center_x).abs() > reach || (z - center_z).abs() > reach {
            return;
        }
        let blocks = |middle: f64, start: i32| {
            let first = (middle - width).floor() as i32 - start - 1;
            let last = (middle + width).floor() as i32 - start;
            first.max(0)..=last.min(15)
        };
        let Layers { bottom, count } = self.layers;
        let lowest = ((y - height).floor() as i32 - 1).max(bottom + 1);
        let highest = ((y + height).floor() as i32 + 1).min(bottom + count - 1 - PROTECTED_LAYERS);
        let [start_x, start_z] = self.start;
        for block_x in blocks(x, start_x) {
            let distance_x = (f64::from(start_x + block_x) + 0.5 - x) / width;
            for block_z in blocks(z, start_z) {
                let distance_z = (f64::from(start_z + block_z) + 0.5 - z) / width;
                if distance_x * distance_x + distance_z * distance_z >= 1.0 {
                    continue;
                }
                let column = (block_x * 16 + block_z) * count;
                for layer in lowest + 1..=highest {
                    let distance_y = (f64::from(layer) - 0.5 - y) / height;
                    if is_inside([distance_x, distance_y, distance_z], layer) {
                        self.blocks[(column + layer - bottom) as usize] = true;
                    }
                }
            }
        }
    }

    /// Whether a tunnel can still come into the chunk
    fn is_in_reach(&self, place: [f64; 3], steps_left: i32, thickness: f32) -> bool {
        let [center_x, center_z] = self.center();
        let (x, z) = (place[0] - center_x, place[2] - center_z);
        let left = f64::from(steps_left);
        let radius = f64::from(thickness + 2.0 + 16.0);
        x * x + z * z - left * left <= radius * radius
    }
}

/// Where a tunnel is and where it goes, in radians
#[derive(Debug, Clone, Copy)]
struct Walk {
    place: [f64; 3],
    yaw: f32,
    pitch: f32,
    yaw_change: f32,
    pitch_change: f32,
}

/// How fast a tunnel changes its direction
#[derive(Debug, Clone, Copy)]
struct Bends {
    strength: f32,
    keep_pitch: f32,
    keep_pitch_change: f32,
    keep_yaw_change: f32,
}

impl Walk {
    fn new(place: [f64; 3], yaw: f32, pitch: f32) -> Self {
        Self {
            place,
            yaw,
            pitch,
            yaw_change: 0.0,
            pitch_change: 0.0,
        }
    }

    fn step(&mut self, bends: Bends, random: &mut WorldRandom) {
        let flat = cos(self.pitch);
        self.place[0] += f64::from(cos(self.yaw) * flat);
        self.place[1] += f64::from(sin(self.pitch));
        self.place[2] += f64::from(sin(self.yaw) * flat);
        self.pitch = self.pitch * bends.keep_pitch + self.pitch_change * bends.strength;
        self.yaw += self.yaw_change * bends.strength;
        let mut change = || (random.float() - random.float()) * random.float();
        self.pitch_change = self.pitch_change * bends.keep_pitch_change + change() * 2.0;
        self.yaw_change = self.yaw_change * bends.keep_yaw_change + change() * 4.0;
    }
}

/// The radius of a tunnel, which is thicker in the middle
fn radius(step: i32, length: i32, thickness: f32) -> f64 {
    1.5 + f64::from(sin(PI * step as f32 / length as f32) * thickness)
}

/// A place in the chunk where a tunnel starts
fn start(random: &mut WorldRandom, y: &HeightValue, layers: Layers, chunk: [i32; 2]) -> [f64; 3] {
    let x = chunk[0] + random.below(16);
    let y = y.sample(random, layers);
    [x, y, chunk[1] + random.below(16)].map(f64::from)
}

/// The parts of a cave have this in common.
#[derive(Debug, Clone, Copy)]
struct CaveSize {
    width: f64,
    height: f64,
    floor: f64,
}

impl CaveSize {
    fn is_inside(self, [x, y, z]: [f64; 3]) -> bool {
        y > self.floor && x * x + y * y + z * z < 1.0
    }
}

impl Cave {
    fn dig(&self, mask: &mut Mask, random: &mut WorldRandom, chunk: [i32; 2]) {
        if random.float() > self.probability {
            return;
        }
        for _ in 0..self.count.sample(random) {
            let place = start(random, &self.y, mask.layers, chunk);
            let size = CaveSize {
                width: self.horizontal_radius_multiplier.sample(random).into(),
                height: self.vertical_radius_multiplier.sample(random).into(),
                floor: self.floor_level.sample(random).into(),
            };
            let mut count = 1;
            if random.below(4) == 0 {
                let height = f64::from(self.room_vertical_radius_multiplier.sample(random));
                let radius = 1.5 + f64::from(1.0 + random.float() * 6.0);
                let middle = [place[0] + 1.0, place[1], place[2]];
                mask.dig_hole(middle, [radius, radius * height], |distance, _| {
                    size.is_inside(distance)
                });
                count += random.below(4);
            }
            for _ in 0..count {
                let yaw = random.float() * TAU;
                let pitch = (random.float() - 0.5) / 4.0;
                let thickness = self.thickness(random);
                let length = MAX_LENGTH - random.below(MAX_LENGTH / 4);
                let walk = Walk::new(place, yaw, pitch);
                let tunnel = WorldRandom::legacy(random.long());
                dig_tunnel(mask, tunnel, walk, size, thickness, 0..length);
            }
        }
    }

    fn thickness(&self, random: &mut WorldRandom) -> f32 {
        let thickness = self.thickness.sample(random);
        if self.weird_thickness_bias && random.below(10) == 0 {
            thickness * (random.float() * random.float() * 3.0 + 1.0)
        } else {
            thickness
        }
    }
}

fn dig_tunnel(
    mask: &mut Mask,
    mut random: WorldRandom,
    mut walk: Walk,
    size: CaveSize,
    thickness: f32,
    steps: std::ops::Range<i32>,
) {
    let length = steps.end;
    let split = random.below(length / 2) + length / 4;
    let bends = Bends {
        strength: 0.1,
        keep_pitch: if random.below(6) == 0 { 0.92 } else { 0.7 },
        keep_pitch_change: 0.9,
        keep_yaw_change: 0.75,
    };
    for step in steps {
        let radius = radius(step, length, thickness);
        walk.step(bends, &mut random);
        // The two branches are too thin to split again.
        if step == split && thickness > 1.0 {
            for turn in [-FRAC_PI_2, FRAC_PI_2] {
                let branch = Walk::new(walk.place, walk.yaw + turn, walk.pitch / 3.0);
                let numbers = WorldRandom::legacy(random.long());
                let thickness = random.float() * 0.5 + 0.5;
                dig_tunnel(mask, numbers, branch, size, thickness, step..length);
            }
            return;
        }
        if random.below(4) == 0 {
            continue;
        }
        if !mask.is_in_reach(walk.place, length - step, thickness) {
            return;
        }
        let hole = [radius * size.width, radius * size.height];
        mask.dig_hole(walk.place, hole, |distance, _| size.is_inside(distance));
    }
}

impl Canyon {
    fn dig(&self, mask: &mut Mask, random: &mut WorldRandom, chunk: [i32; 2]) {
        if random.float() > self.probability {
            return;
        }
        let shape = &self.shape;
        let place = start(random, &self.y, mask.layers, chunk);
        let yaw = random.float() * TAU;
        let pitch = self.vertical_rotation.sample(random);
        let height = f64::from(shape.y_scale.sample(random));
        let thickness = shape.thickness.sample(random);
        let length = (MAX_LENGTH as f32 * shape.distance_factor.sample(random)) as i32;
        let mut random = WorldRandom::legacy(random.long());
        let walls = shape.walls(&mut random, mask.layers.count);
        let bottom = mask.layers.bottom;
        let mut walk = Walk::new(place, yaw, pitch);
        let bends = Bends {
            strength: 0.05,
            keep_pitch: 0.7,
            keep_pitch_change: 0.8,
            keep_yaw_change: 0.5,
        };
        for step in 0..length {
            let radius = radius(step, length, thickness);
            let width = radius * f64::from(shape.horizontal_radius_factor.sample(&mut random));
            let height = shape.height(&mut random, radius * height, step as f32 / length as f32);
            walk.step(bends, &mut random);
            if random.below(4) == 0 {
                continue;
            }
            if !mask.is_in_reach(walk.place, length - step, thickness) {
                return;
            }
            mask.dig_hole(walk.place, [width, height], |[x, y, z], layer| {
                let wall = f64::from(walls[(layer - bottom - 1) as usize]);
                (x * x + z * z) * wall + y * y / 6.0 < 1.0
            });
        }
    }
}

impl CanyonShape {
    /// How much narrower the canyon is in every layer
    fn walls(&self, random: &mut WorldRandom, layers: i32) -> Vec<f32> {
        let mut factor = 1.0;
        let walls = (0..layers).map(|layer| {
            if layer == 0 || random.below(self.width_smoothness) == 0 {
                factor = 1.0 + random.float() * random.float();
            }
            factor * factor
        });
        walls.collect()
    }

    fn height(&self, random: &mut WorldRandom, height: f64, progress: f32) -> f64 {
        let center = 1.0 - (0.5 - progress).abs() * 2.0;
        let factor =
            self.vertical_radius_default_factor + self.vertical_radius_center_factor * center;
        let share = random.float() * (1.0 - 0.75) + 0.75;
        f64::from(factor) * height * f64::from(share)
    }
}
