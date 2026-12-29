//! The blocks of the world and how they change.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use waterlemon_common::{BlockPos, ChunkPos, Direction, Random, Vec3};
use waterlemon_protocol::play::Clientbound;
use waterlemon_world::{BlockState, Level};

use crate::chunks::Chunks;
use crate::entities::{Entity, Kind};
use crate::item::Stack;
use crate::player::encode;
use crate::saving::StoredEntities;
use crate::{DIMENSION, blocks, drops};

/// How many blocks react to their neighbours in one tick. The rest waits, so
/// that a chain reaction cannot stop the server.
const MAX_UPDATES: usize = 10_000;
/// Ticks until a block like sand starts to fall.
const FALL_DELAY: i64 = 2;

/// The loaded part of the world with everything in it except for the players.
pub struct World {
    pub chunks: Chunks,
    pub level: Level,
    pub random: Random,
    /// By their IDs, which they share with the players.
    pub entities: BTreeMap<i32, Entity>,
    /// By their chunks. Those without any are left out.
    pub stored: HashMap<ChunkPos, StoredEntities>,
    last_id: i32,
    /// The number of ticks since the start of the server.
    pub ticks: i64,
    /// Blocks that have changed in this tick.
    changed: HashMap<ChunkPos, HashSet<BlockPos>>,
    /// Blocks with the side on which something has changed.
    updates: VecDeque<(BlockPos, Direction)>,
    /// Blocks that may fall, with the tick in which they do.
    falls: VecDeque<(i64, BlockPos)>,
    /// What players see and hear at some place.
    effects: Vec<Effect>,
}

/// A packet for all players who have a chunk.
pub struct Effect {
    pub chunk: ChunkPos,
    /// The player who knows it already.
    pub except: Option<i32>,
    pub packet: Arc<[u8]>,
}

impl World {
    pub fn new(chunks: Chunks, level: Level, random: Random) -> Self {
        Self {
            chunks,
            level,
            random,
            entities: BTreeMap::new(),
            stored: HashMap::new(),
            last_id: 0,
            ticks: 0,
            changed: HashMap::new(),
            updates: VecDeque::new(),
            falls: VecDeque::new(),
            effects: Vec::new(),
        }
    }

    /// An ID for a new player or entity.
    pub fn next_id(&mut self) -> i32 {
        self.last_id += 1;
        self.last_id
    }

    /// Air if the block is not loaded or outside of the world.
    pub fn block(&self, pos: BlockPos) -> BlockState {
        self.chunks.map.block(pos).unwrap_or(BlockState::AIR)
    }

    /// Whether the block can be changed: it is in the world and loaded together
    /// with everything around it.
    pub fn is_changeable(&self, pos: BlockPos) -> bool {
        self.chunks.map.block(pos).is_some() && self.chunks.map.is_surrounded(pos.into())
    }

    /// Changes a block and lets those next to it react in the next tick. Returns
    /// `false` where the world is not loaded.
    pub fn change_block(&mut self, pos: BlockPos, new: BlockState) -> bool {
        let Some(old) = self.chunks.map.set_block(pos, new) else {
            return false;
        };
        if old != new {
            self.changed.entry(pos.into()).or_default().insert(pos);
            let around = Direction::ALL.map(|side| (pos.next(side), side.opposite()));
            self.updates.extend(around);
            self.may_fall(pos, new);
        }
        true
    }

    /// Breaks a block and leaves the stacks. The breaker sees it without the
    /// help of the server. Returns `false` if there is nothing to break.
    pub fn break_block(&mut self, pos: BlockPos, breaker: Option<i32>, drops: Vec<Stack>) -> bool {
        let old = self.block(pos);
        if old.is_air() || !self.change_block(pos, blocks::after_breaking(old)) {
            return false;
        }
        let state = old.id();
        self.show(
            pos.into(),
            breaker,
            &Clientbound::BlockBroken { block: pos, state },
        );
        for stack in drops {
            self.pop_out(pos, stack);
        }
        true
    }

    /// Lets a stack jump out of a block.
    fn pop_out(&mut self, pos: BlockPos, stack: Stack) {
        let mut offset = |range: f64| (self.random.fraction() * 2.0 - 1.0) * range;
        let position = pos.center() + Vec3::new(offset(0.25), offset(0.25) - 0.125, offset(0.25));
        let motion = Vec3::new(offset(0.1), 0.2, offset(0.1));
        let item = Entity::item(stack, position, motion, &mut self.random);
        self.spawn(item);
    }

    /// Adds an entity and returns its ID.
    pub fn spawn(&mut self, entity: Entity) -> i32 {
        let id = self.next_id();
        self.entities.insert(id, entity);
        id
    }

    /// Sends a packet to all players who have the chunk at the end of the tick.
    pub fn show(&mut self, chunk: ChunkPos, except: Option<i32>, packet: &Clientbound<'_>) {
        self.effects.extend(encode(packet).map(|packet| Effect {
            chunk,
            except,
            packet,
        }));
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// Returns the blocks that have changed since the last call.
    pub fn take_changed(&mut self) -> HashMap<ChunkPos, HashSet<BlockPos>> {
        std::mem::take(&mut self.changed)
    }

    /// Lets everything happen that does not depend on players.
    pub fn tick(&mut self) {
        self.ticks += 1;
        self.update_blocks();
        self.let_blocks_fall();
        self.move_entities();
    }

    fn update_blocks(&mut self) {
        for _ in 0..MAX_UPDATES {
            let Some((pos, side)) = self.updates.pop_front() else {
                break;
            };
            let old = self.block(pos);
            if old.is_air() {
                continue;
            }
            match blocks::after_change(old, side, |offset| self.block(pos.at(offset))) {
                Some(new) if new == old => self.may_fall(pos, old),
                Some(new) => {
                    self.change_block(pos, new);
                }
                None => {
                    let drops = drops::drops(old, None, &mut self.random);
                    self.break_block(pos, None, drops);
                }
            }
        }
    }

    fn may_fall(&mut self, pos: BlockPos, state: BlockState) {
        if state.block_facts().falls {
            self.falls.push_back((self.ticks + FALL_DELAY, pos));
        }
    }

    fn let_blocks_fall(&mut self) {
        while let Some((_, pos)) = self.falls.pop_front_if(|(tick, _)| *tick <= self.ticks) {
            let state = self.block(pos);
            let is_free = blocks::lets_fall(self.block(pos.next(Direction::Down)));
            if !state.block_facts().falls || !is_free || pos.y < DIMENSION.min_y {
                continue;
            }
            if self.change_block(pos, blocks::after_breaking(state)) {
                let dry = state.with("waterlogged", "false").unwrap_or(state);
                let position = pos.corner() + Vec3::new(0.5, 0.0, 0.5);
                let kind = Kind::FallingBlock {
                    state: dry,
                    start: pos,
                };
                let entity = Entity::new(kind, position, Vec3::ZERO, &mut self.random);
                self.spawn(entity);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::testing::{TestWorld, state};

    const GROUND: i32 = -60;

    fn at(x: i32, y: i32, z: i32) -> BlockPos {
        BlockPos::new(x, y, z)
    }

    fn items(world: &World) -> Vec<(&'static str, u8)> {
        let items = world
            .entities
            .values()
            .filter_map(|entity| match &entity.kind {
                Kind::Item { stack, .. } => {
                    Some((&stack.name()["minecraft:".len()..], stack.count))
                }
                Kind::FallingBlock { .. } => None,
            });
        items.collect()
    }

    fn broken(world: &mut World) -> Vec<(ChunkPos, Option<i32>, Arc<[u8]>)> {
        let effects = world.take_effects();
        effects
            .into_iter()
            .map(|effect| (effect.chunk, effect.except, effect.packet))
            .collect()
    }

    #[test]
    fn blocks_break_when_they_lose_what_holds_them() {
        let (base, top) = (at(3, GROUND, 3), at(3, GROUND + 1, 3));
        let mut world = TestWorld::new(&[(base, "stone"), (top, "torch")]);
        let pebble = vec![crate::testing::stack("cobblestone", 1)];
        assert!(world.break_block(base, Some(7), pebble));
        world.tick();
        assert_eq!(world.block(base), BlockState::AIR);
        assert_eq!(world.block(top), BlockState::AIR);
        assert_eq!(items(&world), [("cobblestone", 1), ("torch", 1)]);

        // The breaker has already seen the first block break.
        let packet = |block, name: &str| {
            let state = state(name).id();
            encode(&Clientbound::BlockBroken { block, state }).expect("a packet")
        };
        let chunk = ChunkPos { x: 0, z: 0 };
        let expected = [
            (chunk, Some(7), packet(base, "stone")),
            (chunk, None, packet(top, "torch")),
        ];
        assert_eq!(broken(&mut world), expected);
        assert_eq!(broken(&mut world), []);

        let mut changed: Vec<_> = world
            .take_changed()
            .remove(&chunk)
            .expect("changes")
            .into_iter()
            .collect();
        changed.sort_by_key(|pos| pos.y);
        assert_eq!(changed, [base, top]);
        assert!(world.take_changed().is_empty());
    }

    #[test]
    fn nothing_breaks_outside_of_the_world() {
        let mut world = TestWorld::new(&[]);
        assert!(!world.break_block(at(0, 400, 0), None, Vec::new()));
        assert!(!world.break_block(at(5000, GROUND, 0), None, Vec::new()));
        // There is nothing to break either.
        assert!(!world.break_block(at(0, GROUND, 0), None, Vec::new()));
        assert!(broken(&mut world).is_empty() && world.take_changed().is_empty());
    }

    #[test]
    fn doors_break_as_a_whole_and_drop_one_item() {
        let (low, high) = (at(3, GROUND, 3), at(3, GROUND + 1, 3));
        for part in [low, high] {
            let mut world = TestWorld::new(&[]);
            assert!(world.change_block(high, state("oak_door[half=upper]")));
            assert!(world.change_block(low, state("oak_door[half=lower]")));
            world.tick();
            assert_eq!(world.block(low), state("oak_door[half=lower]"));
            let drops = drops::drops(world.block(part), None, &mut Random::new(1));
            world.break_block(part, None, drops);
            world.tick();
            assert!(world.block(low).is_air() && world.block(high).is_air());
            assert_eq!(items(&world), [("oak_door", 1)]);
        }
    }

    #[test]
    fn fences_connect_when_their_neighbor_appears() {
        let mut world = TestWorld::new(&[(at(3, GROUND, 3), "oak_fence")]);
        world.change_block(at(4, GROUND, 3), state("oak_fence[west=true]"));
        world.tick();
        assert_eq!(world.block(at(3, GROUND, 3)), state("oak_fence[east=true]"));
        world.break_block(at(4, GROUND, 3), None, Vec::new());
        world.tick();
        assert_eq!(world.block(at(3, GROUND, 3)), state("oak_fence"));
    }

    #[test]
    fn water_stays_where_a_wet_block_was() {
        let pos = at(3, GROUND, 3);
        let mut world = TestWorld::new(&[(pos, "oak_slab[waterlogged=true]")]);
        world.break_block(pos, None, Vec::new());
        assert_eq!(world.block(pos), BlockState::WATER);
    }

    #[test]
    fn sand_falls_down_and_becomes_a_block_again() {
        let start = at(3, GROUND + 5, 3);
        let mut world = TestWorld::new(&[]);
        world.change_block(start, BlockState::SAND);
        world.tick();
        assert_eq!(
            (world.block(start), world.entities.len()),
            (BlockState::SAND, 0)
        );
        world.tick();
        assert_eq!(
            (world.block(start), world.entities.len()),
            (BlockState::AIR, 1)
        );
        let entity = world.entities.values().next().expect("the sand");
        assert_eq!(entity.position.x, 3.5);
        assert!(
            matches!(entity.kind, Kind::FallingBlock { state, .. } if state == BlockState::SAND)
        );
        for _ in 0..40 {
            world.tick();
        }
        assert_eq!(world.block(at(3, GROUND, 3)), BlockState::SAND);
        assert!(world.entities.is_empty());

        // A block on the ground stays, also when something changes next to it.
        world.change_block(at(4, GROUND, 3), BlockState::STONE);
        for _ in 0..5 {
            world.tick();
        }
        assert_eq!(world.block(at(3, GROUND, 3)), BlockState::SAND);
    }

    #[test]
    fn concrete_powder_becomes_hard_in_water() {
        // The lowest layer of a pool, two blocks deep
        let mut world = TestWorld::new(&[]);
        let pos = |y| BlockPos::new(0, -60 + y, 0);
        for side in Direction::HORIZONTAL {
            for y in 0..2 {
                assert!(world.change_block(pos(y).next(side), BlockState::STONE));
            }
        }
        for y in 0..2 {
            assert!(world.change_block(pos(y), BlockState::WATER));
        }
        assert!(world.change_block(pos(5), state("red_concrete_powder")));
        for _ in 0..40 {
            world.tick();
        }
        // It stops at the surface.
        assert_eq!(world.block(pos(1)), state("red_concrete"));
        assert_eq!(world.block(pos(0)), BlockState::WATER);
        assert!(world.entities.is_empty());

        // Water that comes next to it is enough, but not water below it.
        let beside = pos(0).next(Direction::East).next(Direction::East);
        assert!(world.change_block(beside, state("red_concrete_powder")));
        world.tick();
        assert_eq!(world.block(beside), state("red_concrete_powder"));
        assert!(world.change_block(beside.next(Direction::East), BlockState::WATER));
        world.tick();
        assert_eq!(world.block(beside), state("red_concrete"));
    }

    #[test]
    fn scaffolding_needs_a_near_support() {
        let mut world = TestWorld::new(&[]);
        let pos = |x| BlockPos::new(x, -59, 0);
        let scaffolding = |distance: i32| state(&format!("scaffolding[distance={distance}]"));
        assert!(world.change_block(BlockPos::new(-3, -60, 0), BlockState::STONE));
        for x in -3..3 {
            assert!(world.change_block(pos(x), scaffolding(x + 3)));
        }
        world.tick();
        for x in -3..3 {
            assert_eq!(world.block(pos(x)).block_id(), scaffolding(0).block_id());
        }
        // Without its support everything breaks.
        assert!(world.change_block(BlockPos::new(-3, -60, 0), BlockState::AIR));
        world.tick();
        for x in -3..3 {
            assert!(world.block(pos(x)).is_air(), "{x}");
        }
    }

    #[test]
    fn falling_blocks_become_items_where_they_do_not_fit() {
        let torch = at(3, GROUND, 3);
        let mut world = TestWorld::new(&[(torch, "torch")]);
        world.change_block(at(3, GROUND + 4, 3), BlockState::SAND);
        for _ in 0..40 {
            world.tick();
        }
        assert_eq!(world.block(torch), state("torch"));
        assert_eq!(items(&world), [("sand", 1)]);
    }

    #[test]
    fn removed_support_lets_a_whole_column_fall() {
        let blocks: Vec<_> = (1..5).map(|y| (at(3, GROUND + y, 3), "gravel")).collect();
        let mut world = TestWorld::new(&blocks);
        world.change_block(at(3, GROUND, 3), BlockState::STONE);
        world.tick();
        world.break_block(at(3, GROUND, 3), None, Vec::new());
        for _ in 0..60 {
            world.tick();
        }
        for y in 0..4 {
            assert_eq!(world.block(at(3, GROUND + y, 3)), BlockState::GRAVEL);
        }
        assert!(world.block(at(3, GROUND + 4, 3)).is_air());
        assert!(world.entities.is_empty());
    }

    #[test]
    fn chain_reactions_are_spread_over_several_ticks() {
        let mut world = TestWorld::new(&[]);
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..10 {
                    world.change_block(at(x, GROUND + y, z), BlockState::STONE);
                }
            }
        }
        let waiting = world.updates.len();
        assert_eq!(waiting, 16 * 16 * 10 * 6);
        world.tick();
        assert_eq!(world.updates.len(), waiting - MAX_UPDATES);
        world.tick();
        assert!(world.updates.is_empty());
    }

    #[test]
    fn items_jump_out_of_the_middle_of_a_block() {
        let pos = at(3, GROUND, 3);
        let mut world = TestWorld::new(&[(pos, "stone")]);
        world.break_block(pos, None, vec![crate::testing::stack("cobblestone", 1)]);
        let (_, item) = world.entities.first_key_value().expect("an item");
        let from_center = item.position - Vec3::new(3.5, f64::from(GROUND) + 0.375, 3.5);
        assert!(
            [from_center.x, from_center.y, from_center.z]
                .iter()
                .all(|d| d.abs() <= 0.25)
        );
        assert_eq!(item.motion.y, 0.2);
        assert!(item.motion.x.abs() <= 0.1 && item.motion.z.abs() <= 0.1);
        assert!(matches!(
            item.kind,
            Kind::Item {
                pickup_delay: 10,
                ..
            }
        ));
    }
}
