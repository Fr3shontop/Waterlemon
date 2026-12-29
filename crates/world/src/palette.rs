//! Compact storage for many values of which most are equal.

/// The most values that fit into one byte per position.
const MAX_FEW: usize = 256;

/// `N` values, e.g. the blocks of a section. Takes no memory per position if
/// all values are equal and one byte if there are at most 256 different ones.
#[derive(Debug, Clone)]
pub enum Palette<const N: usize> {
    One(u16),
    /// The positions of the values in `palette`, which has no duplicates but may
    /// have unused values.
    Few {
        palette: Vec<u16>,
        indices: Box<[u8; N]>,
    },
    Many(Box<[u16; N]>),
}

impl<const N: usize> Palette<N> {
    /// Finds the smallest storage for the values. Missing ones are 0.
    pub fn new(values: impl Iterator<Item = u16> + Clone) -> Self {
        let mut palette = Vec::new();
        let mut indices = Box::new([0; N]);
        // Most values are the same as the one before.
        let mut last = (None, 0);
        for (index, value) in indices.iter_mut().zip(values.clone()) {
            if last.0 != Some(value) {
                let position = palette.iter().position(|other| *other == value);
                let position = position.unwrap_or_else(|| {
                    palette.push(value);
                    palette.len() - 1
                });
                let Ok(position) = u8::try_from(position) else {
                    let mut all = Box::new([0; N]);
                    all.iter_mut().zip(values).for_each(|(to, from)| *to = from);
                    return Self::Many(all);
                };
                last = (Some(value), position);
            }
            *index = last.1;
        }
        match palette[..] {
            [] => Self::One(0),
            [value] => Self::One(value),
            _ => Self::Few { palette, indices },
        }
    }

    /// `index` must be less than `N`.
    pub fn get(&self, index: usize) -> u16 {
        match self {
            Self::One(value) => *value,
            Self::Few { palette, indices } => palette[usize::from(indices[index])],
            Self::Many(values) => values[index],
        }
    }

    /// Returns the old value. `index` must be less than `N`.
    pub fn set(&mut self, index: usize, value: u16) -> u16 {
        let old = self.get(index);
        if old == value {
            return old;
        }
        if let Self::One(only) = *self {
            *self = Self::Few {
                palette: vec![only],
                indices: Box::new([0; N]),
            };
        }
        if let Self::Few { palette, .. } = self
            && palette.len() == MAX_FEW
            && !palette.contains(&value)
        {
            // Some of the values may not be used any more.
            *self = self.compacted();
            if let Self::Few { palette, .. } = self
                && palette.len() == MAX_FEW
            {
                let mut all = Box::new([0; N]);
                all.iter_mut()
                    .zip(self.iter())
                    .for_each(|(to, from)| *to = from);
                *self = Self::Many(all);
            }
        }
        match self {
            // Cannot happen: `compacted` keeps the 256 different values.
            Self::One(only) => *only = value,
            Self::Few { palette, indices } => {
                let position = palette.iter().position(|other| *other == value);
                let position = position.unwrap_or_else(|| {
                    palette.push(value);
                    palette.len() - 1
                });
                indices[index] = position as u8;
            }
            Self::Many(values) => values[index] = value,
        }
        old
    }

    pub fn iter(&self) -> impl Iterator<Item = u16> + Clone + '_ {
        (0..N).map(|index| self.get(index))
    }

    /// The same values in the smallest storage.
    pub fn compacted(&self) -> Self {
        match self {
            Self::One(value) => Self::One(*value),
            _ => Self::new(self.iter()),
        }
    }

    /// Whether a value may be here. Cheaper than looking at every position.
    pub fn may_contain(&self, mut test: impl FnMut(u16) -> bool) -> bool {
        match self {
            Self::One(value) => test(*value),
            Self::Few { palette, .. } => palette.iter().any(|value| test(*value)),
            Self::Many(values) => values.iter().any(|value| test(*value)),
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn grows_with_the_number_of_different_values() {
        let mut palette = Palette::<512>::new(std::iter::repeat_n(7, 512));
        assert!(matches!(palette, Palette::One(7)));

        for index in 0..256 {
            assert_eq!(palette.set(index, 1000 + index as u16), 7);
        }
        // 256 new values and the old one.
        assert!(matches!(palette, Palette::Many(_)));
        assert_eq!(palette.get(255), 1255);
        assert_eq!(palette.get(256), 7);

        let first = Palette::<512>::new(palette.iter().map(|value| value.min(1100)));
        assert!(matches!(&first, Palette::Few { palette, .. } if palette.len() == 102));
    }

    #[test]
    fn unused_values_make_room_for_new_ones() {
        let mut palette = Palette::<16>::new(std::iter::repeat_n(0, 16));
        for value in 1..2000 {
            palette.set(3, value);
        }
        assert!(matches!(palette, Palette::Few { .. }));
        assert_eq!((palette.get(3), palette.get(4)), (1999, 0));
        assert!(matches!(palette.compacted(), Palette::Few { palette, .. } if palette.len() == 2));
    }

    proptest! {
        #[test]
        fn behaves_like_an_array(
            start in prop::collection::vec(0..300_u16, 600),
            changes in prop::collection::vec((0..600_usize, 0..400_u16), 0..400),
        ) {
            let mut expected = start.clone();
            let mut palette = Palette::<600>::new(start.into_iter());
            for (index, value) in changes {
                prop_assert_eq!(palette.set(index, value), expected[index]);
                expected[index] = value;
            }
            prop_assert!(palette.iter().eq(expected.iter().copied()));
            prop_assert!(palette.compacted().iter().eq(expected.iter().copied()));
            prop_assert!(palette.may_contain(|value| value == expected[0]));
        }
    }
}
