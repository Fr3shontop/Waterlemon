//! Loading the chunks that players need, unloading and saving the others.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use waterlemon_common::ChunkPos;
use waterlemon_world::{Chunk, ChunkMap, Level, Storage, StorageError};

use crate::view::at_offset;

/// How long an unused chunk stays loaded, in ticks. Players often turn around.
const UNLOAD_DELAY: i64 = 200;
/// How often unused chunks are unloaded, in ticks.
const UNLOAD_INTERVAL: i64 = 20;
/// The pause before another attempt to load a chunk, in ticks.
const RETRY_DELAY: i64 = 600;
/// Chunks that are taken in per tick. The light at their borders takes time.
const MAX_NEW_CHUNKS: usize = 64;
/// Chunks that are being loaded at the same time.
const MAX_REQUESTS: usize = 256;

/// The loaded chunks and the reasons to keep them.
pub struct Chunks {
    pub map: ChunkMap,
    storage: Storage,
    /// The number of players that need each chunk.
    needed: HashMap<ChunkPos, u32>,
    /// Loaded chunks that nobody needs, with the tick since when.
    unused: HashMap<ChunkPos, i64>,
    requested: HashSet<ChunkPos>,
    /// Chunks that could not be loaded, with the tick of the next attempt.
    failed: HashMap<ChunkPos, i64>,
    now: i64,
}

/// The state of a chunk that somebody needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Loaded,
    Waiting,
    /// It will be tried again later.
    Failed,
    /// Too many chunks are being loaded.
    Rejected,
}

impl Chunks {
    pub fn new(storage: Storage) -> Self {
        Self {
            map: ChunkMap::default(),
            storage,
            needed: HashMap::new(),
            unused: HashMap::new(),
            requested: HashSet::new(),
            failed: HashMap::new(),
            now: 0,
        }
    }

    /// Keeps the chunks around `center` loaded until [`Self::release`].
    pub fn need(&mut self, center: ChunkPos, offsets: &[ChunkPos]) {
        for offset in offsets {
            let pos = at_offset(center, *offset);
            *self.needed.entry(pos).or_default() += 1;
            self.unused.remove(&pos);
        }
    }

    pub fn release(&mut self, center: ChunkPos, offsets: &[ChunkPos]) {
        for offset in offsets {
            let pos = at_offset(center, *offset);
            if let Some(count) = self.needed.get_mut(&pos) {
                *count -= 1;
                if *count == 0 {
                    self.needed.remove(&pos);
                    if self.map.contains(pos) {
                        self.unused.insert(pos, self.now);
                    }
                }
            }
        }
    }

    /// Makes sure that the chunk is loaded or gets loaded.
    pub fn request(&mut self, pos: ChunkPos) -> Request {
        if self.map.contains(pos) {
            return Request::Loaded;
        }
        if self.requested.contains(&pos) {
            return Request::Waiting;
        }
        if self.failed.get(&pos).is_some_and(|time| *time > self.now) {
            return Request::Failed;
        }
        if self.requested.len() >= MAX_REQUESTS || !self.storage.load(pos) {
            return Request::Rejected;
        }
        self.failed.remove(&pos);
        self.requested.insert(pos);
        Request::Waiting
    }

    /// Takes the chunks that are ready and unloads those that nobody needed for
    /// some time. `time` is the age of the world.
    pub fn tick(&mut self, time: i64) {
        self.now += 1;
        for _ in 0..MAX_NEW_CHUNKS {
            let Some(loaded) = self.storage.loaded() else {
                break;
            };
            let pos = loaded.pos;
            self.requested.remove(&pos);
            let Some(chunk) = loaded.chunk else {
                self.failed.insert(pos, self.now + RETRY_DELAY);
                continue;
            };
            self.map.insert(pos, chunk, loaded.is_new);
            if !self.needed.contains_key(&pos) {
                self.unused.insert(pos, self.now);
            }
        }
        if self.now % UNLOAD_INTERVAL == 0 {
            self.unload(time);
            self.failed.retain(|_, time| *time > self.now);
        }
    }

    fn unload(&mut self, time: i64) {
        let old: Vec<_> = self
            .unused
            .iter()
            .filter(|(_, since)| self.now - **since >= UNLOAD_DELAY)
            .map(|(pos, _)| *pos)
            .collect();
        self.save(|pos| old.contains(&pos), time);
        for pos in old {
            // Some may have to wait until the storage has room for them.
            if !self.map.is_unsaved(pos) {
                self.map.remove(pos);
                self.unused.remove(&pos);
            }
        }
    }

    /// Asks the storage to save all changed chunks.
    pub fn save_all(&mut self, level: &Level) {
        self.save(|_| true, level.time);
        self.storage.save_level(level);
    }

    fn save(&mut self, is_wanted: impl Fn(ChunkPos) -> bool, time: i64) {
        let unsaved = self.map.unsaved();
        let chunks: Vec<_> = unsaved.filter(|(pos, _)| is_wanted(*pos)).collect();
        for (pos, _) in &chunks {
            self.map.set_unsaved(*pos, false);
        }
        for (pos, _) in self.storage.save(chunks, time) {
            self.map.set_unsaved(pos, true);
        }
    }

    /// Saves everything and waits until it is on the disk.
    pub fn close(self, level: &Level) -> Result<(), StorageError> {
        let unsaved: Vec<(ChunkPos, Arc<Chunk>)> = self.map.unsaved().collect();
        self.storage.close(unsaved, level)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::thread::sleep;
    use std::time::Duration;

    use waterlemon_world::Generator;

    use super::*;

    /// Many chunks at once must not make a tick slow.
    #[test]
    fn every_tick_takes_in_a_limited_number_of_chunks() {
        let dir = tempfile::tempdir().expect("a writable directory");
        let (storage, _) = Storage::open(dir.path(), Generator::Flat).expect("a new world");
        let mut chunks = Chunks::new(storage);
        let row: Vec<_> = (0..200).map(|x| ChunkPos { x, z: 0 }).collect();
        // Otherwise the first ones are unloaded before the last ones are there.
        chunks.need(ChunkPos { x: 0, z: 0 }, &row);
        for pos in &row {
            assert_eq!(chunks.request(*pos), Request::Waiting);
        }
        // Most of them are ready before the first tick.
        sleep(Duration::from_millis(800));
        for ticks in 1..20_000 {
            chunks.tick(0);
            let count = chunks.map.positions().count();
            assert!(count <= ticks * MAX_NEW_CHUNKS);
            if count == row.len() {
                return;
            }
            sleep(Duration::from_millis(1));
        }
        panic!("the chunks were not loaded");
    }
}
