//! What the game needs from the storage: chunks and the data of players.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use uuid::Uuid;
use waterlemon_common::ChunkPos;
use waterlemon_nbt::Compound;
use waterlemon_world::{ChunkMap, Level, SaveCheck, Storage, StorageError, Unsaved, Unusable};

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
    /// Players who are requested, `None` until they are loaded.
    loaded_players: HashMap<Uuid, Option<Result<Option<Compound>, Unusable>>>,
    /// Players for whom the storage had no room, usually none.
    unsaved_players: HashMap<Uuid, Compound>,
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
            loaded_players: HashMap::new(),
            unsaved_players: HashMap::new(),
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

    /// Takes in the chunks that are ready. Returns the entities that were saved
    /// in them. Must be called once per tick.
    pub fn take_loaded(&mut self) -> Vec<(ChunkPos, Vec<Compound>)> {
        self.now += 1;
        let mut entities = Vec::new();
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
            if !loaded.entities.is_empty() {
                entities.push((pos, loaded.entities));
            }
            if !self.needed.contains_key(&pos) {
                self.unused.insert(pos, self.now);
            }
        }
        if !self.unsaved_players.is_empty() {
            self.save_players([]);
        }
        entities
    }

    /// Returns the chunks that nobody has needed for some time.
    pub fn unused(&mut self) -> HashSet<ChunkPos> {
        if self.now % UNLOAD_INTERVAL != 0 {
            return HashSet::new();
        }
        self.failed.retain(|_, time| *time > self.now);
        let unused = self.unused.iter();
        unused
            .filter(|(_, since)| self.now - **since >= UNLOAD_DELAY)
            .map(|(pos, _)| *pos)
            .collect()
    }

    pub fn unload(&mut self, pos: ChunkPos) {
        self.map.remove(pos);
        self.unused.remove(&pos);
    }

    /// Returns the data of a player as soon as it is loaded, `None` in it for a
    /// new player. Has to be called again until then.
    pub fn player(&mut self, id: Uuid) -> Option<Result<Option<Compound>, Unusable>> {
        // This is newer than the file.
        if let Some(data) = self.unsaved_players.get(&id) {
            return Some(Ok(Some(data.clone())));
        }
        while let Some(loaded) = self.storage.loaded_player() {
            self.loaded_players.insert(loaded.id, Some(loaded.data));
        }
        match self.loaded_players.entry(id) {
            Entry::Occupied(entry) if entry.get().is_some() => entry.remove(),
            Entry::Occupied(_) => None,
            Entry::Vacant(entry) => {
                if self.storage.load_player(id) {
                    entry.insert(None);
                }
                None
            }
        }
    }

    /// Asks the storage to save players. Returns `false` if it has no room for
    /// some of them, who are saved later.
    pub fn save_players(&mut self, players: impl IntoIterator<Item = (Uuid, Compound)>) -> bool {
        self.unsaved_players.extend(players);
        let players = std::mem::take(&mut self.unsaved_players).into_iter();
        let players = players.map(|(id, data)| Unsaved::Player(id, data));
        for rejected in self.storage.save(players.collect(), 0) {
            if let Unsaved::Player(id, data) = rejected {
                self.unsaved_players.insert(id, data);
            }
        }
        self.unsaved_players.is_empty()
    }

    /// Asks the storage to save something. `time` is the age of the world.
    /// Returns that for which it has no room.
    pub fn save(&self, unsaved: Vec<Unsaved>, time: i64) -> Vec<Unsaved> {
        self.storage.save(unsaved, time)
    }

    /// Returns `false` if the storage has no room for it.
    pub fn save_level(&self, level: &Level) -> bool {
        self.storage.save_level(level)
    }

    /// Asks whether everything is on the disk that was saved up to now.
    pub fn check_saved(&self) -> Option<SaveCheck> {
        self.storage.check()
    }

    /// Saves everything and waits until it is on the disk.
    pub fn close(
        mut self,
        mut unsaved: Vec<Unsaved>,
        players: Vec<(Uuid, Compound)>,
        level: &Level,
    ) -> Result<(), StorageError> {
        self.unsaved_players.extend(players);
        let players = self.unsaved_players.into_iter();
        unsaved.extend(players.map(|(id, data)| Unsaved::Player(id, data)));
        self.storage.close(unsaved, level)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::thread::sleep;
    use std::time::Duration;

    use waterlemon_common::TARGET_VERSION;
    use waterlemon_nbt::Tag;
    use waterlemon_world::Generator;

    use super::*;
    use crate::testing::wait_for;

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
        let mut ticks = 0;
        let loaded = wait_for(|| {
            chunks.take_loaded();
            ticks += 1;
            let count = chunks.map.positions().count();
            assert!(count <= ticks * MAX_NEW_CHUNKS);
            (count == row.len()).then_some(())
        });
        loaded.expect("all chunks");
    }

    #[test]
    fn players_wait_until_the_storage_has_room() {
        let dir = tempfile::tempdir().expect("a writable directory");
        let (storage, level) = Storage::open(dir.path(), Generator::Flat).expect("a new world");
        let id = Uuid::from_u128(3);
        let player = |health| {
            let version = Tag::Int(TARGET_VERSION.data_version);
            Compound::from([
                ("DataVersion".into(), version),
                ("Health".into(), Tag::Int(health)),
            ])
        };
        let mut chunks = Chunks::new(storage);
        let regions = [0, 32, 64, 96].map(|x| ChunkPos { x, z: 0 });
        for health in [1, 2] {
            // Nobody takes the chunks. So all threads have to wait at some time
            // and their queues stay full, no matter how slow the computer is.
            loop {
                while regions.iter().any(|pos| chunks.storage.load(*pos)) {}
                chunks.save_players([(id, player(health))]);
                if !chunks.unsaved_players.is_empty() {
                    break;
                }
            }
            let data = chunks.player(id).expect("an answer").expect("usable");
            assert_eq!(data, Some(player(health)));
        }
        let saved = wait_for(|| {
            chunks.take_loaded();
            chunks.unsaved_players.is_empty().then_some(())
        });
        saved.expect("room for the player");
        chunks
            .close(Vec::new(), Vec::new(), &level)
            .expect("a working disk");

        let (storage, level) = Storage::open(dir.path(), Generator::Flat).expect("a world");
        let mut chunks = Chunks::new(storage);
        let data = wait_for(|| chunks.player(id));
        let data = data.expect("an answer").expect("usable data");
        assert_eq!(data, Some(player(2)));
        chunks
            .close(Vec::new(), Vec::new(), &level)
            .expect("a working disk");
    }
}
