//! Which chunks a player has.

use std::collections::HashSet;

use waterlemon_common::ChunkPos;

/// The chunks around a player, a square with the player in the middle.
pub struct ChunkView {
    center: ChunkPos,
    /// The distance to the outermost chunks.
    radius: i32,
    sent: HashSet<ChunkPos>,
}

impl ChunkView {
    pub fn new(center: ChunkPos, radius: u8) -> Self {
        Self {
            center,
            radius: radius.into(),
            sent: HashSet::new(),
        }
    }

    pub fn center(&self) -> ChunkPos {
        self.center
    }

    /// Moves the view and returns the sent chunks that are no longer in it.
    pub fn move_to(&mut self, center: ChunkPos) -> Vec<ChunkPos> {
        self.center = center;
        let radius = self.radius;
        self.sent
            .extract_if(|chunk| distance(*chunk, center) > radius)
            .collect()
    }

    /// Whether the player has every chunk in the view.
    pub fn is_complete(&self) -> bool {
        // Only chunks in the view are ever stored.
        let side = 2 * self.radius.unsigned_abs() as usize + 1;
        self.sent.len() == side * side
    }

    /// Returns up to `count` missing chunks, the nearest first, and counts them
    /// as sent.
    pub fn take_missing(&mut self, count: usize) -> Vec<ChunkPos> {
        let ChunkPos { x, z } = self.center;
        let range = -self.radius..=self.radius;
        let mut missing: Vec<_> = range
            .clone()
            .flat_map(|dx| range.clone().map(move |dz| (dx, dz)))
            .map(|(dx, dz)| ChunkPos {
                x: x + dx,
                z: z + dz,
            })
            .filter(|chunk| !self.sent.contains(chunk))
            .collect();
        missing.sort_by_key(|chunk| (chunk.x - x).pow(2) + (chunk.z - z).pow(2));
        missing.truncate(count);
        self.sent.extend(&missing);
        missing
    }
}

fn distance(a: ChunkPos, b: ChunkPos) -> i32 {
    (a.x - b.x).abs().max((a.z - b.z).abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(x: i32, z: i32) -> ChunkPos {
        ChunkPos { x, z }
    }

    #[test]
    fn missing_chunks_come_from_the_nearest_to_the_farthest() {
        let mut view = ChunkView::new(chunk(-5, 7), 1);

        assert_eq!(view.take_missing(1), [chunk(-5, 7)]);
        assert!(!view.is_complete());
        let rest = view.take_missing(100);
        assert_eq!(rest.len(), 8);
        // The corners are farther away than the sides.
        assert!(rest[..4].iter().all(|side| side.x == -5 || side.z == 7));
        assert!(view.is_complete());
        assert_eq!(view.take_missing(100), []);
    }

    #[test]
    fn moving_replaces_only_the_chunks_at_the_edge() {
        let mut view = ChunkView::new(chunk(0, 0), 1);
        view.take_missing(100);

        let mut outside = view.move_to(chunk(1, 0));
        outside.sort_by_key(|chunk| chunk.z);
        assert_eq!(outside, [chunk(-1, -1), chunk(-1, 0), chunk(-1, 1)]);
        assert!(!view.is_complete());
        let new = view.take_missing(100);
        assert_eq!(new.len(), 3);
        assert!(new.iter().all(|chunk| chunk.x == 2));

        assert_eq!(view.move_to(chunk(100, 100)).len(), 9);
        assert_eq!(view.take_missing(100).len(), 9);
    }
}
