//! The world: dimensions, chunks, blocks, light, the terrain and its storage.

mod block;
mod chunk;
mod generate;
mod light;
mod map;
mod palette;
mod storage;
#[expect(
    dead_code,
    reason = "The server uses it as soon as ores and plants grow."
)]
mod worldgen;

pub use block::BlockState;
pub use chunk::{
    BlockEntity, COLUMNS, Chunk, HeightMap, Heights, LocalPos, SECTION_BIOMES, SECTION_BLOCKS,
    Section,
};
pub use generate::Generator;
pub use light::{Light, LightKind};
pub use map::ChunkMap;
pub use palette::Palette;
pub use storage::{
    Level, Loaded, LoadedPlayer, SaveCheck, Storage, StorageError, Unsaved, Unusable,
};

/// A space with its own chunks, described by a vanilla dimension type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dimension {
    pub name: &'static str,
    /// ID in the registry `minecraft:dimension_type`.
    pub type_id: u16,
    /// ID in the registry `minecraft:world_clock` of the clock that moves the
    /// sun.
    pub clock_id: u16,
    /// The lowest block layer.
    pub min_y: i32,
    /// In sections of 16 blocks.
    pub sections: usize,
}

impl Dimension {
    /// The values come from `dimension_type/overworld.json` in the official
    /// server.
    pub const OVERWORLD: Self = Self {
        name: "minecraft:overworld",
        type_id: 0,
        clock_id: 0,
        min_y: -64,
        sections: 24,
    };

    /// The first layer above the highest block.
    pub const fn top(&self) -> i32 {
        self.min_y + 16 * self.sections as i32
    }
}
