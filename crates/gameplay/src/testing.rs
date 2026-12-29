//! Helpers for tests.

#![allow(clippy::expect_used)]

use std::sync::{Arc, LazyLock};

use waterlemon_common::{BlockPos, ChunkPos};
use waterlemon_data::registries::ITEM;
use waterlemon_world::{BlockState, Chunk, ChunkMap, Generator};

use crate::item::Stack;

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
