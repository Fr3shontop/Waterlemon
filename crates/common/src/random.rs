//! Numbers that only look random. They are not meant for secrets.

use std::hash::{BuildHasher, RandomState};

/// The output function of SplitMix64: every bit of the input changes about half
/// of the bits of the result.
pub fn mix(value: u64) -> u64 {
    let value = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let value = (value ^ value >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let value = (value ^ value >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ value >> 31
}

/// SplitMix64, a fast generator. Equal seeds give equal numbers.
#[derive(Debug, Clone)]
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Other numbers in every run of the program.
    pub fn unpredictable() -> Self {
        Self(RandomState::new().hash_one(0_u8))
    }

    /// A number from 0 to `limit - 1`.
    pub fn below(&mut self, limit: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        ((u128::from(mix(self.0)) * u128::from(limit)) >> 64) as u64
    }

    /// A number from 0 to 1, without 1 itself.
    pub fn fraction(&mut self) -> f64 {
        const STEPS: u64 = 1 << 53;
        self.below(STEPS) as f64 / STEPS as f64
    }

    /// Every whole number from `low` to `high` with the same chance.
    pub fn between(&mut self, low: i32, high: i32) -> i32 {
        let count = i64::from(high) - i64::from(low) + 1;
        let offset = self.below(u64::try_from(count).unwrap_or(1));
        low.saturating_add_unsigned(u32::try_from(offset).unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_stay_in_their_range_and_reach_all_of_it() {
        let mut random = Random::new(1);
        let mut found = [0; 4];
        for _ in 0..1000 {
            found[random.between(-1, 2) as usize & 3] += 1;
            assert!((0.0..1.0).contains(&random.fraction()));
            assert!(random.below(3) < 3);
        }
        assert!(
            found.iter().all(|count| (180..320).contains(count)),
            "{found:?}"
        );
        assert_eq!(random.between(5, 5), 5);
        assert_eq!(random.between(5, 4), 5);
        assert_eq!(random.below(0), 0);
        let average = (0..1000).map(|_| random.fraction()).sum::<f64>() / 1000.0;
        assert!((0.45..0.55).contains(&average), "{average}");
    }

    #[test]
    fn seeds_decide_about_the_numbers() {
        let numbers = |mut random: Random| [(); 8].map(|()| random.below(u64::MAX));
        assert_eq!(numbers(Random::new(7)), numbers(Random::new(7)));
        assert_ne!(numbers(Random::new(7)), numbers(Random::new(8)));
        assert_ne!(
            numbers(Random::unpredictable()),
            numbers(Random::unpredictable())
        );
    }
}
