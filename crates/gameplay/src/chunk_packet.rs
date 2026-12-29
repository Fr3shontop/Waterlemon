//! What clients get to see of a chunk.

use std::sync::Arc;

use waterlemon_common::ChunkPos;
use waterlemon_data::registries::BLOCK_ENTITY_TYPE;
use waterlemon_nbt::Compound;
use waterlemon_protocol::play::Clientbound;
use waterlemon_protocol::{EncodeError, chunk};
use waterlemon_world::{BlockEntity, COLUMNS, Chunk, HeightMap, Light, Palette};

use crate::player::encode;

/// Encodes the packet with a whole chunk.
pub fn encode_chunk(position: ChunkPos, chunk: &Chunk) -> Result<Vec<u8>, EncodeError> {
    let sections = sections(chunk);
    let heights: [&[u16; COLUMNS]; 3] = [
        HeightMap::Surface,
        HeightMap::MotionBlocking,
        HeightMap::MotionBlockingNoLeaves,
    ]
    .map(|map| chunk.heights(map));
    let block_entities = chunk.block_entities().iter();
    let block_entities: Vec<_> = block_entities
        .map(|((x, y, z), entity)| chunk::BlockEntity {
            x: *x as u8,
            y: *y as i16,
            z: *z as u8,
            kind: entity.kind,
            data: visible_data(entity),
        })
        .collect();
    let chunk = &chunk::Chunk {
        sections: &sections,
        heights,
        block_entities: &block_entities,
    };
    Clientbound::Chunk { position, chunk }.encode()
}

/// Encodes the packet with the light of a chunk that the client already has.
pub fn encode_light(position: ChunkPos, chunk: &Chunk) -> Option<Arc<[u8]>> {
    let sections = &sections(chunk);
    encode(&Clientbound::Light { position, sections })
}

fn sections(chunk: &Chunk) -> Vec<chunk::Section<'_>> {
    fn values<const N: usize>(values: &Palette<N>) -> chunk::Values<'_, N> {
        match values {
            Palette::One(value) => chunk::Values::One(*value),
            Palette::Few { palette, indices } => chunk::Values::Few { palette, indices },
            Palette::Many(values) => chunk::Values::Many(values),
        }
    }
    fn light(light: &Light) -> chunk::Light<'_> {
        match light {
            Light::Uniform(level) => chunk::Light::Uniform(*level),
            Light::Each(levels) => chunk::Light::Each(levels),
        }
    }
    let sections = chunk.sections().iter();
    let sections = sections.map(|section| chunk::Section {
        blocks: values(section.blocks()),
        biomes: values(section.biomes()),
        non_air: section.non_air(),
        fluids: section.fluids(),
        sky_light: light(section.sky_light()),
        block_light: light(section.block_light()),
    });
    sections.collect()
}

/// The part of the data that vanilla shows to clients. Most kinds keep all of it
/// secret, e.g. what is in a chest.
fn visible_data(entity: &BlockEntity) -> Compound {
    let kind = BLOCK_ENTITY_TYPE.entries.get(usize::from(entity.kind));
    let is_visible = |name: &str| match kind.copied().unwrap_or_default() {
        "minecraft:banner"
        | "minecraft:beacon"
        | "minecraft:conduit"
        | "minecraft:creaking_heart"
        | "minecraft:decorated_pot"
        | "minecraft:end_gateway"
        | "minecraft:hanging_sign"
        | "minecraft:sign"
        | "minecraft:skull" => name != "components",
        "minecraft:mob_spawner" => name != "components" && name != "SpawnPotentials",
        "minecraft:campfire" => name == "Items",
        "minecraft:shelf" => name == "Items" || name == "align_items_to_bottom",
        "minecraft:vault" => name == "shared_data",
        _ => false,
    };
    let data = entity.data.iter().filter(|(name, _)| is_visible(name));
    data.map(|(name, tag)| (name.clone(), tag.clone()))
        .collect()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use waterlemon_nbt::Tag;

    use super::*;

    #[test]
    fn clients_do_not_see_what_is_inside_of_blocks() {
        let visible = |kind: &str, names: &[&str]| {
            let data = names.iter().map(|name| ((*name).into(), Tag::Int(1)));
            let entity = BlockEntity {
                kind: BLOCK_ENTITY_TYPE.id(kind).expect("a kind"),
                data: data.collect(),
            };
            visible_data(&entity).into_keys().collect::<Vec<_>>()
        };
        assert!(visible("minecraft:chest", &["Items", "lock", "LootTable"]).is_empty());
        assert!(visible("minecraft:command_block", &["Command"]).is_empty());
        let names = ["front_text", "components"];
        assert_eq!(visible("minecraft:sign", &names), ["front_text"]);
        let names = ["Items", "CookingTimes"];
        assert_eq!(visible("minecraft:campfire", &names), ["Items"]);
        let names = ["SpawnData", "SpawnPotentials"];
        assert_eq!(visible("minecraft:mob_spawner", &names), ["SpawnData"]);
    }
}
