//! Checks the generated tables. The expected numbers come from the official
//! 26.3 reports.
#![allow(clippy::expect_used)]

use std::collections::HashSet;

use waterlemon_data::registries::{BLOCK, ITEM};
use waterlemon_data::{
    Aabb, BLOCKS, EquipmentSlot, ITEM_FACTS, Registry, STATE_COUNT, Situation, TAGS, Tilt,
    block_drops, block_facts, block_of, item_facts, registries, state_facts, synchronized,
};

#[test]
fn tables_are_complete() {
    let count = |registries: &[&Registry]| {
        let entries: usize = registries
            .iter()
            .map(|registry| registry.entries.len())
            .sum();
        (registries.len(), entries)
    };

    assert_eq!(count(&registries::ALL), (95, 7053));
    assert_eq!(count(&synchronized::ALL), (32, 432));
}

#[test]
fn names_are_valid_and_unique() {
    let mut registries = HashSet::new();
    for Registry { name, entries } in registries::ALL.into_iter().chain(synchronized::ALL) {
        assert!(is_identifier(name) && registries.insert(name), "{name}");
        let mut unique = HashSet::new();
        for entry in *entries {
            assert!(
                is_identifier(entry) && unique.insert(entry),
                "{entry} in {name}"
            );
        }
    }
}

/// Checks the characters that vanilla allows in `namespace:path`.
fn is_identifier(name: &str) -> bool {
    let is_valid = |part: &str, symbols: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || symbols.contains(c))
    };
    name.split_once(':')
        .is_some_and(|(namespace, path)| is_valid(namespace, "_.-") && is_valid(path, "_.-/"))
}

#[test]
fn blocks_have_the_ids_of_their_registry() {
    let names = BLOCKS.iter().map(|block| block.name);

    assert!(names.eq(registries::BLOCK.entries.iter().copied()));
}

#[test]
fn every_state_id_belongs_to_one_block() {
    let mut next = 0;
    for block in &BLOCKS {
        let count: usize = block
            .properties
            .iter()
            .map(|property| property.values.len())
            .product();
        let states = next..next + count;
        assert_eq!(
            usize::from(block.first_state),
            states.start,
            "{}",
            block.name
        );
        assert!(
            states.contains(&block.default_state.into()),
            "{}",
            block.name
        );
        next = states.end;
    }
    assert_eq!(next, 35_723);
}

#[test]
fn properties_are_sorted_and_have_different_values() {
    for block in &BLOCKS {
        assert!(
            block.properties.is_sorted_by(|a, b| a.name < b.name),
            "{}",
            block.name
        );
        for property in block.properties {
            let unique: HashSet<_> = property.values.iter().collect();
            assert_eq!(
                unique.len(),
                property.values.len(),
                "{} of {}",
                property.name,
                block.name
            );
        }
    }
}

#[test]
fn ids_match_the_official_reports() {
    for (registry, entry, id) in [
        (&registries::ITEM, "minecraft:diamond_sword", 1050),
        (&registries::ENTITY_TYPE, "minecraft:player", 159),
        (
            &registries::SOUND_EVENT,
            "minecraft:block.stone.break",
            1600,
        ),
        (&synchronized::WORLDGEN_BIOME, "minecraft:plains", 41),
        (&synchronized::DIMENSION_TYPE, "minecraft:the_nether", 3),
    ] {
        assert_eq!(registry.id(entry), Some(id), "{entry}");
    }
    assert_eq!(registries::ITEM.id("minecraft:missing"), None);

    for (name, first_state, default_state) in [
        ("minecraft:air", 0, 0),
        ("minecraft:grass_block", 8, 9),
        ("minecraft:oak_log", 139, 140),
        ("minecraft:chest", 5543, 5544),
        ("minecraft:firefly_bush", 35_722, 35_722),
    ] {
        let id = registries::BLOCK.id(name).expect("a block");
        let block = &BLOCKS[usize::from(id)];
        assert_eq!(
            (block.first_state, block.default_state),
            (first_state, default_state),
            "{name}"
        );
    }
}

#[test]
fn tags_list_different_entries_of_their_registry() {
    let mut count = 0;
    for tags in &TAGS {
        let registry = registries::ALL
            .into_iter()
            .chain(synchronized::ALL)
            .find(|registry| registry.name == tags.registry)
            .expect("a known registry");
        assert!(tags.tags.is_sorted_by(|a, b| a.name < b.name));
        for tag in tags.tags {
            let entries: HashSet<_> = tag.entries.iter().collect();
            assert_eq!(entries.len(), tag.entries.len(), "{}", tag.name);
            assert!(
                entries
                    .iter()
                    .all(|id| usize::from(**id) < registry.entries.len())
            );
            count += 1;
        }
    }
    assert_eq!((TAGS.len(), count), (15, 773));
}

#[test]
fn facts_describe_the_right_blocks() {
    let facts = |name: &str| {
        let id = BLOCKS
            .iter()
            .position(|block| block.name == name)
            .expect("a block of 26.3");
        let block = block_facts(id as u16).expect("facts of every block");
        let state = state_facts(BLOCKS[id].default_state).expect("facts of every state");
        (block, state)
    };

    let (block, state) = facts("minecraft:stone");
    assert_eq!((block.hardness, block.needs_tool), (1.5, true));
    assert_eq!(state.collision, [Aabb::new([0.0; 3], [1.0; 3])]);
    assert_eq!((state.light_dampening, state.sturdy_faces), (15, 0b11_1111));
    assert!(state.motion_blocking && state.suffocates && !state.is_air);
    assert!(state.is_solid);

    let (_, state) = facts("minecraft:air");
    assert!(state.is_air && state.is_replaceable && state.collision.is_empty());
    let (block, state) = facts("minecraft:water");
    assert_eq!((state.water, state.lava, state.light_dampening), (8, 0, 1));
    assert_eq!(block.item, 0);
    let (_, state) = facts("minecraft:oak_leaves");
    assert!(state.motion_blocking && !state.motion_blocking_no_leaves);
    let (_, state) = facts("minecraft:torch");
    assert_eq!(state.light_emission, 14);
    // The lower half: light cannot pass its bottom.
    let (_, state) = facts("minecraft:oak_slab");
    assert_eq!(state.dark_faces, 0b1);
    // All sides are covered up to the middle, starting with the lowest row.
    let faces = state.partial_faces.expect("partially covered sides");
    let side = std::array::from_fn(|row| if row < 8 { u16::MAX } else { 0 });
    assert_eq!(faces[1], [0; 16]);
    assert_eq!(faces[2..], [side; 4]);
    assert_eq!(state.collision, [Aabb::new([0.0; 3], [1.0, 0.5, 1.0])]);
    let (block, _) = facts("minecraft:bedrock");
    assert!(block.hardness < 0.0);
    let (block, _) = facts("minecraft:chest");
    assert!(block.entity_type.is_some());
}

#[test]
fn every_state_belongs_to_a_block() {
    for (id, block) in BLOCKS.iter().enumerate() {
        assert_eq!(block_of(block.first_state), Some(id as u16));
        assert_eq!(block_of(block.default_state), Some(id as u16));
    }
    assert_eq!(block_of(STATE_COUNT - 1), Some(BLOCKS.len() as u16 - 1));
    assert_eq!(block_of(STATE_COUNT), None);
    assert!(state_facts(STATE_COUNT - 1).is_some());
    assert!(state_facts(STATE_COUNT).is_none());
}

fn item(name: &str) -> u16 {
    ITEM.id(name).expect("an item")
}

fn block(name: &str) -> u16 {
    BLOCK.id(name).expect("a block")
}

#[test]
fn item_facts_describe_the_right_items() {
    let facts = |name| item_facts(item(name)).expect("facts of every item");
    let stone = facts("minecraft:stone");
    assert_eq!(stone.max_count, 64);
    assert_eq!(stone.block, Some(block("minecraft:stone")));
    let seeds = facts("minecraft:wheat_seeds");
    assert_eq!(seeds.block, Some(block("minecraft:wheat")));
    // Its block entity has another block for walls.
    let torch = facts("minecraft:torch");
    assert_eq!(torch.block, Some(block("minecraft:torch")));
    assert_eq!(facts("minecraft:apple").block, None);

    let helmet = facts("minecraft:iron_helmet");
    assert_eq!(helmet.slot, Some(EquipmentSlot::Head));
    let shield = item_facts(item("minecraft:shield")).expect("facts");
    assert_eq!(shield.slot, Some(EquipmentSlot::OffHand));
    assert_eq!((helmet.armor, helmet.max_damage), (2.0, 165));

    let pickaxe = facts("minecraft:iron_pickaxe");
    let tool = pickaxe.tool.as_ref().expect("a tool");
    let [stone, dirt, obsidian] =
        ["stone", "dirt", "obsidian"].map(|name| block(&format!("minecraft:{name}")));
    assert_eq!([stone, dirt].map(|block| tool.speed(block)), [6.0, 1.0]);
    let is_correct = [stone, dirt, obsidian].map(|block| tool.is_correct(block));
    assert_eq!(is_correct, [true, false, false]);
    assert_eq!(facts("minecraft:iron_sword").attack_damage, 5.0);
}

#[test]
fn blocks_have_their_drops() {
    let only = |name| {
        let [pool] = block_drops(block(name)) else {
            panic!("{name} has one pool");
        };
        pool.iter().map(|drop| drop.item).collect::<Vec<_>>()
    };
    let stone = ["minecraft:stone", "minecraft:cobblestone"].map(item);
    assert_eq!(only("minecraft:stone"), stone);
    // Not a block with a table of its own.
    assert_eq!(only("minecraft:wall_torch"), [item("minecraft:torch")]);
    assert!(block_drops(block("minecraft:bedrock")).is_empty());
}

#[test]
fn blocks_know_the_neighbors_they_need() {
    let default = |name: &str| BLOCKS[usize::from(block(name))].default_state;
    let supports = |name: &str| state_facts(default(name)).expect("facts").supports;
    assert!(supports("minecraft:stone").is_none());

    let [stone, dirt, air, glass] =
        ["stone", "dirt", "air", "glass"].map(|name| default(&format!("minecraft:{name}")));
    let below = |name| {
        let supports = supports(name).expect("a block that needs support");
        assert!((1..6).all(|side| !supports.contains(side, stone)));
        [stone, dirt, air, glass].map(|state| supports.contains(0, state))
    };
    assert_eq!(below("minecraft:torch"), [true, true, false, true]);
    assert_eq!(below("minecraft:poppy"), [false, true, false, false]);

    // It hangs on the block in the south and looks to the north.
    let wall_torch = supports("minecraft:wall_torch").expect("needs support");
    let sides: [_; 6] = std::array::from_fn(|side| wall_torch.contains(side, stone));
    assert_eq!(sides, [false, false, false, true, false, false]);

    let fence = block_facts(block("minecraft:oak_fence")).expect("facts");
    let connections = fence.connections.expect("a fence");
    let birch = default("minecraft:birch_fence");
    let nether = default("minecraft:nether_brick_fence");
    let sides = [stone, birch, nether, air].map(|state| connections.contains(2, state));
    assert_eq!(sides, [true, true, false, false]);
    assert!(block_facts(block("minecraft:sand")).expect("facts").falls);
}

#[test]
fn items_place_the_right_state() {
    let place = |name: &str, side, turn, tilt, is_upper_half| {
        let situation = Situation {
            side,
            turn,
            tilt,
            is_upper_half,
            replaces_clicked: false,
        };
        let facts = item_facts(item(&format!("minecraft:{name}"))).expect("facts");
        let state = facts.placed_state(situation)?;
        let block = &BLOCKS[usize::from(block_of(state).expect("a block"))];
        Some((block.name, state - block.first_state))
    };
    let state = |name: &str, properties: &str| {
        let block = &BLOCKS[usize::from(block(&format!("minecraft:{name}")))];
        let mut position = 0;
        for property in block.properties {
            let start = properties.find(property.name).expect("a value");
            let value = &properties[start + property.name.len() + 1..];
            let value = value.split(',').next();
            let index = property.values.iter().position(|v| Some(*v) == value);
            position = position * property.values.len() + index.expect("a known value");
        }
        Some((block.name, position as u16))
    };
    const TOP: usize = 1;
    const NORTH: usize = 2;
    let level = Tilt::SlightlyDown;

    // Looking to the west.
    let stairs = |half: &str| {
        let properties = format!("facing=west,half={half},shape=straight,waterlogged=false");
        state("oak_stairs", &properties)
    };
    assert_eq!(place("oak_stairs", TOP, 1, level, true), stairs("bottom"));
    assert_eq!(place("oak_stairs", NORTH, 1, level, true), stairs("top"));
    assert_eq!(place("oak_stairs", 0, 1, level, false), stairs("top"));

    assert_eq!(place("torch", TOP, 0, level, false), state("torch", ""));
    let wall_torch = state("wall_torch", "facing=north");
    assert_eq!(place("torch", NORTH, 0, level, false), wall_torch);

    let piston = |facing: &str| state("piston", &format!("facing={facing},extended=false"));
    assert_eq!(place("piston", TOP, 3, level, false), piston("west"));
    assert_eq!(place("piston", TOP, 3, Tilt::Up, false), piston("down"));
    assert_eq!(place("piston", TOP, 3, Tilt::Down, false), piston("up"));

    // There is no place for the upper half of a door below a block.
    assert_eq!(place("oak_door", 0, 0, level, false), None);
    assert_eq!(place("stone", 0, 0, level, false), state("stone", ""));
    assert_eq!(place("stick", 0, 0, level, false), None);
    assert_eq!(place("stick", 6, 0, level, false), None);

    let tries_all = |name| item_facts(item(name)).expect("facts").tries_all_sides;
    assert!(tries_all("minecraft:torch") && tries_all("minecraft:lever"));
    assert!(!tries_all("minecraft:amethyst_cluster") && !tries_all("minecraft:oak_log"));

    let sounds = |name| block_facts(block(name)).expect("facts").open_sounds;
    assert!(sounds("minecraft:oak_door").is_some());
    assert!(sounds("minecraft:iron_door").is_none());
    assert!(sounds("minecraft:stone").is_none());
}

#[test]
fn seagrass_needs_ground_like_other_plants() {
    let block_state = |name: &str| BLOCKS[usize::from(block(name))].default_state;
    for name in ["minecraft:seagrass", "minecraft:tall_seagrass"] {
        let facts = state_facts(block_state(name)).expect("facts");
        let supports = facts.supports.expect("supports");
        assert!(
            supports.contains(0, block_state("minecraft:sand")),
            "{name}"
        );
        assert!(!supports.contains(0, block_state("minecraft:magma_block")));
        assert!(!supports.contains(0, 0));
    }
}

#[test]
fn trapdoors_turn_to_the_player_when_they_replace_grass() {
    let facts = item_facts(item("minecraft:oak_trapdoor")).expect("facts");
    let place = |replaces_clicked| {
        let state = facts.placed_state(Situation {
            side: 2,
            turn: 1,
            tilt: Tilt::SlightlyDown,
            is_upper_half: false,
            replaces_clicked,
        });
        state.expect("a state") - BLOCKS[usize::from(block("minecraft:oak_trapdoor"))].first_state
    };
    // facing, half, open, powered, waterlogged: north and bottom, east and top
    assert_eq!((place(false), place(true)), (15, 48 + 7));
}

#[test]
fn some_blocks_cannot_be_next_to_others() {
    let state = |name: &str| BLOCKS[usize::from(block(name))].default_state;
    let conflicts = |name: &str| state_facts(state(name)).expect("facts").conflicts;
    let cactus = conflicts("minecraft:cactus").expect("conflicts");
    let (stone, lava) = (state("minecraft:stone"), state("minecraft:lava"));
    for side in 2..6 {
        assert!(cactus.contains(side, stone) && cactus.contains(side, lava));
        assert!(!cactus.contains(side, 0) && !cactus.contains(side, state("minecraft:torch")));
    }
    assert!(!cactus.contains(1, stone));
    let farmland = conflicts("minecraft:farmland").expect("conflicts");
    assert!(farmland.contains(1, stone) && !farmland.contains(1, state("minecraft:wheat")));
    assert!(!farmland.contains(0, stone) && !farmland.contains(2, stone));
    assert!(conflicts("minecraft:stone").is_none() && conflicts("minecraft:torch").is_none());
}

#[test]
fn some_blocks_need_a_dry_place_and_some_give_way() {
    let is_dry = |name: &str| item_facts(item(name)).expect("facts").needs_dry_place;
    assert!(is_dry("minecraft:bamboo") && is_dry("minecraft:lily_pad"));
    assert!(!is_dry("minecraft:stone") && !is_dry("minecraft:seagrass"));
    let gives_way = |id: u16| state_facts(id).expect("facts").gives_way;
    let snow = &BLOCKS[usize::from(block("minecraft:snow"))];
    assert!(gives_way(snow.first_state) && !gives_way(snow.first_state + 1));
    assert!(gives_way(0) && !gives_way(1));
}

/// Every item places a state of its own blocks in all situations.
#[test]
fn placed_states_belong_to_the_item() {
    for facts in &ITEM_FACTS {
        for index in 0..384_usize {
            let tilts = [Tilt::Up, Tilt::SlightlyUp, Tilt::SlightlyDown, Tilt::Down];
            let state = facts.placed_state(Situation {
                side: index / 32 % 6,
                turn: index / 8 % 4,
                tilt: tilts[index / 2 % 4],
                is_upper_half: index % 2 == 1,
                replaces_clicked: index >= 192,
            });
            if let Some(state) = state {
                let block = block_of(state);
                assert!(block.is_some());
                assert!(block == facts.block || block == facts.other_block);
            }
        }
    }
}
