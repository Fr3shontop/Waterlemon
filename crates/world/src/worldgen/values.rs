//! Random values like the data describes them, and heights in a world.

use std::f64::consts::PI;
use std::sync::LazyLock;

use serde::Deserialize;

use super::random::WorldRandom;

/// Vanilla looks sines up in a table with this many entries for a full turn.
const SINE_COUNT: usize = 65_536;
static SINES: LazyLock<Vec<f32>> = LazyLock::new(|| {
    let sines = (0..SINE_COUNT).map(|index| (index as f64 / SINE_SCALE).sin() as f32);
    sines.collect()
});
const SINE_SCALE: f64 = SINE_COUNT as f64 / (2.0 * PI);

pub fn sin(angle: f32) -> f32 {
    let index = (f64::from(angle) * SINE_SCALE) as i64;
    SINES[index as usize % SINE_COUNT]
}

pub fn cos(angle: f32) -> f32 {
    let index = (f64::from(angle) * SINE_SCALE + SINE_COUNT as f64 / 4.0) as i64;
    SINES[index as usize % SINE_COUNT]
}

/// The layers that the generator fills
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layers {
    pub bottom: i32,
    pub count: i32,
}

/// A height in the world
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    Absolute(i32),
    AboveBottom(i32),
    BelowTop(i32),
}

impl Anchor {
    pub fn resolve(self, layers: Layers) -> i32 {
        match self {
            Self::Absolute(y) => y,
            Self::AboveBottom(offset) => layers.bottom + offset,
            Self::BelowTop(offset) => layers.bottom + layers.count - 1 - offset,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum IntValue {
    Constant(i32),
    Random(Box<RandomInt>),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RandomInt {
    Uniform {
        min_inclusive: i32,
        max_inclusive: i32,
    },
    /// Numbers in the middle are more common. Those of the plateau are all
    /// equally common.
    Trapezoid { min: i32, max: i32, plateau: i32 },
    BiasedToBottom {
        min_inclusive: i32,
        max_inclusive: i32,
    },
    VeryBiasedToBottom {
        min_inclusive: i32,
        max_inclusive: i32,
    },
    Clamped {
        source: IntValue,
        min_inclusive: i32,
        max_inclusive: i32,
    },
    ClampedNormal {
        mean: f32,
        deviation: f32,
        min_inclusive: i32,
        max_inclusive: i32,
    },
    WeightedList {
        distribution: Vec<Weighted<IntValue>>,
    },
}

impl IntValue {
    /// The smallest and the largest possible value
    pub fn range(&self) -> [i32; 2] {
        let kind = match self {
            Self::Constant(value) => return [*value; 2],
            Self::Random(kind) => &**kind,
        };
        match kind {
            RandomInt::Trapezoid { min, max, .. } => [*min, *max],
            RandomInt::Uniform {
                min_inclusive,
                max_inclusive,
            }
            | RandomInt::BiasedToBottom {
                min_inclusive,
                max_inclusive,
            }
            | RandomInt::VeryBiasedToBottom {
                min_inclusive,
                max_inclusive,
            }
            | RandomInt::ClampedNormal {
                min_inclusive,
                max_inclusive,
                ..
            } => [*min_inclusive, *max_inclusive],
            RandomInt::Clamped {
                source,
                min_inclusive,
                max_inclusive,
            } => {
                let [min, max] = source.range();
                [min.max(*min_inclusive), max.min(*max_inclusive)]
            }
            RandomInt::WeightedList { distribution } => {
                let ranges = distribution.iter().map(|entry| entry.data.range());
                let ranges = ranges.reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])]);
                ranges.unwrap_or([0; 2])
            }
        }
    }

    pub fn sample(&self, random: &mut WorldRandom) -> i32 {
        let kind = match self {
            Self::Constant(value) => return *value,
            Self::Random(kind) => &**kind,
        };
        match kind {
            RandomInt::Uniform {
                min_inclusive,
                max_inclusive,
            } => random.between(*min_inclusive, *max_inclusive),
            RandomInt::Trapezoid { min, max, plateau } => {
                if *plateau == 0 && *max == -min {
                    return random.below(max + 1) - random.below(max + 1);
                }
                trapezoid(random, *min, *max, *plateau)
            }
            RandomInt::BiasedToBottom {
                min_inclusive,
                max_inclusive,
            } => {
                let limit = random.below(max_inclusive - min_inclusive + 1);
                min_inclusive + random.below(limit + 1)
            }
            RandomInt::VeryBiasedToBottom {
                min_inclusive,
                max_inclusive,
            } => {
                let limit = random.below(max_inclusive - min_inclusive + 1);
                let limit = random.below(limit + 1);
                min_inclusive + random.below(limit + 1)
            }
            RandomInt::Clamped {
                source,
                min_inclusive,
                max_inclusive,
            } => source.sample(random).clamp(*min_inclusive, *max_inclusive),
            RandomInt::ClampedNormal {
                mean,
                deviation,
                min_inclusive,
                max_inclusive,
            } => {
                let value = mean + random.gaussian() as f32 * deviation;
                value.clamp(*min_inclusive as f32, *max_inclusive as f32) as i32
            }
            RandomInt::WeightedList { distribution } => {
                pick(distribution, random).map_or(0, |value| value.sample(random))
            }
        }
    }
}

fn trapezoid(random: &mut WorldRandom, min: i32, max: i32, plateau: i32) -> i32 {
    let range = max - min;
    if plateau >= range {
        return random.between(min, max);
    }
    let start = (range - plateau) / 2;
    min + random.between(0, range - start) + random.between(0, start)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FloatValue {
    Constant(f32),
    Random(RandomFloat),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RandomFloat {
    Uniform {
        min_inclusive: f32,
        max_exclusive: f32,
    },
    Trapezoid {
        min: f32,
        max: f32,
        plateau: f32,
    },
    ClampedNormal {
        mean: f32,
        deviation: f32,
        min: f32,
        max: f32,
    },
}

impl FloatValue {
    pub fn sample(&self, random: &mut WorldRandom) -> f32 {
        let kind = match self {
            Self::Constant(value) => return *value,
            Self::Random(kind) => kind,
        };
        match kind {
            RandomFloat::Uniform {
                min_inclusive,
                max_exclusive,
            } => random.float() * (max_exclusive - min_inclusive) + min_inclusive,
            RandomFloat::Trapezoid { min, max, plateau } => {
                let range = max - min;
                let start = (range - plateau) / 2.0;
                min + random.float() * (range - start) + random.float() * start
            }
            RandomFloat::ClampedNormal {
                mean,
                deviation,
                min,
                max,
            } => clamped_normal(random, [*mean, *deviation], [*min, *max]),
        }
    }
}

/// A random number near the mean, but not outside of the range
pub fn clamped_normal(
    random: &mut WorldRandom,
    [mean, deviation]: [f32; 2],
    [min, max]: [f32; 2],
) -> f32 {
    (mean + random.gaussian() as f32 * deviation).clamp(min, max)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum HeightValue {
    Random(RandomHeight),
    Constant(Anchor),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RandomHeight {
    Uniform {
        min_inclusive: Anchor,
        max_inclusive: Anchor,
    },
    Trapezoid {
        min_inclusive: Anchor,
        max_inclusive: Anchor,
        #[serde(default)]
        plateau: i32,
    },
    VeryBiasedToBottom {
        min_inclusive: Anchor,
        max_inclusive: Anchor,
        #[serde(default = "one")]
        inner: i32,
    },
}

/// Does not need a random number if there is only one possible result.
fn up_to(random: &mut WorldRandom, min: i32, max: i32) -> i32 {
    if min < max {
        random.between(min, max)
    } else {
        min
    }
}

fn one() -> i32 {
    1
}

impl HeightValue {
    pub fn sample(&self, random: &mut WorldRandom, layers: Layers) -> i32 {
        let kind = match self {
            Self::Constant(anchor) => return anchor.resolve(layers),
            Self::Random(kind) => kind,
        };
        let (RandomHeight::Uniform {
            min_inclusive,
            max_inclusive,
        }
        | RandomHeight::Trapezoid {
            min_inclusive,
            max_inclusive,
            ..
        }
        | RandomHeight::VeryBiasedToBottom {
            min_inclusive,
            max_inclusive,
            ..
        }) = kind;
        let (min, max) = (min_inclusive.resolve(layers), max_inclusive.resolve(layers));
        if min > max {
            return min;
        }
        match kind {
            RandomHeight::Uniform { .. } => random.between(min, max),
            RandomHeight::Trapezoid { plateau, .. } => trapezoid(random, min, max, *plateau),
            RandomHeight::VeryBiasedToBottom { inner, .. } => {
                if max - min - inner < 0 {
                    return min;
                }
                let upper = up_to(random, min + inner, max);
                let upper = up_to(random, min, upper - 1);
                up_to(random, min, upper - 1 + inner)
            }
        }
    }
}

/// An entry of a list that is chosen more often with a higher weight
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weighted<T> {
    pub data: T,
    pub weight: i32,
}

/// Returns `None` if there is nothing to choose.
pub fn pick<'a, T>(entries: &'a [Weighted<T>], random: &mut WorldRandom) -> Option<&'a T> {
    let total = entries.iter().map(|entry| entry.weight).sum();
    if total <= 0 {
        return None;
    }
    let mut rest = random.below(total);
    let chosen = entries.iter().find(|entry| {
        rest -= entry.weight;
        rest < 0
    });
    chosen.map(|entry| &entry.data)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const LAYERS: Layers = Layers {
        bottom: -64,
        count: 384,
    };

    /// Draws six values for each of two seeds, like the recorder did.
    fn samples(mut sample: impl FnMut(&mut WorldRandom) -> String) -> Vec<String> {
        let randoms = [1, 2].map(WorldRandom::legacy);
        let samples = randoms.into_iter().flat_map(|mut random| {
            let samples: Vec<_> = (0..6).map(|_| sample(&mut random)).collect();
            samples
        });
        samples.collect()
    }

    fn feature(seed: i64, chunk: [i32; 2]) -> Vec<String> {
        let bits = |value: f64| format!("{:x}", value.to_bits());
        let mut random = WorldRandom::mixed(0);
        let decoration = random.seed_for_decoration(seed, chunk.map(|chunk| chunk * 16));
        random.seed_for_feature(decoration, 17, 9);
        let mut values = vec![
            format!("{decoration:x}"),
            format!("{:x}", random.float().to_bits()),
            random.below(1_000_000).to_string(),
            random.bool().to_string(),
            format!("{:x}", random.long()),
            bits(random.gaussian()),
            random.int().to_string(),
        ];
        random.seed_for_feature(decoration, 3, 10);
        values.extend([bits(random.gaussian()), random.below(1_000_000).to_string()]);
        values
    }

    #[test]
    fn values_are_those_of_vanilla() {
        let mut count = 0;
        for line in include_str!("data/values.txt").lines() {
            if line.starts_with('#') {
                continue;
            }
            let (what, expected) = line.split_once(" = ").expect("a result");
            let (kind, what) = what.split_once(' ').unwrap_or((what, ""));
            let place = || {
                let mut numbers = what.split(' ').map(|word| word.parse().expect("a number"));
                let mut next = || numbers.next().expect("a number");
                let (seed, x, z): (i64, i64, i64) = (next(), next(), next());
                (seed, [x, z].map(|value| value as i32))
            };
            let result = match kind {
                "int" => {
                    let value: IntValue = serde_json::from_str(what).expect("a value");
                    samples(|random| value.sample(random).to_string())
                }
                "float" => {
                    let value: FloatValue = serde_json::from_str(what).expect("a value");
                    samples(|random| format!("{:x}", value.sample(random).to_bits()))
                }
                "height" => {
                    let value: HeightValue = serde_json::from_str(what).expect("a value");
                    samples(|random| value.sample(random, LAYERS).to_string())
                }
                "carver" => {
                    let (seed, chunk) = place();
                    let mut random = WorldRandom::legacy(0);
                    random.seed_for_carver(seed, chunk);
                    let float = format!("{:x}", random.float().to_bits());
                    vec![float, random.below(1_000_000).to_string()]
                }
                "feature" => {
                    let (seed, chunk) = place();
                    feature(seed, chunk)
                }
                "sine" => {
                    let hash = (0..SINE_COUNT).fold(0xcbf2_9ce4_8422_2325_u64, |hash, index| {
                        let bits = SINES[index].to_bits();
                        (hash ^ u64::from(bits)).wrapping_mul(0x100_0000_01b3)
                    });
                    vec![format!("{hash:x}")]
                }
                other => panic!("{other}"),
            };
            assert_eq!(result.join(" "), expected, "{kind} {what}");
            count += 1;
        }
        assert_eq!(count, 31);
    }

    #[test]
    fn a_quarter_turn_leads_from_the_sine_to_the_cosine() {
        for angle in [-7.5, -1.0, 0.0, 0.3, 2.0, 100.0] {
            let expected = f64::from(angle);
            assert!((f64::from(sin(angle)) - expected.sin()).abs() < 2e-4);
            assert!((f64::from(cos(angle)) - expected.cos()).abs() < 2e-4);
        }
    }
}
