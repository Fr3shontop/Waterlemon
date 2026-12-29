//! Creates the chunks of the overworld step by step.

use std::sync::Arc;

use waterlemon_common::ChunkPos;
use waterlemon_data::synchronized::WORLDGEN_BIOME;

use super::WorldgenError;
use super::aquifer::{Aquifer, AquiferFunctions, Filling, Fluid};
use super::biome::Biome;
use super::carver::{Carver, Mask};
use super::climate::{BiomeArea, BiomeMap, Biomes, ClimateFunctions, blur_seed, quantize};
use super::density::{Compiler, FunctionId, Functions, Sampler};
use super::features::{Area, Decorations, Site, World};
use super::parameters::Parameters;
use super::proto::{BIOME_WIDTH, ProtoChunk};
use super::random::{PositionalRandom, WorldRandom};
use super::surface::{RuleData, Surface};
use super::values::Layers;
use super::volume::Volume;
use crate::{BlockState, Chunk, Dimension};

const LAVA: BlockState = BlockState::named("minecraft:lava");
const DIRT: BlockState = BlockState::named("minecraft:dirt");
const GRASS_BLOCK: BlockState = BlockState::named("minecraft:grass_block");
const MYCELIUM: BlockState = BlockState::named("minecraft:mycelium");

/// The overworld of vanilla for a certain seed
#[derive(Debug)]
pub struct Overworld {
    dimension: Dimension,
    functions: Functions,
    final_density: FunctionId,
    aquifer: AquiferFunctions,
    aquifer_random: PositionalRandom,
    climate: ClimateFunctions,
    biome_map: BiomeMap,
    /// What is known about the biomes in the order of their numbers
    biomes: Vec<&'static Biome>,
    blur_seed: i64,
    surface: Surface,
    carvers: Vec<&'static Carver>,
    parameters: &'static Parameters,
    /// Like [`Settings::spawn_target`](super::parameters::Settings), but the
    /// values have the scale of climates.
    spawn_target: Vec<Vec<(FunctionId, [i64; 2])>>,
    /// The IDs of `biomes` in the registry `minecraft:worldgen/biome`
    biome_ids: Vec<u16>,
    pub(super) decorations: Decorations,
    /// For the few features that need other random numbers than the rest
    region_random: PositionalRandom,
    layers: Layers,
    seed: i64,
    sea_level: i32,
    stone: BlockState,
    water: BlockState,
}

/// Reads a block state like `oak_log[axis=y]`.
pub fn block_state(text: &str) -> Result<BlockState, WorldgenError> {
    let (name, properties) = match text.split_once('[') {
        Some((name, properties)) => (name, properties.trim_end_matches(']')),
        None => (text, ""),
    };
    let properties = properties.split(',').filter(|text| !text.is_empty());
    let properties: Option<Vec<_>> = properties.map(|text| text.split_once('=')).collect();
    properties
        .and_then(|properties| BlockState::parse(&format!("minecraft:{name}"), properties))
        .ok_or_else(|| WorldgenError::Missing(format!("block state {text}")))
}

/// The radius and the distance between two places of the searches for the
/// first players, each around the best place of the one before
const ORIGIN_SEARCHES: [(f32, f32); 2] = [(2048.0, 512.0), (512.0, 32.0)];

impl Overworld {
    pub fn new(
        parameters: &'static Parameters,
        dimension: Dimension,
        seed: i64,
    ) -> Result<Self, WorldgenError> {
        let settings = &parameters.settings;
        let layers = [settings.noise.min_y, settings.noise.height];
        if layers != [dimension.min_y, dimension.top() - dimension.min_y] {
            return Err(WorldgenError::Invalid("another height of the world"));
        }
        let random = WorldRandom::modern(seed).fork_positional();
        let random_for = |name: &str| random.for_name(name).fork_positional();
        let mut compiler = Compiler::new(&parameters.density_function, &parameters.noise, random);
        let router = &settings.noise_router;
        let aquifers = &settings.aquifers;
        let names = &parameters.climate.biomes;
        let biomes = names.iter().map(|name| {
            let missing = || WorldgenError::Missing(format!("biome {name}"));
            parameters.biome.get(name).ok_or_else(missing)
        });
        let biomes = biomes.collect::<Result<Vec<_>, _>>()?;
        // Vanilla looks up the biome of every chunk around for this.
        let carvers = biomes.first().map_or(&[][..], |biome| &biome.carvers);
        if biomes.iter().any(|biome| biome.carvers != carvers) {
            return Err(WorldgenError::Invalid("the biomes have different caves"));
        }
        let carvers = carvers.iter().map(|name| {
            let missing = || WorldgenError::Missing(format!("carver {name}"));
            parameters.carver.get(name).ok_or_else(missing)
        });
        let layers = Layers {
            bottom: settings.noise.min_y,
            count: settings.noise.height,
        };
        let stone = block_state(&settings.default_block)?;
        let level = compiler.compile(&router.chunk_surface_level)?;
        let rules = RuleData {
            rules: &parameters.material_rule,
            conditions: &parameters.material_condition,
            noises: &parameters.noise,
            biomes: names,
            random,
            layers,
        };
        let spawn_target = settings.spawn_target.iter().map(|climate| {
            let functions = climate
                .iter()
                .map(|(function, range)| Ok((compiler.compile(function)?, range.map(quantize))));
            functions.collect::<Result<_, WorldgenError>>()
        });
        let spawn_target = spawn_target.collect::<Result<_, _>>()?;
        let biome_ids = names.iter().map(|name| {
            let id = WORLDGEN_BIOME.id(&format!("minecraft:{name}"));
            id.ok_or_else(|| WorldgenError::Missing(format!("ID of the biome {name}")))
        });
        let rule = &settings.material_rule;
        let surface = Surface::new(rule, rules, &mut compiler, level, settings.sea_level, stone)?;
        Ok(Self {
            dimension,
            final_density: compiler.compile(&router.final_density)?,
            climate: [
                compiler.compile(&router.temperature)?,
                compiler.compile(&router.vegetation)?,
                compiler.compile(&router.continents)?,
                compiler.compile(&router.erosion)?,
                compiler.compile(&router.depth)?,
                compiler.compile(&router.ridges)?,
            ],
            aquifer: AquiferFunctions {
                barrier: compiler.compile(&aquifers.barrier)?,
                floodedness: compiler.compile(&aquifers.fluid_level_floodedness)?,
                spread: compiler.compile(&aquifers.fluid_level_spread)?,
                lava: compiler.compile(&aquifers.lava)?,
                exclusion: compiler.compile(&aquifers.exclusion)?,
                surface_level: compiler.compile(&aquifers.surface_level)?,
            },
            aquifer_random: random_for("minecraft:aquifer"),
            region_random: random_for("minecraft:worldgen_region_random"),
            decorations: Decorations::new(parameters, &biomes)?,
            parameters,
            spawn_target,
            biome_ids: biome_ids.collect::<Result<_, _>>()?,
            surface,
            biomes,
            carvers: carvers.collect::<Result<_, _>>()?,
            layers,
            seed,
            functions: compiler.finish(),
            biome_map: BiomeMap::new(&parameters.climate)?,
            blur_seed: blur_seed(seed),
            sea_level: settings.sea_level,
            stone,
            water: block_state(&settings.default_fluid)?,
        })
    }

    /// The chunk around which the first players start
    pub fn origin(&self) -> ChunkPos {
        let mut sampler = Sampler::new(&self.functions);
        let mut best = self.spawn_fitness(&mut sampler, [0, 0]);
        let mut origin = [0, 0];
        for (max_radius, step) in ORIGIN_SEARCHES {
            let center = origin;
            let (mut angle, mut radius) = (0.0_f32, step);
            while radius <= max_radius {
                let (sin, cos) = f64::from(angle).sin_cos();
                let distance = f64::from(radius);
                let place = [
                    center[0] + (sin * distance) as i32,
                    center[1] + (cos * distance) as i32,
                ];
                let fitness = self.spawn_fitness(&mut sampler, place);
                if fitness < best {
                    (best, origin) = (fitness, place);
                }
                angle += step / radius;
                if f64::from(angle) > std::f64::consts::TAU {
                    angle = 0.0;
                    radius += step;
                }
            }
        }
        let [x, z] = origin.map(|coordinate| coordinate >> 4);
        ChunkPos { x, z }
    }

    /// How bad a place is for the first players
    fn spawn_fitness(&self, sampler: &mut Sampler, [x, z]: [i32; 2]) -> i64 {
        let cube = [x & !3, 0, z & !3];
        let climates = self.spawn_target.iter().map(|climate| {
            let functions = climate.iter().map(|(function, [min, max])| {
                let value = quantize(sampler.value(*function, cube));
                (value - max).max(min - value).max(0).pow(2)
            });
            functions.sum::<i64>()
        });
        let distance = i64::from(x).pow(2) + i64::from(z).pow(2);
        climates.min().unwrap_or(0) * 2048 * 2048 + distance
    }

    /// The first step: the biomes of a chunk
    pub fn biomes(&self, pos: ChunkPos) -> Biomes {
        let mut sampler = Sampler::new(&self.functions);
        let min = [pos.x * 4, self.dimension.min_y / 4, pos.z * 4];
        let height = (self.dimension.top() - self.dimension.min_y) as usize / 4;
        let size = [BIOME_WIDTH, height, BIOME_WIDTH];
        Biomes::new(&self.biome_map, &self.climate, &mut sampler, min, size)
    }

    /// Starts to create the ground of a chunk. `biomes` are those of the chunk
    /// and the eight around it, first all along x and then the next z.
    fn build<'a>(&'a self, pos: ChunkPos, biomes: &'a [Arc<Biomes>; 9]) -> Builder<'a> {
        let chunk = ProtoChunk::new(pos, self.dimension, Arc::clone(&biomes[4]));
        let [min_x, min_z] = chunk.start();
        let volume = Volume {
            size: [
                16,
                (self.dimension.top() - self.dimension.min_y) as usize,
                16,
            ],
            min: [min_x, self.dimension.min_y, min_z],
            step: [1; 3],
        };
        let mut sampler = Sampler::new(&self.functions);
        let aquifer = Aquifer::new(
            self.aquifer,
            self.aquifer_random,
            self.sea_level,
            &volume,
            &mut sampler,
        );
        Builder {
            world: self,
            biomes: BiomeArea {
                center: pos,
                radius: 1,
                chunks: biomes,
                blur_seed: self.blur_seed,
            },
            chunk,
            volume,
            sampler,
            aquifer,
        }
    }
}

impl Overworld {
    /// The first four steps for a chunk. `biomes` are those of the chunk and the
    /// ones around it, first all along x and then the next z.
    pub fn ground(&self, pos: ChunkPos, biomes: &[Arc<Biomes>; 9]) -> ProtoChunk {
        let mut builder = self.build(pos, biomes);
        builder.fill();
        builder.cover();
        builder.carve();
        builder.finish()
    }

    /// Turns the chunk into the form for the game, without light.
    pub fn finish(&self, chunk: &ProtoChunk) -> Chunk {
        chunk.to_chunk(&self.biome_ids)
    }

    /// Adds ores, lakes, trees and plants to the chunk in the middle. They can
    /// reach into the eight chunks around it, so all nine need their ground.
    /// The chunks are first all along x and then the next z.
    pub fn decorate(&self, chunks: [&mut ProtoChunk; 9]) {
        self.with_site(chunks, |site| self.decorations.place(site));
    }

    pub(super) fn with_site<T>(
        &self,
        chunks: [&mut ProtoChunk; 9],
        action: impl FnOnce(&mut Site<'_>) -> T,
    ) -> T {
        let center = chunks[4].pos;
        let biomes = chunks.each_ref().map(|chunk| Arc::clone(&chunk.biomes));
        let mut site = Site {
            world: World {
                parameters: self.parameters,
                biomes: &self.biomes,
                layers: self.layers,
                sea_level: self.sea_level,
                seed: self.seed,
            },
            area: Area {
                chunks,
                biomes: BiomeArea {
                    center,
                    radius: 1,
                    chunks: &biomes,
                    blur_seed: self.blur_seed,
                },
            },
            random: WorldRandom::mixed(0),
            region_random: self.region_random.at(center.x * 16, 0, center.z * 16),
            places: Vec::new(),
        };
        action(&mut site)
    }

    /// The ground of a chunk and the eight around it
    #[cfg(test)]
    pub(super) fn area(&self, center: ChunkPos) -> Vec<ProtoChunk> {
        let biomes = (-2..=2).flat_map(|z| (-2..=2).map(move |x| [x, z]));
        let biomes = biomes.map(|[x, z]| {
            Arc::new(self.biomes(ChunkPos {
                x: center.x + x,
                z: center.z + z,
            }))
        });
        let biomes = biomes.collect::<Vec<_>>();
        let chunks = (0..9).map(|index| {
            let [x, z] = [index % 3, index / 3];
            let around: [_; 9] = std::array::from_fn(|other| {
                Arc::clone(&biomes[(z + other / 3) * 5 + x + other % 3])
            });
            let pos = ChunkPos {
                x: center.x + x as i32 - 1,
                z: center.z + z as i32 - 1,
            };
            self.ground(pos, &around)
        });
        chunks.collect()
    }
}

/// Creates the ground of a chunk. The steps share what they calculated.
#[derive(Debug)]
pub struct Builder<'a> {
    world: &'a Overworld,
    biomes: BiomeArea<'a>,
    chunk: ProtoChunk,
    /// All blocks of the chunk
    volume: Volume,
    sampler: Sampler<'a>,
    aquifer: Aquifer,
}

impl Builder<'_> {
    pub fn finish(mut self) -> ProtoChunk {
        self.chunk.finish_ground();
        self.chunk
    }

    /// The second step: ground, water and lava, but no other blocks yet
    pub fn fill(&mut self) {
        let densities = self.sampler.volume(self.world.final_density, &self.volume);
        let columns = densities.chunks_exact(self.volume.size[1]);
        for (densities, [x, z]) in columns.zip(self.volume.columns()) {
            // Starts at the top so that the heights are never searched.
            for (y, density) in self.volume.axis(1).zip(densities).rev() {
                let block = [x, y, z];
                if self.fill_block(block, f64::from(*density)).is_none() {
                    self.chunk.set(block, self.world.stone);
                }
            }
        }
        self.sampler.recycle(densities);
    }

    /// The third step: grass, sand, snow and other blocks at the surface
    pub fn cover(&mut self) {
        let world = self.world;
        let (biomes, sampler) = (self.biomes, &mut self.sampler);
        let facts = &world.biomes;
        world.surface.cover(&mut self.chunk, biomes, facts, sampler);
    }

    /// The fourth step: caves and canyons
    pub fn carve(&mut self) {
        let world = self.world;
        let pos = self.chunk.pos;
        let mask = Mask::dig(&world.carvers, world.seed, pos, world.layers);
        let [min_x, min_z] = self.chunk.start();
        for x in 0..16 {
            for z in 0..16 {
                for part in mask.parts([x, z]) {
                    self.carve_part([min_x + x, min_z + z], part);
                }
            }
        }
    }

    fn carve_part(&mut self, [x, z]: [i32; 2], [bottom, top]: [i32; 2]) {
        let uncarvable = waterlemon_data::tag("minecraft:block", "minecraft:uncarvable");
        let mut had_grass = false;
        for y in (bottom..=top).rev() {
            let block = [x, y, z];
            let old = self.chunk.get(block).block_id();
            if uncarvable.contains(&old) {
                continue;
            }
            had_grass |= old == GRASS_BLOCK.block_id() || old == MYCELIUM.block_id();
            let Some(filling) = self.fill_block(block, 0.0) else {
                continue;
            };
            let below = [x, y - 1, z];
            if !had_grass || self.chunk.get(below).block_id() != DIRT.block_id() {
                continue;
            }
            let is_under_fluid = filling.fluid != Fluid::Air;
            let (biomes, sampler) = (self.biomes, &mut self.sampler);
            let surface = &self.world.surface;
            let top = surface.top_block(&self.chunk, biomes, sampler, below, is_under_fluid);
            if let Some(top) = top {
                self.chunk.set(below, top);
                if top.is_fluid() {
                    self.chunk.check_later(below);
                }
            }
        }
    }

    /// Replaces a block with what is there according to the density of the
    /// ground. Returns `None` if that is solid.
    fn fill_block(&mut self, block: [i32; 3], density: f64) -> Option<Filling> {
        let filling = self.aquifer.fill(&mut self.sampler, block, density)?;
        let state = match filling.fluid {
            Fluid::Air => BlockState::AIR,
            Fluid::Water => self.world.water,
            Fluid::Lava => LAVA,
        };
        self.chunk.set(block, state);
        if filling.flows {
            self.chunk.check_later(block);
        }
        Some(filling)
    }
}

/// A chunk with hills, trees and a dungeon next to it for tests of other modules
#[cfg(test)]
#[allow(clippy::expect_used)]
pub(crate) fn example_chunk() -> Chunk {
    static CHUNK: std::sync::LazyLock<Chunk> = std::sync::LazyLock::new(|| {
        let parameters = Parameters::get().expect("the parameters");
        let world = Overworld::new(parameters, Dimension::OVERWORLD, 1).expect("a world");
        let mut chunks = world.area(ChunkPos { x: 54, z: 16 });
        let area: &mut [ProtoChunk; 9] = chunks.as_mut_slice().try_into().expect("nine");
        world.decorate(area.each_mut());
        let mut chunk = world.finish(&chunks[4]);
        crate::light::light_chunk(&mut chunk);
        chunk
    });
    CHUNK.clone()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use waterlemon_nbt::Tag;

    use super::*;

    fn hash(values: impl IntoIterator<Item = u64>) -> String {
        let start = 0xcbf2_9ce4_8422_2325;
        let hash = values.into_iter().fold(start, |hash: u64, value| {
            (hash ^ value).wrapping_mul(0x100_0000_01b3)
        });
        format!("{hash:x}")
    }

    /// The names of the biomes and a hash of all
    fn describe_biomes(names: &[String], biomes: &Biomes, pos: ChunkPos) -> String {
        let mut found = BTreeSet::new();
        let mut bytes = Vec::new();
        for y in -16..80 {
            for z in 0..4 {
                for x in 0..4 {
                    let biome = biomes.of_cube([pos.x * 4 + x, y, pos.z * 4 + z]);
                    let name = &names[usize::from(biome)];
                    found.insert(name.clone());
                    bytes.extend(name.bytes().chain(*b"\n").map(u64::from));
                }
            }
        }
        let found: Vec<_> = found.into_iter().collect();
        format!("{} {}", found.join(","), hash(bytes))
    }

    /// The number of blocks that are not air and a hash of all
    fn describe_blocks<'a>(chunks: impl IntoIterator<Item = &'a ProtoChunk>) -> String {
        let blocks = chunks.into_iter().flat_map(ProtoChunk::blocks);
        let blocks = blocks.copied().collect::<Vec<_>>();
        let count = blocks.iter().filter(|block| **block != BlockState::AIR);
        let ids = blocks.iter().map(|block| u64::from(block.id()));
        format!("{} {}", count.count(), hash(ids))
    }

    /// Reads the seed and the position of a chunk.
    fn parse(place: &str) -> (i64, ChunkPos) {
        let numbers = place.split(' ').map(|word| word.parse().expect("a number"));
        let numbers: Vec<i64> = numbers.collect();
        let [x, z] = [numbers[1], numbers[2]].map(|number| number as i32);
        (numbers[0], ChunkPos { x, z })
    }

    /// Calls `check` for all entries with the world and the chunk that `place`
    /// returns. Uses all processors.
    fn check_chunks<T: Sync>(
        entries: &[T],
        place: impl Fn(&T) -> (i64, ChunkPos) + Sync,
        check: impl Fn(&T, &Overworld, ChunkPos) + Sync,
    ) {
        let parameters = Parameters::get().expect("the parameters");
        let seeds: BTreeSet<_> = entries.iter().map(|entry| place(entry).0).collect();
        let worlds = seeds.into_iter().map(|seed| {
            let world = Overworld::new(parameters, Dimension::OVERWORLD, seed);
            (seed, world.expect("a world"))
        });
        let worlds: BTreeMap<_, _> = worlds.collect();
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..std::thread::available_parallelism().map_or(1, usize::from) {
                scope.spawn(|| {
                    while let Some(entry) = entries.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let (seed, pos) = place(entry);
                        check(entry, &worlds[&seed], pos);
                    }
                });
            }
        });
    }

    /// Creates a chunk and describes it after every step, like the recorder did.
    fn describe(world: &Overworld, names: &[String], place: &str, pos: ChunkPos) -> Vec<String> {
        let around = std::array::from_fn(|index| {
            let (x, z) = (index as i32 % 3 - 1, index as i32 / 3 - 1);
            let pos = ChunkPos {
                x: pos.x + x,
                z: pos.z + z,
            };
            Arc::new(world.biomes(pos))
        });
        let biomes = describe_biomes(names, &around[4], pos);
        let mut results = vec![format!("biomes {place} = {biomes}")];
        let mut builder = world.build(pos, &around);
        for name in ["noise", "surface", "carvers"] {
            match name {
                "noise" => builder.fill(),
                "surface" => builder.cover(),
                _ => builder.carve(),
            }
            let blocks = describe_blocks([&builder.chunk]);
            results.push(format!("{name} {place} = {blocks}"));
        }
        results
    }

    #[test]
    fn chunks_are_those_of_vanilla() {
        let parameters = Parameters::get().expect("the parameters");
        let names = &parameters.climate.biomes;
        let place = |line: &'static str| {
            let (place, _) = line.split_once(" = ").expect("a place");
            place.split_once(' ').expect("a step").1
        };
        let lines = include_str!("data/chunks.txt").lines();
        let lines: Vec<_> = lines.filter(|line| !line.starts_with('#')).collect();
        let chunks: Vec<_> = lines.chunk_by(|a, b| place(a) == place(b)).collect();
        assert_eq!(chunks.len(), 58);

        let place_of = |chunk: &&[&'static str]| parse(place(chunk[0]));
        check_chunks(&chunks, place_of, |chunk, world, pos| {
            assert_eq!(describe(world, names, place(chunk[0]), pos), *chunk);
        });
    }

    /// Recorded from the official classes like `features.txt`
    #[test]
    fn chests_spawners_and_nests_are_filled() {
        let parameters = Parameters::get().expect("the parameters");
        let world = Overworld::new(parameters, Dimension::OVERWORLD, 1).expect("a world");
        let mut chunks = world.area(ChunkPos { x: 54, z: 16 });
        let area: &mut [ProtoChunk; 9] = chunks.as_mut_slice().try_into().expect("nine");
        world.decorate(area.each_mut());
        let contents: BTreeMap<_, _> = chunks.iter().flat_map(|chunk| &chunk.contents).collect();
        assert_eq!(contents.len(), 4);
        let int = |tag: &Tag| match tag {
            Tag::Int(value) => *value,
            _ => panic!("{tag:?}"),
        };
        for (pos, seed) in [
            ([870, 19, 265], -3_180_891_921_947_284_484),
            ([864, 19, 269], -1_417_168_664_453_922_731),
        ] {
            let chest = contents[&pos];
            assert_eq!(chest["LootTableSeed"], Tag::Long(seed));
            let loot = Tag::String("minecraft:chests/simple_dungeon".into());
            assert_eq!(chest["LootTable"], loot);
        }
        let spawner = contents[&[867, 19, 267]];
        let expected = r#""minecraft:zombie""#;
        assert!(
            format!("{:?}", spawner["SpawnData"]).contains(expected),
            "{spawner:?}"
        );
        let Tag::List(bees) = &contents[&[869, 71, 258]]["bees"] else {
            panic!("no bees");
        };
        let ticks = bees.iter().map(|bee| match bee {
            Tag::Compound(bee) => int(&bee["ticks_in_hive"]),
            _ => panic!("{bee:?}"),
        });
        assert_eq!(ticks.collect::<Vec<_>>(), [42, 378]);
    }

    /// Recorded from `getOrigin` of the official generator
    #[test]
    fn players_start_around_the_same_chunk_as_in_vanilla() {
        for (seed, x, z) in [
            (1, 10, 10),
            (42, -2, 0),
            (26, -7, 0),
            (-7_213_467_891_234_567, -4, -4),
            (0, -2, 0),
            (123_456_789, 4, -3),
            (9, 0, 0),
        ] {
            let parameters = Parameters::get().expect("the parameters");
            let world = Overworld::new(parameters, Dimension::OVERWORLD, seed);
            let origin = world.expect("a world").origin();
            assert_eq!(origin, ChunkPos { x, z }, "seed {seed}");
        }
    }

    #[test]
    fn a_chunk_can_be_put_away_and_used_again() {
        let parameters = Parameters::get().expect("the parameters");
        let world = Overworld::new(parameters, Dimension::OVERWORLD, 1).expect("a world");
        let mut chunks = world.area(ChunkPos { x: 54, z: 16 });
        let area: &mut [ProtoChunk; 9] = chunks.as_mut_slice().try_into().expect("nine");
        world.decorate(area.each_mut());
        for proto in chunks {
            let chunk = world.finish(&proto);
            let again = ProtoChunk::from_chunk(proto.pos, &chunk, Arc::clone(&proto.biomes));
            assert!(again.blocks() == proto.blocks());
            assert_eq!(again.contents, proto.contents);
            assert!(again.has_same_heights(&proto));
            // Biomes: the lowest and the highest cube of a corner
            let sections = chunk.sections();
            let ids = [&sections[0], &sections[23]].map(|section| section.biomes());
            let ids = [ids[0].get(0), ids[1].get(63)];
            let of_cube = |cube| world.biome_ids[usize::from(proto.biomes.of_cube(cube))];
            let [x, z] = [proto.pos.x * 4, proto.pos.z * 4];
            assert_eq!(ids, [of_cube([x, -16, z]), of_cube([x + 3, 79, z + 3])]);
        }
    }

    #[test]
    fn decorated_chunks_are_those_of_vanilla() {
        let lines = include_str!("data/features.txt").lines();
        let lines = lines.filter(|line| !line.starts_with('#'));
        let lines: Vec<_> = lines.filter_map(|line| line.split_once(" = ")).collect();
        assert_eq!(lines.len(), 45);
        check_chunks(
            &lines,
            |(place, _)| parse(place),
            |(place, expected), world, pos| {
                let mut chunks = world.area(pos);
                let chunks: &mut [ProtoChunk; 9] = chunks.as_mut_slice().try_into().expect("nine");
                world.decorate(chunks.each_mut());
                let entities = chunks.iter().flat_map(ProtoChunk::blocks);
                let entities = entities.filter(|block| block.block_facts().entity_type.is_some());
                let result = format!("{} {}", entities.count(), describe_blocks(&*chunks));
                let (blocks, entities) = expected.rsplit_once(' ').expect("three numbers");
                assert_eq!(result, format!("{entities} {blocks}"), "{place}");
            },
        );
    }
}
