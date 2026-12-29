//! Helpers for tests.

#![allow(clippy::expect_used)]

use std::ops::{Deref, DerefMut};
use std::sync::{Arc, LazyLock};
use std::thread::sleep;
use std::time::{Duration, Instant};

use tempfile::TempDir;
use waterlemon_common::{BlockPos, ChunkPos, Random};
use waterlemon_data::registries::ITEM;
use waterlemon_world::{BlockState, Chunk, ChunkMap, Generator, Storage};

use crate::chunks::Chunks;
use crate::item::Stack;
use crate::world::World;

/// Tries it again and again until there is a result, which other threads have to
/// prepare. They can be slow, so only a hopeless attempt ends without one.
pub fn wait_for<T>(mut attempt: impl FnMut() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        if let Some(result) = attempt() {
            return Some(result);
        }
        sleep(Duration::from_micros(200));
    }
    None
}

/// The same everywhere.
static FLAT: LazyLock<Arc<Chunk>> =
    LazyLock::new(|| Arc::new(Generator::Flat.generate(ChunkPos { x: 0, z: 0 })));

/// A flat world in which the blocks from -16 to 31 can be changed. Everything
/// above Y = -61 is air, except for the given blocks.
pub fn world(blocks: &[(BlockPos, &str)]) -> ChunkMap {
    let mut map = ChunkMap::default();
    // Only chunks with all their neighbors can be changed.
    for x in -2..=2 {
        for z in -2..=2 {
            map.insert(ChunkPos { x, z }, Arc::clone(&FLAT), false);
        }
    }
    for (pos, name) in blocks {
        map.set_block(*pos, state(name)).expect("a loaded chunk");
    }
    map
}

/// The world of [`world`] with everything that happens in it.
pub struct TestWorld {
    world: World,
    _dir: TempDir,
}

impl TestWorld {
    pub fn new(blocks: &[(BlockPos, &str)]) -> Self {
        let dir = tempfile::tempdir().expect("a writable directory");
        let (storage, level) = Storage::open(dir.path(), Generator::Flat).expect("a new world");
        let mut chunks = Chunks::new(storage);
        chunks.map = world(blocks);
        Self {
            world: World::new(chunks, level, Random::new(1)),
            _dir: dir,
        }
    }
}

impl Deref for TestWorld {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

impl DerefMut for TestWorld {
    fn deref_mut(&mut self) -> &mut World {
        &mut self.world
    }
}

/// Reads a block with some of its properties, e.g. `oak_slab[type=top]`.
pub fn state(text: &str) -> BlockState {
    let (name, rest) = text.split_once('[').unwrap_or((text, ""));
    let properties = rest.trim_end_matches(']').split(',');
    let properties = properties.filter_map(|property| property.split_once('='));
    BlockState::parse(&format!("minecraft:{name}"), properties).expect("a state")
}

pub fn stack(name: &str, count: u8) -> Stack {
    let item = ITEM.id(&format!("minecraft:{name}")).expect("an item");
    Stack::new(item, count).expect("a stack")
}
