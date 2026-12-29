//! Covers the ground with grass, sand, snow and so on.
//!
//! The data contains rules for this. They depend on the biome, the height, the
//! depth below the surface and some noises.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::WorldgenError;
use super::biome::Biome;
use super::climate::{BiomeArea, BiomeFinder};
use super::density::{Compiler, Function, FunctionId, Sampler, create_noise};
use super::noise::{Noise, NoiseParameters};
use super::overworld::block_state;
use super::proto::ProtoChunk;
use super::random::{PositionalRandom, WorldRandom};
use super::values::{Anchor, Layers};
use super::volume::Volume;
use crate::{BlockState, HeightMap};

const PACKED_ICE: BlockState = BlockState::named("minecraft:packed_ice");
const SNOW_BLOCK: BlockState = BlockState::named("minecraft:snow_block");
const WATER: BlockState = BlockState::named("minecraft:water");
const TERRACOTTA: BlockState = BlockState::named("minecraft:terracotta");
const WHITE_TERRACOTTA: BlockState = BlockState::named("minecraft:white_terracotta");
const LIGHT_GRAY_TERRACOTTA: BlockState = BlockState::named("minecraft:light_gray_terracotta");
/// The colors of badlands with the least width of their layers
const BANDS: [(BlockState, i32); 3] = [
    (BlockState::named("minecraft:yellow_terracotta"), 1),
    (BlockState::named("minecraft:brown_terracotta"), 2),
    (BlockState::named("minecraft:red_terracotta"), 1),
];
const ORANGE_TERRACOTTA: BlockState = BlockState::named("minecraft:orange_terracotta");
/// The layers of badlands repeat after this many blocks.
const BAND_COUNT: usize = 192;
/// The rules for the surface also apply to this many blocks below it.
const SURFACE_MARGIN: i32 = 8;
/// A slope is steep if the ground on both sides differs by this.
const STEEP: i32 = 4;
/// Stands for a height that does not exist.
const NOWHERE: i32 = -32_512;

/// A rule like in the data: its name or its content
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum RuleEntry {
    Named(String),
    Rule(Box<RuleKind>),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuleKind {
    /// The first rule that applies wins.
    Sequence {
        sequence: Vec<RuleEntry>,
    },
    Condition {
        if_true: ConditionEntry,
        then_run: RuleEntry,
    },
    Block {
        result_state: String,
    },
    /// The layers of badlands. The data has this typing mistake.
    Bandlands,
    OreVein {
        ore_block: String,
        raw_ore_block: String,
        filler_block: String,
        raw_ore_chance: f32,
        density: Function,
        richness: Function,
        filler_gap: Function,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum ConditionEntry {
    Named(String),
    Condition(Box<ConditionKind>),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConditionKind {
    AbovePreliminarySurface,
    Biome {
        biome_is: OneOrMore,
    },
    Hole,
    NoiseThreshold {
        noise: String,
        min_threshold: f64,
        max_threshold: f64,
        #[serde(default)]
        is_3d: bool,
    },
    Not {
        invert: ConditionEntry,
    },
    Steep,
    StoneDepth {
        offset: i32,
        add_surface_depth: bool,
        secondary_depth_range: i32,
        surface_type: Side,
    },
    VerticalGradient {
        random_name: String,
        true_at_and_below: Anchor,
        false_at_and_above: Anchor,
    },
    Water {
        offset: i32,
        surface_depth_multiplier: i32,
        add_stone_depth: bool,
    },
    YAbove {
        anchor: Anchor,
        surface_depth_multiplier: i32,
        add_stone_depth: bool,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum OneOrMore {
    One(String),
    More(Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Floor,
    Ceiling,
}

/// A rule for a world with a certain seed
#[derive(Debug)]
enum Rule {
    Sequence(Vec<Self>),
    If(Condition, Box<Self>),
    Block(BlockState),
    Bands,
    /// The position in the list of veins
    Vein(usize),
}

#[derive(Debug)]
struct Vein {
    ore: BlockState,
    raw_ore: BlockState,
    filler: BlockState,
    raw_ore_chance: f32,
    density: FunctionId,
    richness: FunctionId,
    gap: FunctionId,
    random: PositionalRandom,
}

#[derive(Debug)]
enum Condition {
    AboveSurface,
    /// Contains whether it holds for every biome.
    /// One bit for every biome, see [`Biomes::present`](super::climate::Biomes::present)
    Biome(u64),
    Hole,
    /// The value of a noise is in this range.
    Noise {
        /// The position in the list of noises
        index: usize,
        min: f64,
        max: f64,
        is_3d: bool,
    },
    Not(Box<Self>),
    Steep,
    StoneDepth {
        offset: i32,
        add_surface_depth: bool,
        secondary_range: i32,
        side: Side,
    },
    /// Holds less often with every layer between these heights.
    Gradient {
        random: PositionalRandom,
        always: i32,
        never: i32,
    },
    Water {
        offset: i32,
        multiplier: i32,
        add_stone_depth: bool,
    },
    Above {
        y: i32,
        multiplier: i32,
        add_stone_depth: bool,
    },
}

/// The data that the rules name
#[derive(Clone, Copy)]
pub struct RuleData<'a> {
    pub rules: &'a BTreeMap<String, RuleEntry>,
    pub conditions: &'a BTreeMap<String, ConditionEntry>,
    pub noises: &'a BTreeMap<String, NoiseParameters>,
    /// The names of the biomes in the order of their numbers
    pub biomes: &'a [String],
    pub random: PositionalRandom,
    pub layers: Layers,
}

/// Everything about the surface of a world
#[derive(Debug)]
pub struct Surface {
    rule: Rule,
    veins: Vec<Vein>,
    /// The noises that the rules use
    noises: Vec<Noise>,
    level: FunctionId,
    random: PositionalRandom,
    sea_level: i32,
    stone: BlockState,
    depth_noise: Noise,
    secondary_noise: Noise,
    bands: Vec<BlockState>,
    band_noise: Noise,
    badlands: Pillars,
    icebergs: Pillars,
    eroded_badlands: Option<u16>,
    frozen_oceans: Vec<u16>,
}

/// The noises for pillars that rise above the ground
#[derive(Debug)]
struct Pillars {
    surface: Noise,
    pillar: Noise,
    roof: Noise,
}

impl Pillars {
    fn height(&self, [x, z]: [i32; 2], pillar_scale: f64) -> f64 {
        let (x, z) = (f64::from(x), f64::from(z));
        let surface = f64::from(self.surface.get(x, 0.0, z)) * 8.25;
        let pillar = self.pillar.get(x * pillar_scale, 0.0, z * pillar_scale) * 15.0;
        surface.abs().min(f64::from(pillar))
    }

    fn roof(&self, [x, z]: [i32; 2], scale: f64) -> f64 {
        let (x, z) = (f64::from(x) * scale, f64::from(z) * scale);
        (f64::from(self.roof.get(x, 0.0, z)) * 1.5).abs()
    }
}

struct RuleCompiler<'a, 'b, 'c> {
    data: RuleData<'a>,
    functions: &'b mut Compiler<'c>,
    veins: Vec<Vein>,
    /// With their names
    noises: Vec<(&'a str, Noise)>,
}

impl<'a> RuleCompiler<'a, '_, '_> {
    fn random(&self, name: &str) -> PositionalRandom {
        let mut random = self.data.random.for_name(&format!("minecraft:{name}"));
        random.fork_positional()
    }

    fn noise(&self, name: &str) -> Result<Noise, WorldgenError> {
        create_noise(self.data.noises, self.data.random, name)
    }

    fn noise_index(&mut self, name: &'a str) -> Result<usize, WorldgenError> {
        let mut known = self.noises.iter();
        if let Some(index) = known.position(|(other, _)| *other == name) {
            return Ok(index);
        }
        self.noises.push((name, self.noise(name)?));
        Ok(self.noises.len() - 1)
    }

    fn rule(&mut self, entry: &'a RuleEntry) -> Result<Rule, WorldgenError> {
        let kind = match entry {
            RuleEntry::Rule(kind) => &**kind,
            RuleEntry::Named(name) => {
                let entry = self.data.rules.get(name);
                let missing = || WorldgenError::Missing(format!("rule {name}"));
                return self.rule(entry.ok_or_else(missing)?);
            }
        };
        Ok(match kind {
            RuleKind::Sequence { sequence } => {
                let rules = sequence.iter().map(|rule| self.rule(rule));
                Rule::Sequence(rules.collect::<Result<_, _>>()?)
            }
            RuleKind::Condition { if_true, then_run } => {
                Rule::If(self.condition(if_true)?, Box::new(self.rule(then_run)?))
            }
            RuleKind::Block { result_state } => Rule::Block(block_state(result_state)?),
            RuleKind::Bandlands => Rule::Bands,
            RuleKind::OreVein {
                ore_block,
                raw_ore_block,
                filler_block,
                raw_ore_chance,
                density,
                richness,
                filler_gap,
            } => {
                self.veins.push(Vein {
                    ore: block_state(ore_block)?,
                    raw_ore: block_state(raw_ore_block)?,
                    filler: block_state(filler_block)?,
                    raw_ore_chance: *raw_ore_chance,
                    density: self.functions.compile(density)?,
                    richness: self.functions.compile(richness)?,
                    gap: self.functions.compile(filler_gap)?,
                    random: self.random("ore"),
                });
                Rule::Vein(self.veins.len() - 1)
            }
        })
    }

    fn condition(&mut self, entry: &'a ConditionEntry) -> Result<Condition, WorldgenError> {
        let kind = match entry {
            ConditionEntry::Condition(kind) => &**kind,
            ConditionEntry::Named(name) => {
                let entry = self.data.conditions.get(name);
                let missing = || WorldgenError::Missing(format!("condition {name}"));
                return self.condition(entry.ok_or_else(missing)?);
            }
        };
        let height = |anchor: Anchor| anchor.resolve(self.data.layers);
        Ok(match kind {
            ConditionKind::AbovePreliminarySurface => Condition::AboveSurface,
            ConditionKind::Biome { biome_is } => {
                let names = match biome_is {
                    OneOrMore::One(name) => std::slice::from_ref(name),
                    OneOrMore::More(names) => names,
                };
                let biomes = (0..).zip(self.data.biomes);
                let biomes = biomes.filter(|(_, biome)| names.contains(biome));
                Condition::Biome(biomes.fold(0, |all, (biome, _)| all | 1 << biome))
            }
            ConditionKind::Hole => Condition::Hole,
            ConditionKind::NoiseThreshold {
                noise,
                min_threshold,
                max_threshold,
                is_3d,
            } => Condition::Noise {
                index: self.noise_index(noise)?,
                min: *min_threshold,
                max: *max_threshold,
                is_3d: *is_3d,
            },
            ConditionKind::Not { invert } => Condition::Not(Box::new(self.condition(invert)?)),
            ConditionKind::Steep => Condition::Steep,
            ConditionKind::StoneDepth {
                offset,
                add_surface_depth,
                secondary_depth_range,
                surface_type,
            } => Condition::StoneDepth {
                offset: *offset,
                add_surface_depth: *add_surface_depth,
                secondary_range: *secondary_depth_range,
                side: *surface_type,
            },
            ConditionKind::VerticalGradient {
                random_name,
                true_at_and_below,
                false_at_and_above,
            } => Condition::Gradient {
                random: self.random(random_name),
                always: height(*true_at_and_below),
                never: height(*false_at_and_above),
            },
            ConditionKind::Water {
                offset,
                surface_depth_multiplier,
                add_stone_depth,
            } => Condition::Water {
                offset: *offset,
                multiplier: *surface_depth_multiplier,
                add_stone_depth: *add_stone_depth,
            },
            ConditionKind::YAbove {
                anchor,
                surface_depth_multiplier,
                add_stone_depth,
            } => Condition::Above {
                y: height(*anchor),
                multiplier: *surface_depth_multiplier,
                add_stone_depth: *add_stone_depth,
            },
        })
    }
}

/// What the rules know about a block
struct Place<'a> {
    block: [i32; 3],
    /// The number of solid blocks to the next opening, with the block itself
    depth_above: i32,
    depth_below: i32,
    /// The layer above the water over the block
    water: Option<i32>,
    column: &'a Column,
    /// Known as soon as a rule asked for it
    biome: Option<u16>,
}

/// What the rules know about a column
struct Column {
    /// The thickness of the surface
    depth: i32,
    /// Between -1 and 1
    secondary: f64,
    is_steep: bool,
    /// The lowest layer of the surface
    lowest: i32,
}

/// The values of the functions for the ore veins of a chunk
struct VeinValues {
    volume: Volume,
    density: Vec<f32>,
    richness: Vec<f32>,
}

/// Covers one chunk.
struct Cover<'a, 'b> {
    surface: &'a Surface,
    biomes: BiomeFinder<'a>,
    sampler: &'a mut Sampler<'b>,
    veins: Vec<VeinValues>,
    /// Those of the noises for the whole column, as far as a rule needed them
    noise_values: Vec<Option<f32>>,
}

impl Surface {
    /// `level` is the function for the height of the surface.
    pub fn new(
        rule: &str,
        data: RuleData,
        functions: &mut Compiler,
        level: FunctionId,
        sea_level: i32,
        stone: BlockState,
    ) -> Result<Self, WorldgenError> {
        let mut compiler = RuleCompiler {
            data,
            functions,
            veins: Vec::new(),
            noises: Vec::new(),
        };
        let missing = || WorldgenError::Missing(format!("rule {rule}"));
        let rule = compiler.rule(data.rules.get(rule).ok_or_else(missing)?)?;
        let noise = |name| compiler.noise(name);
        let biome = |name: &str| {
            let position = data.biomes.iter().position(|biome| biome == name);
            position.map(|position| position as u16)
        };
        Ok(Self {
            rule,
            level,
            random: data.random,
            sea_level,
            stone,
            depth_noise: noise("surface")?,
            secondary_noise: noise("surface_secondary")?,
            bands: bands(&mut data.random.for_name("minecraft:clay_bands")),
            band_noise: noise("clay_bands_offset")?,
            badlands: Pillars {
                surface: noise("badlands_surface")?,
                pillar: noise("badlands_pillar")?,
                roof: noise("badlands_pillar_roof")?,
            },
            icebergs: Pillars {
                surface: noise("iceberg_surface")?,
                pillar: noise("iceberg_pillar")?,
                roof: noise("iceberg_pillar_roof")?,
            },
            eroded_badlands: biome("eroded_badlands"),
            frozen_oceans: ["frozen_ocean", "deep_frozen_ocean"]
                .into_iter()
                .filter_map(biome)
                .collect(),
            veins: compiler.veins,
            noises: compiler
                .noises
                .into_iter()
                .map(|(_, noise)| noise)
                .collect(),
        })
    }

    /// Replaces the stone at the surface of a chunk.
    pub fn cover(
        &self,
        chunk: &mut ProtoChunk,
        biomes: BiomeArea,
        facts: &[&Biome],
        sampler: &mut Sampler,
    ) {
        let [min_x, min_z] = chunk.start();
        let bottom = chunk.bottom();
        let layers = chunk.filled_layers().max(1);
        let volume = |height, min_y| Volume {
            size: [16, height, 16],
            min: [min_x, min_y, min_z],
            step: [1; 3],
        };
        let whole = volume(layers as usize, bottom);
        let veins = self.veins.iter().map(|vein| VeinValues {
            volume: whole,
            density: sampler.volume(vein.density, &whole),
            richness: sampler.volume(vein.richness, &whole),
        });
        let veins = veins.collect();
        let levels = sampler.volume(self.level, &volume(1, 0));
        let mut cover = Cover {
            surface: self,
            biomes: BiomeFinder::new(biomes),
            sampler,
            veins,
            noise_values: vec![None; self.noises.len()],
        };
        for x in 0..16 {
            for z in 0..16 {
                let place = [min_x + x, min_z + z];
                let start = chunk.height(HeightMap::Surface, place);
                let biome = cover.biomes.of_block([place[0], start, place[1]]);
                if Some(biome) == self.eroded_badlands {
                    self.raise_badlands(chunk, place, start);
                }
                let depth = self.depth(place);
                let column = Column {
                    depth,
                    secondary: self.secondary(place),
                    is_steep: is_steep(chunk, place),
                    lowest: levels[(x + z * 16) as usize].floor() as i32 + depth - SURFACE_MARGIN,
                };
                cover.cover_column(chunk, place, &column);
                if self.frozen_oceans.contains(&biome) {
                    let facts = facts[usize::from(biome)];
                    self.raise_icebergs(chunk, place, start, facts, column.lowest);
                }
            }
        }
        for values in cover.veins {
            sampler.recycle(values.density);
            sampler.recycle(values.richness);
        }
        sampler.recycle(levels);
    }

    /// The block with which the rules replace the ground at a new opening, for
    /// example where a cave comes to the surface
    pub fn top_block(
        &self,
        chunk: &ProtoChunk,
        biomes: BiomeArea,
        sampler: &mut Sampler,
        block: [i32; 3],
        is_under_fluid: bool,
    ) -> Option<BlockState> {
        let [x, y, z] = block;
        let depth = self.depth([x, z]);
        let level = sampler.value(self.level, [x, 0, z]);
        let column = Column {
            depth,
            secondary: self.secondary([x, z]),
            is_steep: is_steep(chunk, [x, z]),
            lowest: level.floor() as i32 + depth - SURFACE_MARGIN,
        };
        let mut cover = Cover {
            surface: self,
            biomes: BiomeFinder::new(biomes),
            sampler,
            veins: Vec::new(),
            noise_values: vec![None; self.noises.len()],
        };
        let mut place = Place {
            block,
            depth_above: 1,
            depth_below: 1,
            water: is_under_fluid.then_some(y + 1),
            column: &column,
            biome: None,
        };
        cover.apply(&self.rule, &mut place)
    }

    fn depth(&self, [x, z]: [i32; 2]) -> i32 {
        let noise = self.depth_noise.get(f64::from(x), 0.0, f64::from(z));
        let random = self.random.at(x, 0, z).double();
        (f64::from(noise) * 2.75 + 3.0 + random * 0.25) as i32
    }

    fn secondary(&self, [x, z]: [i32; 2]) -> f64 {
        let noise = &self.secondary_noise;
        noise.get(f64::from(x), 0.0, f64::from(z)).into()
    }

    fn band(&self, [x, y, z]: [i32; 3]) -> BlockState {
        let offset = self.band_noise.get(f64::from(x), 0.0, f64::from(z)) * 4.0;
        let offset = (offset + 0.5).floor() as i32;
        let index = (y + offset).rem_euclid(BAND_COUNT as i32);
        self.bands[index as usize]
    }

    /// Makes the thin towers of eroded badlands.
    fn raise_badlands(&self, chunk: &mut ProtoChunk, [x, z]: [i32; 2], height: i32) {
        let pillar = self.badlands.height([x, z], 0.2);
        if pillar <= 0.0 {
            return;
        }
        let roof = (self.badlands.roof([x, z], 0.75) * 50.0).ceil() + 24.0;
        let top = (64.0 + (pillar * pillar * 2.5).min(roof)).floor() as i32;
        if height > top {
            return;
        }
        for y in (chunk.bottom()..=top).rev() {
            let block = chunk.get([x, y, z]).block_id();
            if block == self.stone.block_id() {
                break;
            }
            if block == WATER.block_id() {
                return;
            }
        }
        for y in (chunk.bottom()..=top).rev() {
            if !chunk.get([x, y, z]).is_air() {
                break;
            }
            chunk.set([x, y, z], self.stone);
        }
    }

    fn raise_icebergs(
        &self,
        chunk: &mut ProtoChunk,
        [x, z]: [i32; 2],
        height: i32,
        biome: &Biome,
        lowest: i32,
    ) {
        let iceberg = self.icebergs.height([x, z], 1.28);
        if iceberg <= 1.8 {
            return;
        }
        let roof = (self.icebergs.roof([x, z], 1.17) * 40.0).ceil() + 14.0;
        let mut top = (iceberg * iceberg * 1.2).min(roof);
        if biome.temperature([x, self.sea_level, z], self.sea_level) > 0.1 {
            top -= 2.0;
        }
        if top <= 2.0 {
            return;
        }
        let bottom = (f64::from(self.sea_level) - top - 7.0) as i32;
        let top = (top + f64::from(self.sea_level)) as i32;
        let mut random = self.random.at(x, 0, z);
        let max_snow = 2 + random.below(4);
        let snow_level = self.sea_level + 18 + random.below(10);
        let mut snow = 0;
        for y in (lowest..=height.max(top + 1)).rev() {
            let block = chunk.get([x, y, z]);
            let is_ice = block.is_air() && y < top && random.double() > 0.01
                || block.block_id() == WATER.block_id()
                    && y > bottom
                    && y < self.sea_level
                    && random.double() > 0.15;
            if !is_ice {
                continue;
            }
            if snow <= max_snow && y > snow_level {
                chunk.set([x, y, z], SNOW_BLOCK);
                snow += 1;
            } else {
                chunk.set([x, y, z], PACKED_ICE);
            }
        }
    }
}

/// Vanilla looks only at two of the four directions.
fn is_steep(chunk: &ProtoChunk, [x, z]: [i32; 2]) -> bool {
    let height = |x, z| chunk.height(HeightMap::Surface, [x, z]);
    let ends = |value: i32| {
        let start = value & !15;
        ((value - 1).max(start), (value + 1).min(start + 15))
    };
    let (west, east) = ends(x);
    let (north, south) = ends(z);
    height(east, z) - height(west, z) <= -STEEP || height(x, south) - height(x, north) >= STEEP
}

/// The layers of badlands from the bottom to the top
fn bands(random: &mut WorldRandom) -> Vec<BlockState> {
    let mut bands = vec![TERRACOTTA; BAND_COUNT];
    let mut index = 0;
    while index < BAND_COUNT {
        index += random.below(5) as usize + 1;
        if let Some(band) = bands.get_mut(index) {
            *band = ORANGE_TERRACOTTA;
        }
        index += 1;
    }
    for (block, least_width) in BANDS {
        for _ in 0..random.between(6, 15) {
            let width = (least_width + random.below(3)) as usize;
            let start = random.below(BAND_COUNT as i32) as usize;
            let end = BAND_COUNT.min(start + width);
            bands[start..end].fill(block);
        }
    }
    let count = random.between(9, 15);
    let (mut index, mut start) = (0, 0);
    while index < count && start < BAND_COUNT {
        bands[start] = WHITE_TERRACOTTA;
        if start > 1 && random.bool() {
            bands[start - 1] = LIGHT_GRAY_TERRACOTTA;
        }
        if start + 1 < BAND_COUNT && random.bool() {
            bands[start + 1] = LIGHT_GRAY_TERRACOTTA;
        }
        index += 1;
        start += random.below(16) as usize + 4;
    }
    bands
}

impl Cover<'_, '_> {
    fn cover_column(&mut self, chunk: &mut ProtoChunk, [x, z]: [i32; 2], column: &Column) {
        self.noise_values.fill(None);
        let bottom = chunk.bottom();
        let is_solid = |state: BlockState| !state.is_air() && !state.is_fluid();
        let mut depth_above = 0;
        let mut water = None;
        let mut next_opening = i32::MAX;
        for y in (bottom..=chunk.height(HeightMap::Surface, [x, z])).rev() {
            let old = chunk.get([x, y, z]);
            if old.is_air() {
                depth_above = 0;
                water = None;
                continue;
            }
            if old.is_fluid() {
                water.get_or_insert(y + 1);
                continue;
            }
            if next_opening >= y {
                let below = (bottom - 1..y).rev();
                let mut below = below.filter(|y| !is_solid(chunk.get([x, *y, z])));
                next_opening = below.next().map_or(NOWHERE, |y| y + 1);
            }
            depth_above += 1;
            let mut place = Place {
                block: [x, y, z],
                depth_above,
                depth_below: y - next_opening + 1,
                water,
                column,
                biome: None,
            };
            if let Some(state) = self.apply(&self.surface.rule, &mut place) {
                chunk.set([x, y, z], state);
                if state.is_fluid() {
                    chunk.check_later([x, y, z]);
                }
            }
        }
    }

    fn apply(&mut self, rule: &Rule, place: &mut Place) -> Option<BlockState> {
        match rule {
            Rule::Sequence(rules) => rules.iter().find_map(|rule| self.apply(rule, place)),
            Rule::If(condition, rule) => {
                let holds = self.holds(condition, place);
                if holds { self.apply(rule, place) } else { None }
            }
            Rule::Block(state) => Some(*state),
            Rule::Bands => Some(self.surface.band(place.block)),
            Rule::Vein(index) => self.vein(*index, place.block),
        }
    }

    fn vein(&mut self, index: usize, block: [i32; 3]) -> Option<BlockState> {
        let vein = &self.surface.veins[index];
        let known = self.veins.get(index).and_then(|values| {
            let index = values.volume.index_of(block)?;
            Some((values.density[index], values.richness[index]))
        });
        let density = match known {
            Some((density, _)) => density,
            None => self.sampler.value(vein.density, block),
        };
        if density <= 0.0 {
            return None;
        }
        let [x, y, z] = block;
        let mut random = vein.random.at(x, y, z);
        if random.float() > density {
            return None;
        }
        let richness = match known {
            Some((_, richness)) => richness,
            None => self.sampler.value(vein.richness, block),
        };
        let is_ore = random.float() < richness && self.sampler.value(vein.gap, block) < 0.0;
        Some(if !is_ore {
            vein.filler
        } else if random.float() < vein.raw_ore_chance {
            vein.raw_ore
        } else {
            vein.ore
        })
    }

    fn noise(&mut self, index: usize, [x, y, z]: [i32; 3], is_3d: bool) -> f32 {
        let [x, y, z] = [x, y, z].map(f64::from);
        let noise = &self.surface.noises[index];
        if is_3d {
            noise.get(x, y, z)
        } else {
            *self.noise_values[index].get_or_insert_with(|| noise.get(x, 0.0, z))
        }
    }

    fn holds(&mut self, condition: &Condition, place: &mut Place) -> bool {
        let [x, y, z] = place.block;
        let column = place.column;
        let stone_depth = |add: bool| if add { place.depth_above } else { 0 };
        match condition {
            Condition::AboveSurface => y >= column.lowest,
            Condition::Biome(biomes) => {
                // Most rules are for biomes that are not here at all.
                biomes & self.biomes.present != 0 && {
                    let biome = &mut place.biome;
                    let biome = biome.get_or_insert_with(|| self.biomes.of_block(place.block));
                    biomes >> *biome & 1 == 1
                }
            }
            Condition::Hole => column.depth <= 0,
            Condition::Noise {
                index,
                min,
                max,
                is_3d,
            } => {
                let value = self.noise(*index, place.block, *is_3d);
                (*min..=*max).contains(&f64::from(value))
            }
            Condition::Not(condition) => !self.holds(condition, place),
            Condition::Steep => column.is_steep,
            Condition::StoneDepth {
                offset,
                add_surface_depth,
                secondary_range,
                side,
            } => {
                let depth = match side {
                    Side::Floor => place.depth_above,
                    Side::Ceiling => place.depth_below,
                };
                let surface = if *add_surface_depth { column.depth } else { 0 };
                let share = (column.secondary + 1.0) / 2.0;
                let secondary = (share * f64::from(*secondary_range)) as i32;
                depth <= 1 + offset + surface + secondary
            }
            Condition::Gradient {
                random,
                always,
                never,
            } => {
                y <= *always
                    || y < *never && {
                        let share = f64::from(y - always) / f64::from(never - always);
                        f64::from(random.at(x, y, z).float()) < 1.0 - share
                    }
            }
            Condition::Water {
                offset,
                multiplier,
                add_stone_depth,
            } => place.water.is_none_or(|water| {
                y + stone_depth(*add_stone_depth) >= water + offset + column.depth * multiplier
            }),
            Condition::Above {
                y: anchor,
                multiplier,
                add_stone_depth,
            } => y + stone_depth(*add_stone_depth) >= anchor + column.depth * multiplier,
        }
    }
}
