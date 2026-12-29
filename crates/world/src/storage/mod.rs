//! Worlds on the disk, in the format of Minecraft 26.3.
//!
//! Reading, writing and creating chunks happens in threads of their own. Every
//! region belongs to one thread, so a chunk is never read before an earlier
//! request to save it is done.

mod anvil;
mod level;
mod maker;
mod players;
mod region;
mod regions;

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{
    Receiver, Sender, SyncSender, TryRecvError, TrySendError, channel, sync_channel,
};
use std::thread::{self, JoinHandle};

use tracing::{error, info, warn};
use uuid::Uuid;
use waterlemon_common::ChunkPos;
use waterlemon_nbt::Compound;

use self::anvil::Decoded;
use self::maker::{MAX_DRAFTS, Maker, Makers, Request};
use self::region::RegionPos;
use self::regions::Regions;
use crate::worldgen::{Overworld, Parameters};
use crate::{Chunk, Dimension, Generator, spawn};

pub use self::level::{Level, StorageError};

/// The other dimensions are not supported yet.
const DIMENSION: Dimension = Dimension::OVERWORLD;
const MAX_THREADS: usize = 4;
/// Requests that wait for one thread.
const MAX_JOBS: usize = 1024;
/// Loaded chunks or players that wait for the game.
const MAX_LOADED: usize = 256;
/// So many new chunks are written at once.
const MAX_KEPT: usize = 128;
/// Things per thread that stay in memory because the disk does not work. After
/// that no other chunks are loaded.
const MAX_UNSAVED: usize = 4096;

/// The answer to [`Storage::load`].
#[derive(Debug)]
pub struct Loaded {
    pub pos: ChunkPos,
    /// `None` if the chunk cannot be read. The reason is in the log.
    pub chunk: Option<Arc<Chunk>>,
    /// The entities in the chunk as they were saved
    pub entities: Vec<Compound>,
    /// The chunk is not on the disk yet.
    pub is_new: bool,
}

/// The answer to [`Storage::load_player`].
#[derive(Debug)]
pub struct LoadedPlayer {
    pub id: Uuid,
    /// `None` for a new player
    pub data: Result<Option<Compound>, Unusable>,
}

/// There is saved data, but it cannot be read. The reason is in the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unusable;

/// A chunk that is not finished, because its features or those of the chunks
/// around it are missing. It has no light.
#[derive(Debug, Clone)]
struct Draft {
    chunk: Arc<Chunk>,
    /// Whether it has its own features
    is_decorated: bool,
    /// The heights before any features, if they are known
    ground: Option<[Vec<i32>; 2]>,
}

/// The blocks that the disk has at a place
#[derive(Debug, Clone)]
enum Stored {
    Draft(Draft),
    Finished(Arc<Chunk>),
}

/// Something that is not on the disk in its current form.
#[derive(Debug, Clone)]
pub enum Unsaved {
    Chunk(ChunkPos, Arc<Chunk>),
    /// All entities in a chunk
    Entities(ChunkPos, Vec<Compound>),
    Player(Uuid, Compound),
}

/// An open world. No other server can open it at the same time.
#[derive(Debug)]
pub struct Storage {
    threads: Vec<(SyncSender<Job>, JoinHandle<usize>)>,
    loaded: Receiver<Loaded>,
    players: Receiver<LoadedPlayer>,
    /// `None` for a flat world. Comes after the queues, because the threads end
    /// only if there is a place or no receiver.
    makers: Option<Makers>,
    is_closing: Arc<AtomicBool>,
    dir: PathBuf,
    /// Locked as long as it is open. The threads may still write after the
    /// storage was dropped.
    lock: Arc<File>,
}

enum Job {
    Load(ChunkPos),
    LoadPlayer(Uuid),
    /// With the age of the world.
    Save(Vec<Unsaved>, i64),
    SaveLevel(Box<Level>),
    /// Asks for a chunk in order to create others. `None` if it is not on the
    /// disk
    LoadDraft(ChunkPos, Sender<Result<Option<Stored>, Unusable>>),
    /// A chunk that was created. It is written with the next `Save` or as soon
    /// as there are many of them.
    Keep(ChunkPos, Stored),
    /// Asks how many things are not on the disk.
    Check(Sender<usize>),
}

/// Finds out whether everything that was saved is on the disk.
#[derive(Debug)]
pub struct SaveCheck {
    answers: Receiver<usize>,
    /// How many threads have not answered yet
    missing: usize,
    unsaved: usize,
}

impl SaveCheck {
    /// Returns the number of things that could not be saved, or `None` as long
    /// as the storage is busy.
    pub fn unsaved(&mut self) -> Option<usize> {
        while self.missing > 0 {
            match self.answers.try_recv() {
                Ok(unsaved) => self.unsaved += unsaved,
                Err(TryRecvError::Empty) => return None,
                // Only after a panic.
                Err(TryRecvError::Disconnected) => self.unsaved += 1,
            }
            self.missing -= 1;
        }
        Some(self.unsaved)
    }
}

impl Storage {
    /// Opens the world in the directory. If there is none, creates one with the
    /// given generator.
    pub fn open(dir: &Path, generator: Generator) -> Result<(Self, Level), StorageError> {
        Self::open_with(dir, generator, MAX_DRAFTS)
    }

    fn open_with(
        dir: &Path,
        generator: Generator,
        max_drafts: usize,
    ) -> Result<(Self, Level), StorageError> {
        fs::create_dir_all(dir).map_err(StorageError::io(dir))?;
        let lock = Arc::new(lock(dir)?);
        let mut level = match Level::load(dir)? {
            Some(level) => level,
            None => {
                let name = dir.file_name().unwrap_or(dir.as_os_str());
                let level = Level::new(generator, &name.to_string_lossy());
                level.create(dir)?;
                info!(world = %dir.display(), "created a new world");
                level
            }
        };
        let blocks = directory(dir, "region");
        let entities = directory(dir, "entities");
        let player_dir = players::directory(dir);
        for dir in [&blocks, &entities, &player_dir] {
            fs::create_dir_all(dir).map_err(StorageError::io(dir))?;
        }

        let cores = thread::available_parallelism().map_or(1, usize::from);
        let (chunk_results, loaded) = sync_channel(MAX_LOADED);
        let (player_results, players) = sync_channel(MAX_LOADED);
        let world = match level.generator {
            Generator::Flat => None,
            Generator::Terrain { seed } => {
                let parameters = Parameters::get();
                let parameters = parameters.map_err(StorageError::generator)?;
                let world = Overworld::new(parameters, DIMENSION, seed);
                Some(world.map_err(|error| StorageError::generator(&error))?)
            }
        };
        let without_spawn = world.as_ref().filter(|_| !level.has_spawn);
        let origin = without_spawn.map(Overworld::origin);
        let requests = sync_channel(MAX_JOBS);
        let is_closing = Arc::new(AtomicBool::new(false));
        let threads = (0..cores.min(MAX_THREADS))
            .map(|number| {
                let (sender, jobs) = sync_channel(MAX_JOBS);
                let worker = Worker {
                    world: dir.to_owned(),
                    player_dir: player_dir.clone(),
                    requests: world.is_some().then(|| requests.0.clone()),
                    is_closing: Arc::clone(&is_closing),
                    loaded: chunk_results.clone(),
                    loaded_players: player_results.clone(),
                    blocks: Regions::new(blocks.clone(), "blocks"),
                    entities: Regions::new(entities.clone(), "entities"),
                    unsaved_blocks: HashMap::new(),
                    unsaved_entities: HashMap::new(),
                    unsaved_players: HashMap::new(),
                    is_level_unsaved: false,
                    _lock: Arc::clone(&lock),
                };
                let thread = thread::Builder::new()
                    .name(format!("world-{number}"))
                    .spawn(move || worker.run(&jobs))
                    .map_err(StorageError::io(dir))?;
                Ok((sender, thread))
            })
            .collect::<Result<Vec<_>, StorageError>>()?;
        let regions = threads.iter().map(|(jobs, _)| SyncSender::clone(jobs));
        let regions = regions.collect();
        let start = |world| {
            let closing = Arc::clone(&is_closing);
            let maker = Maker::new(world, max_drafts, regions, chunk_results, closing);
            Makers::start(maker, requests)
        };
        let makers = world.map(start).transpose();
        let storage = Self {
            loaded,
            players,
            makers: makers.map_err(StorageError::io(dir))?,
            threads,
            is_closing,
            dir: dir.to_owned(),
            lock,
        };
        if !level.has_spawn {
            storage.find_spawn(&mut level, origin)?;
        }
        Ok((storage, level))
    }

    /// Looks for a place for the first players like vanilla.
    fn find_spawn(&self, level: &mut Level, origin: Option<ChunkPos>) -> Result<(), StorageError> {
        for pos in origin.into_iter().flat_map(spawn::chunks) {
            if !self.load(pos) {
                break;
            }
            // Fails only after a panic.
            let Ok(loaded) = self.loaded.recv() else {
                break;
            };
            let place = loaded.chunk.and_then(|chunk| spawn::place_in(&chunk, pos));
            if let Some(place) = place {
                level.spawn = place;
                break;
            }
        }
        level.has_spawn = true;
        // A world with chunks needs its level.
        level.save(&self.dir)?;
        info!(spawn = ?level.spawn, "found a place for the first players");
        Ok(())
    }

    /// The thread that a region belongs to. Neighbours have different ones.
    fn thread_of_region(&self, region: RegionPos) -> usize {
        thread_of_region(region, self.threads.len())
    }

    fn thread_of_player(&self, id: Uuid) -> usize {
        (id.as_u128() % self.threads.len() as u128) as usize
    }

    fn send(&self, thread: usize, job: Job) -> Result<(), Job> {
        let (jobs, _) = &self.threads[thread];
        jobs.try_send(job).map_err(|error| match error {
            TrySendError::Full(job) | TrySendError::Disconnected(job) => job,
        })
    }

    /// Asks for a chunk, which is read or created and then returned by
    /// [`Self::loaded`]. Returns `false` if there are too many requests.
    #[must_use]
    pub fn load(&self, chunk: ChunkPos) -> bool {
        self.send(self.thread_of_region(chunk.into()), Job::Load(chunk))
            .is_ok()
    }

    /// Returns a chunk that was requested and is ready.
    pub fn loaded(&self) -> Option<Loaded> {
        self.loaded.try_recv().ok()
    }

    /// Asks for the data of a player, which is then returned by
    /// [`Self::loaded_player`]. Returns `false` if there are too many requests.
    #[must_use]
    pub fn load_player(&self, id: Uuid) -> bool {
        self.send(self.thread_of_player(id), Job::LoadPlayer(id))
            .is_ok()
    }

    /// Returns a player who was requested and is ready.
    pub fn loaded_player(&self) -> Option<LoadedPlayer> {
        self.players.try_recv().ok()
    }

    /// Asks to save something. `time` is the age of the world. Returns that for
    /// which there are too many requests.
    #[must_use]
    pub fn save(&self, unsaved: Vec<Unsaved>, time: i64) -> Vec<Unsaved> {
        let mut rejected = Vec::new();
        for (thread, unsaved) in self.split(unsaved).into_iter().enumerate() {
            if !unsaved.is_empty()
                && let Err(Job::Save(unsaved, _)) = self.send(thread, Job::Save(unsaved, time))
            {
                rejected.extend(unsaved);
            }
        }
        rejected
    }

    /// Distributes work to the threads.
    fn split(&self, unsaved: Vec<Unsaved>) -> Vec<Vec<Unsaved>> {
        let mut parts: Vec<_> = self.threads.iter().map(|_| Vec::new()).collect();
        for unsaved in unsaved {
            let thread = match &unsaved {
                Unsaved::Chunk(pos, _) | Unsaved::Entities(pos, _) => {
                    self.thread_of_region((*pos).into())
                }
                Unsaved::Player(id, _) => self.thread_of_player(*id),
            };
            parts[thread].push(unsaved);
        }
        parts
    }

    /// Asks to save the level and the chunks that are not finished. Skips it and
    /// returns `false` if there are too many requests.
    pub fn save_level(&self, level: &Level) -> bool {
        if let Some(makers) = &self.makers {
            makers.save_drafts();
        }
        let result = self.send(0, Job::SaveLevel(Box::new(level.clone())));
        if result.is_err() {
            warn!("the level was not saved, because the disk is too slow");
        }
        result.is_ok()
    }

    /// Asks whether everything is on the disk that was saved up to now. Returns
    /// `None` if there are too many requests.
    pub fn check(&self) -> Option<SaveCheck> {
        let (answer, answers) = channel();
        for thread in 0..self.threads.len() {
            self.send(thread, Job::Check(answer.clone())).ok()?;
        }
        Some(SaveCheck {
            answers,
            missing: self.threads.len(),
            unsaved: 0,
        })
    }

    /// Saves everything that is left and waits for the disk.
    pub fn close(self, unsaved: Vec<Unsaved>, level: &Level) -> Result<(), StorageError> {
        // Nobody needs the requested chunks any more.
        self.is_closing.store(true, Ordering::Relaxed);
        let parts = self.split(unsaved);
        let Self {
            threads,
            loaded,
            players,
            is_closing: _,
            makers,
            dir,
            lock,
        } = self;
        // Without a receiver, no thread waits for a place in these queues.
        drop((loaded, players));
        if let Some(makers) = makers {
            makers.finish();
        }
        let mut lost = 0;
        let mut handles = Vec::new();
        for ((jobs, thread), unsaved) in threads.into_iter().zip(parts) {
            let count = unsaved.len();
            // Waits for a place in the queue. Fails only after a panic.
            if jobs.send(Job::Save(unsaved, level.time)).is_err() {
                lost += count;
            }
            // The thread ends after the last job, because `jobs` is dropped.
            handles.push(thread);
        }
        for thread in handles {
            lost += thread.join().unwrap_or(1);
        }
        level.save(&dir)?;
        drop(lock);
        if lost > 0 {
            return Err(StorageError::Unsaved(lost));
        }
        Ok(())
    }
}

fn thread_of_region(region: RegionPos, threads: usize) -> usize {
    let number = region.x.wrapping_add(region.z.wrapping_mul(2));
    number.rem_euclid(threads as i32) as usize
}

/// Where vanilla keeps a kind of files for the dimension.
fn directory(world: &Path, name: &str) -> PathBuf {
    let dimension = DIMENSION.name.replace(':', "/");
    world.join("dimensions").join(dimension).join(name)
}

/// Makes sure that the world is not opened twice.
fn lock(dir: &Path) -> Result<File, StorageError> {
    let path = dir.join("session.lock");
    let mut file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(StorageError::io(&path))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Err(StorageError::InUse(dir.to_owned())),
        Err(fs::TryLockError::Error(error)) => return Err(StorageError::io(&path)(error)),
    }
    // The content of the vanilla file.
    file.write_all("☃".as_bytes())
        .map_err(StorageError::io(&path))?;
    Ok(file)
}

struct Worker {
    world: PathBuf,
    player_dir: PathBuf,
    /// Where chunks are created. `None` for a flat world
    requests: Option<SyncSender<Request>>,
    is_closing: Arc<AtomicBool>,
    loaded: SyncSender<Loaded>,
    loaded_players: SyncSender<LoadedPlayer>,
    blocks: Regions,
    entities: Regions,
    /// Chunks that are not on the disk yet, with the age of the world.
    unsaved_blocks: HashMap<ChunkPos, (Stored, i64)>,
    unsaved_entities: HashMap<ChunkPos, Vec<Compound>>,
    unsaved_players: HashMap<Uuid, Compound>,
    /// The last version of the level could not be written.
    is_level_unsaved: bool,
    _lock: Arc<File>,
}

impl Worker {
    /// Returns the number of things that could not be saved.
    fn run(mut self, jobs: &Receiver<Job>) -> usize {
        while let Ok(job) = jobs.recv() {
            let is_closing = self.is_closing.load(Ordering::Relaxed);
            match job {
                Job::Load(_) | Job::LoadPlayer(_) if is_closing => {}
                Job::Load(pos) => {
                    if let Some(loaded) = self.load(pos) {
                        // Fails only when the server stops.
                        let _ = self.loaded.send(loaded);
                    }
                }
                Job::LoadDraft(pos, answer) => {
                    let _ = answer.send(self.load_blocks(pos));
                }
                Job::Keep(pos, chunk) => {
                    self.unsaved_blocks.insert(pos, (chunk, 0));
                    if self.unsaved_blocks.len().is_multiple_of(MAX_KEPT) {
                        self.save();
                    }
                }
                Job::LoadPlayer(id) => {
                    let data = self.load_player(id);
                    let _ = self.loaded_players.send(LoadedPlayer { id, data });
                }
                Job::Save(unsaved, time) => {
                    for unsaved in unsaved {
                        match unsaved {
                            Unsaved::Chunk(pos, chunk) => {
                                let chunk = Stored::Finished(chunk);
                                self.unsaved_blocks.insert(pos, (chunk, time));
                            }
                            Unsaved::Entities(pos, entities) => {
                                self.unsaved_entities.insert(pos, entities);
                            }
                            Unsaved::Player(id, data) => {
                                self.unsaved_players.insert(id, data);
                            }
                        }
                    }
                    self.save();
                }
                Job::SaveLevel(level) => {
                    let result = level.save(&self.world);
                    if let Err(error) = &result {
                        error!(error = with_causes(error), "the level was not saved");
                    }
                    self.is_level_unsaved = result.is_err();
                }
                Job::Check(answer) => {
                    // Fails only if nobody waits for the answer any more.
                    let _ = answer.send(self.unsaved() + usize::from(self.is_level_unsaved));
                }
            }
        }
        self.unsaved()
    }

    fn unsaved(&self) -> usize {
        self.unsaved_blocks.len() + self.unsaved_entities.len() + self.unsaved_players.len()
    }

    /// Returns `None` if the chunk is created by another thread.
    fn load(&mut self, pos: ChunkPos) -> Option<Loaded> {
        let is_possible = self.unsaved_blocks.contains_key(&pos) || self.unsaved() < MAX_UNSAVED;
        let blocks = is_possible.then(|| self.load_blocks(pos).ok()).flatten();
        // Without its entities, the chunk must not be saved again.
        let content = blocks.and_then(|blocks| Some((blocks, self.load_entities(pos).ok()?)));
        let loaded = |chunk, entities, is_new| Loaded {
            pos,
            chunk,
            entities,
            is_new,
        };
        Some(match (content, &self.requests) {
            (Some((Some(Stored::Finished(chunk)), entities)), _) => {
                loaded(Some(chunk), entities, false)
            }
            (Some((_, entities)), Some(requests)) => {
                match requests.try_send(Request::Create(pos, entities)) {
                    Ok(()) => return None,
                    // The game tries it again later.
                    Err(_) => loaded(None, Vec::new(), false),
                }
            }
            (Some((_, entities)), None) => loaded(Some(Generator::flat_chunk()), entities, true),
            (None, _) => loaded(None, Vec::new(), false),
        })
    }

    /// Returns `None` if the chunk is not on the disk.
    fn load_blocks(&mut self, pos: ChunkPos) -> Result<Option<Stored>, Unusable> {
        if let Some((stored, _)) = self.unsaved_blocks.get(&pos) {
            return Ok(Some(stored.clone()));
        }
        let decode = |nbt| anvil::decode(nbt, pos, DIMENSION);
        let Some(Decoded { stored, unknown }) = self.blocks.load(pos, decode)?.flatten() else {
            return Ok(None);
        };
        if !unknown.is_empty() {
            let names = anvil::shorten(&unknown);
            warn!(chunk = ?pos, names, "replaced unknown blocks or biomes");
            self.blocks.will_lose_something(pos);
        }
        Ok(Some(stored))
    }

    fn load_entities(&mut self, pos: ChunkPos) -> Result<Vec<Compound>, Unusable> {
        if let Some(entities) = self.unsaved_entities.get(&pos) {
            return Ok(entities.clone());
        }
        let decode = |nbt| anvil::decode_entities(nbt, pos);
        Ok(self.entities.load(pos, decode)?.unwrap_or_default())
    }

    fn load_player(&self, id: Uuid) -> Result<Option<Compound>, Unusable> {
        if let Some(data) = self.unsaved_players.get(&id) {
            return Ok(Some(data.clone()));
        }
        players::load(&self.player_dir, id).map_err(|error| {
            let error = with_causes(&error);
            error!(player = %id, error, "a player cannot be loaded");
            Unusable
        })
    }

    /// Writes everything that is not on the disk yet.
    fn save(&mut self) {
        let blocks = &mut self.unsaved_blocks;
        for region in regions::all(blocks.keys()) {
            let chunks = blocks
                .iter()
                .filter(|(pos, _)| RegionPos::from(**pos) == region)
                .map(|(pos, (stored, time))| {
                    let nbt = match stored {
                        Stored::Finished(chunk) => anvil::encode(chunk, *pos, *time),
                        Stored::Draft(draft) => anvil::encode_draft(draft, *pos, *time),
                    };
                    (*pos, Some(nbt))
                });
            for pos in self.blocks.save(region, chunks) {
                blocks.remove(&pos);
            }
        }
        let entities = &mut self.unsaved_entities;
        for region in regions::all(entities.keys()) {
            let chunks = entities
                .iter()
                .filter(|(pos, _)| RegionPos::from(**pos) == region)
                .map(|(pos, entities)| (*pos, anvil::encode_entities(entities, *pos)));
            for pos in self.entities.save(region, chunks) {
                entities.remove(&pos);
            }
        }
        self.unsaved_players.retain(|id, data| {
            let result = players::save(&self.player_dir, *id, data);
            if let Err(error) = &result {
                error!(player = %id, %error, "a player was not saved, trying again later");
            }
            result.is_err()
        });
    }
}

/// The error followed by everything that caused it.
fn with_causes(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text = format!("{text}: {cause}");
        source = cause.source();
    }
    text
}

/// An empty directory that is removed after the test.
#[cfg(test)]
#[allow(clippy::expect_used)]
fn test_dir() -> tempfile::TempDir {
    tempfile::tempdir().expect("a writable directory")
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::collections::HashSet;
    use std::time::{Duration, Instant};

    use proptest::prelude::*;
    use tempfile::TempDir;
    use waterlemon_common::{BlockPos, TARGET_VERSION, files};
    use waterlemon_nbt::{Tag, read_file, write_file};

    use super::region::Region;
    use super::regions::MAX_CHUNK_MEMORY;
    use super::*;
    use crate::BlockState;

    const A: ChunkPos = ChunkPos { x: 0, z: 0 };
    const B: ChunkPos = ChunkPos { x: 1, z: 5 };
    /// The threads and the disk can be slow. Only a hopeless wait reaches this.
    const PATIENCE: Duration = Duration::from_secs(60);

    fn open(dir: &TempDir) -> (Storage, Level) {
        Storage::open(dir.path(), Generator::Flat).expect("a writable directory")
    }

    fn open_terrain(dir: &TempDir) -> (Storage, Level) {
        let generator = Generator::Terrain { seed: 1 };
        Storage::open(dir.path(), generator).expect("a writable directory")
    }

    impl Storage {
        /// How many chunks are in the memory that are not finished
        fn drafts(&self) -> usize {
            self.makers.as_ref().map_or(0, Makers::drafts)
        }
    }

    /// Waits for the chunk.
    fn load(storage: &Storage, pos: ChunkPos) -> Loaded {
        assert!(storage.load(pos));
        let loaded = storage.loaded.recv_timeout(PATIENCE).expect("an answer");
        assert_eq!(loaded.pos, pos);
        loaded
    }

    /// Opens the world only to look at a chunk.
    fn look(dir: &TempDir, pos: ChunkPos) -> Loaded {
        let (storage, level) = open(dir);
        let loaded = load(&storage, pos);
        storage.close(Vec::new(), &level).expect("a working disk");
        loaded
    }

    /// A flat chunk that differs from all generated ones.
    fn marked(pos: ChunkPos) -> Unsaved {
        let mut chunk = Chunk::clone(&Generator::flat_chunk());
        chunk.set_block(1, 300, 2, BlockState::STONE);
        Unsaved::Chunk(pos, Arc::new(chunk))
    }

    fn is_marked(loaded: &Loaded) -> bool {
        let chunk = loaded.chunk.as_ref().expect("a chunk");
        assert_ne!(
            loaded.is_new,
            chunk.block(1, 300, 2) == Some(BlockState::STONE)
        );
        !loaded.is_new
    }

    /// A world in which the given chunks were saved.
    fn world(chunks: &[ChunkPos]) -> TempDir {
        let dir = test_dir();
        let (storage, level) = open(&dir);
        let chunks = chunks.iter().copied().map(marked).collect();
        storage.close(chunks, &level).expect("a working disk");
        dir
    }

    fn blocks_dir(dir: &TempDir) -> PathBuf {
        directory(dir.path(), "region")
    }

    fn entities_dir(dir: &TempDir) -> PathBuf {
        directory(dir.path(), "entities")
    }

    fn entity(name: &str) -> Compound {
        Compound::from([("id".into(), Tag::String(name.into()))])
    }

    fn player_file(dir: &TempDir, id: Uuid) -> PathBuf {
        dir.path().join(format!("players/data/{id}.dat"))
    }

    /// Waits for the data of a player.
    fn load_player(storage: &Storage, id: Uuid) -> LoadedPlayer {
        assert!(storage.load_player(id));
        let loaded = storage.players.recv_timeout(PATIENCE);
        let loaded = loaded.expect("an answer");
        assert_eq!(loaded.id, id);
        loaded
    }

    fn player(health: f32) -> Compound {
        let version = Tag::Int(TARGET_VERSION.data_version);
        Compound::from([
            ("DataVersion".into(), version),
            ("Health".into(), Tag::Float(health)),
        ])
    }

    fn region_file(dir: &TempDir) -> PathBuf {
        RegionPos { x: 0, z: 0 }.path(&blocks_dir(dir))
    }

    /// The content of the copies of damaged region files.
    fn copies(dir: &TempDir) -> Vec<Vec<u8>> {
        fs::read_dir(blocks_dir(dir))
            .expect("a directory")
            .map(|entry| entry.expect("a file").path())
            .filter(|path| path.to_string_lossy().contains(".mca.damaged-"))
            .map(|path| fs::read(path).expect("a file"))
            .collect()
    }

    /// Saves a changed form of chunk A.
    fn rewrite(regions: &Path, change: impl FnOnce(&mut Compound)) {
        let mut region = Region::open(regions, RegionPos::from(A)).expect("a region file");
        let data = region.read(A).expect("valid").expect("saved");
        let mut nbt = read_file(&mut &data[..], MAX_CHUNK_MEMORY).expect("valid");
        change(&mut nbt);
        let mut data = Vec::new();
        write_file(&nbt, &mut data).expect("valid");
        let data = region::compress(&data).expect("memory");
        region.write(&[(A, Some(data))]).expect("a writable file");
    }

    /// Loads one chunk after the other, so that the features always grow in the
    /// same order.
    fn load_all(storage: &Storage, chunks: &[ChunkPos]) -> Vec<Vec<u16>> {
        let blocks = chunks.iter().map(|pos| {
            let chunk = load(storage, *pos).chunk.expect("a chunk");
            let sections = chunk.sections().iter();
            sections
                .flat_map(|section| section.blocks().iter().collect::<Vec<_>>())
                .collect()
        });
        blocks.collect()
    }

    #[test]
    fn features_do_not_end_at_chunks_that_were_created_earlier() {
        // Places in an old forest
        let chunks = [(54, 16), (55, 16), (55, 17), (53, 17)].map(|(x, z)| ChunkPos { x, z });
        let dir = TempDir::new().expect("a temporary directory");
        let (storage, level) = open_terrain(&dir);
        let expected = load_all(&storage, &chunks);
        storage.close(Vec::new(), &level).expect("a working disk");

        let check = |found: &[Vec<u16>]| {
            for (pos, (expected, found)) in chunks.iter().zip(expected.iter().zip(found)) {
                let wrong = expected.iter().zip(found).filter(|(a, b)| a != b);
                assert_eq!(wrong.count(), 0, "{pos:?}");
            }
        };

        // A new start after every chunk
        let dir = TempDir::new().expect("a temporary directory");
        let mut found = Vec::new();
        for pos in chunks {
            let (storage, level) = open_terrain(&dir);
            found.extend(load_all(&storage, &[pos]));
            storage.close(Vec::new(), &level).expect("a working disk");
        }
        check(&found);
        // The disk has the finished chunks, too.
        let (storage, _) = open_terrain(&dir);
        check(&load_all(&storage, &chunks));

        // A memory in which only a few drafts have a place
        let dir = TempDir::new().expect("a temporary directory");
        let generator = Generator::Terrain { seed: 1 };
        let opened = Storage::open_with(dir.path(), generator, 30);
        let (storage, _) = opened.expect("a writable directory");
        check(&load_all(&storage, &chunks));
        assert!(storage.drafts() < 40, "{}", storage.drafts());
    }

    #[test]
    fn drafts_leave_the_memory_if_nobody_needs_them() {
        let dir = test_dir();
        let (storage, level) = open_terrain(&dir);
        load(&storage, A);
        assert!(storage.drafts() > 0);
        let deadline = Instant::now() + PATIENCE;
        while storage.drafts() > 0 {
            assert!(Instant::now() < deadline, "{}", storage.drafts());
            assert!(storage.save_level(&level));
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn many_chunks_are_created_at_once() {
        let dir = TempDir::new().expect("a temporary directory");
        let (storage, level) = open_terrain(&dir);
        let chunks = (0..100).map(|index| ChunkPos {
            x: index % 10,
            z: index / 10,
        });
        let mut missing: HashSet<_> = chunks.collect();
        assert!(missing.iter().all(|pos| storage.load(*pos)));
        while !missing.is_empty() {
            let loaded = storage.loaded.recv_timeout(PATIENCE).expect("a chunk");
            assert!(loaded.chunk.is_some());
            assert!(missing.remove(&loaded.pos), "{:?}", loaded.pos);
        }
        storage.close(Vec::new(), &level).expect("a working disk");
        // Closing while chunks are created
        let (storage, level) = open_terrain(&dir);
        for x in 20..60 {
            assert!(storage.load(ChunkPos { x, z: 0 }));
        }
        storage.close(Vec::new(), &level).expect("a working disk");
    }

    #[test]
    fn closes_although_nobody_takes_the_chunks() {
        let dir = test_dir();
        let (storage, level) = open_terrain(&dir);
        // Their regions have different threads.
        let chunks = [(0, 0), (40, 0), (0, 40), (40, 40)].map(|(x, z)| ChunkPos { x, z });
        load_all(&storage, &chunks);
        // Until all threads wait for someone who takes the chunks
        let mut full = 0;
        while full < 20 {
            let accepted = chunks.iter().filter(|pos| storage.load(**pos));
            full = if accepted.count() == 0 { full + 1 } else { 0 };
            thread::sleep(Duration::from_millis(5));
        }
        let (done, closed) = channel();
        thread::spawn(move || done.send(storage.close(Vec::new(), &level)));
        let closed = closed.recv_timeout(PATIENCE).expect("an end");
        closed.expect("a working disk");
    }

    #[test]
    fn players_start_where_vanilla_lets_them_start() {
        let dir = TempDir::new().expect("a temporary directory");
        // The official client chose this place for a new world with this seed.
        // With others, trees can grow there or not, because the order of its
        // threads is not always the same.
        let place = BlockPos {
            x: -32,
            y: 71,
            z: 0,
        };
        let open = || {
            let generator = Generator::Terrain { seed: 42 };
            Storage::open(dir.path(), generator).expect("a writable directory")
        };
        let (storage, level) = open();
        assert_eq!(level.spawn, place);
        storage.close(Vec::new(), &level).expect("a working disk");
        assert_eq!(open().1.spawn, place);
    }

    #[test]
    fn world_is_the_same_after_a_restart() {
        let dir = test_dir();
        let far = ChunkPos { x: -400, z: 77 };
        let (storage, mut level) = open(&dir);
        assert!(load(&storage, A).is_new);
        level.time = 500;
        let chunks = [A, B, far].map(marked).into();
        storage.close(chunks, &level).expect("a working disk");

        // The generator is only for new worlds.
        let (storage, loaded_level) =
            Storage::open(dir.path(), Generator::Flat).expect("an existing world");
        assert_eq!(
            (loaded_level.generator, loaded_level.time),
            (Generator::Flat, 500)
        );
        for pos in [A, B, far] {
            assert!(is_marked(&load(&storage, pos)), "{pos:?}");
        }
        assert!(load(&storage, ChunkPos { x: 2, z: 5 }).is_new);
        storage.close(Vec::new(), &level).expect("a working disk");
    }

    #[test]
    fn chunk_can_be_loaded_right_after_a_request_to_save_it() {
        let dir = test_dir();
        let (storage, level) = open(&dir);
        for x in 0..20 {
            let pos = ChunkPos { x: x * 9, z: -x };
            assert!(storage.save(vec![marked(pos)], 0).is_empty());
            assert!(is_marked(&load(&storage, pos)), "{pos:?}");
        }
        storage.close(Vec::new(), &level).expect("a working disk");
    }

    #[test]
    fn world_cannot_be_opened_twice() {
        let dir = test_dir();
        let (storage, level) = open(&dir);
        let error = Storage::open(dir.path(), Generator::Flat).expect_err("already open");
        assert!(matches!(error, StorageError::InUse(_)), "{error}");
        storage.close(Vec::new(), &level).expect("a working disk");
        look(&dir, A);
    }

    #[test]
    fn world_stays_locked_until_everything_is_written() {
        let dir = test_dir();
        let (storage, mut level) = open(&dir);
        level.time = 77;
        let chunks = (0..60).map(|x| marked(ChunkPos { x, z: 0 })).collect();
        assert!(storage.save(chunks, 0).is_empty());
        storage.save_level(&level);
        // Without waiting for the threads.
        drop(storage);

        let start = Instant::now();
        let (storage, level) = loop {
            match Storage::open(dir.path(), Generator::Flat) {
                Err(StorageError::InUse(_)) if start.elapsed() < PATIENCE => {
                    thread::sleep(Duration::from_millis(5));
                }
                result => break result.expect("the threads end"),
            }
        };
        assert_eq!(level.time, 77);
        assert!(is_marked(&load(&storage, ChunkPos { x: 59, z: 0 })));
        storage.close(Vec::new(), &level).expect("a working disk");
    }

    #[test]
    fn damaged_chunk_is_replaced_and_a_copy_is_kept() {
        let dir = world(&[A, B]);
        let path = region_file(&dir);
        let mut damaged = fs::read(&path).expect("a file");
        // Damages the compressed data of one of the chunks.
        damaged[3 * 4096 - 4000..3 * 4096 - 3900].fill(0);
        fs::write(&path, &damaged).expect("a writable file");

        let (storage, level) = open(&dir);
        let loaded = [A, B].map(|pos| load(&storage, pos));
        let new: Vec<_> = loaded.iter().filter(|loaded| !is_marked(loaded)).collect();
        assert_eq!(new.len(), 1, "exactly one of the chunks was damaged");
        // Looking at the world does not change it.
        assert!(copies(&dir).is_empty());
        assert_eq!(fs::read(&path).expect("a file"), damaged);

        let (pos, kept) = if new[0].pos == A { (A, B) } else { (B, A) };
        storage
            .close(vec![marked(pos)], &level)
            .expect("a working disk");
        assert_eq!(copies(&dir), [damaged]);
        assert!(is_marked(&look(&dir, pos)));
        assert!(is_marked(&look(&dir, kept)));
    }

    #[test]
    fn only_the_first_change_makes_a_copy() {
        let dir = world(&[A]);
        let path = region_file(&dir);
        let mut damaged = fs::read(&path).expect("a file");
        damaged[2 * 4096 + 100..2 * 4096 + 200].fill(0);
        fs::write(&path, &damaged).expect("a writable file");

        let (storage, level) = open(&dir);
        assert!(!is_marked(&load(&storage, A)));
        assert!(storage.save(vec![marked(A)], 0).is_empty());
        // The chunk comes after everything before it is done.
        assert!(is_marked(&load(&storage, A)));
        let regions = blocks_dir(&dir);
        let files = fs::read_dir(regions).expect("a directory");
        let copy = files
            .map(|entry| entry.expect("a file").path())
            .find(|file| *file != path)
            .expect("a copy");
        fs::write(copy, "the first copy").expect("a writable file");

        storage
            .close(vec![marked(A), marked(B)], &level)
            .expect("a working disk");
        assert_eq!(copies(&dir), [b"the first copy"]);
    }

    #[test]
    fn chunks_in_unsupported_compression_are_not_touched() {
        let dir = world(&[A]);
        let path = region_file(&dir);
        let mut file = fs::read(&path).expect("a file");
        // LZ4, which vanilla can use as well.
        file[2 * 4096 + 4] = 4;
        fs::write(&path, &file).expect("a writable file");

        let (storage, level) = open(&dir);
        let loaded = load(&storage, A);
        assert!(loaded.chunk.is_none());
        assert!(!loaded.is_new);
        storage.close(Vec::new(), &level).expect("a working disk");
        assert_eq!(fs::read(&path).expect("a file"), file);
    }

    #[test]
    fn region_without_its_list_of_chunks_is_copied() {
        let dir = world(&[A]);
        let path = region_file(&dir);
        let mut damaged = fs::read(&path).expect("a file");
        damaged[..8192].fill(0);
        fs::write(&path, &damaged).expect("a writable file");

        let (storage, level) = open(&dir);
        storage
            .close(vec![marked(B)], &level)
            .expect("a working disk");

        assert_eq!(copies(&dir), [damaged]);
    }

    #[test]
    fn chunks_of_other_versions_are_not_touched() {
        let dir = world(&[A, B]);
        rewrite(&blocks_dir(&dir), |nbt| {
            nbt.insert("DataVersion".into(), Tag::Int(4000));
        });

        let (storage, level) = open(&dir);
        assert!(load(&storage, A).chunk.is_none());
        assert!(is_marked(&load(&storage, B)));
        storage
            .close(vec![marked(B)], &level)
            .expect("a working disk");

        let mut region =
            Region::open(&blocks_dir(&dir), RegionPos::from(A)).expect("a region file");
        let data = region.read(A).expect("valid").expect("still there");
        let nbt = read_file(&mut &data[..], MAX_CHUNK_MEMORY).expect("valid");
        assert_eq!(nbt.get("DataVersion"), Some(&Tag::Int(4000)));
    }

    #[test]
    fn unknown_blocks_are_copied_before_they_get_lost() {
        let dir = world(&[A]);
        rewrite(&blocks_dir(&dir), |nbt| {
            let palette = Tag::List(vec![Tag::String("mod:machine".into())]);
            let blocks = Tag::Compound(Compound::from([("palette".into(), palette)]));
            let section =
                Compound::from([("Y".into(), Tag::Byte(0)), ("block_states".into(), blocks)]);
            nbt.insert("sections".into(), Tag::List(vec![Tag::Compound(section)]));
        });
        let before = fs::read(region_file(&dir)).expect("a file");

        let (storage, level) = open(&dir);
        let loaded = load(&storage, A);
        assert!(!loaded.is_new);
        let chunk = loaded.chunk.expect("a chunk");
        assert_eq!(chunk.block(0, 0, 0), Some(BlockState::AIR));
        storage
            .close(vec![Unsaved::Chunk(A, chunk)], &level)
            .expect("a working disk");

        assert_eq!(copies(&dir), [before]);
    }

    #[test]
    fn nothing_gets_lost_while_the_disk_does_not_work() {
        let dir = test_dir();
        let (storage, level) = open(&dir);
        // A directory in place of the file makes every access fail.
        let path = region_file(&dir);
        fs::create_dir(&path).expect("a writable directory");

        assert!(storage.save(vec![marked(A)], 0).is_empty());
        assert!(is_marked(&load(&storage, A)));
        assert!(load(&storage, B).chunk.is_none());

        fs::remove_dir(&path).expect("an empty directory");
        storage.close(Vec::new(), &level).expect("a working disk");
        assert!(is_marked(&look(&dir, A)));
    }

    #[test]
    fn entities_are_saved_next_to_their_chunks() {
        let dir = test_dir();
        let (storage, level) = open(&dir);
        assert_eq!(load(&storage, A).entities, []);
        let entities = vec![entity("minecraft:item"), entity("minecraft:cow")];
        let unsaved = vec![marked(A), Unsaved::Entities(A, entities.clone())];
        assert!(storage.save(unsaved, 0).is_empty());
        assert_eq!(load(&storage, A).entities, entities);
        storage.close(Vec::new(), &level).expect("a working disk");
        let loaded = look(&dir, A);
        assert!(is_marked(&loaded));
        assert_eq!(loaded.entities, entities);

        let read = || {
            let region = Region::open(&entities_dir(&dir), RegionPos::from(A));
            region.expect("a region file").read(A).expect("valid data")
        };
        let data = read().expect("saved entities");
        let nbt = read_file(&mut &data[..], MAX_CHUNK_MEMORY).expect("valid");
        let version = Tag::Int(TARGET_VERSION.data_version);
        assert_eq!(nbt.get("DataVersion"), Some(&version));
        assert_eq!(nbt.get("Position"), Some(&Tag::IntArray(vec![0, 0])));

        // Vanilla does not keep empty lists either.
        let (storage, level) = open(&dir);
        storage
            .close(vec![Unsaved::Entities(A, Vec::new())], &level)
            .expect("a working disk");
        assert_eq!(look(&dir, A).entities, []);
        assert_eq!(read(), None);
    }

    #[test]
    fn damaged_entities_are_copied_before_they_get_lost() {
        for (change, is_usable) in [
            (("Position", Tag::IntArray(vec![0, 1])), true),
            (("Entities", Tag::Int(3)), true),
            (("DataVersion", Tag::Int(4000)), false),
        ] {
            let dir = test_dir();
            let (storage, level) = open(&dir);
            let entities = Unsaved::Entities(A, vec![entity("minecraft:cow")]);
            storage
                .close(vec![marked(A), entities.clone()], &level)
                .expect("a working disk");
            rewrite(&entities_dir(&dir), |nbt| {
                nbt.insert(change.0.into(), change.1.clone());
            });

            let (storage, level) = open(&dir);
            let loaded = load(&storage, A);
            assert_eq!(loaded.chunk.is_some(), is_usable, "{change:?}");
            assert_eq!(loaded.entities, []);
            let unsaved = if is_usable { vec![entities] } else { vec![] };
            storage.close(unsaved, &level).expect("a working disk");
            let files = fs::read_dir(entities_dir(&dir)).expect("a directory");
            assert_eq!(files.count(), 1 + usize::from(is_usable));
        }
    }

    #[test]
    fn players_are_the_same_after_a_restart() {
        let dir = test_dir();
        let (storage, level) = open(&dir);
        let id = Uuid::from_u128(7);
        let other = Uuid::from_u128(8);
        assert_eq!(load_player(&storage, id).data, Ok(None));
        assert!(
            storage
                .save(vec![Unsaved::Player(id, player(3.5))], 0)
                .is_empty()
        );
        assert_eq!(load_player(&storage, id).data, Ok(Some(player(3.5))));
        let last = vec![
            Unsaved::Player(id, player(4.5)),
            Unsaved::Player(other, player(1.0)),
        ];
        storage.close(last, &level).expect("a working disk");

        let (storage, level) = open(&dir);
        assert_eq!(load_player(&storage, id).data, Ok(Some(player(4.5))));
        assert_eq!(load_player(&storage, other).data, Ok(Some(player(1.0))));
        storage.close(Vec::new(), &level).expect("a working disk");
        // The same names as in vanilla
        assert!(player_file(&dir, id).is_file());
        assert!(files::old(&player_file(&dir, id)).is_file());
    }

    #[test]
    fn damaged_player_file_is_replaced_by_the_old_one() {
        let dir = test_dir();
        let id = Uuid::from_u128(7);
        let path = player_file(&dir, id);
        for health in [1.0, 2.0] {
            let (storage, level) = open(&dir);
            let unsaved = vec![Unsaved::Player(id, player(health))];
            storage.close(unsaved, &level).expect("a working disk");
        }
        let copies = || {
            let files = fs::read_dir(dir.path().join("players/data")).expect("a directory");
            let paths = files.map(|file| file.expect("a file").path());
            let copies = paths.filter(|path| path.to_string_lossy().contains("damaged-"));
            copies
                .map(|copy| fs::read(copy).expect("a file"))
                .collect::<Vec<_>>()
        };
        fs::write(&path, b"damaged").expect("a writable file");
        let (storage, level) = open(&dir);
        assert_eq!(load_player(&storage, id).data, Ok(Some(player(1.0))));
        assert_eq!(copies(), [b"damaged"]);
        storage.close(Vec::new(), &level).expect("a working disk");

        // Without any usable file it is a new player.
        fs::write(files::old(&path), b"as well").expect("a writable file");
        let (storage, level) = open(&dir);
        assert_eq!(load_player(&storage, id).data, Ok(None));
        storage.close(Vec::new(), &level).expect("a working disk");
    }

    #[test]
    fn players_of_other_versions_are_not_touched() {
        let dir = test_dir();
        let (storage, level) = open(&dir);
        let id = Uuid::from_u128(7);
        let mut saved = player(3.0);
        saved.insert("DataVersion".into(), Tag::Int(4000));
        assert!(storage.save(vec![Unsaved::Player(id, saved)], 0).is_empty());
        let (storage, level) = {
            storage.close(Vec::new(), &level).expect("a working disk");
            open(&dir)
        };
        let before = fs::read(player_file(&dir, id)).expect("a file");
        assert_eq!(load_player(&storage, id).data, Err(Unusable));
        storage.close(Vec::new(), &level).expect("a working disk");
        assert_eq!(fs::read(player_file(&dir, id)).expect("a file"), before);
    }

    #[test]
    fn players_and_entities_stay_in_memory_while_the_disk_does_not_work() {
        let dir = test_dir();
        let (storage, level) = open(&dir);
        let id = Uuid::from_u128(7);
        let region = RegionPos::from(A).path(&entities_dir(&dir));
        let blocked = [files::new(&player_file(&dir, id)), region];
        for path in &blocked {
            fs::create_dir_all(path).expect("a writable directory");
        }
        let entities = vec![entity("minecraft:cow")];
        let unsaved = vec![
            Unsaved::Entities(A, entities.clone()),
            Unsaved::Player(id, player(3.0)),
        ];
        assert!(storage.save(unsaved, 0).is_empty());
        assert_eq!(load(&storage, A).entities, entities);
        assert_eq!(load_player(&storage, id).data, Ok(Some(player(3.0))));

        for path in &blocked {
            fs::remove_dir(path).expect("an empty directory");
        }
        storage.close(Vec::new(), &level).expect("a working disk");
        assert_eq!(look(&dir, A).entities, entities);
        let (storage, level) = open(&dir);
        assert_eq!(load_player(&storage, id).data, Ok(Some(player(3.0))));
        fs::create_dir(&blocked[0]).expect("a writable directory");
        let error = storage
            .close(vec![Unsaved::Player(id, player(1.0))], &level)
            .expect_err("the file cannot be written");
        assert!(matches!(error, StorageError::Unsaved(1)), "{error}");
    }

    #[test]
    fn savings_can_be_checked() {
        let dir = test_dir();
        let (storage, level) = open(&dir);
        let check = || {
            let mut check = storage.check().expect("room for a request");
            let start = Instant::now();
            loop {
                if let Some(unsaved) = check.unsaved() {
                    return unsaved;
                }
                assert!(start.elapsed() < PATIENCE);
            }
        };
        assert_eq!(check(), 0);
        let id = Uuid::from_u128(7);
        let blocked = [files::new(&player_file(&dir, id)), region_file(&dir)];
        let level_file = files::new(&dir.path().join("level.dat"));
        for path in blocked.iter().chain([&level_file]) {
            fs::create_dir(path).expect("a writable directory");
        }
        let unsaved = vec![Unsaved::Player(id, player(3.0)), marked(A), marked(B)];
        assert!(storage.save(unsaved, 0).is_empty());
        assert_eq!(check(), 3);
        assert!(storage.save_level(&level));
        assert_eq!(check(), 4);

        for path in blocked.iter().chain([&level_file]) {
            fs::remove_dir(path).expect("an empty directory");
        }
        assert!(storage.save_level(&level));
        let unsaved = vec![Unsaved::Player(id, player(4.0)), marked(A)];
        assert!(storage.save(unsaved, 0).is_empty());
        assert_eq!(check(), 0);
        // The storage answers even if it closes in the meantime.
        let mut late = storage.check().expect("room for a request");
        storage.close(Vec::new(), &level).expect("a working disk");
        assert_eq!(late.unsaved(), Some(0));
    }

    #[test]
    fn closing_reports_chunks_that_could_not_be_saved() {
        let dir = test_dir();
        let (storage, level) = open(&dir);
        fs::create_dir(region_file(&dir)).expect("a writable directory");
        let error = storage
            .close(vec![marked(A), marked(B)], &level)
            .expect_err("the file cannot be written");
        assert!(matches!(error, StorageError::Unsaved(2)), "{error}");
    }

    #[test]
    fn too_many_requests_are_rejected() {
        let dir = test_dir();
        let (storage, level) =
            Storage::open(dir.path(), Generator::Flat).expect("a writable directory");
        // One chunk is finished, but there is no room for it.
        let limit = MAX_JOBS + MAX_LOADED + 1;
        let mut accepted = 0;
        let start = Instant::now();
        while start.elapsed() < PATIENCE {
            if storage.load(A) {
                accepted += 1;
            } else if accepted == limit {
                break;
            } else {
                thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(accepted, limit);

        let rejected = storage.save(vec![marked(A), marked(B)], 0);
        assert_eq!(rejected.len(), 2);
        // Must not wait until somebody takes the finished chunks.
        storage.close(rejected, &level).expect("a working disk");
        assert!(is_marked(&look(&dir, B)));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]
        #[test]
        fn damaged_region_files_never_stop_the_server(
            changes in prop::collection::vec((0.0..1.0_f64, any::<u8>()), 1..60),
            is_header in any::<bool>(),
            keep in prop::option::of(0.0..1.0_f64),
        ) {
            let dir = world(&[A, B]);
            let path = region_file(&dir);
            let mut data = fs::read(&path).expect("a file");
            let end = if is_header { 4096 } else { data.len() };
            for (place, value) in changes {
                data[(place * end as f64) as usize] = value;
            }
            if let Some(keep) = keep {
                data.truncate((keep * data.len() as f64) as usize);
            }
            fs::write(&path, data).expect("a writable file");

            let (storage, level) = open(&dir);
            for pos in [A, B] {
                load(&storage, pos);
            }
            storage.close(vec![marked(A), marked(B)], &level).expect("a working disk");
            prop_assert!(is_marked(&look(&dir, A)) && is_marked(&look(&dir, B)));
        }
    }
}
