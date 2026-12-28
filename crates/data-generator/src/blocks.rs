//! Blocks and the numbering of their states.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{HEADER, Result};

#[derive(Debug, PartialEq)]
pub struct Block {
    pub name: String,
    pub properties: BTreeMap<String, Vec<String>>,
    pub first_state: u16,
    pub default_state: u16,
}

#[derive(Deserialize)]
struct BlockReport {
    #[serde(default)]
    properties: BTreeMap<String, Vec<String>>,
    states: Vec<StateReport>,
}

#[derive(Deserialize)]
struct StateReport {
    id: u16,
    #[serde(default)]
    default: bool,
    #[serde(default)]
    properties: BTreeMap<String, String>,
}

/// Reads `blocks.json`.
pub fn parse(json: &[u8]) -> Result<Vec<Block>> {
    let report: BTreeMap<String, BlockReport> = serde_json::from_slice(json)?;
    let mut blocks = report
        .into_iter()
        .map(|(name, report)| {
            block(&name, report).ok_or_else(|| format!("{name}: unexpected states").into())
        })
        .collect::<Result<Vec<_>>>()?;
    blocks.sort_by_key(|block| block.first_state);
    Ok(blocks)
}

/// Returns `None` if the states are not numbered in the way that is described
/// at `waterlemon_data::Block`, because the generated code relies on it.
fn block(name: &str, BlockReport { properties, states }: BlockReport) -> Option<Block> {
    let first_state = states.first()?.id;
    for (index, state) in states.iter().enumerate() {
        let mut rest = index;
        for (property, values) in properties.iter().rev() {
            if state.properties.get(property)? != values.get(rest.checked_rem(values.len())?)? {
                return None;
            }
            rest /= values.len();
        }
        let expected_id = usize::from(first_state) + index;
        if rest != 0
            || usize::from(state.id) != expected_id
            || state.properties.len() != properties.len()
        {
            return None;
        }
    }
    let mut defaults = states.iter().filter(|state| state.default);
    let (Some(default), None) = (defaults.next(), defaults.next()) else {
        return None;
    };
    let count: usize = properties.values().map(Vec::len).product();
    (states.len() == count).then(|| Block {
        name: name.into(),
        default_state: default.id,
        properties,
        first_state,
    })
}

/// Returns the Rust code of the blocks.
pub fn render(blocks: &[Block]) -> String {
    let count = blocks.len();
    let mut code = format!(
        "{HEADER}
use crate::{{Block, Property}};

/// Every block. The position of a block is its ID in the block registry.
pub static BLOCKS: [Block; {count}] = [
"
    );
    for block in blocks {
        let properties: Vec<_> = block
            .properties
            .iter()
            .map(|(name, values)| format!("Property {{ name: {name:?}, values: &{values:?} }}"))
            .collect();
        code += &format!(
            "    Block {{ name: {:?}, properties: &[{}], first_state: {}, default_state: {} }},\n",
            block.name,
            properties.join(", "),
            block.first_state,
            block.default_state,
        );
    }
    code + "];\n"
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    /// The report lists `type` before the other properties, but numbers the
    /// states as if the names were sorted.
    const CHEST: &str = r#"{ "minecraft:chest": {
        "properties": { "type": ["single", "left"], "facing": ["north", "south"] },
        "states": [
            { "id": 7, "properties": { "type": "single", "facing": "north" } },
            { "id": 8, "properties": { "type": "left", "facing": "north" }, "default": true },
            { "id": 9, "properties": { "type": "single", "facing": "south" } },
            { "id": 10, "properties": { "type": "left", "facing": "south" } }
        ]
    } }"#;

    fn chest() -> Block {
        let values = |values: [&str; 2]| values.map(Into::into).into();
        Block {
            name: "minecraft:chest".into(),
            properties: [
                ("facing".into(), values(["north", "south"])),
                ("type".into(), values(["single", "left"])),
            ]
            .into(),
            first_state: 7,
            default_state: 8,
        }
    }

    fn stone() -> Block {
        Block {
            name: "minecraft:stone".into(),
            properties: BTreeMap::new(),
            first_state: 1,
            default_state: 1,
        }
    }

    #[test]
    fn states_become_a_range() {
        assert_eq!(parse(CHEST.as_bytes()).expect("a valid report"), [chest()]);
    }

    #[test]
    fn blocks_are_ordered_by_their_states() {
        let json = r#"{
            "minecraft:a": { "states": [{ "id": 2, "default": true }] },
            "minecraft:stone": { "states": [{ "id": 1, "default": true }] }
        }"#;

        let blocks = parse(json.as_bytes()).expect("a valid report");

        assert_eq!(blocks[0], stone());
        assert_eq!(blocks[1].name, "minecraft:a");
    }

    #[test]
    fn states_that_break_the_numbering_are_rejected() {
        for (name, from, to) in [
            ("gap", "\"id\": 9", "\"id\": 11"),
            (
                "swapped states",
                "\"single\", \"facing\": \"south\"",
                "\"left\", \"facing\": \"south\"",
            ),
            (
                "unknown value",
                "\"type\": \"left\", \"facing\": \"south\"",
                "\"type\": \"x\", \"facing\": \"south\"",
            ),
            (
                "missing state",
                ",\n            { \"id\": 10, \"properties\": { \"type\": \"left\", \"facing\": \"south\" } }",
                "",
            ),
            ("no default", ", \"default\": true", ""),
            (
                "two defaults",
                "\"id\": 7,",
                "\"id\": 7, \"default\": true,",
            ),
            ("too large ID", "\"id\": 10", "\"id\": 65536"),
        ] {
            assert_eq!(CHEST.matches(from).count(), 1, "{name}");
            assert!(parse(CHEST.replace(from, to).as_bytes()).is_err(), "{name}");
        }
    }

    #[test]
    fn code_has_a_line_for_every_block() {
        assert_eq!(
            render(&[stone(), chest()])
                .strip_prefix(crate::HEADER)
                .expect("the header"),
            r#"
use crate::{Block, Property};

/// Every block. The position of a block is its ID in the block registry.
pub static BLOCKS: [Block; 2] = [
    Block { name: "minecraft:stone", properties: &[], first_state: 1, default_state: 1 },
    Block { name: "minecraft:chest", properties: &[Property { name: "facing", values: &["north", "south"] }, Property { name: "type", values: &["single", "left"] }], first_state: 7, default_state: 8 },
];
"#
        );
    }
}
