//! The NBT form of chunks in region files.

use std::fmt::Display;
use std::sync::Arc;

use waterlemon_common::{BlockPos, ChunkPos, TARGET_VERSION};
use waterlemon_data::registries::BLOCK_ENTITY_TYPE;
use waterlemon_data::synchronized::WORLDGEN_BIOME;
use waterlemon_nbt::{Compound, Tag};

use super::{Draft, Stored};
use crate::chunk::{
    BlockEntity, COLUMNS, Chunk, HeightMap, LocalPos, SECTION_BIOMES, SECTION_BLOCKS, Section,
};
use crate::light::light_chunk;
use crate::palette::Palette;
use crate::{BlockState, Dimension};

/// Chunks with another status are not finished. Players have never seen them.
const FINISHED: &str = "minecraft:full";
/// The status of a draft without features
const GROUND: &str = "minecraft:terrain";
/// The status of a draft with features
const DECORATED: &str = "minecraft:features";
/// What vanilla does next does not change any blocks.
const LATER: [&str; 3] = [
    "minecraft:initialize_light",
    "minecraft:light",
    "minecraft:spawn",
];
/// The names of the heights before the features. Vanilla ignores them in saved
/// chunks.
const GROUND_HEIGHTS: [&str; 2] = ["WORLD_SURFACE_WG", "OCEAN_FLOOR_WG"];
/// Height maps have 9 bits per column in a world with 384 layers.
const HEIGHT_BITS: usize = 9;
/// Everything that depends on the blocks and is written new every time. The
/// light is not saved at all, because it is faster to calculate it again.
const DERIVED: [&str; 9] = [
    "DataVersion",
    "xPos",
    "yPos",
    "zPos",
    "Status",
    "sections",
    "isLightOn",
    "Heightmaps",
    "LastUpdate",
];

/// Why the content of a chunk cannot be used.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(super) enum ChunkError {
    #[error("{0} is missing or has a wrong type")]
    Field(&'static str),
    #[error("it was saved by another version of the game (data version {0})")]
    Version(i32),
    #[error("it belongs to the position {x}, {z}", x = .0.x, z = .0.z)]
    Position(ChunkPos),
    #[error("a palette or its data is invalid")]
    Palette,
}

/// A chunk that was read.
pub(super) struct Decoded {
    pub stored: Stored,
    /// Blocks and biomes that 26.3 does not have, e.g. from mods. They are
    /// replaced by air and plains.
    pub unknown: Vec<String>,
}

/// What is known about a chunk that is not finished
struct Progress {
    is_decorated: bool,
    ground: Option<[Vec<i32>; 2]>,
}

/// Returns `None` if the chunk does not have its ground yet.
pub(super) fn decode(
    mut nbt: Compound,
    pos: ChunkPos,
    dimension: Dimension,
) -> Result<Option<Decoded>, ChunkError> {
    check(&nbt, [int(&nbt, "xPos")?, int(&nbt, "zPos")?], pos)?;
    let draft = match nbt.get("Status") {
        Some(Tag::String(status)) => match status.as_str() {
            FINISHED => None,
            GROUND => Some(false),
            DECORATED => Some(true),
            status if LATER.contains(&status) => Some(true),
            _ => return Ok(None),
        },
        _ => return Err(ChunkError::Field("Status")),
    };
    let progress = draft.map(|is_decorated| Progress {
        is_decorated,
        ground: decode_ground(&nbt, dimension),
    });

    let mut unknown = Vec::new();
    let mut sections = vec![None; dimension.sections];
    let Some(Tag::List(saved)) = nbt.remove("sections") else {
        return Err(ChunkError::Field("sections"));
    };
    for section in saved {
        let Tag::Compound(section) = section else {
            return Err(ChunkError::Field("sections"));
        };
        let Some(Tag::Byte(y)) = section.get("Y") else {
            return Err(ChunkError::Field("Y"));
        };
        let index = i32::from(*y) - dimension.min_y / 16;
        // Vanilla saves the light above and below the world as well.
        if let Some(slot) = usize::try_from(index)
            .ok()
            .and_then(|index| sections.get_mut(index))
        {
            *slot = Some(decode_section(&section, &mut unknown)?);
        }
    }
    let empty = || Section::new(Palette::One(BlockState::AIR.id()), Palette::One(plains()));
    let sections = sections
        .into_iter()
        .map(|section| section.unwrap_or_else(empty))
        .collect();

    for name in DERIVED {
        nbt.remove(name);
    }
    let mut chunk = Chunk::new(dimension, sections, nbt);
    if let Some(Tag::List(entities)) = chunk.other.get_mut("block_entities") {
        // The ones that this server does not understand stay as they are.
        entities.retain_mut(|entity| match decode_block_entity(entity, pos) {
            Some((pos, entity)) => {
                chunk.block_entities.insert(pos, entity);
                false
            }
            None => true,
        });
    }
    if progress.is_none() {
        light_chunk(&mut chunk);
    }
    let chunk = Arc::new(chunk);
    let stored = match progress {
        None => Stored::Finished(chunk),
        Some(Progress {
            is_decorated,
            ground,
        }) => Stored::Draft(Draft {
            chunk,
            is_decorated,
            ground,
        }),
    };
    Ok(Some(Decoded { stored, unknown }))
}

fn decode_ground(nbt: &Compound, dimension: Dimension) -> Option<[Vec<i32>; 2]> {
    let Some(Tag::Compound(maps)) = nbt.get("Heightmaps") else {
        return None;
    };
    let read = |name| {
        let Some(Tag::LongArray(data)) = maps.get(name) else {
            return None;
        };
        let per_long = 64 / HEIGHT_BITS;
        let heights = (0..COLUMNS).map(|column| {
            let long = data.get(column / per_long)?.cast_unsigned();
            let height = long >> (column % per_long * HEIGHT_BITS) & ((1 << HEIGHT_BITS) - 1);
            Some(dimension.min_y + height as i32)
        });
        heights.collect::<Option<Vec<_>>>()
    };
    let [surface, floor] = GROUND_HEIGHTS;
    Some([read(surface)?, read(floor)?])
}

/// Like [`encode`] for a chunk that is not finished
pub(super) fn encode_draft(draft: &Draft, pos: ChunkPos, time: i64) -> Compound {
    let mut nbt = encode(&draft.chunk, pos, time);
    let status = if draft.is_decorated {
        DECORATED
    } else {
        GROUND
    };
    nbt.insert("Status".into(), Tag::String(status.into()));
    if let (Some(Tag::Compound(maps)), Some(ground)) = (nbt.get_mut("Heightmaps"), &draft.ground) {
        for (name, heights) in GROUND_HEIGHTS.into_iter().zip(ground) {
            let min_y = draft.chunk.min_y();
            let heights = heights.iter().map(|height| (height - min_y) as usize);
            maps.insert(name.into(), Tag::LongArray(pack(heights, HEIGHT_BITS)));
        }
    }
    nbt
}

/// Makes sure that the version and the position are right.
fn check(nbt: &Compound, [x, z]: [i32; 2], pos: ChunkPos) -> Result<(), ChunkError> {
    let version = int(nbt, "DataVersion")?;
    if version != TARGET_VERSION.data_version {
        return Err(ChunkError::Version(version));
    }
    let saved = ChunkPos { x, z };
    if saved != pos {
        return Err(ChunkError::Position(saved));
    }
    Ok(())
}

/// Returns the entities of a chunk, which have region files of their own.
pub(super) fn decode_entities(
    mut nbt: Compound,
    pos: ChunkPos,
) -> Result<Vec<Compound>, ChunkError> {
    let saved = match nbt.get("Position") {
        Some(Tag::IntArray(saved)) => <[i32; 2]>::try_from(&saved[..]).ok(),
        _ => None,
    };
    check(&nbt, saved.ok_or(ChunkError::Field("Position"))?, pos)?;
    let Some(Tag::List(entities)) = nbt.remove("Entities") else {
        return Err(ChunkError::Field("Entities"));
    };
    let entities = entities.into_iter().map(|entity| match entity {
        Tag::Compound(entity) => Ok(entity),
        _ => Err(ChunkError::Field("Entities")),
    });
    entities.collect()
}

/// Returns `None` if there are no entities, because then nothing is saved.
pub(super) fn encode_entities(entities: &[Compound], pos: ChunkPos) -> Option<Compound> {
    if entities.is_empty() {
        return None;
    }
    let entities = entities.iter().cloned().map(Tag::Compound).collect();
    Some(Compound::from([
        ("DataVersion".into(), Tag::Int(TARGET_VERSION.data_version)),
        ("Position".into(), Tag::IntArray(vec![pos.x, pos.z])),
        ("Entities".into(), Tag::List(entities)),
    ]))
}

/// Takes the data out of the tag if the kind and the position are valid.
fn decode_block_entity(entity: &mut Tag, chunk: ChunkPos) -> Option<(LocalPos, BlockEntity)> {
    let Tag::Compound(entity) = entity else {
        return None;
    };
    let Some(Tag::String(name)) = entity.get("id") else {
        return None;
    };
    let kind = BLOCK_ENTITY_TYPE.id(name)?;
    let [x, y, z] = ["x", "y", "z"].map(|name| int(entity, name).ok());
    let pos = BlockPos {
        x: x?,
        y: y?,
        z: z?,
    };
    if ChunkPos::from(pos) != chunk {
        return None;
    }
    let mut data = std::mem::take(entity);
    for name in ["id", "x", "y", "z", "keepPacked"] {
        data.remove(name);
    }
    Some(((pos.x & 15, pos.y, pos.z & 15), BlockEntity { kind, data }))
}

fn encode_block_entity(entity: &BlockEntity, pos: LocalPos, chunk: ChunkPos) -> Tag {
    let mut data = entity.data.clone();
    let name = BLOCK_ENTITY_TYPE.entries.get(usize::from(entity.kind));
    let name = name.copied().unwrap_or_default();
    data.extend([
        ("id".into(), Tag::String(name.into())),
        ("x".into(), Tag::Int(chunk.x * 16 + pos.0)),
        ("y".into(), Tag::Int(pos.1)),
        ("z".into(), Tag::Int(chunk.z * 16 + pos.2)),
        ("keepPacked".into(), Tag::Byte(0)),
    ]);
    Tag::Compound(data)
}

fn decode_section(section: &Compound, unknown: &mut Vec<String>) -> Result<Section, ChunkError> {
    let blocks = match section.get("block_states") {
        Some(Tag::Compound(container)) => {
            decode_palette::<SECTION_BLOCKS>(container, 4, |entry| {
                let state = parse_block(entry)?;
                let state = state.unwrap_or_else(|name| {
                    unknown.push(name);
                    BlockState::AIR
                });
                Some(state.id())
            })?
        }
        None => Palette::One(BlockState::AIR.id()),
        _ => return Err(ChunkError::Field("block_states")),
    };
    let biomes = match section.get("biomes") {
        Some(Tag::Compound(container)) => {
            decode_palette::<SECTION_BIOMES>(container, 1, |entry| {
                let Tag::String(name) = entry else {
                    return None;
                };
                Some(WORLDGEN_BIOME.id(name).unwrap_or_else(|| {
                    unknown.push(name.clone());
                    plains()
                }))
            })?
        }
        None => Palette::One(plains()),
        _ => return Err(ChunkError::Field("biomes")),
    };
    Ok(Section::new(blocks, biomes))
}

/// Returns `None` if the entry has a wrong type and the description of the
/// block if it is unknown.
fn parse_block(entry: &Tag) -> Option<Result<BlockState, String>> {
    let state = match entry {
        Tag::String(name) => BlockState::parse(name, []).ok_or_else(|| name.clone()),
        Tag::Compound(entry) => {
            let Some(Tag::String(name)) = entry.get("id") else {
                return None;
            };
            let empty = Compound::new();
            let properties = match entry.get("properties") {
                Some(Tag::Compound(properties)) => properties,
                None => &empty,
                Some(_) => return None,
            };
            let mut values = Vec::new();
            for (property, value) in properties {
                let Tag::String(value) = value else {
                    return None;
                };
                values.push((property.as_str(), value.as_str()));
            }
            BlockState::parse(name, values.iter().copied())
                .ok_or_else(|| format!("{name} {values:?}"))
        }
        _ => return None,
    };
    Some(state)
}

fn decode_palette<const N: usize>(
    container: &Compound,
    min_bits: usize,
    mut parse: impl FnMut(&Tag) -> Option<u16>,
) -> Result<Palette<N>, ChunkError> {
    let Some(Tag::List(entries)) = container.get("palette") else {
        return Err(ChunkError::Field("palette"));
    };
    let palette: Vec<u16> = entries
        .iter()
        .map(|entry| parse(entry).ok_or(ChunkError::Palette))
        .collect::<Result<_, _>>()?;
    if let [value] = palette[..] {
        return Ok(Palette::One(value));
    }
    let bits = bits(palette.len(), min_bits);
    let Some(Tag::LongArray(data)) = container.get("data") else {
        return Err(ChunkError::Palette);
    };
    if palette.is_empty() || palette.len() > N || data.len() != N.div_ceil(64 / bits) {
        return Err(ChunkError::Palette);
    }
    let positions = unpack(data, bits).take(N);
    if positions.clone().any(|position| position >= palette.len()) {
        return Err(ChunkError::Palette);
    }
    Ok(Palette::new(positions.map(|position| palette[position])))
}

/// Returns the chunk as it gets saved. `time` is the age of the world in ticks.
pub(super) fn encode(chunk: &Chunk, pos: ChunkPos, time: i64) -> Compound {
    let min_section = chunk.min_y() / 16;
    let sections = chunk
        .sections()
        .iter()
        .zip(min_section..)
        .map(|(section, y)| {
            let blocks = encode_palette(section.blocks(), 4, |id| {
                BlockState::new(id).unwrap_or(BlockState::AIR).to_nbt()
            });
            let biomes = encode_palette(section.biomes(), 1, |id| {
                let name = WORLDGEN_BIOME.entries.get(usize::from(id));
                Tag::String(name.map_or("minecraft:plains", |name| *name).into())
            });
            Tag::Compound(Compound::from([
                ("Y".into(), Tag::Byte(y as i8)),
                ("block_states".into(), blocks),
                ("biomes".into(), biomes),
            ]))
        })
        .collect();
    let height_maps = HeightMap::ALL.map(|map| {
        let name = match map {
            HeightMap::Surface => "WORLD_SURFACE",
            HeightMap::OceanFloor => "OCEAN_FLOOR",
            HeightMap::MotionBlocking => "MOTION_BLOCKING",
            HeightMap::MotionBlockingNoLeaves => "MOTION_BLOCKING_NO_LEAVES",
        };
        let heights = chunk.heights(map).iter().map(|height| usize::from(*height));
        (name.into(), Tag::LongArray(pack(heights, HEIGHT_BITS)))
    });
    let mut nbt = chunk.other.clone();
    let entities = nbt.entry("block_entities".into());
    let entities = entities.or_insert_with(|| Tag::List(Vec::new()));
    if let Tag::List(entities) = entities {
        let known = chunk.block_entities.iter();
        entities.extend(known.map(|(at, entity)| encode_block_entity(entity, *at, pos)));
    }
    nbt.extend([
        ("DataVersion".into(), Tag::Int(TARGET_VERSION.data_version)),
        ("xPos".into(), Tag::Int(pos.x)),
        ("yPos".into(), Tag::Int(min_section)),
        ("zPos".into(), Tag::Int(pos.z)),
        ("Status".into(), Tag::String(FINISHED.into())),
        ("LastUpdate".into(), Tag::Long(time)),
        ("sections".into(), Tag::List(sections)),
        ("Heightmaps".into(), Tag::Compound(height_maps.into())),
    ]);
    nbt
}

impl BlockState {
    /// Reads a state as it is saved in chunks and entities. Returns `None` if it
    /// is unknown.
    pub fn from_nbt(saved: &Tag) -> Option<Self> {
        parse_block(saved)?.ok()
    }

    pub fn to_nbt(self) -> Tag {
        let name = Tag::String(self.block().name.into());
        if self.is_default() {
            return name;
        }
        let properties = self
            .properties()
            .map(|(name, value)| (name.into(), Tag::String(value.into())))
            .collect();
        Tag::Compound(Compound::from([
            ("id".into(), name),
            ("properties".into(), Tag::Compound(properties)),
        ]))
    }
}

fn encode_palette<const N: usize>(
    values: &Palette<N>,
    min_bits: usize,
    entry: impl Fn(u16) -> Tag,
) -> Tag {
    let mut palette = Vec::new();
    let positions: Vec<usize> = match values.compacted() {
        Palette::One(value) => {
            palette.push(value);
            Vec::new()
        }
        Palette::Few {
            palette: p,
            indices,
        } => {
            palette = p;
            indices.iter().map(|index| usize::from(*index)).collect()
        }
        Palette::Many(values) => {
            let mut known = std::collections::HashMap::new();
            let mut position = |value| {
                *known.entry(value).or_insert_with(|| {
                    palette.push(value);
                    palette.len() - 1
                })
            };
            values.iter().map(|value| position(*value)).collect()
        }
    };
    let entries = palette.iter().map(|value| entry(*value)).collect();
    let mut container = Compound::from([("palette".into(), Tag::List(entries))]);
    if palette.len() > 1 {
        let bits = bits(palette.len(), min_bits);
        container.insert(
            "data".into(),
            Tag::LongArray(pack(positions.into_iter(), bits)),
        );
    }
    Tag::Compound(container)
}

/// The number of bits for positions in a palette with more than one entry.
fn bits(entries: usize, min: usize) -> usize {
    let needed = usize::BITS - entries.saturating_sub(1).leading_zeros();
    (needed as usize).clamp(min, 32)
}

/// Puts as many values as fit into every number, starting with the lowest bits.
fn pack(values: impl Iterator<Item = usize>, bits: usize) -> Vec<i64> {
    let mut packed = Vec::new();
    let mut shift = 64;
    for value in values {
        if shift + bits > 64 {
            packed.push(0_u64);
            shift = 0;
        }
        if let Some(last) = packed.last_mut() {
            *last |= (value as u64) << shift;
        }
        shift += bits;
    }
    packed.into_iter().map(u64::cast_signed).collect()
}

fn unpack(data: &[i64], bits: usize) -> impl Iterator<Item = usize> + Clone {
    let mask = (1_u64 << bits) - 1;
    data.iter().flat_map(move |number| {
        let number = number.cast_unsigned();
        (0..64 / bits).map(move |index| (number >> (index * bits) & mask) as usize)
    })
}

fn int(nbt: &Compound, name: &'static str) -> Result<i32, ChunkError> {
    match nbt.get(name) {
        Some(Tag::Int(value)) => Ok(*value),
        _ => Err(ChunkError::Field(name)),
    }
}

fn plains() -> u16 {
    WORLDGEN_BIOME.id("minecraft:plains").unwrap_or(0)
}

/// Lists the first few names, so that a message stays readable.
pub(super) fn shorten(names: &[impl Display]) -> String {
    let shown: Vec<_> = names.iter().take(5).map(ToString::to_string).collect();
    let more = names.len() - shown.len();
    let rest = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    shown.join(", ") + &rest
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::worldgen::overworld::example_chunk;
    use crate::{Generator, LightKind};

    const POS: ChunkPos = ChunkPos { x: -3, z: 12 };

    fn read(nbt: Compound) -> Result<Option<Decoded>, ChunkError> {
        decode(nbt, POS, Dimension::OVERWORLD)
    }

    fn finished(decoded: Decoded) -> Arc<Chunk> {
        match decoded.stored {
            Stored::Finished(chunk) => chunk,
            Stored::Draft(draft) => panic!("{draft:?}"),
        }
    }

    fn assert_same_blocks(a: &Chunk, b: &Chunk) {
        assert_eq!(a.sections().len(), b.sections().len());
        for (a, b) in a.sections().iter().zip(b.sections()) {
            assert!(a.blocks().iter().eq(b.blocks().iter()));
            assert!(a.biomes().iter().eq(b.biomes().iter()));
            assert_eq!((a.non_air(), a.fluids()), (b.non_air(), b.fluids()));
        }
    }

    #[test]
    fn chunk_is_the_same_after_saving() {
        let mut chunk = example_chunk();
        chunk.other.insert("InhabitedTime".into(), Tag::Long(77));
        chunk.set_block(3, 200, 4, BlockState::named("minecraft:glowstone"));

        let nbt = encode(&chunk, POS, 5);
        let decoded = read(nbt).expect("valid").expect("finished");
        assert!(decoded.unknown.is_empty());
        let loaded = finished(decoded);

        assert_same_blocks(&chunk, &loaded);
        for map in HeightMap::ALL {
            assert_eq!(chunk.heights(map), loaded.heights(map));
        }
        assert_eq!(loaded.other.get("InhabitedTime"), Some(&Tag::Long(77)));
        assert_eq!(loaded.light(LightKind::Block, 3, 201, 4), Some(14));
    }

    #[test]
    fn block_entities_belong_to_their_blocks() {
        let mut chunk = Chunk::clone(&Generator::flat_chunk());
        let [sign, stone, chest] = ["oak_sign", "stone", "chest"]
            .map(|name| BlockState::parse(&format!("minecraft:{name}"), []).expect("a block"));
        chunk.set_block(3, 70, 4, sign);
        chunk.set_block(5, 70, 4, chest);
        chunk.set_block(6, 70, 4, chest);
        chunk.set_block(6, 70, 4, stone);
        let text = Compound::from([("front_text".into(), Tag::Int(1))]);
        let entity = chunk.block_entities.get_mut(&(3, 70, 4)).expect("a sign");
        entity.data = text;
        // Turning the sign keeps the text.
        let turned = sign.with("rotation", "4").expect("a rotation");
        chunk.set_block(3, 70, 4, turned);
        // From a mod, at another position and without a name.
        let strange = [
            ("id", "mod:box", 0),
            ("id", "minecraft:chest", 0),
            ("a", "b", POS.x * 16),
        ]
        .map(|(key, name, x)| {
            Tag::Compound(Compound::from([
                (key.into(), Tag::String(name.into())),
                ("x".into(), Tag::Int(x)),
                ("y".into(), Tag::Int(0)),
                ("z".into(), Tag::Int(POS.z * 16)),
            ]))
        });
        let strange = Tag::List(strange.into());
        chunk.other.insert("block_entities".into(), strange.clone());

        let nbt = encode(&chunk, POS, 0);
        let Some(Tag::List(saved)) = nbt.get("block_entities") else {
            panic!("no block entities");
        };
        assert_eq!(saved.len(), 5);
        let saved_sign = Tag::Compound(Compound::from([
            ("front_text".into(), Tag::Int(1)),
            ("id".into(), Tag::String("minecraft:sign".into())),
            ("x".into(), Tag::Int(-45)),
            ("y".into(), Tag::Int(70)),
            ("z".into(), Tag::Int(196)),
            ("keepPacked".into(), Tag::Byte(0)),
        ]));
        assert!(saved.contains(&saved_sign), "{saved:?}");

        let loaded = finished(read(nbt).expect("valid").expect("finished"));
        assert_eq!(loaded.block_entities, chunk.block_entities);
        let positions: Vec<_> = loaded.block_entities.keys().copied().collect();
        assert_eq!(positions, [(3, 70, 4), (5, 70, 4)]);
        assert_eq!(loaded.other.get("block_entities"), Some(&strange));
    }

    #[test]
    fn sections_with_many_different_blocks_are_saved() {
        let mut chunk = Chunk::clone(&Generator::flat_chunk());
        for index in 0..4096 {
            let block = BlockState::new(index as u16 * 8).expect("a state");
            chunk.set_block(index % 16, 64 + index / 256, index / 16 % 16, block);
        }

        let loaded = read(encode(&chunk, POS, 0))
            .expect("valid")
            .expect("finished");

        assert_same_blocks(&chunk, &finished(loaded));
    }

    #[test]
    fn unfinished_chunks_do_not_count() {
        let mut nbt = encode(&example_chunk(), POS, 0);
        nbt.insert("Status".into(), Tag::String("minecraft:noise".into()));
        assert!(read(nbt).expect("valid").is_none());
    }

    #[test]
    fn drafts_keep_what_is_needed_to_go_on() {
        let ground = [70, 40].map(|height| (0..256).map(|column| height + column % 7).collect());
        for is_decorated in [false, true] {
            let draft = Draft {
                chunk: Arc::new(example_chunk()),
                is_decorated,
                ground: Some(ground.clone()),
            };
            let nbt = encode_draft(&draft, POS, 0);
            let loaded = read(nbt).expect("valid").expect("a draft");
            let Stored::Draft(loaded) = loaded.stored else {
                panic!("the chunk is finished");
            };
            assert_same_blocks(&draft.chunk, &loaded.chunk);
            assert_eq!(loaded.is_decorated, is_decorated);
            assert_eq!(loaded.ground, draft.ground);
            for map in HeightMap::ALL {
                assert_eq!(draft.chunk.heights(map), loaded.chunk.heights(map));
            }
        }
    }

    #[test]
    fn unknown_blocks_become_air_and_are_listed() {
        let mut nbt = encode(&Generator::flat_chunk(), POS, 0);
        let Some(Tag::List(sections)) = nbt.get_mut("sections") else {
            panic!("no sections");
        };
        let Tag::Compound(lowest) = &mut sections[0] else {
            panic!("no section");
        };
        let palette = [
            Tag::String("mod:machine".into()),
            Tag::Compound(Compound::from([
                ("id".into(), Tag::String("minecraft:stone".into())),
                (
                    "properties".into(),
                    Tag::Compound(Compound::from([("a".into(), Tag::String("b".into()))])),
                ),
            ])),
        ];
        let data = Tag::LongArray(vec![0x1111_1111_1111_1111; 256]);
        let blocks = Compound::from([
            ("palette".into(), Tag::List(palette.into())),
            ("data".into(), data),
        ]);
        lowest.insert("block_states".into(), Tag::Compound(blocks));

        let loaded = read(nbt).expect("valid").expect("finished");

        assert_eq!(
            loaded.unknown,
            ["mod:machine", r#"minecraft:stone [("a", "b")]"#]
        );
        assert_eq!(finished(loaded).block(0, -64, 0), Some(BlockState::AIR));
    }

    #[test]
    fn wrong_content_is_rejected() {
        let good = encode(&example_chunk(), POS, 0);
        let with = |name: &str, tag: Tag| {
            let mut nbt = good.clone();
            nbt.insert(name.into(), tag);
            read(nbt).map(|_| ()).expect_err(name)
        };
        let section = |fields: &[(&str, Tag)]| {
            let fields = fields
                .iter()
                .map(|(name, tag)| ((*name).into(), tag.clone()))
                .collect();
            let blocks = ("block_states".into(), Tag::Compound(fields));
            Tag::List(vec![Tag::Compound(Compound::from([
                ("Y".into(), Tag::Byte(0)),
                blocks,
            ]))])
        };
        let two = Tag::List(vec![
            Tag::String("minecraft:stone".into()),
            Tag::String("minecraft:dirt".into()),
        ]);

        assert_eq!(
            with("DataVersion", Tag::Int(4000)),
            ChunkError::Version(4000)
        );
        assert_eq!(
            with("xPos", Tag::Int(0)),
            ChunkError::Position(ChunkPos { x: 0, z: 12 })
        );
        assert_eq!(with("zPos", Tag::Long(12)), ChunkError::Field("zPos"));
        assert_eq!(with("Status", Tag::Int(1)), ChunkError::Field("Status"));
        assert_eq!(with("sections", Tag::Int(1)), ChunkError::Field("sections"));
        assert_eq!(with("sections", section(&[])), ChunkError::Field("palette"));
        for (palette, data) in [
            (Tag::List(Vec::new()), vec![0; 256]),
            (Tag::List(vec![Tag::Int(1), Tag::Int(2)]), vec![0; 256]),
            (two.clone(), vec![0; 255]),
            (two.clone(), vec![0; 257]),
            // Position 2 in a palette with two entries.
            (two.clone(), vec![2; 256]),
        ] {
            let sections = section(&[("palette", palette), ("data", Tag::LongArray(data))]);
            assert_eq!(with("sections", sections), ChunkError::Palette);
        }
        assert_eq!(
            with("sections", section(&[("palette", two)])),
            ChunkError::Palette
        );
    }

    proptest! {
        #[test]
        fn packed_values_can_be_unpacked(
            values in prop::collection::vec(0..5000_usize, 0..300),
            bits in 13..20_usize,
        ) {
            let packed = pack(values.iter().copied(), bits);
            prop_assert_eq!(packed.len(), values.len().div_ceil(64 / bits));
            let unpacked: Vec<_> = unpack(&packed, bits).take(values.len()).collect();
            prop_assert_eq!(unpacked, values);
        }
    }
}
