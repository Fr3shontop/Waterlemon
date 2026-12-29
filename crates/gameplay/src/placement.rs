//! Which state a new block gets.

use std::cmp::Reverse;

use waterlemon_common::{BlockPos, Direction, Rotation, Vec3};
use waterlemon_data::{ItemFacts, Situation, Tilt};
use waterlemon_world::BlockState;

use crate::blocks::{self, SCAFFOLDING};

/// How somebody places a block.
#[derive(Debug, Clone, Copy)]
pub struct Placing {
    /// Where the new block will be
    pub pos: BlockPos,
    /// The clicked side of the block next to it or of the one that it replaces
    pub side: Direction,
    /// The clicked point in that block
    pub cursor: Vec3,
    pub rotation: Rotation,
    /// The clicked block makes room for the new one.
    pub replaces_clicked: bool,
}

/// The state of a new block that fits to the player and the blocks around it.
/// `None` if it cannot be there. `block` returns the blocks of the world.
pub fn new_state(
    facts: &ItemFacts,
    how: &Placing,
    block: impl Fn(BlockPos) -> BlockState,
) -> Option<BlockState> {
    let next_to = |side| block(how.pos.next(side));
    let nearest = nearest_directions(how.rotation);
    let looks = Direction::from_yaw(how.rotation.yaw);
    let tilt = match nearest[0] {
        Direction::Up => Tilt::Up,
        Direction::Down => Tilt::Down,
        _ if how.rotation.pitch < 0.0 => Tilt::SlightlyUp,
        _ => Tilt::SlightlyDown,
    };
    let turn = Direction::HORIZONTAL
        .iter()
        .position(|side| *side == looks)?;
    let state_on = |side: Direction| {
        let state = facts.placed_state(Situation {
            side: side as usize,
            turn,
            tilt,
            is_upper_half: how.cursor.y > 0.5,
            replaces_clicked: how.replaces_clicked && !facts.tries_all_sides,
        })?;
        let state = BlockState::new(state)?;
        // Heads stay on their walls without them, but somebody has to put them
        // there.
        let has_support = !next_to(side.opposite()).facts().gives_way;
        let is_on_wall = side.is_horizontal() && facts.other_block.is_some();
        (blocks::is_supported(state, next_to) && (has_support || !is_on_wall)).then_some(state)
    };
    let mut state = if facts.block == Some(SCAFFOLDING.block_id()) {
        // Only the blocks around it matter.
        SCAFFOLDING
    } else if facts.tries_all_sides {
        // The clicked block is the first choice if it is still there.
        let first = (!how.replaces_clicked).then_some(how.side);
        let others = nearest.into_iter().map(Direction::opposite);
        let mut sides: Vec<_> = first.into_iter().chain(others).collect();
        // A torch that does not stand on the ground is on any of the walls.
        if facts.other_block.is_some()
            && let Some(wall) = sides.iter().position(|side| side.is_horizontal())
        {
            sides[wall..].sort_by_key(|side| !side.is_horizontal());
        }
        sides.into_iter().find_map(state_on)?
    } else {
        state_on(how.side)?
    };

    if let Some(rotated) = state.property("rotation")
        // Signs that hang flat below a block have only four directions.
        && state.property("attached") != Some("false")
    {
        // The table has only the four main directions.
        let segment = |yaw: f32| (yaw * 16.0 / 360.0 + 0.5).floor() as i32;
        let rotated =
            rotated.parse::<i32>().ok()? + segment(how.rotation.yaw) - segment(looks.yaw());
        state = state.with("rotation", ROTATIONS[(rotated & 15) as usize])?;
    }
    if state.property("hinge").is_some() {
        let above = |side| block(how.pos.next(side).next(Direction::Up));
        // Seen from the new block
        let mut cursor = how.cursor;
        if !how.replaces_clicked {
            let [x, y, z] = how.side.offset().map(f64::from);
            cursor = cursor - Vec3::new(x, y, z);
        }
        state = state.with("hinge", hinge(looks, cursor, next_to, above))?;
    }
    let old = block(how.pos);
    let is_wet = holds_water(old);
    if facts.needs_dry_place && old.facts().water > 0 {
        return None;
    }
    state = with_water(state, is_wet);
    if is_wet && state.property("signal_fire").is_some() {
        state = state.with("lit", "false")?;
    }
    // Some plants bring their own water but cannot be on dry land.
    if holds_water(state) && !is_wet {
        return None;
    }
    state = blocks::in_place_of(old, state, next_to);
    let other_part = blocks::other_part(state);
    let has_room = |side| {
        let other = next_to(side);
        other.facts().is_replaceable && Some(other.block_id()) != facts.block
    };
    if !other_part.is_none_or(has_room) {
        return None;
    }
    for side in Direction::ALL {
        if Some(side) != other_part {
            state = blocks::after_change(state, side, next_to)?;
        }
    }
    Some(state)
}

/// What the block at this place becomes together with one more of its kind.
/// `side` is `None` if the click was on the block next to it. Otherwise the
/// click must be where the new part belongs.
pub fn with_one_more(
    state: BlockState,
    side: Option<Direction>,
    is_upper_half: bool,
) -> Option<BlockState> {
    let is_right = side.is_none_or(|side| match state.property("type") {
        Some("bottom") => side == Direction::Up || side.is_horizontal() && is_upper_half,
        Some("top") => side == Direction::Down || side.is_horizontal() && !is_upper_half,
        _ => state.property("layers").is_none() || side == Direction::Up,
    });
    if !is_right {
        return None;
    }
    if matches!(state.property("type"), Some("top" | "bottom")) {
        let double = state.with("type", "double")?;
        return Some(double.with("waterlogged", "false").unwrap_or(double));
    }
    let (name, count) = COUNTS
        .iter()
        .find_map(|name| Some((name, state.property(name)?)))?;
    let more = count.parse::<u8>().ok()? + 1;
    state.with(name, &more.to_string())
}

/// Properties of blocks that take in more of the same item.
const COUNTS: [&str; 6] = [
    "layers",
    "candles",
    "pickles",
    "eggs",
    "flower_amount",
    "segment_amount",
];
const ROTATIONS: [&str; 16] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
];

/// Whether the block is a source of water, or has one in it.
pub fn holds_water(state: BlockState) -> bool {
    // Falling water is as high as a source.
    let falls = state.block_id() == BlockState::WATER.block_id() && state != BlockState::WATER;
    state.facts().water == 8 && !falls
}

pub fn with_water(state: BlockState, is_wet: bool) -> BlockState {
    let wet = state.with("waterlogged", if is_wet { "true" } else { "false" });
    wet.unwrap_or(state)
}

/// All directions, starting with the one in which the player looks.
fn nearest_directions(Rotation { yaw, pitch }: Rotation) -> [Direction; 6] {
    let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    let look = [
        (Direction::East, Direction::West, -yaw.sin() * pitch.cos()),
        (Direction::Up, Direction::Down, -pitch.sin()),
        (Direction::South, Direction::North, yaw.cos() * pitch.cos()),
    ];
    let mut axes = look.map(|(positive, negative, part)| {
        let towards = if part > 0.0 { positive } else { negative };
        (towards, part.abs())
    });
    axes.sort_by_key(|(_, size)| Reverse(size.to_bits()));
    let [a, b, c] = axes.map(|(towards, _)| towards);
    [a, b, c, c.opposite(), b.opposite(), a.opposite()]
}

/// The side of a new door on which it turns. `next_to` and `above` return the
/// blocks next to its lower and upper half.
fn hinge(
    looks: Direction,
    cursor: Vec3,
    next_to: impl Fn(Direction) -> BlockState,
    above: impl Fn(Direction) -> BlockState,
) -> &'static str {
    let (left, right) = (looks.clockwise().opposite(), looks.clockwise());
    let walls = |side| {
        let blocks = [next_to(side), above(side)];
        blocks
            .into_iter()
            .filter(|block| blocks::is_full(*block))
            .count()
    };
    let has_door = |side| {
        let state = next_to(side);
        state.property("hinge").is_some() && state.property("half") == Some("lower")
    };
    let (door_left, door_right) = (has_door(left), has_door(right));
    if door_left && !door_right || walls(right) > walls(left) {
        return "right";
    }
    if door_right && !door_left || walls(left) > walls(right) {
        return "left";
    }
    let is_left = match looks {
        Direction::South => cursor.x >= 0.5,
        Direction::North => cursor.x <= 0.5,
        Direction::West => cursor.z >= 0.5,
        _ => cursor.z <= 0.5,
    };
    if is_left { "left" } else { "right" }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    use waterlemon_data::{BLOCKS, ITEM_FACTS};

    use super::*;

    /// How the official classes place random items at random places. Every line
    /// has the item, the clicked side, yaw, pitch, the clicked point, whether
    /// the clicked block is replaced, the old block, the six blocks around it,
    /// the six around the one above and the new state, or -1 if there is none.
    const PLACES: &str = include_str!("../tests/data/places.txt");

    #[test]
    fn items_are_placed_like_in_vanilla() {
        const POS: BlockPos = BlockPos::new(0, 0, 0);
        let mut wrong: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for line in PLACES.lines() {
            let numbers: Vec<f64> = line
                .split(' ')
                .map(|number| number.parse().expect("a number"))
                .collect();
            let [
                item,
                side,
                yaw,
                pitch,
                x,
                y,
                z,
                replaces_clicked,
                center,
                around @ ..,
                expected,
            ] = &numbers[..]
            else {
                panic!("a wrong line: {line}");
            };
            let state = |id: f64| BlockState::new(id as u16).expect("a state");
            let mut blocks = HashMap::new();
            let places = [POS, POS.next(Direction::Up)].into_iter();
            let places = places.flat_map(|pos| Direction::ALL.map(|side| pos.next(side)));
            for (pos, id) in places.zip(around) {
                blocks.insert(pos, state(*id));
            }
            blocks.insert(POS, state(*center));
            let how = Placing {
                pos: POS,
                side: Direction::ALL[*side as usize],
                cursor: Vec3::new(*x, *y, *z),
                rotation: Rotation {
                    yaw: *yaw as f32,
                    pitch: *pitch as f32,
                },
                replaces_clicked: *replaces_clicked == 1.0,
            };
            let facts = &ITEM_FACTS[*item as usize];
            let new = new_state(facts, &how, |pos| {
                blocks.get(&pos).copied().unwrap_or(BlockState::AIR)
            });
            let expected = (*expected >= 0.0).then(|| state(*expected));
            if new != expected {
                let block = facts.block.expect("an item for a block");
                let lines = wrong.entry(BLOCKS[usize::from(block)].name).or_default();
                lines.push(format!("{line}: {new:?} instead of {expected:?}"));
            }
        }
        for (name, lines) in &wrong {
            println!("{name} {} {}", lines.len(), lines[0]);
        }
        assert!(wrong.is_empty(), "{} items", wrong.len());
    }
}
