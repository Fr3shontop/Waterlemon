//! Choose the places of features in a chunk.

use serde::Deserialize;

use super::Site;
use super::area::{HeightKind, Pos, add, step};
use super::blocks::Side;
use super::predicate::Predicate;
use crate::worldgen::biome::BIOME_NOISE;
use crate::worldgen::values::{HeightValue, IntValue};

/// The scale of the noise for places that have more flowers than others
const FLOWER_SCALE: f64 = 200.0;

/// Makes other places from a place, or none if it does not fit.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Placement {
    Count {
        count: IntValue,
    },
    NoiseBasedCount {
        noise_to_count_ratio: i32,
        noise_factor: f64,
        #[serde(default)]
        noise_offset: f64,
    },
    NoiseThresholdCount {
        noise_level: f64,
        below_noise: i32,
        above_noise: i32,
    },
    InSquare,
    HeightRange {
        height: HeightValue,
    },
    Heightmap {
        heightmap: HeightKind,
    },
    Offset {
        x: IntValue,
        y: IntValue,
        z: IntValue,
    },
    Cuboid {
        xz_size: IntValue,
        y_size: IntValue,
        include_edges: bool,
        include_interior: bool,
    },
    EnvironmentScan {
        direction_of_search: Side,
        target_condition: Box<Predicate>,
        allowed_search_condition: Option<Box<Predicate>>,
        max_steps: u32,
    },
    RarityFilter {
        chance: i32,
    },
    RandomChance {
        chance: f32,
    },
    SurfaceRelativeThresholdFilter {
        heightmap: HeightKind,
        min_inclusive: Option<i32>,
        max_inclusive: Option<i32>,
    },
    SurfaceWaterDepthFilter {
        max_water_depth: i32,
    },
    BlockPredicateFilter {
        predicate: Predicate,
    },
    /// Only where the biome has the feature
    Biome,
}

impl Placement {
    /// Adds the places to the list of the site. `biomes` are those that have
    /// the feature, one bit for each.
    pub fn spread(&self, site: &mut Site<'_>, pos: Pos, biomes: u64) {
        let [x, y, z] = pos;
        let next = match self {
            Self::Count { count } => {
                let count = count.sample(&mut site.random);
                return site.repeat(pos, count);
            }
            Self::NoiseBasedCount {
                noise_to_count_ratio,
                noise_factor,
                noise_offset,
            } => {
                let [x, z] = [x, z].map(|value| f64::from(value) / noise_factor);
                let noise = f64::from(BIOME_NOISE.get(x, z));
                let count = (noise + noise_offset) * f64::from(*noise_to_count_ratio);
                return site.repeat(pos, count.ceil() as i32);
            }
            Self::NoiseThresholdCount {
                noise_level,
                below_noise,
                above_noise,
            } => {
                let [x, z] = [x, z].map(|value| f64::from(value) / FLOWER_SCALE);
                let is_below = f64::from(BIOME_NOISE.get(x, z)) < *noise_level;
                return site.repeat(pos, if is_below { *below_noise } else { *above_noise });
            }
            Self::InSquare => {
                let x = site.random.below(16) + x;
                let z = site.random.below(16) + z;
                Some([x, y, z])
            }
            Self::HeightRange { height } => {
                Some([x, height.sample(&mut site.random, site.world.layers), z])
            }
            Self::Heightmap { heightmap } => {
                let y = site.area.height(*heightmap, x, z);
                (y > site.world.layers.bottom).then_some([x, y, z])
            }
            Self::Offset {
                x: dx,
                y: dy,
                z: dz,
            } => {
                let random = &mut site.random;
                Some(add(pos, [dx, dy, dz].map(|value| value.sample(random))))
            }
            Self::Cuboid {
                xz_size,
                y_size,
                include_edges,
                include_interior,
            } => {
                let height = y_size.sample(&mut site.random);
                let width = xz_size.sample(&mut site.random);
                let length = xz_size.sample(&mut site.random);
                for dx in 0..=width {
                    for dy in 0..=height {
                        for dz in 0..=length {
                            let sides = [(dx, width), (dy, height), (dz, length)];
                            let sides = sides.iter().filter(|(at, end)| *at == 0 || at == end);
                            let is_used = match sides.count() {
                                0 => *include_interior,
                                1 => true,
                                _ => *include_edges,
                            };
                            if is_used {
                                site.places.push(add(pos, [dx, dy, dz]));
                            }
                        }
                    }
                }
                None
            }
            Self::EnvironmentScan {
                direction_of_search,
                target_condition,
                allowed_search_condition,
                max_steps,
            } => {
                let area = &site.area;
                let is_allowed = |pos| {
                    let condition = allowed_search_condition.as_ref();
                    condition.is_none_or(|condition| condition.test(area, pos))
                };
                if !is_allowed(pos) {
                    return;
                }
                let mut pos = pos;
                for _ in 0..*max_steps {
                    if target_condition.test(area, pos) {
                        break;
                    }
                    pos = step(pos, direction_of_search.0, 1);
                    if !area.is_in_height(pos[1]) {
                        return;
                    }
                    if !is_allowed(pos) {
                        break;
                    }
                }
                target_condition.test(area, pos).then_some(pos)
            }
            Self::RarityFilter { chance } => {
                (site.random.float() < 1.0 / *chance as f32).then_some(pos)
            }
            Self::RandomChance { chance } => (site.random.float() < *chance).then_some(pos),
            Self::SurfaceRelativeThresholdFilter {
                heightmap,
                min_inclusive,
                max_inclusive,
            } => {
                let distance = y - site.area.height(*heightmap, x, z);
                let is_inside = min_inclusive.is_none_or(|min| min <= distance)
                    && max_inclusive.is_none_or(|max| distance <= max);
                is_inside.then_some(pos)
            }
            Self::SurfaceWaterDepthFilter { max_water_depth } => {
                let floor = site.area.height(HeightKind::OceanFloor, x, z);
                let surface = site.area.height(HeightKind::WorldSurface, x, z);
                (surface - floor <= *max_water_depth).then_some(pos)
            }
            Self::BlockPredicateFilter { predicate } => {
                predicate.test(&site.area, pos).then_some(pos)
            }
            Self::Biome => {
                let biome = site.area.biomes.of_block(pos);
                (biomes >> biome & 1 != 0).then_some(pos)
            }
        };
        site.places.extend(next);
    }
}
