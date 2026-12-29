//! Creates the chunks of the overworld step by step.

use std::sync::Arc;

use waterlemon_common::ChunkPos;

use super::WorldgenError;
use super::aquifer::{Aquifer, AquiferFunctions, Filling, Fluid};
use super::biome::Biome;
use super::carver::{Carver, Mask};
use super::climate::{BiomeArea, BiomeMap, Biomes, ClimateFunctions, blur_seed};
use super::density::{Compiler, FunctionId, Functions, Sampler};
use super::parameters::Parameters;
use super::proto::{BIOME_WIDTH, ProtoChunk};
use super::random::{PositionalRandom, WorldRandom};
use super::surface::{RuleData, Surface};
use super::values::Layers;
use super::volume::Volume;
use crate::{BlockState, Dimension};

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
    pub fn build<'a>(&'a self, pos: ChunkPos, biomes: &'a [Arc<Biomes>; 9]) -> Builder<'a> {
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
    pub fn finish(self) -> ProtoChunk {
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
                    self.chunk.flowing.push(below);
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
            self.chunk.flowing.push(block);
        }
        Some(filling)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::atomic::{AtomicUsize, Ordering};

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
    fn describe_blocks(chunk: &ProtoChunk) -> String {
        let blocks = chunk.blocks();
        let count = blocks.iter().filter(|block| **block != BlockState::AIR);
        let ids = blocks.iter().map(|block| u64::from(block.id()));
        format!("{} {}", count.count(), hash(ids))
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
            let blocks = describe_blocks(&builder.chunk);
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

        let parse = |place: &str| -> (i64, ChunkPos) {
            let numbers = place.split(' ').map(|word| word.parse().expect("a number"));
            let numbers: Vec<i64> = numbers.collect();
            let [x, z] = [numbers[1], numbers[2]].map(|number| number as i32);
            (numbers[0], ChunkPos { x, z })
        };
        let seeds: BTreeSet<_> = chunks
            .iter()
            .map(|chunk| parse(place(chunk[0])).0)
            .collect();
        let worlds = seeds.into_iter().map(|seed| {
            let world = Overworld::new(parameters, Dimension::OVERWORLD, seed);
            (seed, world.expect("a world"))
        });
        let worlds: BTreeMap<_, _> = worlds.collect();

        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..std::thread::available_parallelism().map_or(1, usize::from) {
                scope.spawn(|| {
                    while let Some(chunk) = chunks.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let place = place(chunk[0]);
                        let (seed, pos) = parse(place);
                        let results = describe(&worlds[&seed], names, place, pos);
                        assert_eq!(results, *chunk);
                    }
                });
            }
        });
    }
}
