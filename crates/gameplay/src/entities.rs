//! Items on the ground and falling blocks.

use uuid::Uuid;
use waterlemon_common::{BlockPos, ChunkPos, Direction, Random, Vec3};
use waterlemon_data::Aabb;
use waterlemon_nbt::Compound;
use waterlemon_world::{BlockState, ChunkMap};

use crate::item::Stack;
use crate::physics::{self, Liquid};
use crate::world::World;
use crate::{DIMENSION, blocks, placement};

/// A block whose six faces are complete.
const ALL_FACES: u8 = 0b11_1111;

/// Something in the world that moves by itself. Players are not among them.
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    pub uuid: Uuid,
    /// The middle of its lower side.
    pub position: Vec3,
    /// In blocks per tick.
    pub motion: Vec3,
    pub is_on_ground: bool,
    /// In ticks.
    pub age: i32,
    /// It moves in a way that clients do not expect.
    pub is_surprising: bool,
    pub kind: Kind,
    /// Saved values that the server does not use
    pub other: Compound,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Item {
        stack: Stack,
        /// Ticks until somebody can pick it up.
        pickup_delay: i16,
        /// The only player who can pick it up, if it is not for everybody
        owner: Option<Uuid>,
    },
    FallingBlock {
        state: BlockState,
        /// Where it was before
        start: BlockPos,
    },
}

/// Items sink with this speed per tick, falling blocks as well.
const GRAVITY: f64 = 0.04;
/// What the air leaves of a motion per tick.
const AIR_DRAG: f64 = 0.98;
/// Ticks until an item vanishes.
const MAX_ITEM_AGE: i32 = 6000;
/// Ticks until a block that still falls becomes an item.
const MAX_FALL_TIME: i32 = 600;
/// The same if it is above or below the world.
const MAX_FALL_TIME_OUTSIDE: i32 = 100;
/// Ticks until an item from a block or an entity can be picked up.
const PICKUP_DELAY: i16 = 10;
/// Nobody can pick up items with this delay.
const NEVER: i16 = i16::MAX;
/// Items of this age do not get older.
const FOREVER: i32 = i16::MIN as i32;
/// Entities so far below the world are gone.
pub const VOID_DEPTH: f64 = 64.0;

impl Entity {
    pub fn new(kind: Kind, position: Vec3, motion: Vec3, random: &mut Random) -> Self {
        let bytes = [(); 16].map(|()| random.below(256) as u8);
        Self {
            uuid: uuid::Builder::from_random_bytes(bytes).into_uuid(),
            position,
            motion,
            is_on_ground: false,
            age: 0,
            is_surprising: false,
            kind,
            other: Compound::new(),
        }
    }

    pub fn item(stack: Stack, position: Vec3, motion: Vec3, random: &mut Random) -> Self {
        let kind = Kind::Item {
            stack,
            pickup_delay: PICKUP_DELAY,
            owner: None,
        };
        Self::new(kind, position, motion, random)
    }

    pub fn chunk(&self) -> ChunkPos {
        BlockPos::from(self.position).into()
    }

    pub fn body(&self) -> Aabb {
        let size = match self.kind {
            Kind::Item { .. } => 0.25,
            Kind::FallingBlock { .. } => 0.98,
        };
        physics::body(self.position, size, size)
    }

    /// Moves until something is in the way.
    fn go(&mut self, map: &ChunkMap) {
        let around = |area: &Aabb| {
            physics::obstacles(map, area)
                .map(|(_, part)| part)
                .collect()
        };
        let way = physics::walk(around, &self.body(), self.motion, 0.0, false);
        self.is_on_ground = self.motion.y < 0.0 && way.y != self.motion.y;
        self.position = self.position + way;
        // Whatever stops the movement in one direction ends it.
        let left = |wanted: f64, done: f64| if wanted == done { wanted } else { 0.0 };
        self.motion.x = left(self.motion.x, way.x);
        self.motion.y = left(self.motion.y, way.y);
        self.motion.z = left(self.motion.z, way.z);
    }
}

impl World {
    pub(crate) fn move_entities(&mut self) {
        let ids: Vec<_> = self.entities.keys().copied().collect();
        for id in ids {
            // Another one may have taken it in.
            let Some(mut entity) = self.entities.remove(&id) else {
                continue;
            };
            if !self.chunks.map.is_surrounded(entity.chunk()) {
                self.entities.insert(id, entity);
                continue;
            }
            if entity.age != FOREVER {
                entity.age = entity.age.saturating_add(1);
            }
            let is_left = match entity.kind {
                Kind::Item { .. } => self.move_item(id, &mut entity),
                Kind::FallingBlock { state, .. } => self.move_falling_block(&mut entity, state),
            };
            if is_left && entity.position.y >= f64::from(DIMENSION.min_y) - VOID_DEPTH {
                self.entities.insert(id, entity);
            }
        }
    }

    /// Returns `false` if the item is gone.
    fn move_item(&mut self, id: i32, item: &mut Entity) -> bool {
        if let Kind::Item { pickup_delay, .. } = &mut item.kind
            && *pickup_delay != NEVER
        {
            *pickup_delay = (*pickup_delay - 1).max(0);
        }
        let map = &self.chunks.map;
        let (before, start) = (item.motion, item.position);
        let body = item.body();
        let is_in = |liquid| physics::depth(map, &body, liquid) > 0.1;
        let float = |motion: Vec3, drag: f64| {
            let lift = if motion.y < 0.06 { 0.0005 } else { 0.0 };
            Vec3::new(motion.x * drag, motion.y + lift, motion.z * drag)
        };
        if is_in(Liquid::Water) {
            item.motion = float(item.motion, 0.99);
        } else if is_in(Liquid::Lava) {
            item.motion = float(item.motion, 0.95);
        } else {
            item.motion.y -= GRAVITY;
        }

        let is_resting = item.is_on_ground && item.motion.horizontal_squared() <= 1.0e-5;
        // Resting items only look from time to time whether they can fall.
        let time = self.ticks + i64::from(id);
        if !is_resting || time % 4 == 0 {
            if physics::is_free(map, &body) {
                item.go(map);
            } else {
                item.motion = way_out(map, &body, item.motion, &mut self.random);
                item.position = item.position + item.motion;
                item.is_on_ground = false;
            }
            let mut drag = AIR_DRAG;
            if item.is_on_ground {
                let below = BlockPos::from(item.position - Vec3::new(0.0, 0.999_999, 0.0));
                let below = map.block(below).unwrap_or(BlockState::AIR);
                drag *= f64::from(below.block_facts().friction);
            }
            item.motion = Vec3::new(
                item.motion.x * drag,
                item.motion.y * AIR_DRAG,
                item.motion.z * drag,
            );
        }
        item.is_surprising |= (item.motion - before).length_squared() > 0.01;

        let has_moved = BlockPos::from(start) != BlockPos::from(item.position);
        let is_left = time % if has_moved { 2 } else { 40 } != 0 || self.merge(item);
        is_left && item.age < MAX_ITEM_AGE
    }

    /// Puts the item together with equal ones next to it. Returns `false` if
    /// another one has taken it in.
    fn merge(&mut self, item: &mut Entity) -> bool {
        let area = physics::grown(&item.body(), Vec3::new(0.5, 0.0, 0.5));
        let Kind::Item {
            stack,
            pickup_delay,
            owner,
        } = &mut item.kind
        else {
            return true;
        };
        if *pickup_delay == NEVER || item.age == FOREVER {
            return true;
        }
        let mut merged = Vec::new();
        for (id, other) in &mut self.entities {
            if !physics::overlap(&area, &other.body()) {
                continue;
            }
            let Kind::Item {
                stack: other_stack,
                pickup_delay: other_delay,
                owner: other_owner,
            } = &mut other.kind
            else {
                continue;
            };
            let count = stack.count.saturating_add(other_stack.count);
            let is_special = *other_delay == NEVER || other.age == FOREVER || owner != other_owner;
            if is_special || !stack.is_same(other_stack) || count > stack.max_count() {
                continue;
            }
            let delay = (*pickup_delay).max(*other_delay);
            let age = item.age.min(other.age);
            // The larger stack stays where it is.
            if other_stack.count < stack.count {
                (stack.count, *pickup_delay, item.age) = (count, delay, age);
                merged.push(*id);
            } else {
                (other_stack.count, *other_delay, other.age) = (count, delay, age);
                return false;
            }
        }
        for id in merged {
            self.entities.remove(&id);
        }
        true
    }

    /// Returns `false` if it has become a block or an item.
    fn move_falling_block(&mut self, block: &mut Entity, state: BlockState) -> bool {
        block.motion.y -= GRAVITY;
        block.go(&self.chunks.map);
        block.motion = block.motion * AIR_DRAG;
        let pos = BlockPos::from(block.position);
        let old = self.block(pos);
        let is_in_water = old.facts().water > 0 && blocks::stops_in_water(state);
        if block.is_on_ground || is_in_water {
            let next_to = |side| self.block(pos.next(side));
            let fits = old.facts().is_replaceable
                && (is_in_water || !blocks::lets_fall(next_to(Direction::Down)))
                && state.is_supported(|offset| self.block(pos.at(offset)));
            let new = placement::with_water(state, placement::holds_water(old));
            let new = blocks::in_place_of(old, new, next_to);
            if fits && self.change_block(pos, new) {
                return false;
            }
        } else {
            let highest = DIMENSION.top();
            let is_outside = !(DIMENSION.min_y + 1..highest).contains(&pos.y);
            if block.age <= MAX_FALL_TIME && !(is_outside && block.age > MAX_FALL_TIME_OUTSIDE) {
                return true;
            }
        }
        if let Some(stack) = Stack::new(state.block_facts().item, 1) {
            let mut offset = || self.random.fraction() * 0.2 - 0.1;
            let motion = Vec3::new(offset(), 0.2, offset());
            let item = Entity::item(stack, block.position, motion, &mut self.random);
            self.spawn(item);
        }
        false
    }
}

/// The motion of an item that is inside of a block: to the nearest free side.
fn way_out(map: &ChunkMap, body: &Aabb, motion: Vec3, random: &mut Random) -> Vec3 {
    let center = [0, 1, 2].map(|axis| (body.min[axis] + body.max[axis]) / 2.0);
    let center = Vec3::new(center[0], center[1], center[2]);
    let pos = BlockPos::from(center);
    let inside = center - pos.corner();
    let distance = |side: Direction| match side {
        Direction::Down => inside.y,
        Direction::Up => 1.0 - inside.y,
        Direction::North => inside.z,
        Direction::South => 1.0 - inside.z,
        Direction::West => inside.x,
        Direction::East => 1.0 - inside.x,
    };
    let is_open = |side: &Direction| {
        let next = map.block(pos.next(*side)).unwrap_or(BlockState::AIR);
        next.facts().sturdy_faces != ALL_FACES
    };
    let sides = Direction::ALL
        .into_iter()
        .filter(|side| *side != Direction::Down);
    let nearest = sides
        .filter(is_open)
        .min_by(|a, b| distance(*a).total_cmp(&distance(*b)));
    let [x, y, z] = nearest.unwrap_or(Direction::Up).offset().map(f64::from);
    let speed = random.fraction() * 0.2 + 0.1;
    let slowed = motion * 0.75;
    let along = |step: f64, other: f64| if step == 0.0 { other } else { step * speed };
    Vec3::new(along(x, slowed.x), along(y, slowed.y), along(z, slowed.z))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::testing::{TestWorld, stack};

    const GROUND: f64 = -60.0;
    const STILL: Vec3 = Vec3::ZERO;

    fn drop(world: &mut World, name: &str, count: u8, position: Vec3, motion: Vec3) -> i32 {
        let item = Entity::item(stack(name, count), position, motion, &mut Random::new(1));
        world.spawn(item)
    }

    fn ticks(world: &mut World, count: usize) {
        for _ in 0..count {
            world.tick();
        }
    }

    fn assert_near(a: Vec3, b: Vec3) {
        assert!((a - b).length_squared() < 1e-9, "{a:?} is not {b:?}");
    }

    #[test]
    fn items_fall_and_come_to_rest() {
        let mut world = TestWorld::new(&[]);
        let start = Vec3::new(3.5, GROUND + 3.0, 3.5);
        let id = drop(&mut world, "stick", 1, start, Vec3::new(0.1, 0.0, 0.0));
        world.tick();
        let item = &world.entities[&id];
        assert_near(item.position, start + Vec3::new(0.1, -0.04, 0.0));
        assert_near(item.motion, Vec3::new(0.098, -0.0392, 0.0));
        assert!(!item.is_on_ground);
        ticks(&mut world, 60);
        let item = &world.entities[&id];
        assert!(item.is_on_ground);
        assert_eq!(item.position.y, GROUND);
        assert!((4.0..5.5).contains(&item.position.x), "{item:?}");
        let resting = item.position;
        ticks(&mut world, 10);
        assert_near(world.entities[&id].position, resting);
    }

    #[test]
    fn walls_stop_items() {
        let wall = BlockPos::new(5, -60, 3);
        let mut world = TestWorld::new(&[(wall, "stone")]);
        let start = Vec3::new(4.5, GROUND, 3.5);
        let id = drop(&mut world, "stick", 1, start, Vec3::new(0.9, 0.0, 0.0));
        ticks(&mut world, 5);
        let item = &world.entities[&id];
        assert_near(item.position, Vec3::new(4.875, GROUND, 3.5));
        assert_eq!(item.motion.x, 0.0);
    }

    #[test]
    fn items_float_up_in_water_and_sink_through_the_air() {
        let water: Vec<_> = (-60..-55)
            .map(|y| (BlockPos::new(3, y, 3), "water"))
            .collect();
        let mut world = TestWorld::new(&water);
        let start = Vec3::new(3.5, GROUND + 0.5, 3.5);
        let id = drop(&mut world, "stick", 1, start, STILL);
        ticks(&mut world, 100);
        assert!(world.entities[&id].position.y > GROUND + 1.0);
    }

    #[test]
    fn items_leave_solid_blocks() {
        let mut world = TestWorld::new(&[(BlockPos::new(3, -60, 3), "stone")]);
        let start = Vec3::new(3.2, GROUND + 0.3, 3.5);
        let id = drop(&mut world, "stick", 1, start, STILL);
        ticks(&mut world, 40);
        assert!(world.entities[&id].position.x <= 2.875);
    }

    #[test]
    fn equal_items_next_to_each_other_become_one_stack() {
        let mut world = TestWorld::new(&[]);
        let at = |x| Vec3::new(x, GROUND, 3.5);
        let large = drop(&mut world, "stick", 40, at(3.5), STILL);
        let small = drop(&mut world, "stick", 20, at(4.0), STILL);
        // Does not fit into either of them.
        let too_many = drop(&mut world, "stick", 50, at(3.2), STILL);
        let other = drop(&mut world, "stone", 3, at(3.5), STILL);
        let distant = drop(&mut world, "stick", 1, at(5.5), STILL);
        let owned = drop(&mut world, "stick", 1, at(3.5), STILL);
        if let Kind::Item { owner, .. } = &mut world.entities.get_mut(&owned).expect("it").kind {
            *owner = Some(Uuid::from_u128(1));
        }
        if let Kind::Item { pickup_delay, .. } =
            &mut world.entities.get_mut(&small).expect("it").kind
        {
            *pickup_delay = 100;
        }
        ticks(&mut world, 41);
        let left: Vec<_> = world.entities.keys().copied().collect();
        assert_eq!(left, [large, too_many, other, distant, owned]);
        let Kind::Item {
            stack,
            pickup_delay,
            ..
        } = &world.entities[&large].kind
        else {
            panic!("no item");
        };
        // Nobody can pick up the second part earlier than before.
        assert!(stack.count == 60 && *pickup_delay > 50, "{pickup_delay}");
    }

    #[test]
    fn items_vanish_after_five_minutes_and_in_the_void() {
        let mut world = TestWorld::new(&[]);
        let position = Vec3::new(3.5, GROUND, 3.5);
        let id = drop(&mut world, "stick", 1, position, STILL);
        ticks(&mut world, 5999);
        assert!(world.entities.contains_key(&id));
        world.tick();
        assert!(world.entities.is_empty());

        drop(&mut world, "stick", 1, Vec3::new(3.5, -127.0, 3.5), STILL);
        ticks(&mut world, 3);
        assert!(!world.entities.is_empty());
        ticks(&mut world, 10);
        assert!(world.entities.is_empty());
    }

    #[test]
    fn some_items_stay_forever() {
        let mut world = TestWorld::new(&[]);
        let at = |x| Vec3::new(x, GROUND + 0.5, 3.5);
        let first = drop(&mut world, "stick", 1, at(3.5), STILL);
        let second = drop(&mut world, "stick", 1, at(3.5), STILL);
        let third = drop(&mut world, "stick", 1, at(9.5), STILL);
        let entities = &mut world.entities;
        entities.get_mut(&first).expect("it").age = FOREVER;
        for item in [second, third] {
            let item = entities.get_mut(&item).expect("it");
            let Kind::Item { pickup_delay, .. } = &mut item.kind else {
                panic!("no item");
            };
            *pickup_delay = NEVER;
        }
        ticks(&mut world, 5000);
        // Nobody is taken in by another one.
        assert_eq!(world.entities.len(), 3);
        assert_eq!(world.entities[&first].age, FOREVER);
        for item in [second, third] {
            let is_locked = |kind: &Kind| matches!(kind, Kind::Item { pickup_delay, .. } if *pickup_delay == NEVER);
            assert!(is_locked(&world.entities[&item].kind));
        }
        // They fall like all others.
        world.change_block(BlockPos::new(3, -61, 3), BlockState::AIR);
        ticks(&mut world, 1100);
        assert_eq!(world.entities.len(), 1);
        assert!(world.entities[&first].position.y < GROUND);
    }

    #[test]
    fn entities_wait_where_the_world_is_not_loaded() {
        let mut world = TestWorld::new(&[]);
        let position = Vec3::new(500.5, 0.0, 3.5);
        let id = drop(&mut world, "stick", 1, position, STILL);
        ticks(&mut world, 5);
        assert_eq!(world.entities[&id].position, position);
        assert_eq!(world.entities[&id].age, 0);
    }
}
