//! Threads that create new chunks.
//!
//! Trees and other features reach into the chunks around their own. So a chunk
//! is a draft until all eight chunks around it have their features. Drafts are
//! shared by all threads and saved like finished chunks, because what already
//! grew into them would be missing otherwise.
//!
//! A thread that needs the locks of several drafts takes them in the order of
//! their positions. Nobody waits for the lock of a draft while having the one of
//! the list.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::thread::{self, JoinHandle};

use tracing::error;
use waterlemon_common::ChunkPos;
use waterlemon_nbt::Compound;

use super::{Draft, Job, Loaded, Stored, Unusable, thread_of_region};
use crate::Chunk;
use crate::light::light_chunk;
use crate::worldgen::{Biomes, Overworld, ProtoChunk};

const MAX_THREADS: usize = 8;
/// More drafts are only in memory while they are used. Each needs 200 kB.
pub(super) const MAX_DRAFTS: usize = 768;
/// So many are put away at once.
const PUT_AWAY: usize = 32;

pub(super) enum Request {
    /// Creates a chunk that is not on the disk or only a draft. Its entities
    /// are returned with it.
    Create(ChunkPos, Vec<Compound>),
    SaveDrafts,
    /// Ends one thread.
    Stop,
}

/// The threads. They end when this is dropped.
#[derive(Debug)]
pub(super) struct Makers {
    requests: SyncSender<Request>,
    threads: Vec<JoinHandle<()>>,
    maker: Arc<Maker>,
}

impl Makers {
    pub fn start(
        maker: Maker,
        (requests, receiver): (SyncSender<Request>, Receiver<Request>),
    ) -> std::io::Result<Self> {
        let receiver = Arc::new(Mutex::new(receiver));
        let cores = thread::available_parallelism().map_or(1, usize::from);
        // The other half is for the game, the network and the disk.
        let mut makers = Self {
            requests,
            threads: Vec::new(),
            maker: Arc::new(maker),
        };
        for number in 0..(cores / 2).clamp(1, MAX_THREADS) {
            let (maker, receiver) = (Arc::clone(&makers.maker), Arc::clone(&receiver));
            let thread = thread::Builder::new()
                .name(format!("maker-{number}"))
                .spawn(move || maker.run(&receiver))?;
            makers.threads.push(thread);
        }
        Ok(makers)
    }

    #[cfg(test)]
    pub fn drafts(&self) -> usize {
        lock(&self.maker.cells).len()
    }

    /// Asks to save all drafts. If there are too many requests, the next
    /// attempt has to do.
    pub fn save_drafts(&self) {
        let _ = self.requests.try_send(Request::SaveDrafts);
    }

    /// Waits until the threads have finished what they are doing, and gives all
    /// drafts to the threads of the regions.
    pub fn finish(mut self) {
        self.stop();
        for thread in std::mem::take(&mut self.threads) {
            // Fails only after a panic, which has been logged.
            let _ = thread.join();
        }
        self.maker.save_drafts();
    }

    /// Lets the threads end as soon as they can.
    fn stop(&self) {
        self.maker.is_closing.store(true, Ordering::Relaxed);
        for _ in &self.threads {
            // Waits for a place. Fails only if all threads have ended.
            let _ = self.requests.send(Request::Stop);
        }
    }
}

impl Drop for Makers {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A chunk that is not finished, or that is next to one
#[derive(Debug)]
struct Cell {
    biomes: OnceLock<Arc<Biomes>>,
    content: Mutex<Content>,
    /// A larger number for later uses
    last_use: AtomicU64,
}

#[derive(Debug)]
enum Content {
    /// Nobody has asked the disk yet.
    Unknown,
    /// Not on the disk either
    Missing,
    Draft {
        chunk: Box<ProtoChunk>,
        is_decorated: bool,
        /// The disk or the thread of its region has this version.
        is_saved: bool,
    },
    /// On the disk, or `None` if the game has it. Changes get lost.
    Finished(Option<Box<ProtoChunk>>),
}

impl Content {
    fn is_decorated(&self) -> bool {
        match self {
            Self::Unknown | Self::Missing => false,
            Self::Draft { is_decorated, .. } => *is_decorated,
            Self::Finished(_) => true,
        }
    }

    /// Whether it can be loaded again without a loss
    fn is_saved(&self) -> bool {
        !matches!(
            self,
            Self::Draft {
                is_saved: false,
                ..
            }
        )
    }

    /// The chunk, in order to change it
    fn change(&mut self) -> Option<&mut ProtoChunk> {
        match self {
            Self::Unknown | Self::Missing => None,
            Self::Draft {
                chunk, is_saved, ..
            } => {
                *is_saved = false;
                Some(chunk)
            }
            Self::Finished(chunk) => chunk.as_deref_mut(),
        }
    }
}

#[derive(Debug)]
pub(super) struct Maker {
    world: Overworld,
    cells: Mutex<HashMap<ChunkPos, Arc<Cell>>>,
    /// More are only in the memory while they are used.
    max_drafts: usize,
    uses: AtomicU64,
    /// The number of uses when the drafts were saved for the last time
    last_save: AtomicU64,
    /// The threads for the disk. They never wait for this one.
    regions: Vec<SyncSender<Job>>,
    loaded: SyncSender<Loaded>,
    is_closing: Arc<AtomicBool>,
}

/// A thread that panicked cannot leave anything behind that others do not
/// expect.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Returns `None` if another thread has the lock.
fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(error)) => Some(error.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// The chunk and the ones around it, first all along x and then the next z
fn around(pos: ChunkPos) -> [ChunkPos; 9] {
    std::array::from_fn(|index| {
        let [x, z] = [index % 3, index / 3].map(|distance| distance as i32 - 1);
        ChunkPos {
            x: pos.x.wrapping_add(x),
            z: pos.z.wrapping_add(z),
        }
    })
}

/// An error in the generator must neither end the thread nor leave the players
/// without an answer.
fn without_panic<T>(
    pos: ChunkPos,
    create: impl FnOnce() -> Result<T, Unusable>,
) -> Result<T, Unusable> {
    catch_unwind(AssertUnwindSafe(create)).unwrap_or_else(|_| {
        error!(chunk = ?pos, "the world generator panicked, the place stays empty");
        Err(Unusable)
    })
}

/// The ones that no thread is using
fn unused(cells: &HashMap<ChunkPos, Arc<Cell>>) -> Vec<(ChunkPos, Arc<Cell>)> {
    let cells = cells.iter();
    let cells = cells.filter(|(_, cell)| Arc::strong_count(cell) == 1);
    cells.map(|(pos, cell)| (*pos, Arc::clone(cell))).collect()
}

impl Maker {
    pub fn new(
        world: Overworld,
        max_drafts: usize,
        regions: Vec<SyncSender<Job>>,
        loaded: SyncSender<Loaded>,
        is_closing: Arc<AtomicBool>,
    ) -> Self {
        Self {
            world,
            cells: Mutex::new(HashMap::new()),
            max_drafts,
            uses: AtomicU64::new(0),
            last_save: AtomicU64::new(0),
            regions,
            loaded,
            is_closing,
        }
    }

    fn run(&self, requests: &Mutex<Receiver<Request>>) {
        loop {
            let request = lock(requests).recv();
            match request {
                Ok(Request::Create(..)) if self.is_closing.load(Ordering::Relaxed) => {}
                Ok(Request::Create(pos, entities)) => {
                    let loaded = Loaded {
                        pos,
                        // The thread of the region saves it.
                        is_new: false,
                        chunk: without_panic(pos, || self.finish(pos)).ok(),
                        entities,
                    };
                    // Fails only if the storage was dropped.
                    let _ = self.loaded.send(loaded);
                }
                Ok(Request::SaveDrafts) => self.save_drafts(),
                Ok(Request::Stop) | Err(_) => return,
            }
        }
    }

    /// Creates a chunk with everything that grows into it.
    fn finish(&self, pos: ChunkPos) -> Result<Arc<Chunk>, Unusable> {
        let cell = self.cell(pos);
        // Overlapping features depend on the order. Vanilla goes along z first
        // when it creates a single chunk.
        let mut order = around(pos);
        order.sort_by_key(|pos| (pos.x, pos.z));
        self.share_ground(order)?;
        for pos in order {
            self.decorate(pos)?;
        }
        let mut content = lock(&cell.content);
        if !matches!(*content, Content::Draft { .. }) {
            return Err(Unusable);
        }
        let finished = std::mem::replace(&mut *content, Content::Finished(None));
        drop(content);
        let Content::Draft { chunk, .. } = finished else {
            return Err(Unusable);
        };
        let mut chunk = self.world.finish(&chunk);
        light_chunk(&mut chunk);
        let chunk = Arc::new(chunk);
        // Others must not find an old draft on the disk.
        self.send(pos, Job::Keep(pos, Stored::Finished(Arc::clone(&chunk))));
        // Nobody needs it any more, because all chunks around are decorated.
        let mut cells = lock(&self.cells);
        if cells
            .get(&pos)
            .is_some_and(|other| Arc::ptr_eq(other, &cell))
        {
            cells.remove(&pos);
        }
        Ok(chunk)
    }

    /// Creates the ground that chunks need for their features. Leaves out what
    /// others are working on, so that threads for neighbouring chunks share the
    /// work instead of waiting for each other.
    fn share_ground(&self, chunks: [ChunkPos; 9]) -> Result<(), Unusable> {
        let prepare = |pos| {
            let cell = self.cell(pos);
            let Some(content) = try_lock(&cell.content) else {
                return Ok(false);
            };
            let content = self.prepare(pos, &cell, content)?;
            Ok(content.is_decorated())
        };
        for pos in chunks {
            let is_decorated = prepare(pos)?;
            if !is_decorated {
                for pos in around(pos) {
                    prepare(pos)?;
                }
            }
        }
        Ok(())
    }

    /// Makes sure that a chunk has its features.
    fn decorate(&self, pos: ChunkPos) -> Result<(), Unusable> {
        // Whoever holds these keeps them in the list. If the game already has
        // one of them, the chunk in the middle has its features.
        let cells = around(pos).map(|pos| self.cell(pos));
        let content = self.load(pos, &cells[4], lock(&cells[4].content))?;
        if content.is_decorated() {
            return Ok(());
        }
        drop(content);
        for (pos, cell) in around(pos).into_iter().zip(&cells) {
            drop(self.prepare(pos, cell, lock(&cell.content))?);
        }
        let mut contents = cells.each_ref().map(|cell| lock(&cell.content));
        if contents[4].is_decorated() {
            return Ok(());
        }
        let chunks = contents.iter_mut().map(|content| content.change());
        let chunks: Option<Vec<_>> = chunks.collect();
        let chunks: Option<[_; 9]> = chunks.and_then(|chunks| chunks.try_into().ok());
        self.world.decorate(chunks.ok_or(Unusable)?);
        if let Content::Draft { is_decorated, .. } = &mut *contents[4] {
            *is_decorated = true;
        }
        Ok(())
    }

    /// Makes sure that a chunk has its ground.
    fn prepare<'a>(
        &self,
        pos: ChunkPos,
        cell: &Cell,
        content: MutexGuard<'a, Content>,
    ) -> Result<MutexGuard<'a, Content>, Unusable> {
        let mut content = self.load(pos, cell, content)?;
        if matches!(*content, Content::Missing) {
            let biomes = around(pos).map(|pos| self.biomes(pos, &self.cell(pos)));
            *content = Content::Draft {
                chunk: Box::new(self.world.ground(pos, &biomes)),
                is_decorated: false,
                is_saved: false,
            };
        }
        Ok(content)
    }

    fn biomes(&self, pos: ChunkPos, cell: &Cell) -> Arc<Biomes> {
        let biomes = cell.biomes.get_or_init(|| Arc::new(self.world.biomes(pos)));
        Arc::clone(biomes)
    }

    /// Asks the disk if that has not happened yet.
    fn load<'a>(
        &self,
        pos: ChunkPos,
        cell: &Cell,
        mut content: MutexGuard<'a, Content>,
    ) -> Result<MutexGuard<'a, Content>, Unusable> {
        if !matches!(*content, Content::Unknown) {
            return Ok(content);
        }
        let (answer, stored) = channel();
        self.send(pos, Job::LoadDraft(pos, answer));
        // Without an answer, the thread has panicked.
        let stored = stored.recv().unwrap_or(Err(Unusable))?;
        let read = |chunk: &Chunk| {
            let biomes = self.biomes(pos, cell);
            Box::new(ProtoChunk::from_chunk(pos, chunk, biomes))
        };
        *content = match stored {
            None => Content::Missing,
            Some(Stored::Finished(chunk)) => Content::Finished(Some(read(&chunk))),
            Some(Stored::Draft(draft)) => {
                let mut chunk = read(&draft.chunk);
                if let Some(ground) = draft.ground {
                    chunk.set_ground(ground);
                }
                Content::Draft {
                    chunk,
                    is_decorated: draft.is_decorated,
                    is_saved: true,
                }
            }
        };
        Ok(content)
    }

    fn send(&self, pos: ChunkPos, job: Job) {
        let thread = thread_of_region(pos.into(), self.regions.len());
        // Fails only after a panic of the thread.
        let _ = self.regions[thread].send(job);
    }

    fn cell(&self, pos: ChunkPos) -> Arc<Cell> {
        let mut cells = lock(&self.cells);
        if cells.len() >= self.max_drafts && !cells.contains_key(&pos) {
            let mut oldest = unused(&cells);
            oldest.sort_unstable_by_key(|(_, cell)| cell.last_use.load(Ordering::Relaxed));
            oldest.truncate(PUT_AWAY);
            drop(cells);
            self.put_away(oldest);
            cells = lock(&self.cells);
        }
        let cell = cells.entry(pos).or_insert_with(|| {
            Arc::new(Cell {
                biomes: OnceLock::new(),
                content: Mutex::new(Content::Unknown),
                last_use: AtomicU64::new(0),
            })
        });
        let now = self.uses.fetch_add(1, Ordering::Relaxed);
        cell.last_use.store(now, Ordering::Relaxed);
        Arc::clone(cell)
    }

    /// Saves drafts and removes them. Leaves out those that are in use again,
    /// because their thread may be waiting for a lock that this one has.
    fn put_away(&self, drafts: Vec<(ChunkPos, Arc<Cell>)>) {
        for (pos, cell) in &drafts {
            if let Some(mut content) = try_lock(&cell.content) {
                self.save_draft(*pos, &mut content);
            }
        }
        let mut cells = lock(&self.cells);
        for (pos, cell) in drafts {
            // The list has the other reference. Nobody gets a new one while it
            // is locked.
            let is_unused = Arc::strong_count(&cell) == 2
                && try_lock(&cell.content).is_some_and(|content| content.is_saved());
            if is_unused
                && cells
                    .get(&pos)
                    .is_some_and(|other| Arc::ptr_eq(other, &cell))
            {
                cells.remove(&pos);
            }
        }
    }

    /// Saves all drafts. Those that nobody has used since the last time leave
    /// the memory.
    fn save_drafts(&self) {
        let now = self.uses.fetch_add(1, Ordering::Relaxed);
        let last_time = self.last_save.swap(now, Ordering::Relaxed);
        let copy = |(pos, cell): (&ChunkPos, &Arc<Cell>)| (*pos, Arc::clone(cell));
        let cells: Vec<_> = lock(&self.cells).iter().map(copy).collect();
        for (pos, cell) in &cells {
            self.save_draft(*pos, &mut lock(&cell.content));
        }
        let is_old = |cell: &Cell| cell.last_use.load(Ordering::Relaxed) < last_time;
        let old = cells.into_iter().filter(|(_, cell)| is_old(cell));
        self.put_away(old.collect());
        for region in &self.regions {
            // Lets the thread write everything.
            let _ = region.send(Job::Save(Vec::new(), 0));
        }
    }

    /// Needs the lock until the draft is sent. Otherwise, the finished chunk
    /// could be replaced by an old draft.
    fn save_draft(&self, pos: ChunkPos, content: &mut Content) {
        if let Content::Draft {
            chunk,
            is_decorated,
            is_saved: is_saved @ false,
        } = content
        {
            let draft = Draft {
                chunk: Arc::new(self.world.finish(chunk)),
                is_decorated: *is_decorated,
                ground: Some(chunk.ground().clone()),
            };
            self.send(pos, Job::Keep(pos, Stored::Draft(draft)));
            *is_saved = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panic_of_the_generator_is_an_error() {
        let pos = ChunkPos { x: 3, z: -7 };
        assert!(matches!(without_panic(pos, || Ok(5)), Ok(5)));
        let result: Result<(), _> = without_panic(pos, || panic!("only a test"));
        assert!(matches!(result, Err(Unusable)));
    }
}
