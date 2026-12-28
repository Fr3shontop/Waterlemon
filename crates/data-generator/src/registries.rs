//! Lists of game elements with numeric IDs.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::{HEADER, Result};

#[derive(Debug, PartialEq)]
pub struct Registry {
    pub name: String,
    /// The position of an entry is its numeric ID.
    pub entries: Vec<String>,
}

/// The registries that vanilla sends to clients, in this order.
///
/// The reports do not contain this list. It comes from
/// `RegistryDataLoader.SYNCHRONIZED_REGISTRIES` in the official 26.3 classes.
pub const SYNCHRONIZED: [&str; 32] = [
    "minecraft:worldgen/biome",
    "minecraft:chat_type",
    "minecraft:trim_pattern",
    "minecraft:trim_material",
    "minecraft:wolf_variant",
    "minecraft:wolf_sound_variant",
    "minecraft:pig_variant",
    "minecraft:pig_sound_variant",
    "minecraft:frog_variant",
    "minecraft:cat_variant",
    "minecraft:cat_sound_variant",
    "minecraft:cow_sound_variant",
    "minecraft:cow_variant",
    "minecraft:chicken_sound_variant",
    "minecraft:chicken_variant",
    "minecraft:zombie_nautilus_variant",
    "minecraft:painting_variant",
    "minecraft:sulfur_cube_archetype",
    "minecraft:dimension_type",
    "minecraft:damage_type",
    "minecraft:banner_pattern",
    "minecraft:enchantment",
    "minecraft:jukebox_song",
    "minecraft:instrument",
    "minecraft:test_environment",
    "minecraft:test_instance",
    "minecraft:dialog",
    "minecraft:world_clock",
    "minecraft:timeline",
    "minecraft:decorated_pot_pattern",
    "minecraft:block_transformer",
    "minecraft:worldgen/block_state_provider",
];

#[derive(Deserialize)]
struct RegistryReport {
    entries: BTreeMap<String, EntryReport>,
}

#[derive(Deserialize)]
struct EntryReport {
    protocol_id: usize,
}

/// Reads `registries.json`.
pub fn parse(json: &[u8]) -> Result<Vec<Registry>> {
    let report: BTreeMap<String, RegistryReport> = serde_json::from_slice(json)?;
    report
        .into_iter()
        .map(|(name, RegistryReport { entries })| {
            let mut entries: Vec<_> = entries.into_iter().collect();
            entries.sort_by_key(|(_, entry)| entry.protocol_id);
            if !(0..entries.len()).eq(entries.iter().map(|(_, entry)| entry.protocol_id)) {
                return Err(format!("{name}: the IDs have gaps or repeat").into());
            }
            let entries = entries.into_iter().map(|(name, _)| name).collect();
            Ok(Registry { name, entries })
        })
        .collect()
}

/// Lists the entries of a registry that is a directory of the data pack.
///
/// The IDs are not in the reports: vanilla sorts the entries by name.
pub fn list(data: &Path, name: &str) -> Result<Registry> {
    let dir = data.join("minecraft").join(path(name)?);
    let files =
        fs::read_dir(&dir).map_err(|error| format!("cannot read {}: {error}", dir.display()))?;
    let mut entries = Vec::new();
    for file in files {
        let file = file?.path();
        let entry = file
            .file_name()
            .and_then(|name| name.to_str()?.strip_suffix(".json"))
            .ok_or_else(|| format!("unexpected file {}", file.display()))?;
        entries.push(format!("minecraft:{entry}"));
    }
    entries.sort();
    Ok(Registry {
        name: name.into(),
        entries,
    })
}

/// Returns the Rust code of the registries.
pub fn render(registries: &[Registry]) -> Result<String> {
    let mut code = format!("{HEADER}\nuse crate::Registry;\n");
    let mut all = String::new();
    for Registry { name, entries } in registries {
        let constant = path(name)?.replace('/', "_").to_uppercase();
        code += &format!(
            "\npub static {constant}: Registry = Registry {{\n    name: {name:?},\n    entries: &[\n"
        );
        for entry in entries {
            code += &format!("        {entry:?},\n");
        }
        code += "    ],\n};\n";
        all += &format!("    &{constant},\n");
    }
    let count = registries.len();
    code += &format!(
        "\n/// Every registry of this module.\npub static ALL: [&Registry; {count}] = [\n{all}];\n"
    );
    Ok(code)
}

/// The directory of a registry in the data pack.
pub fn path(name: &str) -> Result<&str> {
    name.strip_prefix("minecraft:")
        .ok_or_else(|| format!("{name} is not a vanilla registry").into())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::env;

    use super::*;

    fn registry(name: &str, entries: &[&str]) -> Registry {
        Registry {
            name: name.into(),
            entries: entries.iter().copied().map(Into::into).collect(),
        }
    }

    #[test]
    fn entries_are_ordered_by_id() {
        let json = br#"{
            "minecraft:b": { "protocol_id": 4, "entries": {} },
            "minecraft:a": { "protocol_id": 7, "default": "minecraft:y", "entries": {
                "minecraft:x": { "protocol_id": 1 }, "minecraft:y": { "protocol_id": 0 }
            } }
        }"#;

        assert_eq!(
            parse(json).expect("a valid report"),
            [
                registry("minecraft:a", &["minecraft:y", "minecraft:x"]),
                registry("minecraft:b", &[])
            ]
        );
    }

    #[test]
    fn ids_that_are_not_positions_are_rejected() {
        for ids in [[0, 2], [1, 2], [0, 0]] {
            let [x, y] = ids;
            let json = format!(
                r#"{{ "minecraft:a": {{ "entries": {{
                    "minecraft:x": {{ "protocol_id": {x} }}, "minecraft:y": {{ "protocol_id": {y} }}
                }} }} }}"#
            );
            let error = parse(json.as_bytes())
                .expect_err("unusable IDs")
                .to_string();
            assert!(error.contains("minecraft:a"), "{ids:?}: {error}");
        }
    }

    #[test]
    fn files_are_entries_in_alphabetical_order() {
        let data =
            env::temp_dir().join(format!("waterlemon-data-generator-{}", std::process::id()));
        let dir = data.join("minecraft/worldgen/biome");
        fs::create_dir_all(&dir).expect("a directory");
        for file in ["plains.json", "beach.json", "old_growth.json"] {
            fs::write(dir.join(file), "{}").expect("a file");
        }

        let biomes = list(&data, "minecraft:worldgen/biome").expect("valid files");
        assert_eq!(
            biomes,
            registry(
                "minecraft:worldgen/biome",
                &[
                    "minecraft:beach",
                    "minecraft:old_growth",
                    "minecraft:plains"
                ]
            )
        );

        fs::write(dir.join("notes.txt"), "").expect("a file");
        assert!(
            list(&data, "minecraft:worldgen/biome").is_err(),
            "an unknown file"
        );
        assert!(list(&data, "minecraft:missing").is_err(), "no directory");
        fs::remove_dir_all(data).expect("the directory exists");
    }

    #[test]
    fn code_has_a_static_for_every_registry() {
        let code = render(&[
            registry("minecraft:item", &["minecraft:air", "minecraft:stone"]),
            registry("minecraft:worldgen/biome", &[]),
        ])
        .expect("valid names");

        assert_eq!(
            code.strip_prefix(crate::HEADER).expect("the header"),
            r#"
use crate::Registry;

pub static ITEM: Registry = Registry {
    name: "minecraft:item",
    entries: &[
        "minecraft:air",
        "minecraft:stone",
    ],
};

pub static WORLDGEN_BIOME: Registry = Registry {
    name: "minecraft:worldgen/biome",
    entries: &[
    ],
};

/// Every registry of this module.
pub static ALL: [&Registry; 2] = [
    &ITEM,
    &WORLDGEN_BIOME,
];
"#
        );
        assert!(render(&[registry("other:item", &[])]).is_err());
    }
}
