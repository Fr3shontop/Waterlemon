//! A set of places with the order of vanilla.

use super::area::Pos;

/// Returns its places in the same order as a `HashSet` of Java. Vanilla goes
/// through such sets, so the order decides which place gets which random number.
#[derive(Debug, Default)]
pub struct PlaceSet {
    /// Their number is always a power of two.
    buckets: Vec<Vec<Pos>>,
    count: usize,
}

const FIRST_BUCKETS: usize = 16;
/// A long bucket makes a small set grow.
const LONG_BUCKET: usize = 8;
const SMALL_SET: usize = 64;

impl PlaceSet {
    fn bucket(&self, [x, y, z]: Pos) -> usize {
        let hash = z.wrapping_mul(31).wrapping_add(y);
        let hash = hash.wrapping_mul(31).wrapping_add(x) as u32;
        (hash ^ (hash >> 16)) as usize & (self.buckets.len() - 1)
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn contains(&self, pos: Pos) -> bool {
        !self.is_empty() && self.buckets[self.bucket(pos)].contains(&pos)
    }

    pub fn insert(&mut self, pos: Pos) {
        if self.buckets.is_empty() {
            self.buckets = vec![Vec::new(); FIRST_BUCKETS];
        }
        let index = self.bucket(pos);
        let bucket = &mut self.buckets[index];
        if bucket.contains(&pos) {
            return;
        }
        bucket.push(pos);
        self.count += 1;
        let length = bucket.len();
        let is_long = length > LONG_BUCKET && self.buckets.len() < SMALL_SET;
        if is_long || self.count > self.buckets.len() * 3 / 4 {
            self.grow();
        }
    }

    fn grow(&mut self) {
        let buckets = vec![Vec::new(); self.buckets.len() * 2];
        for pos in std::mem::replace(&mut self.buckets, buckets).concat() {
            let index = self.bucket(pos);
            self.buckets[index].push(pos);
        }
    }

    /// Removes the first place.
    pub fn pop(&mut self) -> Option<Pos> {
        let mut buckets = self.buckets.iter_mut();
        let bucket = buckets.find(|bucket| !bucket.is_empty())?;
        self.count -= 1;
        Some(bucket.remove(0))
    }

    pub fn iter(&self) -> impl Iterator<Item = Pos> {
        self.buckets.iter().flatten().copied()
    }
}

impl FromIterator<Pos> for PlaceSet {
    fn from_iter<T: IntoIterator<Item = Pos>>(places: T) -> Self {
        let mut set = Self::default();
        for pos in places {
            set.insert(pos);
        }
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Recorded from a `HashSet` with the class `BlockPos` of vanilla
    const ORDER: [Pos; 7] = [
        [0, 64, 0],
        [16, 64, 0],
        [32, 64, 0],
        [0, 63, 1],
        [4, 64, 0],
        [2100, 12, -3000],
        [-1, 70, -5],
    ];

    #[test]
    fn places_have_the_order_of_a_set_in_java() {
        let places = [0, 4, 1, 6, 3, 5, 2, 0].map(|index| ORDER[index]);
        let mut set = places.into_iter().collect::<PlaceSet>();
        assert_eq!(set.iter().collect::<Vec<_>>(), ORDER);
        assert_eq!(set.pop(), Some(ORDER[0]));
        assert!(!set.contains(ORDER[0]) && set.contains(ORDER[1]));
        assert_eq!(set.iter().count(), 6);
    }

    #[test]
    fn a_set_with_more_than_three_quarters_grows() {
        let row = |count| (0..count).map(|x| [x * 16, 0, 0]);
        let order = |count| row(count).collect::<PlaceSet>().iter().collect::<Vec<_>>();
        assert_eq!(order(8), row(8).collect::<Vec<_>>());
        // They are all in one bucket, so the ninth makes the set grow, too.
        let expected = [0, 2, 4, 6, 8, 1, 3, 5, 7].map(|x| [x * 16, 0, 0]);
        assert_eq!(order(9), expected);
    }
}
