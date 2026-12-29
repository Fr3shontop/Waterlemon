//! Rooms with a spawner and chests.

use waterlemon_common::Direction;
use waterlemon_nbt::{Compound, Tag};

use super::Site;
use super::area::{Area, Pos, above, add, below, step};
use super::blocks::{TAGS, is_opaque, is_same};
use super::plants::HORIZONTAL;
use crate::BlockState;

const CAVE_AIR: BlockState = BlockState::named("minecraft:cave_air");
const COBBLESTONE: BlockState = BlockState::named("minecraft:cobblestone");
const MOSSY_COBBLESTONE: BlockState = BlockState::named("minecraft:mossy_cobblestone");
const CHEST: BlockState = BlockState::named("minecraft:chest");
const SPAWNER: BlockState = BlockState::named("minecraft:spawner");

/// The layers of the floor and of the ceiling
const LAYERS: [i32; 2] = [-1, 4];
const MAX_DOORS: usize = 5;
/// The creatures from which a spawner chooses
const CREATURES: [&str; 4] = [
    "minecraft:skeleton",
    "minecraft:zombie",
    "minecraft:zombie",
    "minecraft:spider",
];
const LOOT: &str = "minecraft:chests/simple_dungeon";

pub fn place(site: &mut Site<'_>, pos: Pos) -> bool {
    let size = [(); 2].map(|()| site.random.below(2) + 2);
    let walls = size.map(|size| size + 1);
    if !has_room(&site.area, pos, walls) {
        return false;
    }
    let is_wall = |dx: i32, dz: i32| dx.abs() == walls[0] || dz.abs() == walls[1];
    for dx in -walls[0]..=walls[0] {
        for dy in (LAYERS[0]..LAYERS[1]).rev() {
            for dz in -walls[1]..=walls[1] {
                let pos = add(pos, [dx, dy, dz]);
                let old = site.area.get(pos);
                if !is_wall(dx, dz) && dy != LAYERS[0] {
                    if !is_same(old, CHEST) && !is_same(old, SPAWNER) {
                        replace(&mut site.area, pos, CAVE_AIR);
                    }
                } else if site.area.is_in_height(pos[1])
                    && !site.area.get(below(pos)).facts().is_solid
                {
                    site.area.set(pos, CAVE_AIR);
                } else if old.facts().is_solid && !is_same(old, CHEST) {
                    let is_mossy = dy == LAYERS[0] && site.random.below(4) != 0;
                    let wall = if is_mossy {
                        MOSSY_COBBLESTONE
                    } else {
                        COBBLESTONE
                    };
                    replace(&mut site.area, pos, wall);
                }
            }
        }
    }
    for _ in 0..2 {
        place_chest(site, pos, size);
    }
    replace(&mut site.area, pos, SPAWNER);
    if is_same(site.area.get(pos), SPAWNER) {
        let index = site.random.below(CREATURES.len() as i32);
        fill_spawner(&mut site.area, pos, CREATURES[index as usize]);
    }
    true
}

/// Times are in ticks.
fn fill_spawner(area: &mut Area<'_>, pos: Pos, creature: &str) {
    let creature = Compound::from([("id".into(), Tag::String(creature.into()))]);
    let entity = Compound::from([("entity".into(), Tag::Compound(creature))]);
    let contents = [
        ("Delay", Tag::Short(20)),
        ("MinSpawnDelay", Tag::Short(200)),
        ("MaxSpawnDelay", Tag::Short(800)),
        ("SpawnCount", Tag::Short(4)),
        ("MaxNearbyEntities", Tag::Short(6)),
        ("RequiredPlayerRange", Tag::Short(16)),
        ("SpawnRange", Tag::Short(4)),
        ("SpawnData", Tag::Compound(entity)),
        ("SpawnPotentials", Tag::List(Vec::new())),
    ];
    area.set_contents(pos, contents);
}

fn replace(area: &mut Area<'_>, pos: Pos, state: BlockState) {
    if !TAGS.features_cannot_replace.contains(area.get(pos)) {
        area.set(pos, state);
    }
}

/// Whether the floor and the ceiling are complete and there are some doors.
fn has_room(area: &Area<'_>, pos: Pos, walls: [i32; 2]) -> bool {
    let mut doors = 0;
    for dx in -walls[0]..=walls[0] {
        for dz in -walls[1]..=walls[1] {
            let pos = add(pos, [dx, 0, dz]);
            let is_solid = |dy| area.get(add(pos, [0, dy, 0])).facts().is_solid;
            if !LAYERS.into_iter().all(is_solid) {
                return false;
            }
            let is_wall = dx.abs() == walls[0] || dz.abs() == walls[1];
            if is_wall && area.is_air(pos) && area.is_air(above(pos)) {
                doors += 1;
            }
        }
    }
    (1..=MAX_DOORS).contains(&doors)
}

/// Tries three times to find a place next to exactly one wall.
fn place_chest(site: &mut Site<'_>, pos: Pos, size: [i32; 2]) {
    for _ in 0..3 {
        let [dx, dz] = size.map(|size| site.random.below(size * 2 + 1) - size);
        let pos = add(pos, [dx, 0, dz]);
        let area = &mut site.area;
        let next_to = |side: Direction| area.get(step(pos, side, 1));
        let mut walls = HORIZONTAL
            .into_iter()
            .filter(|side| next_to(*side).facts().is_solid);
        let (Some(wall), None) = (walls.next(), walls.next()) else {
            continue;
        };
        if !area.is_air(pos) {
            continue;
        }
        let front = if is_opaque(next_to(wall)) {
            wall.opposite()
        } else {
            Direction::North
        };
        replace(
            area,
            pos,
            CHEST.with("facing", front.name()).unwrap_or(CHEST),
        );
        let seed = site.random.long();
        if is_same(area.get(pos), CHEST) {
            let loot = Tag::String(LOOT.into());
            let contents = [("LootTable", loot), ("LootTableSeed", Tag::Long(seed))];
            area.set_contents(pos, contents);
        }
        return;
    }
}
