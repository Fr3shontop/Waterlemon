//! Facts about blocks that the reports do not contain, e.g. their shapes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use serde::Deserialize;

use crate::{HEADER, Result, read};

/// The output of `Facts.java`.
#[derive(Deserialize)]
pub struct Facts {
    /// Lists of boxes: the lowest and the highest corner.
    shapes: Vec<Vec<[f64; 6]>>,
    /// For all six sides 16 rows with 16 bits.
    faces: Vec<[[u16; 16]; 6]>,
    /// For all six sides the first and the last state of ranges.
    neighbors: Vec<[Vec<[u16; 2]>; 6]>,
    /// In the order of their IDs.
    states: Vec<State>,
    /// In the order of their IDs.
    pub blocks: Vec<Block>,
    /// The states of a placed block, see `Placement` in the data crate.
    pub placements: Vec<Vec<Option<i16>>>,
    /// In the order of their IDs.
    pub items: Vec<PlacedItem>,
}

/// What an item places.
#[derive(Deserialize, Default)]
pub struct PlacedItem {
    pub block: Option<u16>,
    /// E.g. a torch on a wall
    pub other_block: Option<u16>,
    /// `None` if it is always the default state.
    pub placement: Option<usize>,
    #[serde(default)]
    pub tries_all_sides: bool,
    #[serde(default)]
    pub needs_dry_place: bool,
}

#[derive(Deserialize, Clone, PartialEq, Eq, Hash)]
struct State {
    is_air: bool,
    is_replaceable: bool,
    gives_way: bool,
    suffocates: bool,
    is_solid: bool,
    ticks_randomly: bool,
    ocean_floor: bool,
    motion_blocking: bool,
    motion_blocking_no_leaves: bool,
    water: u8,
    lava: u8,
    light_emission: u8,
    light_dampening: u8,
    dark_faces: u8,
    partial_faces: Option<usize>,
    sturdy_faces: u8,
    center_faces: u8,
    supports: Option<usize>,
    conflicts: Option<usize>,
    shape: usize,
}

#[derive(Deserialize)]
pub struct Block {
    hardness: f32,
    needs_tool: bool,
    friction: f32,
    pub item: u16,
    /// `minecraft:blocks/stone`, not always with the name of the block.
    pub loot_table: Option<String>,
    entity_type: Option<u16>,
    falls: bool,
    connections: Option<usize>,
    open_sounds: Option<(u16, u16)>,
    sound_volume: f32,
    sound_pitch: f32,
    place_sound: u16,
    hit_sound: u16,
}

/// Runs `Facts.java` with the classes that the official data generator has
/// unpacked in `dir`.
pub fn generate(dir: &Path) -> Result<PathBuf> {
    const PROGRAM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/java/Facts.java");
    let mut classes = Vec::new();
    find_jars(&dir.join("versions"), &mut classes)?;
    find_jars(&dir.join("libraries"), &mut classes)?;
    let output = dir.join("generated/facts.json");
    let status = Command::new("java")
        .current_dir(dir)
        .arg("-cp")
        .arg(env::join_paths(classes)?)
        .arg(PROGRAM)
        .arg(&output)
        .status()
        .map_err(|error| format!("cannot start java: {error}"))?;
    if status.success() {
        Ok(output)
    } else {
        Err(format!("Facts.java failed: {status}").into())
    }
}

fn find_jars(dir: &Path, jars: &mut Vec<PathBuf>) -> Result<()> {
    let entries =
        fs::read_dir(dir).map_err(|error| format!("cannot read {}: {error}", dir.display()))?;
    for entry in entries {
        let path = entry?.path();
        if path.is_dir() {
            find_jars(&path, jars)?;
        } else if path.extension().is_some_and(|extension| extension == "jar") {
            jars.push(path);
        }
    }
    Ok(())
}

pub fn parse(path: &Path) -> Result<Facts> {
    let facts: Facts = serde_json::from_slice(&read(path)?)?;
    let are_neighbors =
        |index: Option<usize>| index.is_none_or(|index| index < facts.neighbors.len());
    let is_valid = |state: &State| {
        state.shape < facts.shapes.len()
            && state
                .partial_faces
                .is_none_or(|faces| faces < facts.faces.len())
            && are_neighbors(state.supports)
            && are_neighbors(state.conflicts)
    };
    let has_neighbors = |block: &Block| are_neighbors(block.connections);
    let has_table = |item: &PlacedItem| {
        let placement = item.placement;
        placement.is_none_or(|placement| placement < facts.placements.len())
    };
    if facts.states.iter().all(is_valid)
        && facts.blocks.iter().all(has_neighbors)
        && facts.items.iter().all(has_table)
    {
        Ok(facts)
    } else {
        Err("the facts refer to a list that does not exist".into())
    }
}

/// Returns the Rust code of the facts. Equal states share one entry.
pub fn render(facts: &Facts) -> Result<String> {
    let mut kinds = Vec::new();
    let mut positions = HashMap::new();
    let mut state_kinds = Vec::new();
    for state in &facts.states {
        let position = *positions.entry(state).or_insert_with(|| {
            kinds.push(state);
            kinds.len() - 1
        });
        state_kinds.push(u16::try_from(position)?.to_string());
    }

    let mut code = format!(
        "{HEADER}
use crate::{{Aabb, BlockFacts, Face, Neighbors, StateFacts}};

/// The facts of the state with this ID are in `KINDS`.
pub static STATE_KINDS: [u16; {}] = [
",
        state_kinds.len()
    );
    for line in state_kinds.chunks(20) {
        code += &format!("    {},\n", line.join(", "));
    }
    code += &format!(
        "];\n\npub static KINDS: [StateFacts; {}] = [\n",
        kinds.len()
    );
    for kind in kinds {
        code += &format!("    {},\n", render_state(kind));
    }
    code += "];\n";
    for (index, boxes) in facts.shapes.iter().enumerate() {
        code += &format!("\nstatic SHAPE_{index}: [Aabb; {}] = [", boxes.len());
        for [x0, y0, z0, x1, y1, z1] in boxes {
            code +=
                &format!("\n    Aabb::new([{x0:?}, {y0:?}, {z0:?}], [{x1:?}, {y1:?}, {z1:?}]),");
        }
        code += if boxes.is_empty() { "];" } else { "\n];" };
    }
    for (index, faces) in facts.faces.iter().enumerate() {
        code += &format!("\n\nstatic FACES_{index}: [Face; 6] = [");
        for rows in faces {
            let rows: Vec<_> = rows.iter().map(|row| format!("{row:#x}")).collect();
            code += &format!("\n    [{}],", rows.join(", "));
        }
        code += "\n];";
    }
    // Many sides have the same states.
    let mut ranges = HashMap::new();
    for (index, sides) in facts.neighbors.iter().enumerate() {
        let sides = sides.each_ref().map(|states| {
            let next = ranges.len();
            let id = *ranges.entry(states).or_insert_with(|| {
                let count = states.len();
                let states: Vec<_> = states.iter().map(|[a, b]| format!("({a}, {b})")).collect();
                code += &format!("\n\nstatic STATES_{next}: [(u16, u16); {count}] = [");
                for line in states.chunks(7) {
                    code += &format!("\n    {},", line.join(", "));
                }
                code += "\n];";
                next
            });
            format!("&STATES_{id}")
        });
        let sides = sides.join(", ");
        code += &format!("\n\nstatic NEIGHBORS_{index}: Neighbors = Neighbors([{sides}]);");
    }
    code += &format!(
        "\n\n/// In the order of the block registry.\npub static BLOCK_FACTS: [BlockFacts; {}] = [\n",
        facts.blocks.len()
    );
    for block in &facts.blocks {
        code += &format!("    {},\n", render_block(block));
    }
    Ok(code + "];\n")
}

fn render_state(state: &State) -> String {
    let State {
        is_air,
        is_replaceable,
        gives_way,
        suffocates,
        is_solid,
        ticks_randomly,
        ocean_floor,
        motion_blocking,
        motion_blocking_no_leaves,
        water,
        lava,
        light_emission,
        light_dampening,
        dark_faces,
        partial_faces,
        sturdy_faces,
        center_faces,
        supports,
        conflicts,
        shape,
    } = state;
    let supports = neighbors(*supports);
    let conflicts = neighbors(*conflicts);
    let partial_faces = match partial_faces {
        Some(index) => format!("Some(&FACES_{index})"),
        None => "None".into(),
    };
    format!(
        "StateFacts {{ is_air: {is_air}, is_replaceable: {is_replaceable}, gives_way: {gives_way}, \
        suffocates: {suffocates}, is_solid: {is_solid}, \
        ticks_randomly: {ticks_randomly}, ocean_floor: {ocean_floor}, motion_blocking: {motion_blocking}, \
        motion_blocking_no_leaves: {motion_blocking_no_leaves}, water: {water}, lava: {lava}, \
        light_emission: {light_emission}, light_dampening: {light_dampening}, dark_faces: {dark_faces:#x}, \
        partial_faces: {partial_faces}, sturdy_faces: {sturdy_faces:#x}, center_faces: {center_faces:#x}, \
        supports: {supports}, conflicts: {conflicts}, collision: &SHAPE_{shape} }}"
    )
}

fn neighbors(index: Option<usize>) -> String {
    match index {
        Some(index) => format!("Some(&NEIGHBORS_{index})"),
        None => "None".into(),
    }
}

fn render_block(block: &Block) -> String {
    let Block {
        hardness,
        needs_tool,
        friction,
        item,
        loot_table: _,
        entity_type,
        falls,
        connections,
        open_sounds,
        sound_volume,
        sound_pitch,
        place_sound,
        hit_sound,
    } = block;
    let connections = neighbors(*connections);
    format!(
        "BlockFacts {{ hardness: {hardness:?}, needs_tool: {needs_tool}, friction: {friction:?}, \
        item: {item}, entity_type: {entity_type:?}, falls: {falls}, \
        connections: {connections}, open_sounds: {open_sounds:?}, sound_volume: {sound_volume:?}, \
        sound_pitch: {sound_pitch:?}, place_sound: {place_sound}, hit_sound: {hit_sound} }}"
    )
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn state(shape: usize) -> State {
        State {
            is_air: false,
            is_replaceable: true,
            gives_way: true,
            suffocates: false,
            is_solid: true,
            ticks_randomly: false,
            ocean_floor: true,
            motion_blocking: true,
            motion_blocking_no_leaves: true,
            water: 0,
            lava: 0,
            light_emission: 0,
            light_dampening: 15,
            dark_faces: 0,
            partial_faces: (shape == 1).then_some(0),
            sturdy_faces: 0x3f,
            center_faces: 0x3f,
            supports: (shape == 1).then_some(0),
            conflicts: None,
            shape,
        }
    }

    #[test]
    fn equal_states_share_their_facts() {
        let facts = Facts {
            shapes: vec![Vec::new(), vec![[0.0, 0.0, 0.0, 1.0, 0.0625, 1.0]]],
            faces: vec![[[0x00FF; 16]; 6]],
            neighbors: vec![[0, 0, 0, 0, 0, 1].map(|end| vec![[0, end]])],
            states: vec![state(1), state(0), state(1)],
            blocks: vec![Block {
                hardness: 1.5,
                needs_tool: true,
                friction: 0.6,
                item: 7,
                loot_table: None,
                entity_type: None,
                falls: false,
                connections: Some(0),
                open_sounds: Some((3, 4)),
                sound_volume: 1.0,
                sound_pitch: 1.0,
                place_sound: 8,
                hit_sound: 9,
            }],
            placements: Vec::new(),
            items: Vec::new(),
        };

        let code = render(&facts).expect("few states");

        assert!(code.contains("STATE_KINDS: [u16; 3] = [\n    0, 1, 0,\n]"));
        assert!(code.contains("KINDS: [StateFacts; 2]"));
        for faces in ["None", "Some(&FACES_0)"] {
            let expected = format!("dark_faces: 0x0, partial_faces: {faces}, sturdy_faces: 0x3f");
            assert!(code.contains(&expected));
        }
        assert!(code.contains("STATES_0: [(u16, u16); 1] = [\n    (0, 0),\n]"));
        assert!(code.contains(
            "NEIGHBORS_0: Neighbors = Neighbors([&STATES_0, &STATES_0, &STATES_0, &STATES_0, &STATES_0, &STATES_1])"
        ));
        assert!(code.contains("static FACES_0: [Face; 6] = [\n    [0xff, 0xff,"));
        assert!(code.contains("static SHAPE_0: [Aabb; 0] = [];"));
        assert!(code.contains("    Aabb::new([0.0, 0.0, 0.0], [1.0, 0.0625, 1.0]),\n];"));
        assert!(code.contains("BlockFacts { hardness: 1.5, needs_tool: true, friction: 0.6, item: 7, entity_type: None,"));
    }
}
