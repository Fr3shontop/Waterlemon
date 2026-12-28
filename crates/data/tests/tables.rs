//! Checks the generated tables. The expected numbers come from the official
//! 26.3 reports.
#![allow(clippy::expect_used)]

use std::collections::HashSet;

use waterlemon_data::{BLOCKS, Registry, TAGS, registries, synchronized};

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
