//! How blocks react to the blocks next to them.

use std::sync::LazyLock;

use waterlemon_common::Direction;
use waterlemon_data::{BLOCKS, Block, Neighbors};
use waterlemon_world::BlockState;

/// The parts of the block above that make a wall taller, as the lowest and the
/// highest X and Z: the post in the middle and the wall to the north.
const POST: [f64; 4] = [0.4375, 0.5625, 0.4375, 0.5625];
const WALL_TO_NORTH: [f64; 4] = [0.4375, 0.5625, 0.0, 0.5625];

const LAVA: BlockState = BlockState::named("minecraft:lava");
pub const SCAFFOLDING: BlockState = BlockState::named("minecraft:scaffolding");

/// A plant that grows block by block in one direction.
struct Chain {
    end: BlockState,
    middle: BlockState,
    growth: Direction,
}

const CHAINS: [Chain; 4] = [
    Chain::named("minecraft:kelp", "minecraft:kelp_plant", Direction::Up),
    Chain::named(
        "minecraft:twisting_vines",
        "minecraft:twisting_vines_plant",
        Direction::Up,
    ),
    Chain::named(
        "minecraft:weeping_vines",
        "minecraft:weeping_vines_plant",
        Direction::Down,
    ),
    Chain::named(
        "minecraft:cave_vines",
        "minecraft:cave_vines_plant",
        Direction::Down,
    ),
];

impl Chain {
    const fn named(end: &str, middle: &str, growth: Direction) -> Self {
        Self {
            end: BlockState::named(end),
            middle: BlockState::named(middle),
            growth,
        }
    }

    fn contains(&self, state: BlockState) -> bool {
        let block = state.block_id();
        block == self.end.block_id() || block == self.middle.block_id()
    }

    /// Only the last block of the plant can grow.
    fn part(&self, state: BlockState, next: BlockState) -> BlockState {
        let part = if self.contains(next) {
            self.middle
        } else {
            self.end
        };
        if part.block_id() == state.block_id() {
            return state;
        }
        let berries = state.property("berries");
        let with_berries = berries.and_then(|berries| part.with("berries", berries));
        with_berries.unwrap_or(part)
    }
}

struct Tags {
    fire: &'static [u16],
    /// Leaves next to them do not decay.
    logs: &'static [u16],
    snow: &'static [u16],
    walls: &'static [u16],
    /// Blocks on top of a wall that always give it a post.
    wall_post_override: &'static [u16],
}

static TAGS: LazyLock<Tags> = LazyLock::new(|| {
    let tag = |name| waterlemon_data::tag("minecraft:block", name);
    Tags {
        fire: tag("minecraft:fire"),
        logs: tag("minecraft:prevents_nearby_leaf_decay"),
        snow: tag("minecraft:snow"),
        walls: tag("minecraft:walls"),
        wall_post_override: tag("minecraft:wall_post_override"),
    }
});

/// What a block becomes after the block on this side of it has changed. `None`
/// if it breaks. `next_to` returns the blocks around it.
pub fn after_change(
    state: BlockState,
    side: Direction,
    next_to: impl Fn(Direction) -> BlockState,
) -> Option<BlockState> {
    if state.block_id() == SCAFFOLDING.block_id() {
        return scaffolding(state, next_to);
    }
    if let Some(concrete) = hardened(state) {
        let is_wet = touches_water(next_to);
        return Some(if is_wet { concrete } else { state });
    }
    let is_support = |supports: &Neighbors| !supports.0[side as usize].is_empty();
    let has_conflict = |conflicts: &Neighbors| {
        let other = next_to(side);
        conflicts.contains(side as usize, other.id())
    };
    if state.facts().conflicts.is_some_and(has_conflict) {
        // Farmland and paths below another block
        let is_ground = side == Direction::Up;
        return is_ground.then_some(BlockState::DIRT);
    }
    // Candles stay in the air.
    if state.facts().supports.is_some_and(is_support)
        && state.property("candles").is_none()
        && !is_supported(state, &next_to)
    {
        return None;
    }
    if let Some(plant) = CHAINS.iter().find(|plant| plant.contains(state)) {
        let is_end = state.block_id() == plant.end.block_id();
        let is_affected = side == plant.growth || is_end && side == plant.growth.opposite();
        let part = is_affected.then(|| plant.part(state, next_to(plant.growth)));
        return Some(part.unwrap_or(state));
    }
    if state.block().properties.is_empty() {
        return Some(state);
    }
    let other = next_to(side);
    if let Some(other_part) = other_part(state)
        && other_part == side
    {
        return with_other_part(state, other);
    }
    if state.property("persistent").is_some() {
        return state.with("distance", &distance_to_log(next_to).to_string());
    }
    let facing = || Direction::from_name(state.property("facing")?);
    let new = if side == Direction::Up && state.property("snowy").is_some() {
        state.with("snowy", as_text(is_in(other, TAGS.snow)))
    } else if let Some(connections) = state.block_facts().connections {
        let is_connected = connections.contains(side as usize, other.id());
        if state.property("up").is_some() {
            wall(state, side, is_connected, next_to(Direction::Up))
        } else {
            state.with(side.name(), as_text(is_connected))
        }
    } else if !side.is_horizontal() {
        None
    } else if state.property("in_wall").is_some() {
        let is_wall = |side| is_in(next_to(side), TAGS.walls);
        let is_beside = facing().is_some_and(|facing| facing != side && facing != side.opposite());
        let in_wall = is_wall(side) || is_wall(side.opposite());
        state
            .with("in_wall", as_text(in_wall))
            .filter(|_| is_beside)
    } else if is_stairs(state) {
        facing().and_then(|facing| state.with("shape", stairs(state, facing, next_to)))
    } else {
        None
    };
    Some(new.unwrap_or(state))
}

/// Scaffolding reaches up to six blocks away from the one that stands on the
/// ground.
fn scaffolding(state: BlockState, next_to: impl Fn(Direction) -> BlockState) -> Option<BlockState> {
    let distance_of = |state: BlockState| {
        let distance = state.property("distance")?;
        let is_same = state.block_id() == SCAFFOLDING.block_id();
        distance.parse::<u8>().ok().filter(|_| is_same)
    };
    let below = next_to(Direction::Down);
    let is_on_ground = below.has_sturdy_face(Direction::Up);
    let straight = distance_of(below).or(is_on_ground.then_some(0));
    let beside = Direction::HORIZONTAL.map(|side| distance_of(next_to(side)));
    let beside = beside.into_iter().flatten().map(|distance| distance + 1);
    let distance = straight.into_iter().chain(beside).min()?;
    let is_bottom = distance > 0 && distance_of(below).is_none();
    let state = state.with("bottom", as_text(is_bottom))?;
    state
        .with("distance", &distance.to_string())
        .filter(|_| distance < 7)
}

/// How many leaves are between a block and the nearest log, at most 7.
fn distance_to_log(next_to: impl Fn(Direction) -> BlockState) -> u8 {
    let distances = Direction::ALL.into_iter().filter_map(|side| {
        let other = next_to(side);
        if is_in(other, TAGS.logs) {
            return Some(1);
        }
        // Scaffolding has another distance.
        other.property("persistent")?;
        let distance = other.property("distance")?.parse::<u8>().ok()?;
        Some(distance + 1)
    });
    distances.min().map_or(7, |distance| distance.min(7))
}

/// The concrete that this concrete powder becomes in water. `None` for other
/// blocks.
fn hardened(state: BlockState) -> Option<BlockState> {
    static CONCRETE: LazyLock<Vec<(u16, BlockState)>> = LazyLock::new(|| {
        let powder = BLOCKS.iter().enumerate().filter_map(|(id, block)| {
            let name = block.name.strip_suffix("_concrete_powder")?;
            let concrete = |block: &&Block| block.name.strip_suffix("_concrete") == Some(name);
            let concrete = BLOCKS.iter().find(concrete)?;
            Some((id as u16, BlockState::new(concrete.default_state)?))
        });
        powder.collect()
    });
    let concrete = CONCRETE.iter().find(|(id, _)| *id == state.block_id());
    concrete.map(|(_, concrete)| *concrete)
}

/// What becomes of a block that replaces `old`: concrete powder does not stay
/// powder in water.
pub fn in_place_of(
    old: BlockState,
    state: BlockState,
    next_to: impl Fn(Direction) -> BlockState,
) -> BlockState {
    let concrete = hardened(state).filter(|_| old.facts().water > 0 || touches_water(next_to));
    concrete.unwrap_or(state)
}

/// Whether the block stops falling in water.
pub fn stops_in_water(state: BlockState) -> bool {
    hardened(state).is_some()
}

/// Whether water next to a block reaches it.
fn touches_water(next_to: impl Fn(Direction) -> BlockState) -> bool {
    let sides = Direction::ALL
        .into_iter()
        .filter(|side| *side != Direction::Down);
    sides.into_iter().any(|side| {
        let other = next_to(side);
        other.facts().water > 0 && !other.has_sturdy_face(side.opposite())
    })
}

/// Whether the block has the blocks around it that it needs.
pub fn is_supported(state: BlockState, next_to: impl Fn(Direction) -> BlockState) -> bool {
    state.facts().supports.is_none_or(|supports| {
        let mut sides = Direction::ALL.into_iter();
        sides.any(|side| supports.contains(side as usize, next_to(side).id()))
    })
}

/// Whether a block like sand falls through this one.
pub fn lets_fall(state: BlockState) -> bool {
    let facts = state.facts();
    let is_liquid = [BlockState::WATER, LAVA]
        .iter()
        .any(|liquid| liquid.block_id() == state.block_id());
    facts.is_air || facts.is_replaceable || is_liquid || is_in(state, TAGS.fire)
}

/// What is left when the block is gone: the water in it or nothing.
pub fn after_breaking(state: BlockState) -> BlockState {
    if state.facts().water > 0 && state.block_id() != BlockState::WATER.block_id() {
        BlockState::WATER
    } else {
        BlockState::AIR
    }
}

/// Where the other half of a door, a tall plant or a bed is.
pub fn other_part(state: BlockState) -> Option<Direction> {
    if let Some(half) = state.property("half") {
        // Young pitcher plants are not tall yet.
        let is_low = matches!(state.property("age"), Some("0" | "1" | "2"));
        return match half {
            "lower" if !is_low => Some(Direction::Up),
            "upper" => Some(Direction::Down),
            _ => None,
        };
    }
    let part = state.property("part")?;
    let facing = Direction::from_name(state.property("facing")?)?;
    Some(if part == "foot" {
        facing
    } else {
        facing.opposite()
    })
}

/// The other half of a door, a tall plant or a bed.
pub fn opposite_part(state: BlockState) -> BlockState {
    let (name, value) = match (state.property("half"), state.property("part")) {
        (Some("lower"), _) => ("half", "upper"),
        (Some(_), _) => ("half", "lower"),
        (_, Some("foot")) => ("part", "head"),
        _ => ("part", "foot"),
    };
    state.with(name, value).unwrap_or(state)
}

/// Whether the block has the shape of a whole cube.
pub fn is_full(state: BlockState) -> bool {
    let shape = state.facts().collision;
    matches!(shape, [part] if part.min == [0.0; 3] && part.max == [1.0; 3])
}

/// A block with two parts after a change of the other part.
fn with_other_part(state: BlockState, other: BlockState) -> Option<BlockState> {
    let is_door = |state: BlockState| state.property("hinge").is_some();
    let is_pair = state.block_id() == other.block_id() || is_door(state) && is_door(other);
    let name = if state.property("half").is_some() {
        "half"
    } else {
        "part"
    };
    let (part, other_part) = (state.property(name)?, other.property(name)?);
    if !is_pair || part == other_part {
        None
    } else if is_door(state) {
        // Both halves are open or closed.
        other.with(name, part)
    } else if let Some(occupied) = other.property("occupied") {
        state.with("occupied", occupied)
    } else {
        Some(state)
    }
}

fn is_stairs(state: BlockState) -> bool {
    let shape = state.property("shape");
    // Rails have shapes with other names.
    shape.is_some_and(|shape| {
        [
            "straight",
            "inner_left",
            "inner_right",
            "outer_left",
            "outer_right",
        ]
        .contains(&shape)
    })
}

/// Whether stairs form a corner with others behind or in front of them.
fn stairs(
    state: BlockState,
    facing: Direction,
    next_to: impl Fn(Direction) -> BlockState,
) -> &'static str {
    // The direction of stairs in the same half of their block.
    let stairs = |side| {
        let other = next_to(side);
        let is_same_half = is_stairs(other) && other.property("half") == state.property("half");
        is_same_half.then(|| other.property("facing").and_then(Direction::from_name))?
    };
    let corner = |side: Direction, is_outer: bool| {
        let other = stairs(side).filter(|other| *other != facing && *other != facing.opposite())?;
        // There is no corner if the stairs go on in a straight line.
        let line = if is_outer { other.opposite() } else { other };
        (stairs(line) != Some(facing)).then_some(facing.clockwise() == other)
    };
    match (corner(facing, true), corner(facing.opposite(), false)) {
        (Some(false), _) => "outer_left",
        (Some(true), _) => "outer_right",
        (None, Some(false)) => "inner_left",
        (None, Some(true)) => "inner_right",
        (None, None) => "straight",
    }
}

/// A wall after a change on one side of it.
fn wall(
    state: BlockState,
    side: Direction,
    is_connected: bool,
    above: BlockState,
) -> Option<BlockState> {
    if side == Direction::Down {
        return None;
    }
    let mut new = state;
    let heights = Direction::HORIZONTAL.map(|direction| {
        let is_connected = if direction == side {
            is_connected
        } else {
            state.property(direction.name()) != Some("none")
        };
        if !is_connected {
            "none"
        } else if is_covered(above, rotated(WALL_TO_NORTH, direction)) {
            "tall"
        } else {
            "low"
        }
    });
    for (direction, height) in Direction::HORIZONTAL.into_iter().zip(heights) {
        new = new.with(direction.name(), height)?;
    }
    let [south, west, north, east] = heights;
    let is_straight = |a: &str, b: &str| (a == "none") == (b == "none");
    let has_post = is_in(above, TAGS.walls) && above.property("up") == Some("true")
        || heights == ["none"; 4]
        || !is_straight(south, north)
        || !is_straight(west, east)
        || [south, north] != ["tall"; 2]
            && [west, east] != ["tall"; 2]
            && (is_in(above, TAGS.wall_post_override) || is_covered(above, POST));
    new.with("up", as_text(has_post))
}

/// Turns a rectangle on the northern side to another one.
fn rotated([min_x, max_x, min_z, max_z]: [f64; 4], side: Direction) -> [f64; 4] {
    match side {
        Direction::South => [min_x, max_x, 1.0 - max_z, 1.0 - min_z],
        Direction::West => [min_z, max_z, min_x, max_x],
        Direction::East => [1.0 - max_z, 1.0 - min_z, min_x, max_x],
        _ => [min_x, max_x, min_z, max_z],
    }
}

/// Whether the bottom of a block touches the whole area below it, given as the
/// lowest and the highest X and Z.
fn is_covered(state: BlockState, [min_x, max_x, min_z, max_z]: [f64; 4]) -> bool {
    let boxes = || {
        state
            .facts()
            .collision
            .iter()
            .filter(|part| part.min[1] <= 0.0)
    };
    // The edges of the parts divide the area into pieces. Each of them is covered
    // completely or not at all.
    let middles = |axis: usize, min: f64, max: f64| {
        let edges = boxes().flat_map(|part| [part.min[axis], part.max[axis]]);
        let mut edges: Vec<_> = edges.filter(|edge| (min..max).contains(edge)).collect();
        edges.extend([min, max]);
        edges.sort_by(f64::total_cmp);
        let pieces: Vec<_> = edges
            .windows(2)
            .map(|edges| (edges[0] + edges[1]) / 2.0)
            .collect();
        pieces
    };
    let has = |x: f64, z: f64| {
        boxes().any(|part| {
            (part.min[0]..=part.max[0]).contains(&x) && (part.min[2]..=part.max[2]).contains(&z)
        })
    };
    let rows = middles(2, min_z, max_z);
    let columns = middles(0, min_x, max_x);
    columns.iter().all(|x| rows.iter().all(|z| has(*x, *z)))
}

fn is_in(state: BlockState, tag: &[u16]) -> bool {
    tag.contains(&state.block_id())
}

fn as_text(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::testing::state;

    fn all_around(name: &str) -> impl Fn(Direction) -> BlockState + Copy {
        let state = state(name);
        move |_| state
    }

    #[test]
    fn candles_and_seagrass_react_like_in_vanilla() {
        let change = |name: &str, around: &str| {
            after_change(state(name), Direction::Down, all_around(around))
        };
        assert_eq!(change("candle", "air"), Some(state("candle")));
        assert_eq!(change("torch", "air"), None);
        assert_eq!(change("torch", "stone"), Some(state("torch")));
        assert_eq!(change("seagrass", "air"), None);
        assert_eq!(change("seagrass", "sand"), Some(state("seagrass")));
        assert_eq!(change("tall_seagrass[half=lower]", "air"), None);
        assert!(!is_supported(state("candle"), all_around("air")));
        assert!(is_supported(state("candle"), all_around("stone")));
    }

    #[test]
    fn broken_blocks_leave_their_water() {
        let left = |name: &str| after_breaking(state(name));
        assert_eq!(left("oak_slab[waterlogged=true]"), state("water"));
        assert_eq!(left("seagrass"), state("water"));
        assert_eq!(left("oak_slab"), state("air"));
        assert_eq!(left("stone"), state("air"));
        assert_eq!(left("water"), state("air"));
        assert_eq!(left("lava"), state("air"));
    }

    /// Results of the official classes for random blocks with random neighbours,
    /// without those that the documentation lists as limitations. Every line has
    /// the state of the block, those below, above and to the north, south, west
    /// and east of it, the side that has changed and the new state. The last
    /// number is 1 if the official game needs one more tick for it.
    const UPDATES: &str = include_str!("../tests/data/updates.txt");

    #[test]
    fn blocks_react_to_their_neighbors_like_in_vanilla() {
        let mut wrong = std::collections::BTreeMap::new();
        let mut count = 0;
        for line in UPDATES.lines() {
            let numbers: Vec<u16> = line
                .split(' ')
                .map(|n| n.parse().expect("a number"))
                .collect();
            let [id, around @ .., side, expected, later] = &numbers[..] else {
                panic!("a wrong line: {line}");
            };
            let read = |id: u16| BlockState::new(id).expect("a state");
            let next_to = |side: Direction| read(around[side as usize]);
            let state = read(*id);
            let new = after_change(state, Direction::ALL[usize::from(*side)], next_to);
            let new = new.unwrap_or(after_breaking(state));
            count += 1;
            if new != read(*expected) {
                let lines: &mut Vec<_> = wrong.entry(state.block().name).or_default();
                lines.push(format!(
                    "{line} {later}: {new:?} instead of {:?}",
                    read(*expected)
                ));
            }
        }
        for (name, lines) in &wrong {
            println!("{name} {} {}", lines.len(), lines[0]);
        }
        assert!(wrong.is_empty(), "{} of {count} blocks", wrong.len());
    }
}
