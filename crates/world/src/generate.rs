//! Creating new chunks.
//!
//! The terrain is our own: hills, seas, beaches, forests and ores. It does not
//! look like the terrain that vanilla creates from the same seed.

use std::sync::LazyLock;

use waterlemon_common::{BlockPos, ChunkPos};
use waterlemon_data::synchronized;
use waterlemon_nbt::Compound;

use crate::chunk::{COLUMNS, SECTION_BLOCKS, Section};
use crate::light::light_chunk;
use crate::palette::Palette;
use crate::{BlockState, Chunk, Dimension};

const DIMENSION: Dimension = Dimension::OVERWORLD;
/// The first layer above the water in the terrain.
const SEA_LEVEL: i32 = 63;
/// Leaves reach this far from a trunk.
const CROWN_RADIUS: i32 = 2;

/// What new chunks look like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generator {
    /// The default flat world of vanilla: bedrock, two layers of dirt, grass.
    Flat,
    Terrain {
        seed: i64,
    },
}

impl Generator {
    /// Always returns the same chunk for the same position.
    pub fn generate(self, pos: ChunkPos) -> Chunk {
        let mut blocks = Blocks::new();
        let biomes = match self {
            Self::Flat => {
                let layers = [
                    BlockState::BEDROCK,
                    BlockState::DIRT,
                    BlockState::DIRT,
                    BlockState::GRASS_BLOCK,
                ];
                for (y, block) in (DIMENSION.min_y..).zip(layers) {
                    for (x, z) in columns() {
                        blocks.set(x, y, z, block);
                    }
                }
                [BIOMES.plains; COLUMNS]
            }
            Self::Terrain { seed } => Terrain::new(seed).fill(pos, &mut blocks),
        };
        let mut chunk = blocks.into_chunk(&biomes);
        light_chunk(&mut chunk);
        chunk
    }

    /// The terrain depends on it, a flat world does not.
    pub fn seed(self) -> i64 {
        match self {
            Self::Flat => 0,
            Self::Terrain { seed } => seed,
        }
    }

    /// The first layer above the water. The client draws the horizon there.
    pub fn sea_level(self) -> i32 {
        match self {
            Self::Flat => DIMENSION.min_y + 1,
            Self::Terrain { .. } => SEA_LEVEL,
        }
    }

    /// Finds a place for players to appear: the block for their feet. Trees may
    /// grow there.
    pub fn spawn(self) -> BlockPos {
        let Self::Terrain { seed } = self else {
            return BlockPos {
                x: 0,
                y: DIMENSION.min_y + 4,
                z: 0,
            };
        };
        let terrain = Terrain::new(seed);
        // Looks for dry land in growing distances.
        let (x, y, z) = (0..200)
            .flat_map(|step| {
                let distance = step * 16;
                [(distance, 0), (0, distance), (-distance, 0), (0, -distance)]
            })
            .map(|(x, z)| (x, terrain.height(x, z) + 1, z))
            .find(|(_, y, _)| *y > SEA_LEVEL + 1)
            .unwrap_or((0, SEA_LEVEL, 0));
        BlockPos { x, y, z }
    }
}

/// IDs in the registry `minecraft:worldgen/biome`.
struct Biomes {
    plains: u16,
    forest: u16,
    ocean: u16,
    beach: u16,
    hills: u16,
}

static BIOMES: LazyLock<Biomes> = LazyLock::new(|| {
    let id = |name| synchronized::WORLDGEN_BIOME.id(name).unwrap_or(0);
    Biomes {
        plains: id("minecraft:plains"),
        forest: id("minecraft:forest"),
        ocean: id("minecraft:ocean"),
        beach: id("minecraft:beach"),
        hills: id("minecraft:windswept_hills"),
    }
});

/// The blocks of a chunk that is being created.
struct Blocks(Vec<u16>);

impl Blocks {
    fn new() -> Self {
        Self(vec![
            BlockState::AIR.id();
            DIMENSION.sections * SECTION_BLOCKS
        ])
    }

    /// Ignores positions outside of the chunk.
    fn index(x: i32, y: i32, z: i32) -> Option<usize> {
        let layer = usize::try_from(y - DIMENSION.min_y).ok()?;
        let is_inside = (0..16).contains(&x) && (0..16).contains(&z);
        is_inside.then(|| layer * COLUMNS + z as usize * 16 + x as usize)
    }

    fn get(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        self.0.get(Self::index(x, y, z)?).copied()
    }

    fn set(&mut self, x: i32, y: i32, z: i32, block: BlockState) {
        if let Some(id) = Self::index(x, y, z).and_then(|index| self.0.get_mut(index)) {
            *id = block.id();
        }
    }

    fn into_chunk(self, biomes: &[u16; COLUMNS]) -> Chunk {
        // The biome of a cube is that of a column in its middle.
        let biomes = (0..64).map(|index| biomes[(index / 4 % 4 * 4 + 2) * 16 + index % 4 * 4 + 2]);
        let biomes = Palette::new(biomes);
        let sections = self
            .0
            .as_chunks::<SECTION_BLOCKS>()
            .0
            .iter()
            .map(|blocks| Section::new(Palette::new(blocks.iter().copied()), biomes.clone()))
            .collect();
        Chunk::new(DIMENSION, sections, Compound::new())
    }
}

fn columns() -> impl Iterator<Item = (i32, i32)> {
    (0..16).flat_map(|z| (0..16).map(move |x| (x, z)))
}

struct Ore {
    stone: BlockState,
    deepslate: BlockState,
    /// Veins per chunk.
    veins: u64,
    /// Blocks per vein.
    size: u64,
    min_y: i32,
    max_y: i32,
}

/// Roughly as frequent as in vanilla.
const ORES: [Ore; 7] = {
    const fn ore(
        stone: &str,
        deepslate: &str,
        veins: u64,
        size: u64,
        min_y: i32,
        max_y: i32,
    ) -> Ore {
        Ore {
            stone: BlockState::named(stone),
            deepslate: BlockState::named(deepslate),
            veins,
            size,
            min_y,
            max_y,
        }
    }
    [
        ore(
            "minecraft:coal_ore",
            "minecraft:deepslate_coal_ore",
            20,
            14,
            0,
            160,
        ),
        ore(
            "minecraft:iron_ore",
            "minecraft:deepslate_iron_ore",
            14,
            8,
            -60,
            80,
        ),
        ore(
            "minecraft:copper_ore",
            "minecraft:deepslate_copper_ore",
            10,
            9,
            -16,
            100,
        ),
        ore(
            "minecraft:gold_ore",
            "minecraft:deepslate_gold_ore",
            4,
            8,
            -60,
            32,
        ),
        ore(
            "minecraft:redstone_ore",
            "minecraft:deepslate_redstone_ore",
            6,
            7,
            -60,
            15,
        ),
        ore(
            "minecraft:lapis_ore",
            "minecraft:deepslate_lapis_ore",
            2,
            6,
            -60,
            60,
        ),
        ore(
            "minecraft:diamond_ore",
            "minecraft:deepslate_diamond_ore",
            4,
            5,
            -60,
            14,
        ),
    ]
};

const OAK_LOG: BlockState = BlockState::named("minecraft:oak_log");
/// Seven blocks away from a trunk leaves decay, these are closer.
const OAK_LEAVES: BlockState = BlockState::named("minecraft:oak_leaves");
const PLANTS: [BlockState; 6] = [
    BlockState::named("minecraft:short_grass"),
    BlockState::named("minecraft:short_grass"),
    BlockState::named("minecraft:short_grass"),
    BlockState::named("minecraft:short_grass"),
    BlockState::named("minecraft:dandelion"),
    BlockState::named("minecraft:poppy"),
];

struct Terrain {
    seed: u64,
}

impl Terrain {
    fn new(seed: i64) -> Self {
        Self {
            seed: seed.cast_unsigned(),
        }
    }

    /// Smooth random values between about -1 and 1. Every `layer` is
    /// independent of the others.
    fn noise(&self, layer: u64, x: i32, z: i32, scale: f64, octaves: u32) -> f64 {
        let (mut x, mut z) = (f64::from(x) / scale, f64::from(z) / scale);
        let (mut sum, mut amplitude) = (0.0, 1.0);
        for octave in 0..octaves {
            let seed = mix(self.seed ^ mix(layer << 8 | u64::from(octave)));
            sum += gradient_noise(seed, x, z) * amplitude;
            (x, z) = (x * 2.0, z * 2.0);
            amplitude /= 2.0;
        }
        sum
    }

    /// The highest solid block of a column.
    fn height(&self, x: i32, z: i32) -> i32 {
        let continent = self.noise(1, x, z, 700.0, 3);
        let roughness = (self.noise(2, x, z, 900.0, 2) + 0.35).clamp(0.05, 1.0);
        let hills = self.noise(3, x, z, 180.0, 5);
        let height = 68.0 + continent * 38.0 + hills * roughness * 60.0;
        (height as i32).clamp(20, 220)
    }

    /// From about -1 (no trees) to 1 (dense forest).
    fn forest(&self, x: i32, z: i32) -> f64 {
        self.noise(4, x, z, 220.0, 3)
    }

    fn random(&self, layer: u64, x: i32, z: i32) -> Random {
        let position = u64::from(x.cast_unsigned()) << 32 | u64::from(z.cast_unsigned());
        Random(mix(self.seed ^ mix(layer) ^ mix(position)))
    }

    /// Returns the biomes of the columns.
    fn fill(&self, pos: ChunkPos, blocks: &mut Blocks) -> [u16; COLUMNS] {
        let mut biomes = [0; COLUMNS];
        let (start_x, start_z) = (pos.x * 16, pos.z * 16);
        for (biome, (x, z)) in biomes.iter_mut().zip(columns()) {
            let (world_x, world_z) = (start_x + x, start_z + z);
            let height = self.height(world_x, world_z);
            let forest = self.forest(world_x, world_z);
            *biome = match height {
                ..=59 => BIOMES.ocean,
                60..=64 => BIOMES.beach,
                105.. => BIOMES.hills,
                _ if forest > 0.15 => BIOMES.forest,
                _ => BIOMES.plains,
            };
            let mut random = self.random(5, world_x, world_z);
            self.fill_column(blocks, (x, z), height, &mut random);
            let has_grass = height > 64 && height < 105;
            if has_grass && random.below(100) < 18 {
                let plant = PLANTS[random.below(PLANTS.len() as u64) as usize];
                blocks.set(x, height + 1, z, plant);
            }
        }
        self.add_ores(pos, blocks);
        self.add_trees(pos, blocks);
        biomes
    }

    fn fill_column(
        &self,
        blocks: &mut Blocks,
        (x, z): (i32, i32),
        height: i32,
        random: &mut Random,
    ) {
        let (top, below) = match height {
            ..=50 => (BlockState::GRAVEL, BlockState::GRAVEL),
            51..=64 => (BlockState::SAND, BlockState::SAND),
            65..=104 => (BlockState::GRASS_BLOCK, BlockState::DIRT),
            105..=120 => (BlockState::GRASS_BLOCK, BlockState::STONE),
            _ => (BlockState::STONE, BlockState::STONE),
        };
        let bedrock = DIMENSION.min_y + random.below(5) as i32;
        let deepslate = random.below(8) as i32;
        for y in DIMENSION.min_y..=height {
            let block = match y {
                y if y <= bedrock => BlockState::BEDROCK,
                y if y == height => top,
                y if y >= height - 3 => below,
                y if y < deepslate => BlockState::DEEPSLATE,
                _ => BlockState::STONE,
            };
            blocks.set(x, y, z, block);
        }
        for y in height + 1..SEA_LEVEL {
            blocks.set(x, y, z, BlockState::WATER);
        }
    }

    fn add_ores(&self, pos: ChunkPos, blocks: &mut Blocks) {
        let mut random = self.random(6, pos.x, pos.z);
        for ore in &ORES {
            for _ in 0..ore.veins {
                let mut at = [
                    random.below(16) as i32,
                    ore.min_y + random.below((ore.max_y - ore.min_y) as u64) as i32,
                    random.below(16) as i32,
                ];
                for _ in 0..ore.size {
                    let [x, y, z] = at;
                    match blocks.get(x, y, z) {
                        Some(id) if id == BlockState::STONE.id() => blocks.set(x, y, z, ore.stone),
                        Some(id) if id == BlockState::DEEPSLATE.id() => {
                            blocks.set(x, y, z, ore.deepslate);
                        }
                        _ => {}
                    }
                    // A vein never leaves the chunk, so that it does not depend
                    // on the neighbours.
                    at[random.below(3) as usize] += random.below(3) as i32 - 1;
                }
            }
        }
    }

    fn add_trees(&self, pos: ChunkPos, blocks: &mut Blocks) {
        // The crown of a tree can reach into the next chunk.
        let trees: Vec<_> = (-1..=1)
            .flat_map(|z| (-1..=1).map(move |x| (x, z)))
            .flat_map(|(x, z)| self.trees(pos.x + x, pos.z + z))
            .map(|(x, y, z, height)| (x - pos.x * 16, y, z - pos.z * 16, height))
            .collect();
        for (x, y, z, height) in &trees {
            let top = y + height;
            for (layer, radius) in [
                (top - 2, CROWN_RADIUS),
                (top - 1, CROWN_RADIUS),
                (top, 1),
                (top + 1, 1),
            ] {
                for (dx, dz) in
                    (-radius..=radius).flat_map(|z| (-radius..=radius).map(move |x| (x, z)))
                {
                    let is_corner = dx.abs() == radius && dz.abs() == radius;
                    if (!is_corner || (layer == top && radius == 1))
                        && blocks.get(x + dx, layer, z + dz) == Some(BlockState::AIR.id())
                    {
                        let distance = (dx.abs() + dz.abs() + i32::from(layer > top)).clamp(1, 7);
                        let leaves = OAK_LEAVES.with("distance", &distance.to_string());
                        blocks.set(x + dx, layer, z + dz, leaves.unwrap_or(OAK_LEAVES));
                    }
                }
            }
        }
        // Trunks last, so that no crown of another tree cuts them.
        for (x, y, z, height) in trees {
            blocks.set(x, y, z, BlockState::DIRT);
            for y in y + 1..=y + height {
                blocks.set(x, y, z, OAK_LOG);
            }
        }
    }

    /// The trees that stand in a chunk: the ground below the trunk and the
    /// height of the trunk.
    fn trees(&self, chunk_x: i32, chunk_z: i32) -> Vec<(i32, i32, i32, i32)> {
        let mut random = self.random(7, chunk_x, chunk_z);
        let forest = self.forest(chunk_x * 16 + 8, chunk_z * 16 + 8);
        let count = if forest > 0.15 {
            4 + (forest * 10.0) as u64
        } else {
            u64::from(random.below(6) == 0)
        };
        (0..count)
            .filter_map(|_| {
                let x = chunk_x * 16 + random.below(16) as i32;
                let z = chunk_z * 16 + random.below(16) as i32;
                let height = 4 + random.below(3) as i32;
                let y = self.height(x, z);
                (65..=104).contains(&y).then_some((x, y, z, height))
            })
            .collect()
    }
}

/// Perlin noise: every whole coordinate has a random slope and the values
/// between them are blended.
fn gradient_noise(seed: u64, x: f64, z: f64) -> f64 {
    let (left, top) = (x.floor(), z.floor());
    let (dx, dz) = (x - left, z - top);
    let corner = |right: i64, down: i64| {
        let (cell_x, cell_z) = (left as i64 + right, top as i64 + down);
        let hash = mix(seed
            ^ mix(cell_x.cast_unsigned()).rotate_left(32)
            ^ mix(cell_z.cast_unsigned() ^ 0x9E37));
        let (dx, dz) = (dx - right as f64, dz - down as f64);
        match hash >> 61 {
            0 => dx + dz,
            1 => dx - dz,
            2 => -dx + dz,
            3 => -dx - dz,
            4 => dx * 1.4,
            5 => dx * -1.4,
            6 => dz * 1.4,
            _ => dz * -1.4,
        }
    };
    let smooth = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let blend = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let (tx, tz) = (smooth(dx), smooth(dz));
    blend(
        blend(corner(0, 0), corner(1, 0), tx),
        blend(corner(0, 1), corner(1, 1), tx),
        tz,
    )
}

/// The output function of SplitMix64: every bit of the input changes about half
/// of the bits of the result.
fn mix(value: u64) -> u64 {
    let value = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let value = (value ^ value >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let value = (value ^ value >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ value >> 31
}

/// SplitMix64, a fast generator of numbers that only look random.
pub(crate) struct Random(u64);

impl Random {
    /// A number from 0 to `limit - 1`.
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        ((u128::from(mix(self.0)) * u128::from(limit)) >> 64) as u64
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::HeightMap;

    const TERRAIN: Generator = Generator::Terrain { seed: 26 };

    fn area() -> impl Iterator<Item = ChunkPos> {
        (-6..6).flat_map(|x| (-6..6).map(move |z| ChunkPos { x: x * 5, z: z * 5 }))
    }

    #[test]
    fn same_seed_creates_the_same_chunk() {
        let pos = ChunkPos { x: -3, z: 7 };
        let blocks = |generator: Generator| {
            let chunk = generator.generate(pos);
            let ids: Vec<_> = chunk
                .sections()
                .iter()
                .flat_map(|s| s.blocks().iter())
                .collect();
            ids
        };
        assert_eq!(blocks(TERRAIN), blocks(TERRAIN));
        assert_ne!(blocks(TERRAIN), blocks(Generator::Terrain { seed: 27 }));
        // A change of the generator would leave steps between old and new
        // chunks in existing worlds.
        let checksum = blocks(TERRAIN)
            .iter()
            .fold(0, |sum, id| mix(sum ^ u64::from(*id)));
        assert_eq!(checksum, 18_437_288_545_939_809_577);
    }

    #[test]
    fn terrain_has_land_water_and_a_closed_bottom() {
        let (mut land, mut water) = (0, 0);
        for pos in area() {
            let chunk = TERRAIN.generate(pos);
            for (x, z) in columns() {
                assert_eq!(chunk.block(x, -64, z), Some(BlockState::BEDROCK));
                let column = (z * 16 + x) as usize;
                let surface = i32::from(chunk.heights(HeightMap::MotionBlocking)[column]) - 65;
                assert!((62..240).contains(&surface), "{pos:?} {surface}");
                if chunk.block(x, surface, z) == Some(BlockState::WATER) {
                    assert_eq!(surface, SEA_LEVEL - 1);
                    water += 1;
                } else {
                    land += 1;
                }
            }
        }
        assert!(land > 5000 && water > 2000, "{land} {water}");
    }

    #[test]
    fn terrain_is_the_same_on_both_sides_of_a_chunk_border() {
        let terrain = Terrain::new(26);
        for x in -500..500 {
            let step = terrain.height(x, 40) - terrain.height(x + 1, 40);
            assert!(step.abs() <= 4, "{step} at {x}");
        }
    }

    #[test]
    fn crowns_continue_in_the_next_chunk() {
        // Every trunk must have leaves on all sides, also behind a border.
        let mut trunks = 0;
        let mut map = std::collections::HashMap::new();
        let mut block = |x: i32, y: i32, z: i32| {
            let pos = ChunkPos::from(BlockPos { x, y, z });
            let chunk = map.entry(pos).or_insert_with(|| TERRAIN.generate(pos));
            chunk.block(x & 15, y, z & 15).expect("inside of the world")
        };
        let terrain = Terrain::new(26);
        for (x, y, z, height) in (0..40).flat_map(|x| terrain.trees(x, 3)) {
            trunks += 1;
            for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let name = block(x + dx, y + height - 1, z + dz).block().name;
                // Another tree or a slope may be in the way.
                assert_ne!(name, "minecraft:air", "tree at {x} {y} {z}");
            }
        }
        assert!(trunks > 20, "{trunks}");
    }

    #[test]
    fn players_appear_on_dry_ground() {
        for seed in 0..20 {
            let generator = Generator::Terrain { seed };
            let spawn = generator.spawn();
            let chunk = generator.generate(spawn.into());
            let at = |y| {
                chunk
                    .block(spawn.x & 15, y, spawn.z & 15)
                    .expect("in the world")
            };
            assert!(at(spawn.y - 1).facts().motion_blocking, "seed {seed}");
            assert_eq!(at(spawn.y - 1).facts().water, 0, "seed {seed}");
        }
        let spawn = Generator::Flat.spawn();
        let chunk = Generator::Flat.generate(spawn.into());
        assert_eq!(
            chunk.block(0, spawn.y - 1, 0),
            Some(BlockState::GRASS_BLOCK)
        );
        assert_eq!(chunk.block(0, spawn.y, 0), Some(BlockState::AIR));
    }

    #[test]
    fn ores_replace_stone() {
        let mut found = std::collections::HashSet::new();
        for pos in area() {
            for section in TERRAIN.generate(pos).sections() {
                for ore in &ORES {
                    for block in [ore.stone, ore.deepslate] {
                        if section.blocks().may_contain(|id| id == block.id()) {
                            found.insert(block.id());
                        }
                    }
                }
            }
        }
        // Coal does not exist deep enough for the variant of deepslate, except
        // in the layers where both kinds of stone mix.
        assert!(found.len() >= 13, "{}", found.len());
    }
}
