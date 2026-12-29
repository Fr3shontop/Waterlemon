//! A regular grid of points for which something is calculated at once.

/// The points `min + index * step` on every axis.
///
/// Values for them are stored in columns: first all heights at the first place,
/// then those at the next `x`, and at last the next `z`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Volume {
    /// The number of points along x, y and z
    pub size: [usize; 3],
    pub min: [i32; 3],
    pub step: [i32; 3],
}

impl Volume {
    pub fn len(&self) -> usize {
        self.size.iter().product()
    }

    /// The coordinates of all points along an axis: 0 is x, 1 is y and 2 is z.
    pub fn axis(
        &self,
        axis: usize,
    ) -> impl DoubleEndedIterator<Item = i32> + ExactSizeIterator + use<> {
        let (min, step) = (self.min[axis], self.step[axis]);
        (0..self.size[axis] as i32).map(move |index| min + index * step)
    }

    /// The x and z of all columns in the order of the values
    pub fn columns(&self) -> impl Iterator<Item = [i32; 2]> + use<> {
        let volume = *self;
        self.axis(2)
            .flat_map(move |z| volume.axis(0).map(move |x| [x, z]))
    }

    /// The position of a point in the list of values
    pub fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        y + (x + z * self.size[0]) * self.size[1]
    }

    /// The position of the value for a block, if it is one of the points
    pub fn index_of(&self, block: [i32; 3]) -> Option<usize> {
        let mut index = [0; 3];
        for axis in 0..3 {
            let distance = block[axis] - self.min[axis];
            if distance < 0 || distance % self.step[axis] != 0 {
                return None;
            }
            index[axis] = (distance / self.step[axis]) as usize;
            if index[axis] >= self.size[axis] {
                return None;
            }
        }
        Some(self.index(index))
    }
}
