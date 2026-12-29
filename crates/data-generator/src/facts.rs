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
    /// In the order of their IDs.
    states: Vec<State>,
    /// In the order of their IDs.
    blocks: Vec<Block>,
}

#[derive(Deserialize, Clone, PartialEq, Eq, Hash)]
struct State {
    is_air: bool,
    is_replaceable: bool,
    suffocates: bool,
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
    shape: usize,
}

#[derive(Deserialize)]
struct Block {
    hardness: f32,
    needs_tool: bool,
    friction: f32,
    item: u16,
    entity_type: Option<u16>,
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
    let is_valid = |state: &State| {
        state.shape < facts.shapes.len()
            && state
                .partial_faces
                .is_none_or(|faces| faces < facts.faces.len())
    };
    if facts.states.iter().all(is_valid) {
        Ok(facts)
    } else {
        Err("a block state has an unknown shape".into())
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
use crate::{{Aabb, BlockFacts, Face, StateFacts}};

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
        suffocates,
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
        shape,
    } = state;
    let partial_faces = match partial_faces {
        Some(index) => format!("Some(&FACES_{index})"),
        None => "None".into(),
    };
    format!(
        "StateFacts {{ is_air: {is_air}, is_replaceable: {is_replaceable}, suffocates: {suffocates}, \
        ticks_randomly: {ticks_randomly}, ocean_floor: {ocean_floor}, motion_blocking: {motion_blocking}, \
        motion_blocking_no_leaves: {motion_blocking_no_leaves}, water: {water}, lava: {lava}, \
        light_emission: {light_emission}, light_dampening: {light_dampening}, dark_faces: {dark_faces:#x}, \
        partial_faces: {partial_faces}, sturdy_faces: {sturdy_faces:#x}, center_faces: {center_faces:#x}, collision: &SHAPE_{shape} }}"
    )
}

fn render_block(block: &Block) -> String {
    let Block {
        hardness,
        needs_tool,
        friction,
        item,
        entity_type,
        sound_volume,
        sound_pitch,
        place_sound,
        hit_sound,
    } = block;
    format!(
        "BlockFacts {{ hardness: {hardness:?}, needs_tool: {needs_tool}, friction: {friction:?}, \
        item: {item}, entity_type: {entity_type:?}, sound_volume: {sound_volume:?}, \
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
            suffocates: false,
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
            shape,
        }
    }

    #[test]
    fn equal_states_share_their_facts() {
        let facts = Facts {
            shapes: vec![Vec::new(), vec![[0.0, 0.0, 0.0, 1.0, 0.0625, 1.0]]],
            faces: vec![[[0x00FF; 16]; 6]],
            states: vec![state(1), state(0), state(1)],
            blocks: vec![Block {
                hardness: 1.5,
                needs_tool: true,
                friction: 0.6,
                item: 7,
                entity_type: None,
                sound_volume: 1.0,
                sound_pitch: 1.0,
                place_sound: 8,
                hit_sound: 9,
            }],
        };

        let code = render(&facts).expect("few states");

        assert!(code.contains("STATE_KINDS: [u16; 3] = [\n    0, 1, 0,\n]"));
        assert!(code.contains("KINDS: [StateFacts; 2]"));
        for faces in ["None", "Some(&FACES_0)"] {
            let expected = format!("dark_faces: 0x0, partial_faces: {faces}, sturdy_faces: 0x3f");
            assert!(code.contains(&expected));
        }
        assert!(code.contains("static FACES_0: [Face; 6] = [\n    [0xff, 0xff,"));
        assert!(code.contains("static SHAPE_0: [Aabb; 0] = [];"));
        assert!(code.contains("    Aabb::new([0.0, 0.0, 0.0], [1.0, 0.0625, 1.0]),\n];"));
        assert!(code.contains("BlockFacts { hardness: 1.5, needs_tool: true, friction: 0.6, item: 7, entity_type: None,"));
    }
}
