//! Where plants can stand, and plants of more than one block.

use waterlemon_common::Direction;

use super::Site;
use super::area::{Area, Pos, above, below, step};
use super::blocks::{TAGS, is_same, is_water_source};
use super::multiface::{GLOW_LICHEN, SCULK_VEIN, has_face};
use crate::BlockState;

const SUGAR_CANE: BlockState = BlockState::named("minecraft:sugar_cane");
const BROWN_MUSHROOM: BlockState = BlockState::named("minecraft:brown_mushroom");
const RED_MUSHROOM: BlockState = BlockState::named("minecraft:red_mushroom");
const LILY_PAD: BlockState = BlockState::named("minecraft:lily_pad");
const TALL_SEAGRASS: BlockState = BlockState::named("minecraft:tall_seagrass");
const SMALL_DRIPLEAF: BlockState = BlockState::named("minecraft:small_dripleaf");
const SPORE_BLOSSOM: BlockState = BlockState::named("minecraft:spore_blossom");
const PALE_MOSS_CARPET: BlockState = BlockState::named("minecraft:pale_moss_carpet");
const HANGING_MOSS: BlockState = BlockState::named("minecraft:pale_hanging_moss");
const VINE: BlockState = BlockState::named("minecraft:vine");

/// The sides of the world in the order in which vanilla looks at them
pub const HORIZONTAL: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

/// Whether a block could stay at a place while the world is generated.
pub fn can_stand(area: &Area<'_>, state: BlockState, pos: Pos) -> bool {
    let ground = area.get(below(pos));
    let facts = state.facts();
    let has_conflict = facts.conflicts.is_some_and(|conflicts| {
        let mut sides = Direction::ALL.into_iter();
        sides.any(|side| conflicts.contains(side as usize, area.get(step(pos, side, 1)).id()))
    });
    if has_conflict {
        return false;
    }
    let block = area.get(pos);
    let is_one_of = |blocks: &[BlockState]| blocks.iter().any(|other| is_same(state, *other));
    if is_one_of(&[SMALL_DRIPLEAF]) && is_water_source(block) {
        return TAGS.supports_small_dripleaf.contains(ground)
            || TAGS.supports_vegetation.contains(ground);
    }
    if is_one_of(&[BROWN_MUSHROOM, RED_MUSHROOM]) {
        // There is no light yet, and vanilla counts that as bright.
        return TAGS.overrides_mushroom_light_requirement.contains(ground);
    }
    if !area.is_supported(state, pos) {
        return false;
    }
    if is_one_of(&[SUGAR_CANE]) && !is_same(ground, SUGAR_CANE) {
        return HORIZONTAL.into_iter().any(|side| {
            let other = area.get(step(below(pos), side, 1));
            other.facts().water > 0 || TAGS.supports_sugar_cane_adjacently.contains(other)
        });
    }
    if is_one_of(&[LILY_PAD, SPORE_BLOSSOM]) {
        return !block.is_fluid();
    }
    if is_one_of(&[TALL_SEAGRASS]) && state.property("half") == Some("lower") {
        return block.facts().water == 8;
    }
    true
}

/// Places a block, and the second one of plants with two.
pub fn place(site: &mut Site<'_>, state: BlockState, pos: Pos) -> bool {
    if !can_stand(&site.area, state, pos) {
        return false;
    }
    if is_same(state, PALE_MOSS_CARPET) {
        place_moss_carpet(site, pos);
        return true;
    }
    if !is_double_plant(state) {
        site.area.set(pos, state);
        return true;
    }
    let other = site.area.get(above(pos));
    let has_same_fluid = state.facts().water == other.facts().water && other.facts().lava == 0;
    if !other.facts().is_air && !(has_same_fluid && other.facts().is_replaceable) {
        return false;
    }
    place_double_plant(&mut site.area, state, pos);
    true
}

/// Whether the block is a plant with an upper and a lower half.
fn is_double_plant(state: BlockState) -> bool {
    let has_halves = matches!(state.property("half"), Some("upper" | "lower"));
    has_halves && state.property("hinge").is_none()
}

fn place_double_plant(area: &mut Area<'_>, state: BlockState, pos: Pos) {
    for (pos, half) in [(pos, "lower"), (above(pos), "upper")] {
        let state = state.with("half", half).unwrap_or(state);
        let state = with_water(area, state, pos);
        area.set(pos, state);
    }
}

/// Fills a block with the water of its place if it can hold some.
pub fn with_water(area: &Area<'_>, state: BlockState, pos: Pos) -> BlockState {
    let is_wet = area.get(pos).facts().water > 0;
    let value = if is_wet { "true" } else { "false" };
    state.with("waterlogged", value).unwrap_or(state)
}

/// Whether something flat holds at the neighbor in this direction.
pub fn can_attach(area: &Area<'_>, pos: Pos, direction: Direction) -> bool {
    let other = area.get(step(pos, direction, 1));
    other.has_full_face(direction.opposite())
}

/// Moss on the ground that also grows up the blocks around it
fn place_moss_carpet(site: &mut Site<'_>, pos: Pos) {
    let carpet = moss_carpet_sides(&site.area, PALE_MOSS_CARPET, pos, true);
    site.area.set(pos, carpet);
    let top = above(pos);
    let old = site.area.get(top);
    let can_replace = if is_same(old, PALE_MOSS_CARPET) {
        old.property("bottom") != Some("true")
    } else {
        old.facts().is_replaceable
    };
    let Some(topper) = PALE_MOSS_CARPET.with("bottom", "false") else {
        return;
    };
    if !can_replace {
        return;
    }
    let mut topper = moss_carpet_sides(&site.area, topper, top, true);
    for side in HORIZONTAL {
        let has_side = topper.property(side.name()) != Some("none");
        if has_side && !site.region_random.bool() {
            topper = topper.with(side.name(), "none").unwrap_or(topper);
        }
    }
    if has_moss_sides(topper) && topper != old {
        site.area.set(top, topper);
        let carpet = moss_carpet_sides(&site.area, carpet, pos, true);
        site.area.set(pos, carpet);
    }
}

fn has_moss_sides(carpet: BlockState) -> bool {
    let mut sides = HORIZONTAL.into_iter();
    sides.any(|side| carpet.property(side.name()) != Some("none"))
}

/// The carpet with moss on the blocks around it that can hold some. A carpet on
/// the ground gets `new` sides, others only keep theirs.
fn moss_carpet_sides(area: &Area<'_>, carpet: BlockState, pos: Pos, new: bool) -> BlockState {
    let mut state = carpet;
    let is_bottom = state.property("bottom") == Some("true");
    for side in HORIZONTAL {
        let has_moss = |state: BlockState| state.property(side.name()) != Some("none");
        let mut value = "none";
        let old = carpet.property(side.name()).unwrap_or(value);
        let holds = can_attach(area, pos, side);
        if holds && !is_bottom && !new && old != "low" {
            value = old;
        } else if holds {
            value = "low";
            let top = area.get(above(pos));
            if is_same(top, PALE_MOSS_CARPET)
                && has_moss(top)
                && top.property("bottom") == Some("false")
            {
                value = "tall";
            }
            let ground = area.get(below(pos));
            if !is_bottom && is_same(ground, PALE_MOSS_CARPET) && !has_moss(ground) {
                value = "none";
            }
        }
        state = state.with(side.name(), value).unwrap_or(state);
    }
    state
}

/// Blocks that fall apart a moment after they lost what held them
const SLOW_BLOCKS: [BlockState; 10] = [
    SUGAR_CANE,
    BlockState::named("minecraft:cactus"),
    BlockState::named("minecraft:bamboo"),
    BlockState::named("minecraft:kelp"),
    BlockState::named("minecraft:kelp_plant"),
    BlockState::named("minecraft:cave_vines"),
    BlockState::named("minecraft:cave_vines_plant"),
    BlockState::named("minecraft:big_dripleaf_stem"),
    BlockState::named("minecraft:pointed_dripstone"),
    BlockState::named("minecraft:sulfur_spike"),
];

/// What a block becomes when its neighbor on one side changes to `next`, which is
/// a part of a tree or next to one
pub fn react(
    area: &Area<'_>,
    state: BlockState,
    pos: Pos,
    side: Direction,
    next: BlockState,
) -> BlockState {
    if is_same(state, HANGING_MOSS) {
        let is_tip = !is_same(area.get(below(pos)), HANGING_MOSS);
        let is_tip = if is_tip { "true" } else { "false" };
        return state.with("tip", is_tip).unwrap_or(state);
    }
    if is_same(state, VINE) {
        return if side == Direction::Down {
            state
        } else {
            shorten_vine(area, state, pos)
        };
    }
    if is_same(state, GLOW_LICHEN) || is_same(state, SCULK_VEIN) {
        return if has_face(state, side) && !next.has_full_face(side.opposite()) {
            without_faces(state, [side])
        } else {
            state
        };
    }
    if side == Direction::Up && state.property("snowy").is_some() {
        let is_snowy = TAGS.snow.contains(next);
        let is_snowy = if is_snowy { "true" } else { "false" };
        return state.with("snowy", is_snowy).unwrap_or(state);
    }
    if is_double_plant(state) {
        let other_side = if state.property("half") == Some("lower") {
            Direction::Up
        } else {
            Direction::Down
        };
        let is_complete = is_same(state, next) && state.property("half") != next.property("half");
        if side == other_side && !is_complete {
            return BlockState::AIR;
        }
    }
    // Things on walls and ceilings only look at the block that holds them.
    let looks_at_side = state.facts().supports.is_none_or(|supports| {
        let mut sides = [side, Direction::Down].into_iter();
        sides.any(|side| !supports.0[side as usize].is_empty())
    });
    let is_slow = SLOW_BLOCKS.iter().any(|slow| is_same(state, *slow));
    if looks_at_side && !is_slow && !can_stand(area, state, pos) {
        return BlockState::AIR;
    }
    if is_same(state, PALE_MOSS_CARPET) {
        let state = moss_carpet_sides(area, state, pos, false);
        let is_visible = state.property("bottom") == Some("true") || has_moss_sides(state);
        return if is_visible { state } else { BlockState::AIR };
    }
    state
}

/// Removes the sides of a vine that nothing holds any more.
fn shorten_vine(area: &Area<'_>, vine: BlockState, pos: Pos) -> BlockState {
    let top = area.get(above(pos));
    let is_loose = |side: &Direction| {
        let hangs = side.is_horizontal() && is_same(top, VINE) && has_face(top, *side);
        has_face(vine, *side) && !can_attach(area, pos, *side) && !hangs
    };
    let sides = Direction::ALL.into_iter().filter(is_loose);
    without_faces(vine, sides)
}

/// Removes some sides of a flat plant, or all of it if none is left.
fn without_faces(plant: BlockState, sides: impl IntoIterator<Item = Direction>) -> BlockState {
    let state = sides.into_iter().fold(plant, |state, side| {
        state.with(side.name(), "false").unwrap_or(state)
    });
    let mut left = Direction::ALL.into_iter();
    if left.any(|side| has_face(state, side)) {
        state
    } else {
        BlockState::AIR
    }
}
