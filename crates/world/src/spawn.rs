//! Where the first players of a world start.

use waterlemon_common::{BlockPos, ChunkPos, Direction};

use crate::{Chunk, HeightMap};

/// How many chunks the search goes away from its center
const RADIUS: i32 = 5;

/// The chunks in which a place is searched, from the center outwards
pub(crate) fn chunks(center: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    let [mut x, mut z] = [0, 0];
    let [mut step_x, mut step_z] = [0, -1];
    let count = (2 * RADIUS + 1).pow(2);
    (0..count).map(move |_| {
        let pos = ChunkPos {
            x: center.x + x,
            z: center.z + z,
        };
        if x == z || (x < 0 && x == -z) || (x > 0 && x == 1 - z) {
            [step_x, step_z] = [-step_z, step_x];
        }
        x += step_x;
        z += step_z;
        pos
    })
}

/// The first place in the chunk with solid ground under the sky
pub(crate) fn place_in(chunk: &Chunk, pos: ChunkPos) -> Option<BlockPos> {
    let columns = (0..16).flat_map(|x| (0..16).map(move |z| (x, z)));
    let mut places = columns.filter_map(|(x, z)| {
        let height = |map| {
            let height = chunk.heights(map)[(z * 16 + x) as usize];
            chunk.min_y() + i32::from(height)
        };
        let top = height(HeightMap::MotionBlocking);
        let surface = height(HeightMap::Surface);
        // Under water
        if top == chunk.min_y() || (surface <= top && surface > height(HeightMap::OceanFloor)) {
            return None;
        }
        for y in (chunk.min_y()..=top).rev() {
            let Some(state) = chunk.block(x, y, z) else {
                continue;
            };
            if state.facts().water > 0 || state.facts().lava > 0 {
                return None;
            }
            if state.has_full_face(Direction::Up) {
                return Some(BlockPos {
                    x: pos.x * 16 + x,
                    y: y + 1,
                    z: pos.z * 16 + z,
                });
            }
        }
        None
    });
    places.next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockState, Generator};

    #[test]
    fn search_goes_around_the_center() {
        let center = ChunkPos { x: -2, z: 7 };
        let found: Vec<_> = chunks(center).map(|pos| (pos.x + 2, pos.z - 7)).collect();
        let first = [(0, 0), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1)];
        assert_eq!(found[..7], first);
        assert_eq!(found.len(), 121);
        let unique: std::collections::HashSet<_> = found.iter().collect();
        assert_eq!(unique.len(), 121);
        assert!(found.iter().all(|(x, z)| x.abs() <= 5 && z.abs() <= 5));
    }

    #[test]
    fn players_do_not_start_in_water() {
        let pos = ChunkPos { x: 1, z: -1 };
        let mut chunk = Chunk::clone(&Generator::flat_chunk());
        let place = |x, y, z| Some(BlockPos { x, y, z });
        assert_eq!(place_in(&chunk, pos), place(16, -60, -16));
        for z in 0..16 {
            chunk.set_block(0, -60, z, BlockState::named("minecraft:water"));
        }
        chunk.set_block(1, -60, 0, BlockState::named("minecraft:short_grass"));
        assert_eq!(place_in(&chunk, pos), place(17, -60, -16));
        for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
            chunk.set_block(x, -60, z, BlockState::named("minecraft:lava"));
        }
        assert_eq!(place_in(&chunk, pos), None);
    }
}
