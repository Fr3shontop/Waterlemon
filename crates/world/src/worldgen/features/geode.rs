//! Hollow balls with crystals below the ground.

use serde::Deserialize;
use waterlemon_common::Direction;

use super::Site;
use super::area::{Pos, add, step};
use super::blocks::{BlockSet, State, WATER};
use super::ground::cube;
use super::provider::StateProvider;
use crate::BlockState;
use crate::worldgen::noise::NoiseParameters;
use crate::worldgen::random::WorldRandom;
use crate::worldgen::values::IntValue;

/// How far a geode reaches
const REACH: i32 = 16;
/// How often a crystal grows from a block that can have one
const CRYSTAL_CHANCE: f64 = 0.35;
/// How much the noise dents the balls
const NOISE_STRENGTH: f64 = 0.05;
const NOISE_AMPLITUDE: f64 = 0.955_388_882_960_065;
const NOISE_OCTAVE: i32 = -4;
/// The points that a geode is made of: the smallest number and how many others
/// are possible
const POINTS: [i32; 2] = [3, 4];
/// Two points close to each other act like one with a distance.
const POINT_OFFSET: [i32; 2] = [1, 2];
/// The heights of the points of a crack
const CRACK_HEIGHTS: [i32; 3] = [7, 5, 1];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Geode {
    blocks: Blocks,
    crack: Crack,
    layers: Sizes,
    outer_wall_distance: IntValue,
    /// How often the inner layer has a block with crystals
    use_alternate_layer0_chance: f64,
    invalid_blocks_threshold: usize,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Blocks {
    filling_provider: StateProvider,
    inner_layer_provider: StateProvider,
    alternate_inner_layer_provider: StateProvider,
    middle_layer_provider: StateProvider,
    outer_layer_provider: StateProvider,
    /// The crystals
    inner_placements: Vec<State>,
    cannot_replace: BlockSet,
    /// A geode with too many of them around does not exist.
    invalid_blocks: BlockSet,
}

/// The opening of a geode
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Crack {
    generate_crack_chance: f64,
    base_crack_size: f64,
    crack_point_offset: f64,
}

impl Default for Crack {
    fn default() -> Self {
        Self {
            generate_crack_chance: 1.0,
            base_crack_size: 2.0,
            crack_point_offset: 2.0,
        }
    }
}

/// How far the layers are away from the points
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Sizes {
    filling: f64,
    inner_layer: f64,
    middle_layer: f64,
    outer_layer: f64,
}

impl Default for Sizes {
    fn default() -> Self {
        Self {
            filling: 1.7,
            inner_layer: 2.2,
            middle_layer: 3.2,
            outer_layer: 4.2,
        }
    }
}

fn inverse_root(value: f64) -> f64 {
    1.0 / value.sqrt()
}

fn square_distance(a: Pos, b: Pos) -> f64 {
    let squares = [0, 1, 2].map(|axis| {
        let distance = f64::from(a[axis]) - f64::from(b[axis]);
        distance * distance
    });
    squares[0] + squares[1] + squares[2]
}

impl Geode {
    pub fn place(&self, site: &mut Site<'_>, pos: Pos) -> bool {
        let count = site.random.between(POINTS[0], POINTS[1]);
        let noise = NoiseParameters {
            base_amplitude: NOISE_AMPLITUDE,
            base_octave: NOISE_OCTAVE,
            modifiers: vec![1.0],
        };
        let noise = noise.create(&mut WorldRandom::legacy(site.world.seed));
        let extra = f64::from(count) / f64::from(self.outer_wall_distance.range()[1]);
        let layers = &self.layers;
        let filling = inverse_root(layers.filling);
        let inner = inverse_root(layers.inner_layer + extra);
        let middle = inverse_root(layers.middle_layer + extra);
        let outer = inverse_root(layers.outer_layer + extra);
        let crack = &self.crack;
        let crack_size = crack.base_crack_size
            + site.random.double() / 2.0
            + if count > 3 { extra } else { 0.0 };
        let crack_size = inverse_root(crack_size);
        let has_crack = f64::from(site.random.float()) < crack.generate_crack_chance;

        let mut invalid = 0;
        let mut points = Vec::new();
        for _ in 0..count {
            let distance = &self.outer_wall_distance;
            let point = add(pos, [(); 3].map(|()| distance.sample(&mut site.random)));
            let state = site.area.get(point);
            if state.facts().is_air || self.blocks.invalid_blocks.contains(state) {
                invalid += 1;
                if invalid > self.invalid_blocks_threshold {
                    return false;
                }
            }
            let offset = site.random.between(POINT_OFFSET[0], POINT_OFFSET[1]);
            points.push((point, f64::from(offset)));
        }
        let mut crack_points = Vec::new();
        if has_crack {
            let side = site.random.below(4);
            let distance = count * 2 + 1;
            let x = if side == 0 || side == 2 { distance } else { 0 };
            let z = if side == 1 || side == 2 { distance } else { 0 };
            crack_points.extend(CRACK_HEIGHTS.map(|y| add(pos, [x, y, z])));
        }

        let mut crystals = Vec::new();
        for offset in cube([-REACH; 3], [REACH; 3]) {
            let pos = add(pos, offset);
            let [x, y, z] = pos.map(f64::from);
            let dent = f64::from(noise.get(x, y, z)) * NOISE_STRENGTH;
            let mut shell = 0.0;
            for (point, offset) in &points {
                shell += inverse_root(square_distance(pos, *point) + offset) + dent;
            }
            if shell < outer {
                continue;
            }
            if shell >= filling {
                self.replace(site, pos, &self.blocks.filling_provider);
                continue;
            }
            let mut opening = 0.0;
            for point in &crack_points {
                let distance = square_distance(pos, *point) + crack.crack_point_offset;
                opening += inverse_root(distance) + dent;
            }
            if has_crack && opening >= crack_size {
                self.set(site, pos, BlockState::AIR);
                for side in Direction::ALL {
                    let pos = step(pos, side, 1);
                    if site.area.get(pos).is_fluid() {
                        site.area.check_later(pos);
                    }
                }
            } else if shell >= inner {
                let chance = self.use_alternate_layer0_chance;
                let can_have_crystal = f64::from(site.random.float()) < chance;
                let provider = if can_have_crystal {
                    &self.blocks.alternate_inner_layer_provider
                } else {
                    &self.blocks.inner_layer_provider
                };
                self.replace(site, pos, provider);
                if can_have_crystal && f64::from(site.random.float()) < CRYSTAL_CHANCE {
                    crystals.push(pos);
                }
            } else if shell >= middle {
                self.replace(site, pos, &self.blocks.middle_layer_provider);
            } else {
                self.replace(site, pos, &self.blocks.outer_layer_provider);
            }
        }
        for pos in crystals {
            self.place_crystal(site, pos);
        }
        true
    }

    fn replace(&self, site: &mut Site<'_>, pos: Pos, provider: &StateProvider) {
        let state = provider.state(site, pos);
        self.set(site, pos, state);
    }

    fn set(&self, site: &mut Site<'_>, pos: Pos, state: BlockState) {
        if !self.blocks.cannot_replace.contains(site.area.get(pos)) {
            site.area.set(pos, state);
        }
    }

    fn place_crystal(&self, site: &mut Site<'_>, pos: Pos) {
        let crystals = &self.blocks.inner_placements;
        let index = site.random.below(crystals.len() as i32);
        let crystal = crystals[index as usize].0;
        for side in Direction::ALL {
            let pos = step(pos, side, 1);
            let old = site.area.get(pos);
            if old.facts().is_air || old == WATER {
                let is_wet = if old == WATER { "true" } else { "false" };
                let crystal = crystal.with("facing", side.name()).unwrap_or(crystal);
                let crystal = crystal.with("waterlogged", is_wet).unwrap_or(crystal);
                self.set(site, pos, crystal);
                return;
            }
        }
    }
}
