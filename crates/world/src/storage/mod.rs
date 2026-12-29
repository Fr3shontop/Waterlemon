//! Worlds on the disk, in the format of Minecraft 26.3.
//!
//! Reading, writing and creating chunks happens in threads of their own. Every
//! region belongs to one thread, so a chunk is never read before an earlier
//! request to save it is done.

mod anvil;
mod files;
mod level;
mod region;

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

use tracing::{debug, error, info, warn};
use waterlemon_common::ChunkPos;
use waterlemon_nbt::{ReadError, read_file, write_file};

use self::anvil::{ChunkError, Decoded};
use self::region::{Region, RegionError, RegionPos};
use crate::{Chunk, Dimension, Generator};

pub use self::level::{Level, StorageError};

const DIMENSION: Dimension = Dimension::OVERWORLD;
const MAX_THREADS: usize = 4;
/// Requests that wait for one thread.
const MAX_JOBS: usize = 1024;
/// Loaded chunks that wait for the game.
const MAX_LOADED: usize = 256;
/// Open files per thread.
const MAX_OPEN_REGIONS: usize = 64;
/// Chunks per thread that stay in memory because the disk does not work. After
/// that no other chunks are loaded.
const MAX_UNSAVED: usize = 4096;
/// The memory that the values of a chunk may take. Chests full of books can
/// make chunks large.
const MAX_CHUNK_MEMORY: usize = 256 * 1024 * 1024;

/// The answer to [`Storage::load`].
#[derive(Debug)]
pub struct Loaded {
    pub pos: ChunkPos,
    /// `None` if the chunk cannot be read. The reason is in the log.
    pub chunk: Option<Arc<Chunk>>,
    /// The chunk is not on the disk yet.
    pub is_new: bool,
}

/// Chunks that have to be saved.
type Chunks = Vec<(ChunkPos, Arc<Chunk>)>;

/// An open world. No other server can open it at the same time.
#[derive(Debug)]
pub struct Storage {
    threads: Vec<(SyncSender<Job>, JoinHandle<usize>)>,
    loaded: Receiver<Loaded>,
    is_closing: Arc<AtomicBool>,
    dir: PathBuf,
    /// Locked as long as it is open. The threads may still write after the
    /// storage was dropped.
    lock: Arc<File>,
}

enum Job {
    Load(ChunkPos),
    /// With the age of the world.
    Save(Chunks, i64),
    SaveLevel(Box<Level>),
}

impl Storage {
    /// Opens the world in the directory. If there is none, creates one with the
    /// given generator.
    pub fn open(dir: &Path, generator: Generator) -> Result<(Self, Level), StorageError> {
        fs::create_dir_all(dir).map_err(StorageError::io(dir))?;
        let lock = Arc::new(lock(dir)?);
        let level = match Level::load(dir)? {
            Some(level) => level,
            None => {
                let name = dir.file_name().unwrap_or(dir.as_os_str());
                let level = Level::new(generator, &name.to_string_lossy());
                level.create(dir)?;
                info!(world = %dir.display(), "created a new world");
                level
            }
        };
        let regions = region_dir(dir);
        fs::create_dir_all(&regions).map_err(StorageError::io(&regions))?;

        let cores = thread::available_parallelism().map_or(1, usize::from);
        let (results, loaded) = sync_channel(MAX_LOADED);
        let is_closing = Arc::new(AtomicBool::new(false));
        let threads = (0..cores.min(MAX_THREADS))
            .map(|number| {
                let (sender, jobs) = sync_channel(MAX_JOBS);
                let worker = Worker {
                    world: dir.to_owned(),
                    dir: regions.clone(),
                    generator: level.generator,
                    is_closing: Arc::clone(&is_closing),
                    regions: HashMap::new(),
                    unsaved: HashMap::new(),
                    lossy: HashMap::new(),
                    reported: HashSet::new(),
                    _lock: Arc::clone(&lock),
                };
                let results = results.clone();
                let thread = thread::Builder::new()
                    .name(format!("world-{number}"))
                    .spawn(move || worker.run(&jobs, &results))
                    .map_err(StorageError::io(dir))?;
                Ok((sender, thread))
            })
            .collect::<Result<_, StorageError>>()?;
        let storage = Self {
            threads,
            loaded,
            is_closing,
            dir: dir.to_owned(),
            lock,
        };
        Ok((storage, level))
    }

    /// The thread that a region belongs to. Neighbours have different ones.
    fn thread_of(&self, region: RegionPos) -> usize {
        let number = region.x.wrapping_add(region.z.wrapping_mul(2));
        number.rem_euclid(self.threads.len() as i32) as usize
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
        self.send(self.thread_of(chunk.into()), Job::Load(chunk))
            .is_ok()
    }

    /// Returns a chunk that was requested and is ready.
    pub fn loaded(&self) -> Option<Loaded> {
        self.loaded.try_recv().ok()
    }

    /// Asks to save chunks. `time` is the age of the world. Returns the chunks
    /// for which there are too many requests.
    #[must_use]
    pub fn save(&self, chunks: Chunks, time: i64) -> Chunks {
        let mut rejected = Vec::new();
        for (thread, chunks) in self.split(chunks).into_iter().enumerate() {
            if !chunks.is_empty()
                && let Err(Job::Save(chunks, _)) = self.send(thread, Job::Save(chunks, time))
            {
                rejected.extend(chunks);
            }
        }
        rejected
    }

    /// Distributes chunks to the threads.
    fn split(&self, chunks: Chunks) -> Vec<Chunks> {
        let mut parts: Vec<_> = self.threads.iter().map(|_| Vec::new()).collect();
        for chunk in chunks {
            parts[self.thread_of(chunk.0.into())].push(chunk);
        }
        parts
    }

    /// Asks to save the level. Skips it if there are too many requests.
    pub fn save_level(&self, level: &Level) {
        if self
            .send(0, Job::SaveLevel(Box::new(level.clone())))
            .is_err()
        {
            warn!("the level was not saved, because the disk is too slow");
        }
    }

    /// Saves everything that is left and waits for the disk.
    pub fn close(self, chunks: Chunks, level: &Level) -> Result<(), StorageError> {
        // Nobody needs the requested chunks any more.
        self.is_closing.store(true, Ordering::Relaxed);
        let parts = self.split(chunks);
        let Self {
            threads,
            loaded,
            is_closing: _,
            dir,
            lock,
        } = self;
        // Without a receiver, no thread waits for a place in this queue.
        drop(loaded);
        let mut unsaved = 0;
        let mut handles = Vec::new();
        for ((jobs, thread), chunks) in threads.into_iter().zip(parts) {
            let count = chunks.len();
            // Waits for a place in the queue. Fails only after a panic.
            if jobs.send(Job::Save(chunks, level.time)).is_err() {
                unsaved += count;
            }
            // The thread ends after the last job, because `jobs` is dropped.
            handles.push(thread);
        }
        for thread in handles {
            unsaved += thread.join().unwrap_or(1);
        }
        level.save(&dir)?;
        drop(lock);
        if unsaved > 0 {
            return Err(StorageError::Unsaved(unsaved));
        }
        Ok(())
    }
}

/// Where vanilla keeps the region files of the dimension.
fn region_dir(world: &Path) -> PathBuf {
    let dimension = DIMENSION.name.replace(':', "/");
    world.join("dimensions").join(dimension).join("region")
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

/// Why a saved chunk cannot be used.
enum Failure {
    /// Nobody can read it any more, so a new chunk may replace it.
    Damaged(String),
    /// Another program or a later attempt may be able to read it, so it must
    /// not be replaced.
    Unusable(String),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Unusable(error.to_string())
    }
}

impl From<RegionError> for Failure {
    fn from(error: RegionError) -> Self {
        match error {
            RegionError::Io(_) | RegionError::UnsupportedCompression(_) | RegionError::TooLarge => {
                Self::Unusable(error.to_string())
            }
            RegionError::InvalidLocation
            | RegionError::InvalidLength
            | RegionError::UnknownCompression(_)
            | RegionError::InvalidData(_)
            | RegionError::MissingFile(_) => Self::Damaged(error.to_string()),
        }
    }
}

impl From<ReadError> for Failure {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::TooLarge { .. } => Self::Unusable(error.to_string()),
            _ => Self::Damaged(error.to_string()),
        }
    }
}

impl From<ChunkError> for Failure {
    fn from(error: ChunkError) -> Self {
        match error {
            ChunkError::Version(_) => Self::Unusable(error.to_string()),
            _ => Self::Damaged(error.to_string()),
        }
    }
}

struct Worker {
    world: PathBuf,
    /// The directory of the region files.
    dir: PathBuf,
    generator: Generator,
    is_closing: Arc<AtomicBool>,
    regions: HashMap<RegionPos, Region>,
    /// Chunks that are not on the disk yet, with the age of the world.
    unsaved: HashMap<ChunkPos, (Arc<Chunk>, i64)>,
    /// Regions in which something gets lost when a chunk is saved, and whether
    /// there is a copy already.
    lossy: HashMap<RegionPos, bool>,
    /// Regions with unusable chunks that are already in the log.
    reported: HashSet<RegionPos>,
    _lock: Arc<File>,
}

impl Worker {
    /// Returns the number of chunks that could not be saved.
    fn run(mut self, jobs: &Receiver<Job>, results: &SyncSender<Loaded>) -> usize {
        while let Ok(job) = jobs.recv() {
            match job {
                Job::Load(_) if self.is_closing.load(Ordering::Relaxed) => {}
                Job::Load(pos) => {
                    let loaded = self.load(pos);
                    // Fails only when the server stops.
                    let _ = results.send(loaded);
                }
                Job::Save(chunks, time) => {
                    let chunks = chunks.into_iter();
                    self.unsaved
                        .extend(chunks.map(|(pos, chunk)| (pos, (chunk, time))));
                    self.save();
                }
                Job::SaveLevel(level) => {
                    if let Err(error) = level.save(&self.world) {
                        error!(error = with_causes(&error), "the level was not saved");
                    }
                }
            }
        }
        self.unsaved.len()
    }

    fn load(&mut self, pos: ChunkPos) -> Loaded {
        let loaded = |chunk| Loaded {
            pos,
            chunk,
            is_new: false,
        };
        if let Some((chunk, _)) = self.unsaved.get(&pos) {
            return loaded(Some(Arc::clone(chunk)));
        }
        if self.unsaved.len() >= MAX_UNSAVED {
            return loaded(None);
        }
        let region = RegionPos::from(pos);
        match self.read(pos) {
            Ok(Some(Decoded { chunk, unknown })) => {
                if !unknown.is_empty() {
                    let names = anvil::shorten(&unknown);
                    warn!(chunk = ?pos, names, "replaced unknown blocks or biomes");
                    self.lossy.entry(region).or_insert(false);
                }
                return loaded(Some(Arc::new(chunk)));
            }
            Ok(None) => {}
            Err(Failure::Damaged(reason)) => {
                error!(chunk = ?pos, reason, "replaced a damaged chunk by a new one");
                self.lossy.entry(region).or_insert(false);
            }
            Err(Failure::Unusable(reason)) => {
                // There may be thousands, e.g. in a world of another version.
                if self.reported.insert(region) {
                    let region = region.path(&self.dir);
                    error!(
                        region = %region.display(), chunk = ?pos, reason,
                        "chunks cannot be loaded, showing only the first one of this region"
                    );
                } else {
                    debug!(chunk = ?pos, reason, "a chunk cannot be loaded");
                }
                return loaded(None);
            }
        }
        Loaded {
            pos,
            chunk: Some(Arc::new(self.generator.generate(pos))),
            is_new: true,
        }
    }

    /// Returns `None` if the chunk does not exist yet.
    fn read(&mut self, pos: ChunkPos) -> Result<Option<Decoded>, Failure> {
        let region = RegionPos::from(pos);
        if !self.regions.contains_key(&region) && !region.path(&self.dir).try_exists()? {
            return Ok(None);
        }
        let Some(data) = self.open(region)?.read(pos)? else {
            return Ok(None);
        };
        let nbt = read_file(&mut &data[..], MAX_CHUNK_MEMORY)?;
        Ok(anvil::decode(nbt, pos, DIMENSION)?)
    }

    fn open(&mut self, pos: RegionPos) -> io::Result<&mut Region> {
        if !self.regions.contains_key(&pos) {
            let region = Region::open(&self.dir, pos)?;
            if region.is_list_lost() && !self.lossy.contains_key(&pos) {
                let path = pos.path(&self.dir);
                error!(region = %path.display(), "the list of the saved chunks is lost");
                self.lossy.insert(pos, false);
            }
            if self.regions.len() >= MAX_OPEN_REGIONS
                && let Some(other) = self.regions.keys().next().copied()
            {
                self.regions.remove(&other);
            }
            self.regions.insert(pos, region);
        }
        self.regions
            .get_mut(&pos)
            .ok_or_else(|| io::Error::other("the region was just opened"))
    }

    /// Writes all chunks that are not on the disk yet.
    fn save(&mut self) {
        let positions = self.unsaved.keys().copied();
        let regions: HashSet<_> = positions.map(RegionPos::from).collect();
        for region in regions {
            if let Err(error) = self.save_region(region) {
                let path = region.path(&self.dir);
                error!(region = %path.display(), %error, "chunks were not saved, trying again later");
                // The state of the file is not known.
                self.regions.remove(&region);
            }
        }
    }

    fn save_region(&mut self, region: RegionPos) -> io::Result<()> {
        // Notices whether the region is lossy.
        self.open(region)?;
        self.keep_copy(region)?;
        let mut chunks = Vec::new();
        for (pos, (chunk, time)) in &self.unsaved {
            if RegionPos::from(*pos) != region {
                continue;
            }
            let mut data = Vec::new();
            match write_file(&anvil::encode(chunk, *pos, *time), &mut data) {
                Ok(()) => chunks.push((*pos, region::compress(&data)?)),
                Err(error) => error!(chunk = ?pos, %error, "a chunk cannot be saved"),
            }
        }
        self.open(region)?.write(&chunks)?;
        for (pos, _) in chunks {
            self.unsaved.remove(&pos);
        }
        Ok(())
    }

    /// Copies a lossy region before the first chunk in it is replaced.
    fn keep_copy(&mut self, region: RegionPos) -> io::Result<()> {
        if self.lossy.get(&region) != Some(&false) {
            return Ok(());
        }
        let path = region.path(&self.dir);
        let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH);
        let time = since_1970.map_or(0, |time| time.as_secs());
        let copy = path.with_added_extension(format!("damaged-{time}"));
        fs::copy(&path, &copy)?;
        File::options().write(true).open(&copy)?.sync_all()?;
        files::sync_directory(&self.dir)?;
        warn!(copy = %copy.display(), "kept a copy of a damaged region file");
        self.lossy.insert(region, true);
        Ok(())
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
    use std::time::Duration;

    use proptest::prelude::*;
    use tempfile::TempDir;
    use waterlemon_nbt::{Compound, Tag};

    use super::*;
    use crate::BlockState;

    const TERRAIN: Generator = Generator::Terrain { seed: 9 };
    const A: ChunkPos = ChunkPos { x: 0, z: 0 };
    const B: ChunkPos = ChunkPos { x: 1, z: 5 };

    fn open(dir: &TempDir) -> (Storage, Level) {
        Storage::open(dir.path(), TERRAIN).expect("a writable directory")
    }

    /// Waits for the chunk.
    fn load(storage: &Storage, pos: ChunkPos) -> Loaded {
        assert!(storage.load(pos));
        let loaded = storage
            .loaded
            .recv_timeout(Duration::from_secs(20))
            .expect("an answer");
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
    fn marked(pos: ChunkPos) -> (ChunkPos, Arc<Chunk>) {
        let mut chunk = Generator::Flat.generate(pos);
        chunk.set_block(1, 300, 2, BlockState::STONE);
        (pos, Arc::new(chunk))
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

    fn region_file(dir: &TempDir) -> PathBuf {
        RegionPos { x: 0, z: 0 }.path(&region_dir(dir.path()))
    }

    /// The content of the copies of damaged region files.
    fn copies(dir: &TempDir) -> Vec<Vec<u8>> {
        fs::read_dir(region_dir(dir.path()))
            .expect("a directory")
            .map(|entry| entry.expect("a file").path())
            .filter(|path| path.to_string_lossy().contains(".mca.damaged-"))
            .map(|path| fs::read(path).expect("a file"))
            .collect()
    }

    /// Saves a changed form of chunk A.
    fn rewrite(dir: &TempDir, change: impl FnOnce(&mut Compound)) {
        let mut region =
            Region::open(&region_dir(dir.path()), RegionPos::from(A)).expect("a region file");
        let data = region.read(A).expect("valid").expect("saved");
        let mut nbt = read_file(&mut &data[..], MAX_CHUNK_MEMORY).expect("valid");
        change(&mut nbt);
        let mut data = Vec::new();
        write_file(&nbt, &mut data).expect("valid");
        let data = region::compress(&data).expect("memory");
        region.write(&[(A, data)]).expect("a writable file");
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
        assert_eq!((loaded_level.generator, loaded_level.time), (TERRAIN, 500));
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
        let error = Storage::open(dir.path(), TERRAIN).expect_err("already open");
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

        let (storage, level) = (0..2000)
            .find_map(|_| {
                thread::sleep(Duration::from_millis(5));
                Storage::open(dir.path(), TERRAIN).ok()
            })
            .expect("the threads end");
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
        let regions = region_dir(dir.path());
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
        rewrite(&dir, |nbt| {
            nbt.insert("DataVersion".into(), Tag::Int(4000));
        });

        let (storage, level) = open(&dir);
        assert!(load(&storage, A).chunk.is_none());
        assert!(is_marked(&load(&storage, B)));
        storage
            .close(vec![marked(B)], &level)
            .expect("a working disk");

        let mut region =
            Region::open(&region_dir(dir.path()), RegionPos::from(A)).expect("a region file");
        let data = region.read(A).expect("valid").expect("still there");
        let nbt = read_file(&mut &data[..], MAX_CHUNK_MEMORY).expect("valid");
        assert_eq!(nbt.get("DataVersion"), Some(&Tag::Int(4000)));
    }

    #[test]
    fn unknown_blocks_are_copied_before_they_get_lost() {
        let dir = world(&[A]);
        rewrite(&dir, |nbt| {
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
            .close(vec![(A, chunk)], &level)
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
        for _ in 0..20_000 {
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
