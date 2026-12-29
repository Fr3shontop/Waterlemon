//! Icebergs in frozen oceans.

use std::f64::consts::{FRAC_PI_2, PI};

use serde::Deserialize;
use waterlemon_common::Direction;

use super::Site;
use super::area::{Area, Pos, above, add, below, step};
use super::blocks::{State, WATER, is_same};
use super::plants::HORIZONTAL;
use crate::BlockState;
use crate::worldgen::random::WorldRandom;

const AIR: BlockState = BlockState::AIR;
const SNOW: BlockState = BlockState::named("minecraft:snow");
const SNOW_BLOCK: BlockState = BlockState::named("minecraft:snow_block");
const ICE: BlockState = BlockState::named("minecraft:ice");
const PACKED_ICE: BlockState = BlockState::named("minecraft:packed_ice");
const BLUE_ICE: BlockState = BlockState::named("minecraft:blue_ice");

/// Half of the size of an iceberg that is round
const ROUND_SIZE: i32 = 11;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Iceberg {
    state: State,
}

#[derive(Debug, Clone, Copy)]
struct Shape {
    has_snow: bool,
    angle: f64,
    is_ellipse: bool,
    /// Half of the length and of the width of an ellipse
    length: i32,
    breadth: i32,
}

fn is_one_of(state: BlockState, blocks: &[BlockState]) -> bool {
    blocks.iter().any(|block| is_same(state, *block))
}

fn is_iceberg(state: BlockState) -> bool {
    is_one_of(state, &[PACKED_ICE, SNOW_BLOCK, BLUE_ICE])
}

/// Below zero inside of the ellipse
fn ellipse_distance([x, z]: [i32; 2], length: i32, breadth: i32, angle: f64) -> f64 {
    let [x, z] = [f64::from(x), f64::from(z)];
    let along = (x * angle.cos() - z * angle.sin()) / f64::from(length);
    let across = (x * angle.sin() + z * angle.cos()) / f64::from(breadth);
    along * along + across * across - 1.0
}

fn half(scale: f32) -> i32 {
    (scale / 2.0).ceil() as i32
}

/// The radius of a layer of a round iceberg above the water
fn round_radius(random: &mut WorldRandom, y: i32, height: i32, width: i32) -> i32 {
    let [height_f, width_f] = [height as f32, width as f32];
    let steepness = 3.5 - random.float();
    let mut scale = (1.0 - (y * y) as f32 / (height_f * steepness)) * width_f;
    if height > 15 + random.below(5) {
        let y = if y < 3 + random.below(6) { y / 2 } else { y };
        scale = (1.0 - y as f32 / (height_f * steepness * 0.4)) * width_f;
    }
    half(scale)
}

fn ellipse_radius(y: i32, height: i32, width: i32) -> i32 {
    half((1.0 - (y * y) as f32 / height as f32) * width as f32)
}

/// The radius of a layer below the water
fn steep_radius(random: &mut WorldRandom, depth: i32, height: i32, width: i32) -> i32 {
    let steepness = 1.0 + random.float() / 2.0;
    half((1.0 - depth as f32 / (height as f32 * steepness)) * width as f32)
}

impl Iceberg {
    pub fn place(&self, site: &mut Site<'_>, [x, _, z]: Pos) -> bool {
        let pos = [x, site.world.sea_level, z];
        let random = &mut site.random;
        let shape = Shape {
            has_snow: random.double() > 0.7,
            angle: random.double() * 2.0 * PI,
            length: 11 - random.below(5),
            breadth: 3 + random.below(3),
            is_ellipse: random.double() > 0.7,
        };
        let mut height = if shape.is_ellipse {
            random.below(6) + 6
        } else {
            random.below(15) + 3
        };
        if !shape.is_ellipse && random.double() > 0.9 {
            height += random.below(19) + 7;
        }
        let depth = (height + random.below(11)).min(18);
        let width = (height + random.below(7) - random.below(5)).min(ROUND_SIZE);
        let size = if shape.is_ellipse {
            shape.length
        } else {
            ROUND_SIZE
        };

        for x in -size..size {
            for z in -size..size {
                for y in 0..height {
                    let radius = if shape.is_ellipse {
                        ellipse_radius(y, height, width)
                    } else {
                        round_radius(&mut site.random, y, height, width)
                    };
                    if shape.is_ellipse || x < radius {
                        self.place_block(site, pos, [x, y, z], height, [radius, size], shape);
                    }
                }
            }
        }
        smooth(&mut site.area, pos, width, height, shape);
        for x in -size..size {
            for z in -size..size {
                for y in (1 - depth..0).rev() {
                    let size = if shape.is_ellipse {
                        let share = (y * y) as f32 / (depth as f32 * 8.0);
                        (size as f32 * (1.0 - share)).ceil() as i32
                    } else {
                        size
                    };
                    let radius = steep_radius(&mut site.random, -y, depth, width);
                    if x < radius {
                        self.place_block(site, pos, [x, y, z], depth, [radius, size], shape);
                    }
                }
            }
        }
        let has_gap = site.random.double() > if shape.is_ellipse { 0.1 } else { 0.7 };
        if has_gap {
            cut_gap(site, pos, width, height, shape);
        }
        true
    }

    fn place_block(
        &self,
        site: &mut Site<'_>,
        center: Pos,
        offset: Pos,
        height: i32,
        [radius, size]: [i32; 2],
        shape: Shape,
    ) {
        let [x, y, z] = offset;
        let random = &mut site.random;
        let distance = if shape.is_ellipse {
            let from_top = height - y;
            let is_top = y > 0 && from_top <= 3;
            let breadth = shape.breadth - if is_top { 4 - from_top } else { 0 };
            ellipse_distance([x, z], size, breadth, shape.angle)
        } else {
            let uneven = 10.0 * random.float().clamp(0.2, 0.8) / radius as f32;
            f64::from(uneven) + f64::from(x * x) + f64::from(z * z) - f64::from(radius * radius)
        };
        if distance >= 0.0 {
            return;
        }
        let edge = if shape.is_ellipse {
            -0.5
        } else {
            f64::from(-6 - random.below(3))
        };
        if distance > edge && random.double() > 0.9 {
            return;
        }
        let pos = add(center, offset);
        let old = site.area.get(pos);
        if !old.facts().is_air && !is_one_of(old, &[SNOW_BLOCK, ICE, WATER]) {
            return;
        }
        let can_have_snow = !shape.is_ellipse || random.double() > 0.05;
        let snow_share = height / if shape.is_ellipse { 3 } else { 2 };
        let has_snow = shape.has_snow
            && !is_same(old, WATER)
            && f64::from(height - y)
                <= f64::from(random.below(snow_share.max(1))) + f64::from(height) * 0.6
            && can_have_snow;
        site.area
            .set(pos, if has_snow { SNOW_BLOCK } else { self.state.0 });
    }
}

/// Removes single blocks at the border of the part above the water.
fn smooth(area: &mut Area<'_>, center: Pos, width: i32, height: i32, shape: Shape) {
    let size = if shape.is_ellipse {
        shape.length
    } else {
        width / 2
    };
    for x in -size..=size {
        for z in -size..=size {
            for y in 0..=height {
                let pos = add(center, [x, y, z]);
                let state = area.get(pos);
                let is_ice = is_iceberg(state);
                if !is_ice && !is_same(state, SNOW) {
                    continue;
                }
                if area.is_air(below(pos)) {
                    area.set(pos, AIR);
                    area.set(above(pos), AIR);
                } else if is_ice {
                    let is_open = |side: &Direction| !is_iceberg(area.get(step(pos, *side, 1)));
                    if HORIZONTAL.iter().filter(|side| is_open(side)).count() >= 3 {
                        area.set(pos, AIR);
                    }
                }
            }
        }
    }
}

fn cut_gap(site: &mut Site<'_>, center: Pos, width: i32, height: i32, shape: Shape) {
    let random = &mut site.random;
    let signs = [(); 2].map(|()| if random.bool() { -1 } else { 1 });
    let mut offsets = [(); 2].map(|()| {
        let offset = random.below((width / 2 - 2).max(1));
        if random.bool() {
            width / 2 + 1 - random.below((width - width / 2 - 1).max(1))
        } else {
            offset
        }
    });
    if shape.is_ellipse {
        offsets = [random.below((shape.length - 5).max(1)); 2];
    }
    let middle = [signs[0] * offsets[0], signs[1] * offsets[1]];
    let angle = if shape.is_ellipse {
        shape.angle + FRAC_PI_2
    } else {
        random.double() * 2.0 * PI
    };
    for y in 0..height - 3 {
        let radius = round_radius(&mut site.random, y, height, width);
        carve(&mut site.area, center, middle, y, radius, angle, shape);
    }
    let mut y = -1;
    while y > site.random.below(5) - height {
        let radius = steep_radius(&mut site.random, -y, height, width);
        carve(&mut site.area, center, middle, y, radius, angle, shape);
        y -= 1;
    }
}

/// Removes a layer of the gap.
fn carve(
    area: &mut Area<'_>,
    center: Pos,
    middle: [i32; 2],
    y: i32,
    radius: i32,
    angle: f64,
    shape: Shape,
) {
    let length = radius + 1 + shape.length / 3;
    let breadth = (radius - 3).min(3) + shape.breadth / 2 - 1;
    for x in -length..length {
        for z in -length..length {
            let from_middle = [x - middle[0], z - middle[1]];
            let pos = add(center, [x, y, z]);
            if ellipse_distance(from_middle, length, breadth, angle) >= 0.0
                || !is_iceberg(area.get(pos))
            {
                continue;
            }
            if y < 0 {
                area.set(pos, WATER);
            } else {
                area.set(pos, AIR);
                if is_same(area.get(above(pos)), SNOW) {
                    area.set(above(pos), AIR);
                }
            }
        }
    }
}
