//! Named groups of registry entries, e.g. all blocks that an axe mines.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::registries::{self, Registry};
use crate::{HEADER, Result, read};

#[derive(Debug, PartialEq)]
pub struct Tag {
    pub name: String,
    /// Numeric IDs of the entries.
    pub entries: Vec<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TagFile {
    values: Vec<String>,
}

/// The names of tags and what their files list.
type Files = BTreeMap<String, Vec<String>>;

/// Lists the tags of a registry in the data pack, sorted by name.
///
/// A tag can contain other tags. Like in vanilla, their entries take their place
/// and only the first occurrence of an entry counts.
pub fn list(data: &Path, registry: &Registry) -> Result<Vec<Tag>> {
    let dir = data
        .join("minecraft/tags")
        .join(registries::path(&registry.name)?);
    let mut files = Files::new();
    if dir.exists() {
        read_files(&dir, "minecraft:", &mut files)?;
    }
    files
        .keys()
        .map(|name| {
            let mut entries = Vec::new();
            add_entries(name, &files, registry, &mut entries)?;
            let name = name.clone();
            Ok(Tag { name, entries })
        })
        .collect()
}

fn read_files(dir: &Path, prefix: &str, files: &mut Files) -> Result<()> {
    for file in fs::read_dir(dir)? {
        let path = file?.path();
        let unexpected = || format!("unexpected file {}", path.display());
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(unexpected)?;
        if path.is_dir() {
            read_files(&path, &format!("{prefix}{name}/"), files)?;
        } else {
            let name = name.strip_suffix(".json").ok_or_else(unexpected)?;
            let TagFile { values } = serde_json::from_slice(&read(&path)?)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            files.insert(format!("{prefix}{name}"), values);
        }
    }
    Ok(())
}

fn add_entries(
    tag: &str,
    files: &Files,
    registry: &Registry,
    entries: &mut Vec<usize>,
) -> Result<()> {
    let unknown = |name| format!("{name} does not exist in {}", registry.name);
    for value in files.get(tag).ok_or_else(|| unknown(tag))? {
        if let Some(nested) = value.strip_prefix('#') {
            add_entries(nested, files, registry, entries)?;
        } else {
            let id = registry
                .entries
                .iter()
                .position(|entry| entry == value)
                .ok_or_else(|| unknown(value))?;
            if !entries.contains(&id) {
                entries.push(id);
            }
        }
    }
    Ok(())
}

/// Returns the Rust code of the tags of every registry that has any.
pub fn render(registries: &[(&str, Vec<Tag>)]) -> String {
    let mut count = 0;
    let mut all = String::new();
    for (registry, tags) in registries.iter().filter(|(_, tags)| !tags.is_empty()) {
        count += 1;
        all += &format!("    RegistryTags {{\n        registry: {registry:?},\n        tags: &[\n");
        for Tag { name, entries } in tags {
            all += &format!("            Tag {{ name: {name:?}, entries: &{entries:?} }},\n");
        }
        all += "        ],\n    },\n";
    }
    format!(
        "{HEADER}\nuse crate::{{RegistryTags, Tag}};\n\n\
         pub static ALL: [RegistryTags; {count}] = [\n{all}];\n"
    )
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::path::PathBuf;
    use std::{env, fs};

    use super::*;

    /// A data pack in a temporary directory.
    struct Data(PathBuf);

    impl Data {
        fn new(test: &str, files: &[(&str, &str)]) -> Self {
            let data = env::temp_dir().join(format!(
                "waterlemon-data-generator-{test}-{}",
                std::process::id()
            ));
            for (file, json) in files {
                let path = data.join("minecraft/tags").join(file);
                fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
                fs::write(path, json).expect("a file");
            }
            Self(data)
        }
    }

    impl Drop for Data {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn blocks() -> Registry {
        Registry {
            name: "minecraft:block".into(),
            entries: ["minecraft:stone", "minecraft:dirt", "minecraft:log"]
                .map(Into::into)
                .into(),
        }
    }

    fn tag(name: &str, entries: &[usize]) -> Tag {
        Tag {
            name: name.into(),
            entries: entries.into(),
        }
    }

    #[test]
    fn tags_inside_of_tags_are_replaced_with_their_entries() {
        let data = Data::new(
            "nested",
            &[
                (
                    "block/mineable/axe.json",
                    r##"{ "values": ["minecraft:log", "#minecraft:soft", "minecraft:stone"] }"##,
                ),
                (
                    "block/soft.json",
                    r#"{ "values": ["minecraft:dirt", "minecraft:log"] }"#,
                ),
                ("block/empty.json", r#"{ "values": [] }"#),
                ("item/axes.json", r#"{ "values": ["minecraft:axe"] }"#),
            ],
        );

        assert_eq!(
            list(&data.0, &blocks()).expect("valid tags"),
            [
                tag("minecraft:empty", &[]),
                tag("minecraft:mineable/axe", &[2, 1, 0]),
                tag("minecraft:soft", &[1, 2]),
            ]
        );
    }

    #[test]
    fn a_registry_without_a_directory_has_no_tags() {
        let data = Data::new("missing", &[("item/axes.json", r#"{ "values": [] }"#)]);

        assert_eq!(list(&data.0, &blocks()).expect("no tags"), []);
    }

    #[test]
    fn unexpected_content_is_rejected() {
        for (name, file, json) in [
            ("entry", "a.json", r#"{ "values": ["minecraft:missing"] }"#),
            ("tag", "a.json", r##"{ "values": ["#minecraft:missing"] }"##),
            ("field", "a.json", r#"{ "values": [], "replace": true }"#),
            (
                "optional",
                "a.json",
                r#"{ "values": [{ "id": "minecraft:dirt" }] }"#,
            ),
            ("file", "notes.txt", ""),
        ] {
            let data = Data::new(name, &[(&format!("block/{file}"), json)]);

            assert!(list(&data.0, &blocks()).is_err(), "{name}");
        }
    }

    #[test]
    fn code_lists_only_registries_with_tags() {
        let code = render(&[
            (
                "minecraft:block",
                vec![tag("minecraft:a", &[2, 0]), tag("minecraft:b", &[])],
            ),
            ("minecraft:item", vec![]),
        ]);

        assert_eq!(
            code.strip_prefix(crate::HEADER).expect("the header"),
            r#"
use crate::{RegistryTags, Tag};

pub static ALL: [RegistryTags; 1] = [
    RegistryTags {
        registry: "minecraft:block",
        tags: &[
            Tag { name: "minecraft:a", entries: &[2, 0] },
            Tag { name: "minecraft:b", entries: &[] },
        ],
    },
];
"#
        );
    }
}
