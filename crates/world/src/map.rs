//! The loaded chunks of a dimension.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use waterlemon_common::{BlockPos, ChunkPos};

use crate::light::{Area, LightKind, MAX_LIGHT, Spread};
use crate::{BlockState, Chunk};

/// Loaded chunks with correct light across their borders.
#[derive(Debug, Default)]
pub struct ChunkMap {
    chunks: HashMap<ChunkPos, Loaded>,
    /// Chunks in which changed blocks have an effect on the light.
    relit: HashSet<ChunkPos>,
}

#[derive(Debug)]
struct Loaded {
    chunk: Arc<Chunk>,
    /// The blocks are different from those on the disk.
    is_unsaved: bool,
}

impl ChunkMap {
    pub fn get(&self, pos: ChunkPos) -> Option<&Arc<Chunk>> {
        self.chunks.get(&pos).map(|loaded| &loaded.chunk)
    }

    /// Returns the chunks whose light has changed since the last call because
    /// of [`Self::set_block`].
    pub fn take_relit(&mut self) -> HashSet<ChunkPos> {
        std::mem::take(&mut self.relit)
    }

    pub fn contains(&self, pos: ChunkPos) -> bool {
        self.chunks.contains_key(&pos)
    }

    /// Whether the chunk and its eight neighbours are loaded. Only then its
    /// light is complete.
    pub fn is_surrounded(&self, pos: ChunkPos) -> bool {
        around(pos).all(|pos| self.contains(pos))
    }

    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn positions(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.chunks.keys().copied()
    }

    /// Adds a chunk and lets its light and that of its neighbours mix.
    /// `is_unsaved` tells that it is not on the disk yet.
    pub fn insert(&mut self, pos: ChunkPos, chunk: Arc<Chunk>, is_unsaved: bool) {
        let loaded = Loaded { chunk, is_unsaved };
        self.chunks.insert(pos, loaded);
        self.change(pos, |area| {
            for kind in [LightKind::Sky, LightKind::Block] {
                let borders = borders(area, kind);
                let mut light = Spread::new(area, kind);
                for pos in borders {
                    light.spread_from(pos);
                }
                light.run();
            }
        });
    }

    pub fn remove(&mut self, pos: ChunkPos) -> Option<Arc<Chunk>> {
        self.chunks.remove(&pos).map(|loaded| loaded.chunk)
    }

    pub fn is_unsaved(&self, pos: ChunkPos) -> bool {
        self.chunks
            .get(&pos)
            .is_some_and(|loaded| loaded.is_unsaved)
    }

    /// Returns all chunks that are not on the disk in their current form.
    pub fn unsaved(&self) -> impl Iterator<Item = (ChunkPos, Arc<Chunk>)> + '_ {
        self.chunks
            .iter()
            .filter(|(_, loaded)| loaded.is_unsaved)
            .map(|(pos, loaded)| (*pos, Arc::clone(&loaded.chunk)))
    }

    /// Remembers whether the current form of a chunk is on the disk.
    pub fn set_unsaved(&mut self, pos: ChunkPos, is_unsaved: bool) {
        if let Some(loaded) = self.chunks.get_mut(&pos) {
            loaded.is_unsaved = is_unsaved;
        }
    }

    /// `None` if the chunk is not loaded or the position is outside of the
    /// world.
    pub fn block(&self, pos: BlockPos) -> Option<BlockState> {
        let chunk = self.get(pos.into())?;
        chunk.block(pos.x & 15, pos.y, pos.z & 15)
    }

    pub fn light(&self, kind: LightKind, pos: BlockPos) -> Option<u8> {
        let chunk = self.get(pos.into())?;
        chunk.light(kind, pos.x & 15, pos.y, pos.z & 15)
    }

    /// Changes a block and the light around it. Returns the old state. Does
    /// nothing and returns `None` outside of the world or if not all chunks
    /// that the light can reach are loaded.
    pub fn set_block(&mut self, pos: BlockPos, new: BlockState) -> Option<BlockState> {
        let center = ChunkPos::from(pos);
        if !self.is_surrounded(center) {
            return None;
        }
        let old = self.block(pos)?;
        if old == new {
            return Some(old);
        }
        let pos = (pos.x & 15, pos.y, pos.z & 15);
        let relit = self.change(center, |area| {
            let (x, y, z) = pos;
            let Some(chunk) = area.chunk_mut(x, z) else {
                return;
            };
            chunk.set_block(x, y, z, new);
            let is_top = chunk.block(x, y + 1, z).is_none();
            // From here on only the light changes.
            area.changed = [false; 9];
            let (before, after) = (old.facts(), new.facts());
            if before.light_dampening == after.light_dampening
                && before.light_emission == after.light_emission
                && before.dark_faces == after.dark_faces
                && before.partial_faces == after.partial_faces
            {
                return;
            }
            let mut sky = Spread::new(area, LightKind::Sky);
            sky.darken(pos);
            if is_top && after.dark_faces & 2 == 0 {
                sky.brighten(pos, MAX_LIGHT - after.light_dampening);
            }
            sky.run();
            let mut lamps = Spread::new(area, LightKind::Block);
            lamps.darken(pos);
            lamps.brighten(pos, after.light_emission);
            lamps.run();
        });
        let relit = around(center).zip(relit);
        let relit = relit.filter_map(|(pos, is_relit)| is_relit.then_some(pos));
        self.relit.extend(relit);
        self.set_unsaved(center, true);
        Some(old)
    }

    /// Gives `action` access to the chunk and its neighbours. Returns which of
    /// them it has changed, in the order of [`around`].
    fn change(&mut self, center: ChunkPos, action: impl FnOnce(&mut Neighbors)) -> [bool; 9] {
        // Taken out of the map, so that a step from block to block does not
        // have to search in it.
        let mut area = Neighbors {
            chunks: [const { None }; 9],
            changed: [false; 9],
        };
        for (slot, pos) in area.chunks.iter_mut().zip(around(center)) {
            *slot = self.chunks.remove(&pos);
        }
        action(&mut area);
        for (slot, pos) in area.chunks.into_iter().zip(around(center)) {
            if let Some(loaded) = slot {
                self.chunks.insert(pos, loaded);
            }
        }
        area.changed
    }
}

/// The chunk and its eight neighbours, ordered by Z and then X.
fn around(center: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    (-1..=1).flat_map(move |z| {
        (-1..=1).map(move |x| ChunkPos {
            x: center.x + x,
            z: center.z + z,
        })
    })
}

/// In the order of [`around`].
struct Neighbors {
    chunks: [Option<Loaded>; 9],
    changed: [bool; 9],
}

impl Neighbors {
    fn index(x: i32, z: i32) -> Option<usize> {
        let (x, z) = ((x >> 4) + 1, (z >> 4) + 1);
        ((0..3).contains(&x) && (0..3).contains(&z)).then_some((z * 3 + x) as usize)
    }
}

impl Area for Neighbors {
    fn chunk(&self, x: i32, z: i32) -> Option<&Chunk> {
        let loaded = self.chunks[Self::index(x, z)?].as_ref()?;
        Some(&loaded.chunk)
    }

    fn chunk_mut(&mut self, x: i32, z: i32) -> Option<&mut Chunk> {
        let index = Self::index(x, z)?;
        let loaded = self.chunks[index].as_mut()?;
        self.changed[index] = true;
        // Copies the chunk if it is just being saved or sent.
        Some(Arc::make_mut(&mut loaded.chunk))
    }
}

/// X and Z.
type Column = (i32, i32);

/// Finds the blocks on both sides of the borders of the chunk in the middle
/// whose light reaches the other side.
fn borders(area: &Neighbors, kind: LightKind) -> Vec<(i32, i32, i32)> {
    let mut brighter = Vec::new();
    let Some(chunk) = area.chunk(0, 0) else {
        return brighter;
    };
    let light = |chunk: &Chunk, section: usize| {
        let section = &chunk.sections()[section];
        match kind {
            LightKind::Sky => section.sky_light().clone(),
            LightKind::Block => section.block_light().clone(),
        }
    };
    let min_y = chunk.min_y();
    // For every side a function from the position along it to the X and Z of the
    // blocks inside and outside of the chunk.
    let sides: [fn(i32) -> [Column; 2]; 4] = [
        |i| [(i, 0), (i, -1)],
        |i| [(i, 15), (i, 16)],
        |i| [(0, i), (-1, i)],
        |i| [(15, i), (16, i)],
    ];
    for side in sides {
        let [_, (x, z)] = side(0);
        let Some(neighbor) = area.chunk(x, z) else {
            continue;
        };
        for section in 0..chunk.sections().len() {
            let (inside, outside) = (light(chunk, section), light(neighbor, section));
            for y in 0..16 {
                for [a, b] in (0..16).map(side) {
                    let index = |(x, z): (i32, i32)| (y * 256 + (z & 15) * 16 + (x & 15)) as usize;
                    let levels = (inside.get(index(a)), outside.get(index(b)));
                    let y = min_y + section as i32 * 16 + y;
                    if levels.0 > levels.1 + 1 {
                        brighter.push((a.0, y, a.1));
                    } else if levels.1 > levels.0 + 1 {
                        brighter.push((b.0, y, b.1));
                    }
                }
            }
        }
    }
    brighter
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::generate::Generator;
    use crate::light::light_chunk;

    /// 3 × 3 flat chunks with grass at Y = -61.
    fn flat() -> ChunkMap {
        let mut map = ChunkMap::default();
        for pos in around(ChunkPos { x: 0, z: 0 }) {
            map.insert(pos, Arc::new(Generator::Flat.generate(pos)), false);
        }
        map
    }

    fn at(x: i32, y: i32, z: i32) -> BlockPos {
        BlockPos { x, y, z }
    }

    fn sky(map: &ChunkMap, x: i32, y: i32, z: i32) -> u8 {
        map.light(LightKind::Sky, at(x, y, z)).expect("loaded")
    }

    fn lamp(map: &ChunkMap, x: i32, y: i32, z: i32) -> u8 {
        map.light(LightKind::Block, at(x, y, z)).expect("loaded")
    }

    /// The light after any changes must be the same as if it was calculated
    /// from nothing.
    fn assert_light_is_right(map: &ChunkMap) {
        let mut fresh = ChunkMap::default();
        for pos in map.positions() {
            let mut chunk = Chunk::clone(map.get(pos).expect("loaded"));
            light_chunk(&mut chunk);
            fresh.insert(pos, Arc::new(chunk), false);
        }
        for pos in map.positions() {
            let (a, b) = (map.get(pos).expect("loaded"), fresh.get(pos).expect("same"));
            for (index, (a, b)) in a.sections().iter().zip(b.sections()).enumerate() {
                for block in 0..4096 {
                    let levels =
                        |s: &crate::Section| (s.sky_light().get(block), s.block_light().get(block));
                    assert_eq!(
                        levels(a),
                        levels(b),
                        "{pos:?} section {index} block {block}"
                    );
                }
            }
        }
    }

    #[test]
    fn torch_lights_its_surroundings_across_a_chunk_border() {
        let mut map = flat();
        let torch = BlockState::named("minecraft:torch");

        assert_eq!(map.set_block(at(15, -60, 8), torch), Some(BlockState::AIR));

        assert_eq!(lamp(&map, 15, -60, 8), 14);
        assert_eq!(lamp(&map, 16, -60, 8), 13);
        assert_eq!(lamp(&map, 20, -57, 6), 14 - 5 - 3 - 2);
        // Not into the ground.
        assert_eq!(lamp(&map, 15, -61, 8), 0);
        assert_light_is_right(&map);

        assert_eq!(map.set_block(at(15, -60, 8), BlockState::AIR), Some(torch));
        assert_eq!(lamp(&map, 16, -60, 8), 0);
        assert_light_is_right(&map);
    }

    #[test]
    fn roof_casts_a_shadow_and_a_hole_lets_the_sun_in() {
        let mut map = flat();
        for (x, z) in (5..=11).flat_map(|x| (5..=11).map(move |z| (x, z))) {
            assert_eq!(
                map.set_block(at(x, -55, z), BlockState::STONE),
                Some(BlockState::AIR)
            );
        }

        assert_eq!(sky(&map, 8, -54, 8), 15);
        assert_eq!(sky(&map, 8, -55, 8), 0);
        // Four steps from the edge of the roof.
        assert_eq!(sky(&map, 8, -56, 8), 11);
        assert_light_is_right(&map);

        map.set_block(at(8, -55, 8), BlockState::AIR);
        assert_eq!(sky(&map, 8, -60, 8), 15);
        assert_eq!(sky(&map, 9, -60, 8), 14);
        assert_light_is_right(&map);
    }

    #[test]
    fn shape_decides_whether_light_gets_down() {
        let mut map = flat();
        let slab = BlockState::named("minecraft:oak_slab");
        map.set_block(at(4, -58, 4), slab);

        // The lower half is closed at the bottom but not at the top.
        assert_eq!(sky(&map, 4, -58, 4), 15);
        assert_eq!(sky(&map, 4, -59, 4), 14);
        map.set_block(at(4, -58, 4), BlockState::WATER);
        assert_eq!(sky(&map, 4, -58, 4), 14);
        assert_eq!(sky(&map, 4, -59, 4), 14);
        assert_light_is_right(&map);
    }

    #[test]
    fn two_blocks_can_close_an_opening_together() {
        let mut map = flat();
        let slab = BlockState::named("minecraft:oak_slab");
        let upper = slab.with("type", "top").expect("a slab");
        let lamp_block = BlockState::named("minecraft:glowstone");
        // A tunnel through a wall of stone with the lamp at its end.
        for (x, y, z) in
            (5..=11).flat_map(|x| (-59..=-55).flat_map(move |y| (6..=10).map(move |z| (x, y, z))))
        {
            map.set_block(at(x, y, z), BlockState::STONE);
        }
        map.set_block(at(6, -57, 8), lamp_block);
        map.set_block(at(7, -57, 8), slab);
        for (state, expected) in [(slab, 13), (upper, 0), (BlockState::AIR, 13)] {
            map.set_block(at(8, -57, 8), state);
            assert_eq!(lamp(&map, 7, -57, 8), 14);
            // The lower half covers the lower and the upper half the upper part.
            assert_eq!(lamp(&map, 8, -57, 8), expected, "{state}");
            assert_light_is_right(&map);
        }
    }

    #[test]
    fn highest_block_of_the_world_blocks_the_sun() {
        let mut map = flat();
        map.set_block(at(5, 319, 5), BlockState::STONE);
        assert_eq!((sky(&map, 5, 319, 5), sky(&map, 5, 318, 5)), (0, 14));
        map.set_block(at(5, 319, 5), BlockState::AIR);
        assert_eq!((sky(&map, 5, 319, 5), sky(&map, 5, 318, 5)), (15, 15));
        assert_light_is_right(&map);
    }

    #[test]
    fn blocks_change_only_where_all_chunks_are_loaded() {
        let mut map = flat();
        assert_eq!(map.set_block(at(16, 0, 0), BlockState::STONE), None);
        assert_eq!(map.set_block(at(0, 320, 0), BlockState::STONE), None);
        assert_eq!(map.set_block(at(0, -65, 0), BlockState::STONE), None);

        assert_eq!(map.block(at(16, 0, 0)), Some(BlockState::AIR));
        assert!(!map.is_unsaved(ChunkPos { x: 1, z: 0 }));
    }

    #[test]
    fn map_tells_where_the_light_has_changed() {
        let mut map = flat();
        let chunk = |x| ChunkPos { x, z: 0 };
        assert_eq!(map.take_relit(), HashSet::new());
        // Both blocks are opaque.
        map.set_block(at(8, -61, 8), BlockState::DIRT);
        assert_eq!(map.take_relit(), HashSet::new());
        // The shadow stays in the chunk.
        map.set_block(at(7, -55, 8), BlockState::STONE);
        assert_eq!(map.take_relit(), HashSet::from([chunk(0)]));
        // A light of 7 reaches the chunk to the right, but no other one.
        map.set_block(
            at(14, -60, 8),
            BlockState::named("minecraft:redstone_torch"),
        );
        assert_eq!(map.take_relit(), HashSet::from([chunk(0), chunk(1)]));
        assert_eq!(map.take_relit(), HashSet::new());
    }

    #[test]
    fn only_chunks_with_changed_blocks_have_to_be_saved() {
        let mut map = flat();
        assert_eq!(map.unsaved().count(), 0);

        // The light changes in the chunk to the right, too.
        map.set_block(at(15, -60, 8), BlockState::named("minecraft:torch"));

        let unsaved: Vec<_> = map.unsaved().map(|(pos, _)| pos).collect();
        assert_eq!(unsaved, [ChunkPos { x: 0, z: 0 }]);
        assert!(map.is_unsaved(ChunkPos { x: 0, z: 0 }));
        map.set_unsaved(ChunkPos { x: 0, z: 0 }, false);
        assert_eq!(map.unsaved().count(), 0);
    }

    #[test]
    fn many_changes_keep_the_light_right() {
        let mut map = flat();
        let blocks = [
            "stone",
            "air",
            "glowstone",
            "oak_slab",
            "water",
            "oak_leaves",
            "torch",
        ]
        .map(|name| BlockState::parse(&format!("minecraft:{name}"), []).expect("a block"));
        // A small pseudorandom generator is enough here.
        let mut random = 1_u32;
        let mut next = |limit: u32| {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (random >> 16) % limit
        };
        for _ in 0..600 {
            let pos = at(next(8) as i32 + 8, next(6) as i32 - 62, next(16) as i32);
            map.set_block(pos, blocks[next(7) as usize]);
        }
        assert_light_is_right(&map);
    }
}
