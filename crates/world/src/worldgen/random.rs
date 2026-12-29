//! The random numbers of vanilla.

use md5::{Digest, Md5};

const GOLDEN_RATIO: u64 = 0x9e37_79b9_7f4a_7c15;
const SILVER_RATIO: u64 = 0x6a09_e667_f3bc_c909;
/// Constants of `java.util.Random`
const MULTIPLIER: u64 = 0x5_DEEC_E66D;
const LEGACY_MASK: u64 = (1 << 48) - 1;

/// A generator of random numbers that gives the same ones as vanilla.
#[derive(Debug, Clone)]
pub struct WorldRandom {
    state: State,
    /// Normally distributed numbers are made in pairs.
    next_gaussian: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
enum State {
    /// Xoroshiro128++, for noises and biomes
    Modern(u64, u64),
    /// The numbers of Xoroshiro128++ in the shape of the older generator, for
    /// features
    Mixed(u64, u64),
    /// The generator of Java, for caves and structures
    Legacy(u64),
}

impl WorldRandom {
    pub fn modern(seed: i64) -> Self {
        let (low, high) = spread(seed);
        Self::from_bits(low, high)
    }

    pub fn mixed(seed: i64) -> Self {
        let Self { state, .. } = Self::modern(seed);
        let state = match state {
            State::Modern(low, high) => State::Mixed(low, high),
            state => state,
        };
        Self::from(state)
    }

    pub fn legacy(seed: i64) -> Self {
        Self::from(State::Legacy((seed as u64 ^ MULTIPLIER) & LEGACY_MASK))
    }

    fn from_bits(low: u64, high: u64) -> Self {
        Self::from(if low | high == 0 {
            State::Modern(GOLDEN_RATIO, SILVER_RATIO)
        } else {
            State::Modern(low, high)
        })
    }

    /// Starts again with another seed.
    pub fn set_seed(&mut self, seed: i64) {
        *self = match self.state {
            State::Modern(..) => Self::modern(seed),
            State::Mixed(..) => Self {
                // Vanilla forgets to remove this number.
                next_gaussian: self.next_gaussian,
                ..Self::mixed(seed)
            },
            State::Legacy(_) => Self::legacy(seed),
        };
    }

    /// Starts again for the caves that begin in a chunk.
    pub fn seed_for_carver(&mut self, seed: i64, [x, z]: [i32; 2]) {
        self.set_seed(seed);
        let x = i64::from(x).wrapping_mul(self.long());
        let z = i64::from(z).wrapping_mul(self.long());
        self.set_seed(x ^ z ^ seed);
    }

    /// Returns a number from which the seeds of all features in a chunk follow.
    /// `start` is the first block of the chunk.
    pub fn seed_for_decoration(&mut self, seed: i64, [x, z]: [i32; 2]) -> i64 {
        self.set_seed(seed);
        let x = i64::from(x).wrapping_mul(self.long() | 1);
        let z = i64::from(z).wrapping_mul(self.long() | 1);
        let result = x.wrapping_add(z) ^ seed;
        self.set_seed(result);
        result
    }

    /// Starts again for a feature. `decoration` is the number for the chunk.
    pub fn seed_for_feature(&mut self, decoration: i64, index: i32, step: i32) {
        let offset = i64::from(index) + i64::from(step) * 10_000;
        self.set_seed(decoration.wrapping_add(offset));
    }

    /// The highest `count` bits of the next number of the older generator.
    fn bits(&mut self, count: u32) -> i32 {
        match &mut self.state {
            State::Modern(low, high) | State::Mixed(low, high) => {
                (next(low, high) >> (64 - count)) as i32
            }
            State::Legacy(seed) => {
                *seed = seed.wrapping_mul(MULTIPLIER).wrapping_add(11) & LEGACY_MASK;
                (*seed >> (48 - count)) as i32
            }
        }
    }

    pub fn long(&mut self) -> i64 {
        if let State::Modern(low, high) = &mut self.state {
            return next(low, high) as i64;
        }
        let upper = i64::from(self.bits(32));
        (upper << 32).wrapping_add(self.bits(32).into())
    }

    pub fn int(&mut self) -> i32 {
        match self.state {
            State::Modern(..) => self.long() as i32,
            _ => self.bits(32),
        }
    }

    /// A number from 0 to `limit - 1`. The limit must be positive.
    pub fn below(&mut self, limit: i32) -> i32 {
        debug_assert!(limit > 0);
        if let State::Modern(..) = self.state {
            let limit = u64::from(limit as u32);
            let mut product = u64::from(self.int() as u32) * limit;
            if (product & 0xffff_ffff) < limit {
                let first_fair = (1 << 32) % limit;
                while (product & 0xffff_ffff) < first_fair {
                    product = u64::from(self.int() as u32) * limit;
                }
            }
            return (product >> 32) as i32;
        }
        if limit & (limit - 1) == 0 {
            return ((i64::from(limit) * i64::from(self.bits(31))) >> 31) as i32;
        }
        loop {
            let sample = self.bits(31);
            let result = sample % limit;
            if (sample - result).checked_add(limit - 1).is_some() {
                return result;
            }
        }
    }

    /// A number from `min` to `max`. Both are possible.
    pub fn between(&mut self, min: i32, max: i32) -> i32 {
        self.below(max - min + 1) + min
    }

    pub fn bool(&mut self) -> bool {
        match self.state {
            State::Modern(..) => self.long() & 1 != 0,
            _ => self.bits(1) != 0,
        }
    }

    /// A number from 0 to 1 without 1.
    pub fn float(&mut self) -> f32 {
        self.bits(24) as f32 * 2.0_f32.powi(-24)
    }

    /// A number from 0 to 1 without 1.
    pub fn double(&mut self) -> f64 {
        let bits = if let State::Modern(low, high) = &mut self.state {
            (next(low, high) >> 11) as i64
        } else {
            let upper = i64::from(self.bits(26));
            (upper << 27) + i64::from(self.bits(27))
        };
        bits as f64 * 2.0_f64.powi(-53)
    }

    /// A normally distributed number with the mean 0 and the deviation 1.
    pub fn gaussian(&mut self) -> f64 {
        if let Some(number) = self.next_gaussian.take() {
            return number;
        }
        loop {
            let x = 2.0 * self.double() - 1.0;
            let y = 2.0 * self.double() - 1.0;
            let square = x * x + y * y;
            if square < 1.0 && square != 0.0 {
                let factor = (-2.0 * square.ln() / square).sqrt();
                self.next_gaussian = Some(y * factor);
                return x * factor;
            }
        }
    }

    /// A new generator that depends on the state of this one.
    pub fn fork(&mut self) -> Self {
        match self.state {
            State::Legacy(_) => Self::legacy(self.long()),
            _ => {
                let (low, high) = self.pair();
                Self::from_bits(low, high)
            }
        }
    }

    /// A source of generators for places and names.
    pub fn fork_positional(&mut self) -> PositionalRandom {
        match self.state {
            State::Legacy(_) => PositionalRandom::Legacy(self.long()),
            _ => {
                let (low, high) = self.pair();
                PositionalRandom::Modern(low, high)
            }
        }
    }

    fn pair(&mut self) -> (u64, u64) {
        match &mut self.state {
            State::Modern(low, high) | State::Mixed(low, high) => {
                (next(low, high), next(low, high))
            }
            State::Legacy(_) => (self.long() as u64, self.long() as u64),
        }
    }
}

impl From<State> for WorldRandom {
    fn from(state: State) -> Self {
        Self {
            state,
            next_gaussian: None,
        }
    }
}

/// Makes a generator for every place or name. The order does not matter.
#[derive(Debug, Clone, Copy)]
pub enum PositionalRandom {
    Modern(u64, u64),
    Legacy(i64),
}

impl PositionalRandom {
    pub fn at(self, x: i32, y: i32, z: i32) -> WorldRandom {
        let place = position_seed(x, y, z);
        match self {
            Self::Modern(low, high) => WorldRandom::from_bits(place as u64 ^ low, high),
            Self::Legacy(seed) => WorldRandom::legacy(place ^ seed),
        }
    }

    pub fn for_name(self, name: &str) -> WorldRandom {
        match self {
            Self::Modern(low, high) => {
                let hash = u128::from_be_bytes(Md5::digest(name).into());
                WorldRandom::from_bits((hash >> 64) as u64 ^ low, hash as u64 ^ high)
            }
            Self::Legacy(seed) => WorldRandom::legacy(i64::from(java_hash(name)) ^ seed),
        }
    }
}

/// Step of Xoroshiro128++
fn next(low: &mut u64, high: &mut u64) -> u64 {
    let result = low.wrapping_add(*high).rotate_left(17).wrapping_add(*low);
    *high ^= *low;
    *low = low.rotate_left(49) ^ *high ^ (*high << 21);
    *high = high.rotate_left(28);
    result
}

/// Makes 128 bits of a seed.
fn spread(seed: i64) -> (u64, u64) {
    let low = seed as u64 ^ SILVER_RATIO;
    (stafford(low), stafford(low.wrapping_add(GOLDEN_RATIO)))
}

/// The variant 13 of the mixing functions by David Stafford
fn stafford(value: u64) -> u64 {
    let value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

/// Vanilla multiplies `x` with 32 bits and `z` with 64.
fn position_seed(x: i32, y: i32, z: i32) -> i64 {
    let x = i64::from(x.wrapping_mul(3_129_871));
    let seed = x ^ i64::from(z).wrapping_mul(116_129_781) ^ i64::from(y);
    let square = seed.wrapping_mul(seed).wrapping_mul(42_317_861);
    square.wrapping_add(seed.wrapping_mul(11)) >> 16
}

/// `String.hashCode` of Java
fn java_hash(text: &str) -> i32 {
    text.encode_utf16().fold(0, |hash: i32, unit| {
        hash.wrapping_mul(31).wrapping_add(unit.into())
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn numbers(mut random: WorldRandom) -> Vec<String> {
        let long = |random: &mut WorldRandom| format!("{:x}", random.long());
        let gaussian = |random: &mut WorldRandom| format!("{:x}", random.gaussian().to_bits());
        let mut numbers = vec![long(&mut random), random.int().to_string()];
        let limits = [1, 3, 16, 1_000_003, 2_000_000_000];
        numbers.extend(limits.map(|limit| random.below(limit).to_string()));
        numbers.push(random.bool().to_string());
        numbers.push(format!("{:x}", random.float().to_bits()));
        numbers.push(format!("{:x}", random.double().to_bits()));
        numbers.extend([(); 3].map(|()| gaussian(&mut random)));
        numbers.push(long(&mut random));
        numbers
    }

    #[test]
    fn numbers_are_those_of_vanilla() {
        let mut count = 0;
        for line in include_str!("data/noise.txt").lines() {
            let mut words = line.split(' ');
            let kind = words.next().expect("a kind");
            let Some(random) = kind.split('-').next().and_then(|kind| match kind {
                "modern" => Some(WorldRandom::modern as fn(i64) -> WorldRandom),
                "legacy" => Some(WorldRandom::legacy as fn(i64) -> WorldRandom),
                _ => None,
            }) else {
                continue;
            };
            let seed = words.next().expect("a seed").parse().expect("a number");
            let mut random = random(seed);
            let long = |mut random: WorldRandom| format!("{:x}", random.long());
            let result = match kind.split_once('-').map(|(_, what)| what) {
                None => numbers(random),
                Some("hash") => {
                    let source = random.fork_positional();
                    let names = ["minecraft:offset", "octave_-7"];
                    names.map(|name| long(source.for_name(name))).to_vec()
                }
                Some("at") => {
                    let source = random.fork_positional();
                    let far = 29_999_999;
                    let places = [(0, 0, 0), (-5, 70, 123_456), (far, -64, -far)];
                    places.map(|(x, y, z)| long(source.at(x, y, z))).to_vec()
                }
                // The official values were taken after another fork.
                Some("fork") => {
                    random.fork_positional();
                    vec![long(random.fork())]
                }
                other => panic!("{other:?}"),
            };
            assert_eq!(result, words.collect::<Vec<_>>(), "{kind} {seed}");
            count += 1;
        }
        assert_eq!(count, 48);
    }
}
