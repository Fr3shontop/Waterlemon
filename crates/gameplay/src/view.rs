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

    /// Whether the player has this chunk.
    pub fn has(&self, chunk: ChunkPos) -> bool {
        self.sent.contains(&chunk)
    }

    /// Whether the player has this chunk, but not all chunks around it. The
    /// client cannot know then which light comes from there. The next chunks to
    /// the center count as well, because the player may just have moved.
    pub fn is_at_edge(&self, chunk: ChunkPos) -> bool {
        self.has(chunk) && distance(chunk, self.center) >= self.radius - 1
    }

    /// Whether the player has every chunk in the view.
    pub fn is_complete(&self) -> bool {
        // Only chunks in the view are ever stored.
        let side = 2 * self.radius.unsigned_abs() as usize + 1;
        self.sent.len() == side * side
    }

    /// Returns up to `count` missing chunks that are ready, the nearest first,
    /// and counts them as sent. `offsets` are from [`nearest_first`].
    pub fn take_missing(
        &mut self,
        offsets: &[ChunkPos],
        count: usize,
        is_ready: impl Fn(ChunkPos) -> bool,
    ) -> Vec<ChunkPos> {
        let missing: Vec<_> = offsets
            .iter()
            .map(|offset| at_offset(self.center, *offset))
            .filter(|chunk| distance(*chunk, self.center) <= self.radius)
            .filter(|chunk| !self.sent.contains(chunk) && is_ready(*chunk))
            .take(count)
            .collect();
        self.sent.extend(&missing);
        missing
    }
}

/// The offsets of all chunks in a square around a player, starting with the
/// nearest.
pub fn nearest_first(radius: u8) -> Vec<ChunkPos> {
    let radius = i32::from(radius);
    let mut offsets: Vec<_> = (-radius..=radius)
        .flat_map(|x| (-radius..=radius).map(move |z| ChunkPos { x, z }))
        .collect();
    offsets.sort_by_key(|offset| offset.x.pow(2) + offset.z.pow(2));
    offsets
}

pub fn at_offset(center: ChunkPos, offset: ChunkPos) -> ChunkPos {
    ChunkPos {
        x: center.x + offset.x,
        z: center.z + offset.z,
    }
}

pub fn distance(a: ChunkPos, b: ChunkPos) -> i32 {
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
        let offsets = nearest_first(2);
        let mut view = ChunkView::new(chunk(-5, 7), 1);

        assert_eq!(view.take_missing(&offsets, 1, |_| true), [chunk(-5, 7)]);
        assert!(!view.is_complete());
        let rest = view.take_missing(&offsets, 100, |_| true);
        assert_eq!(rest.len(), 8);
        // The corners are farther away than the sides.
        assert!(rest[..4].iter().all(|side| side.x == -5 || side.z == 7));
        assert!(view.is_complete());
        assert_eq!(view.take_missing(&offsets, 100, |_| true), []);
    }

    #[test]
    fn chunks_that_are_not_ready_come_later() {
        let offsets = nearest_first(1);
        let mut view = ChunkView::new(chunk(0, 0), 1);

        let first = view.take_missing(&offsets, 100, |chunk| chunk.x != 0);
        assert_eq!(first.len(), 6);
        let rest = view.take_missing(&offsets, 100, |_| true);
        assert_eq!(rest[0], chunk(0, 0));
        assert!(view.is_complete());
    }

    #[test]
    fn edge_is_two_chunks_wide() {
        let mut view = ChunkView::new(chunk(0, 0), 3);
        assert!(!view.is_at_edge(chunk(3, 0)), "it is not sent yet");
        view.take_missing(&nearest_first(3), 100, |_| true);
        for (x, z) in [(3, 0), (-3, 1), (2, 0), (1, -2)] {
            assert!(view.is_at_edge(chunk(x, z)));
        }
        for (x, z) in [(0, 0), (1, 1), (4, 0)] {
            assert!(!view.is_at_edge(chunk(x, z)));
        }
    }

    #[test]
    fn moving_replaces_only_the_chunks_at_the_edge() {
        let offsets = nearest_first(1);
        let mut view = ChunkView::new(chunk(0, 0), 1);
        view.take_missing(&offsets, 100, |_| true);

        let mut outside = view.move_to(chunk(1, 0));
        outside.sort_by_key(|chunk| chunk.z);
        assert_eq!(outside, [chunk(-1, -1), chunk(-1, 0), chunk(-1, 1)]);
        assert!(!view.is_complete());
        let new = view.take_missing(&offsets, 100, |_| true);
        assert_eq!(new.len(), 3);
        assert!(new.iter().all(|chunk| chunk.x == 2));

        assert_eq!(view.move_to(chunk(100, 100)).len(), 9);
        assert_eq!(view.take_missing(&offsets, 100, |_| true).len(), 9);
    }
}
