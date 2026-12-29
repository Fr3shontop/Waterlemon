//! The position of a player and the rules for changing it.

use std::sync::LazyLock;

use waterlemon_common::{BlockPos, ChunkPos, Rotation, Vec3};
use waterlemon_data::Aabb;
use waterlemon_protocol::play::{Clientbound, GameMode, Movement};
use waterlemon_world::{BlockState, ChunkMap};

use crate::blocks::SCAFFOLDING;
use crate::physics::{self, Liquid};

// Vanilla limits of coordinates.
pub const MAX_HORIZONTAL: f64 = 3.0e7;
const MAX_VERTICAL: f64 = 2.0e7;
/// The longest way that a client can report at once, in blocks. The client
/// reports 20 times per second and the fastest fall is below 4 blocks per tick.
const MAX_STEP: f64 = 10.0;
/// The longest way in one tick, for clients whose packets come late.
const MAX_WAY: f64 = 100.0;

pub const WIDTH: f64 = 0.6;
/// Nobody has to stand upright, so the server only checks the height of a
/// sneaking player.
pub const SNEAKING_HEIGHT: f64 = 1.5;
/// Of players who swim or cannot get up
const SWIMMING_HEIGHT: f64 = 0.6;
/// The height that players climb without a jump
const STEP_HEIGHT: f64 = 0.6;
/// How far from the calculated position a client may be, horizontally and
/// vertically
const MAX_DEVIATION: (f64, f64) = (0.25, 0.5);
/// How many ticks a player may stay in the air without falling
const MAX_FLOATING_TICKS: u8 = 80;
/// The upward speed at the start of a jump
const JUMP_SPEED: f64 = 0.42;
const POWDER_SNOW: BlockState = BlockState::named("minecraft:powder_snow");

/// Blocks that catch everyone who falls through them, e.g. ladders.
static SAFE_BLOCKS: LazyLock<&[u16]> =
    LazyLock::new(|| waterlemon_data::tag("minecraft:block", "minecraft:fall_damage_resetting"));

/// The client sent coordinates that are not numbers.
#[derive(Debug, PartialEq, Eq)]
pub struct InvalidMovement;

/// What came out of a movement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Done,
    /// The player has reached the ground after a fall over this distance.
    Landed(f64),
    /// The movement is impossible, so the client must be teleported back.
    Rejected,
}

pub struct PlayerPosition {
    position: Vec3,
    rotation: Rotation,
    teleport_id: i32,
    /// Until the client confirms the last teleport, it still reports positions
    /// from before.
    is_teleporting: bool,
    is_on_ground: bool,
    /// The distance since the start of the fall
    fallen: f64,
    /// How far the player can still go in this tick
    way_left: f64,
    /// The player is in the air and does not fall.
    is_floating: bool,
    floating_ticks: u8,
    /// What is left of the upward speed of a jump
    lift: f64,
}

/// The box of a player in which the server allows no blocks.
fn body(map: &ChunkMap, feet: Vec3) -> Aabb {
    let sneaking = physics::body(feet, WIDTH, SNEAKING_HEIGHT);
    let is_low = physics::depth(map, &sneaking, Liquid::Water) > 0.0
        || !obstacles(map, &sneaking).is_empty();
    if is_low {
        physics::body(feet, WIDTH, SWIMMING_HEIGHT)
    } else {
        sneaking
    }
}

/// Everything that stops players. They climb in scaffolding, so it is not among
/// it.
fn obstacles(map: &ChunkMap, area: &Aabb) -> Vec<Aabb> {
    physics::obstacles(map, area)
        .filter(|(state, _)| state.block_id() != SCAFFOLDING.block_id())
        .map(|(_, part)| part)
        .collect()
}

impl PlayerPosition {
    pub fn new(position: Vec3, rotation: Rotation) -> Self {
        Self {
            position,
            rotation,
            teleport_id: 0,
            is_teleporting: false,
            is_on_ground: true,
            fallen: 0.0,
            way_left: MAX_WAY,
            is_floating: false,
            floating_ticks: 0,
            lift: 0.0,
        }
    }

    /// The place where a player was the last time. Returns `None` if nobody can
    /// be there.
    pub fn saved(position: Vec3, rotation: Rotation) -> Option<Self> {
        Self::is_possible(position, rotation).then(|| Self::new(position, rotation))
    }

    /// Whether somebody can be there. Infinite and undefined numbers are not
    /// possible.
    pub fn is_possible(position: Vec3, rotation: Rotation) -> bool {
        let Vec3 { x, y, z } = position;
        x.abs() <= MAX_HORIZONTAL
            && z.abs() <= MAX_HORIZONTAL
            && y.abs() <= MAX_VERTICAL
            && rotation.yaw.is_finite()
            && rotation.pitch.abs() <= 90.0
    }

    pub fn position(&self) -> Vec3 {
        self.position
    }

    /// The distance since the start of the fall.
    pub fn fallen(&self) -> f64 {
        self.fallen
    }

    /// Goes on with a fall that was interrupted when the player left.
    pub fn resume_fall(&mut self, fallen: f64) {
        self.fallen = fallen.max(0.0);
    }

    pub fn rotation(&self) -> Rotation {
        self.rotation
    }

    /// Whether the client has not confirmed the last teleport yet.
    pub fn is_teleporting(&self) -> bool {
        self.is_teleporting
    }

    pub fn is_on_ground(&self) -> bool {
        self.is_on_ground
    }

    pub fn chunk(&self) -> ChunkPos {
        BlockPos::from(self.position).into()
    }

    /// Puts the client where the server says that the player is.
    pub fn teleport(&mut self) -> Clientbound<'static> {
        self.teleport_id = self.teleport_id.wrapping_add(1);
        self.is_teleporting = true;
        Clientbound::PlayerPosition {
            teleport_id: self.teleport_id,
            position: self.position,
            rotation: self.rotation,
        }
    }

    /// Handles the confirmation of a teleport. Older ones do not count.
    ///
    /// The result is the same as for [`Self::apply`].
    pub fn confirm_teleport(
        &mut self,
        id: i32,
        movement: Movement,
        map: &ChunkMap,
        game_mode: GameMode,
    ) -> Result<Step, InvalidMovement> {
        if id != self.teleport_id {
            return Ok(Step::Done);
        }
        self.is_teleporting = false;
        self.apply(movement, map, game_mode)
    }

    /// Moves the player if the movement is possible.
    pub fn apply(
        &mut self,
        movement: Movement,
        map: &ChunkMap,
        game_mode: GameMode,
    ) -> Result<Step, InvalidMovement> {
        let Movement { position, rotation } = movement;
        let is_valid = position.is_none_or(|to| [to.x, to.y, to.z].iter().all(|v| !v.is_nan()))
            && rotation.is_none_or(|to| to.yaw.is_finite() && to.pitch.is_finite());
        if !is_valid {
            return Err(InvalidMovement);
        }
        if self.is_teleporting {
            return Ok(Step::Done);
        }
        if let Some(Rotation { yaw, pitch }) = rotation {
            self.rotation = Rotation {
                yaw: yaw % 360.0,
                pitch: pitch.clamp(-90.0, 90.0),
            };
        }
        let Some(to) = position else {
            return Ok(Step::Done);
        };
        let to = Vec3 {
            x: to.x.clamp(-MAX_HORIZONTAL, MAX_HORIZONTAL),
            y: to.y.clamp(-MAX_VERTICAL, MAX_VERTICAL),
            z: to.z.clamp(-MAX_HORIZONTAL, MAX_HORIZONTAL),
        };
        // Clients fall slowly until they get the chunks. The server waits.
        if !map.contains(BlockPos::from(self.position).into()) {
            return Ok(Step::Done);
        }
        // The server cannot check anything there.
        if !map.contains(BlockPos::from(to).into()) {
            return Ok(Step::Rejected);
        }
        let way = to - self.position;
        let length = way.length_squared().sqrt();
        if length > MAX_STEP.min(self.way_left) {
            return Ok(Step::Rejected);
        }
        self.way_left -= length;
        if game_mode != GameMode::Spectator && !self.can_go(map, way) {
            return Ok(Step::Rejected);
        }
        self.position = to;
        Ok(self.fall(map, way.y, game_mode))
    }

    /// Whether nothing is in the way.
    fn can_go(&self, map: &ChunkMap, way: Vec3) -> bool {
        if way == Vec3::ZERO {
            return true;
        }
        let old = body(map, self.position);
        let around = |area: &Aabb| obstacles(map, area);
        // Whoever is stuck in a block may leave it.
        if around(&old).is_empty() {
            let done = physics::walk(around, &old, way, STEP_HEIGHT, self.is_on_ground);
            let missing = way - done;
            let (horizontal, vertical) = MAX_DEVIATION;
            if missing.horizontal_squared() > horizontal * horizontal || missing.y.abs() > vertical
            {
                return false;
            }
        }
        let touching = Vec3::new(-1.0e-5, -1.0e-5, -1.0e-5);
        let new = physics::grown(&physics::moved(&old, way), touching);
        !obstacles(map, &new)
            .iter()
            .any(|part| !physics::overlap(part, &old))
    }

    /// Finds out what is below the player after a movement.
    fn fall(&mut self, map: &ChunkMap, up: f64, game_mode: GameMode) -> Step {
        let body = physics::body(self.position, WIDTH, SNEAKING_HEIGHT);
        let was_on_ground = self.is_on_ground;
        self.is_on_ground = physics::is_on_ground(map, &body);
        if up > 0.0 {
            self.fallen = 0.0;
            if was_on_ground && !self.is_on_ground {
                self.lift = JUMP_SPEED;
            }
        } else {
            self.fallen -= up;
        }
        let can_fly = matches!(game_mode, GameMode::Creative | GameMode::Spectator);
        let is_caught = physics::depth(map, &body, Liquid::Water) > 0.0
            || physics::blocks_in(map, &body)
                .map(|(_, state)| state.block_id())
                .any(|block| SAFE_BLOCKS.contains(&block) || block == POWDER_SNOW.block_id());
        if is_caught {
            self.fallen = 0.0;
        }
        // Everything next to the player can be what they stand on.
        let mut around = physics::grown(&body, Vec3::new(0.0625, 0.0625, 0.0625));
        around.min[1] -= 0.55;
        self.is_floating = !can_fly
            && up >= -0.03125
            && physics::blocks_in(map, &around).all(|(_, state)| state.is_air());
        if self.is_on_ground {
            let fallen = std::mem::take(&mut self.fallen);
            if fallen > 0.0 && !can_fly {
                return Step::Landed(fallen);
            }
        }
        Step::Done
    }

    /// Forgets the current fall, e.g. because the player flies.
    pub fn stop_falling(&mut self) {
        self.fallen = 0.0;
    }

    pub fn is_falling(&self) -> bool {
        self.fallen > 0.0
    }

    /// The speed that the server knows. Clients move on their own, so it is only
    /// what is left of a jump.
    pub fn motion(&self) -> Vec3 {
        Vec3::new(0.0, self.lift, 0.0)
    }

    /// Moves the player to any other place. The client must confirm the packet.
    pub fn place(&mut self, position: Vec3, rotation: Rotation) -> Clientbound<'static> {
        *self = Self {
            teleport_id: self.teleport_id,
            ..Self::new(position, rotation)
        };
        self.teleport()
    }

    /// Must be called once per tick.
    pub fn tick(&mut self) {
        self.lift *= 0.98;
        if self.lift < 0.003 {
            self.lift = 0.0;
        }
        self.way_left = (self.way_left + MAX_STEP).min(MAX_WAY);
        self.floating_ticks = if self.is_floating {
            self.floating_ticks.saturating_add(1)
        } else {
            0
        };
    }

    /// Whether the player has been in the air for so long that it must be a
    /// modified client.
    pub fn floats_too_long(&self) -> bool {
        self.floating_ticks > MAX_FLOATING_TICKS
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::testing::world;

    const SOUTH: Rotation = Rotation {
        yaw: 0.0,
        pitch: 0.0,
    };
    const GROUND: f64 = -60.0;
    const SURVIVAL: GameMode = GameMode::Survival;

    fn at(x: f64) -> Vec3 {
        Vec3::new(x, GROUND, 0.5)
    }

    fn to(position: Vec3) -> Movement {
        Movement {
            position: Some(position),
            rotation: None,
        }
    }

    fn block(x: i32, y: i32, name: &'static str) -> (BlockPos, &'static str) {
        (BlockPos::new(x, -60 + y, 0), name)
    }

    fn player(position: Vec3) -> PlayerPosition {
        PlayerPosition::new(position, SOUTH)
    }

    #[test]
    fn small_steps_move_the_player_and_jumps_do_not() {
        let map = world(&[]);
        let mut player = player(at(0.5));
        let mut go = |x| player.apply(to(at(x)), &map, SURVIVAL);
        assert_eq!(go(10.5), Ok(Step::Done));
        assert_eq!(go(20.6), Ok(Step::Rejected));
        assert_eq!(go(f64::INFINITY), Ok(Step::Rejected));
        assert_eq!(go(f64::NAN), Err(InvalidMovement));
        assert_eq!(go(0.4), Ok(Step::Rejected));
        assert_eq!(player.position(), at(10.5));
    }

    #[test]
    fn delayed_steps_are_accepted_until_there_are_too_many() {
        let map = world(&[]);
        let mut player = player(at(0.5));
        let mut run = |count: usize| {
            let steps = (0..count).map(|step| {
                let x = if step % 2 == 0 { 9.5 } else { 0.5 };
                player.apply(to(at(x)), &map, SURVIVAL)
            });
            steps.take_while(|step| *step == Ok(Step::Done)).count()
        };
        assert_eq!(run(50), 11);
        player.tick();
        let step = player.apply(to(at(8.5)), &map, SURVIVAL);
        assert_eq!(step, Ok(Step::Done));
    }

    #[test]
    fn reports_from_before_a_teleport_are_ignored() {
        let map = world(&[]);
        let mut player = player(at(0.5));
        player.teleport();
        player.teleport();

        assert_eq!(player.apply(to(at(5.5)), &map, SURVIVAL), Ok(Step::Done));
        let step = player.confirm_teleport(1, to(at(5.5)), &map, SURVIVAL);
        assert_eq!(step, Ok(Step::Done));
        assert_eq!(player.position(), at(0.5));
        // The confirmation already contains the next position.
        let step = player.confirm_teleport(2, to(at(1.5)), &map, SURVIVAL);
        assert_eq!(step, Ok(Step::Done));
        assert_eq!(player.position(), at(1.5));
        // Even now nonsense is not accepted.
        player.teleport();
        let step = player.apply(to(at(f64::NAN)), &map, SURVIVAL);
        assert_eq!(step, Err(InvalidMovement));
    }

    /// Otherwise the client would be teleported again and again until the chunks
    /// are there.
    #[test]
    fn players_wait_where_the_world_is_not_loaded() {
        let map = world(&[]);
        let mut player = player(at(500.5));
        player.teleport();
        let step = player.confirm_teleport(1, to(at(500.5)), &map, SURVIVAL);
        assert_eq!(step, Ok(Step::Done));
        for way in [Vec3::new(0.0, -0.1, 0.0), Vec3::new(-499.0, 0.0, 0.0)] {
            let step = player.apply(to(at(500.5) + way), &map, SURVIVAL);
            assert_eq!(step, Ok(Step::Done));
            assert_eq!(player.position(), at(500.5));
        }
    }

    #[test]
    fn rotation_is_normalized_and_must_be_finite() {
        let map = world(&[]);
        let mut player = player(at(0.5));
        let mut look = |yaw, pitch| {
            let movement = Movement {
                position: None,
                rotation: Some(Rotation { yaw, pitch }),
            };
            player.apply(movement, &map, SURVIVAL)
        };
        assert_eq!(look(730.0, 100.0), Ok(Step::Done));
        assert_eq!(look(f32::INFINITY, 0.0), Err(InvalidMovement));
        assert_eq!(look(0.0, f32::NAN), Err(InvalidMovement));
        let expected = Rotation {
            yaw: 10.0,
            pitch: 90.0,
        };
        assert_eq!(player.rotation(), expected);
    }

    /// Tries to go from one point to another one.
    fn go(blocks: &[(BlockPos, &str)], from: Vec3, way: Vec3, game_mode: GameMode) -> Step {
        let map = world(blocks);
        let mut player = player(from);
        let step = player
            .apply(to(from + way), &map, game_mode)
            .expect("numbers");
        let expected = if step == Step::Rejected {
            from
        } else {
            from + way
        };
        assert_eq!(player.position(), expected);
        step
    }

    #[test]
    fn nobody_walks_through_blocks() {
        let wall = [block(2, 0, "stone"), block(2, 1, "stone")];
        let way = |x, y| Vec3::new(x, y, 0.0);
        for (from, way) in [
            // Into the wall, through it and through the ground
            (1.5, way(0.6, 0.0)),
            (1.5, way(2.0, 0.0)),
            (1.5, way(0.0, -1.0)),
            (1.5, way(0.0, -9.0)),
        ] {
            for game_mode in [SURVIVAL, GameMode::Adventure, GameMode::Creative] {
                assert_eq!(go(&wall, at(from), way, game_mode), Step::Rejected);
            }
            assert_eq!(go(&wall, at(from), way, GameMode::Spectator), Step::Done);
        }
        // Out of the loaded part of the world
        for game_mode in [SURVIVAL, GameMode::Spectator] {
            assert_eq!(go(&[], at(47.0), way(0.9, 0.0), game_mode), Step::Done);
            assert_eq!(go(&[], at(47.0), way(1.0, 0.0), game_mode), Step::Rejected);
        }
        assert_eq!(go(&wall, at(1.5), way(0.2, 0.0), SURVIVAL), Step::Done);
        assert_eq!(go(&wall, at(1.5), way(-2.0, 0.0), SURVIVAL), Step::Done);
        // Over a slab, and out of a block that has appeared around the player
        let slab = [block(2, 0, "stone_slab")];
        assert_eq!(go(&slab, at(1.5), way(0.4, 0.5), SURVIVAL), Step::Done);
        assert_eq!(go(&slab, at(1.5), way(0.4, 0.0), SURVIVAL), Step::Rejected);
        assert_eq!(go(&wall, at(2.5), way(0.3, 0.0), SURVIVAL), Step::Done);
        assert_eq!(go(&wall, at(2.5), way(1.0, 0.0), SURVIVAL), Step::Done);
    }

    #[test]
    fn players_climb_in_scaffolding() {
        let blocks = [block(2, 0, "scaffolding"), block(2, 1, "scaffolding")];
        for (x, y, way) in [
            (1.5, 0.0, Vec3::new(1.0, 0.0, 0.0)),
            (2.5, 0.0, Vec3::new(0.0, 0.4, 0.0)),
            (2.5, 2.0, Vec3::new(0.0, -0.4, 0.0)),
        ] {
            let from = Vec3::new(x, GROUND + y, 0.5);
            assert_eq!(go(&blocks, from, way, SURVIVAL), Step::Done);
        }
        let mut player = player(Vec3::new(2.5, GROUND + 3.0, 0.5));
        let map = world(&blocks);
        let step = player.apply(to(Vec3::new(2.5, GROUND + 2.0, 0.5)), &map, SURVIVAL);
        assert_eq!(step, Ok(Step::Landed(1.0)));
        assert!(player.is_on_ground());
    }

    #[test]
    fn low_gaps_need_sneaking_or_swimming() {
        let step = Vec3::new(0.5, 0.0, 0.0);
        let sneaking = [block(2, 1, "stone_slab[type=top]")];
        assert_eq!(go(&sneaking, at(1.5), step, SURVIVAL), Step::Done);
        let gap = [block(2, 1, "stone"), block(3, 1, "stone")];
        assert_eq!(go(&gap, at(1.5), step, SURVIVAL), Step::Rejected);
        assert_eq!(go(&gap, at(2.5), step, SURVIVAL), Step::Done);
        let wet = [block(1, 0, "water"), block(2, 1, "stone")];
        assert_eq!(go(&wet, at(1.5), step, SURVIVAL), Step::Done);
    }

    /// Falls from this height in steps of one block and returns the reported
    /// height of the fall.
    fn fall(blocks: &[(BlockPos, &str)], height: i32, game_mode: GameMode) -> Option<f64> {
        let map = world(blocks);
        let start = Vec3::new(0.5, GROUND + f64::from(height), 0.5);
        let mut player = player(start);
        let mut result = None;
        for y in (0..height).rev() {
            let position = Vec3::new(0.5, GROUND + f64::from(y), 0.5);
            let step = player.apply(to(position), &map, game_mode);
            match step.expect("numbers") {
                Step::Done => {}
                Step::Landed(height) => result = Some(height),
                Step::Rejected => panic!("rejected at {y}"),
            }
        }
        assert!(player.is_on_ground());
        result
    }

    #[test]
    fn falls_are_measured_until_the_ground() {
        assert_eq!(fall(&[], 6, SURVIVAL), Some(6.0));
        assert_eq!(fall(&[], 6, GameMode::Creative), None);
        for name in ["water", "ladder", "cobweb"] {
            assert_eq!(fall(&[block(0, 0, name)], 6, SURVIVAL), None, "{name}");
            // The head leaves the block one block later than the feet.
            let result = fall(&[block(0, 2, name)], 6, SURVIVAL);
            assert_eq!(result, Some(1.0), "{name}");
        }

        // Going up ends a fall.
        let map = world(&[]);
        let mut player = player(at(0.5) + Vec3::new(0.0, 5.0, 0.0));
        let mut go = |y| {
            let position = Vec3::new(0.5, GROUND + y, 0.5);
            player.apply(to(position), &map, SURVIVAL)
        };
        assert_eq!(go(1.0), Ok(Step::Done));
        assert_eq!(go(1.5), Ok(Step::Done));
        assert_eq!(go(0.0), Ok(Step::Landed(1.5)));
        assert_eq!(go(0.0), Ok(Step::Done));
    }

    #[test]
    fn floating_in_the_air_is_noticed() {
        let up = Vec3::new(0.0, 5.0, 0.0);
        let floats = |blocks: &[(BlockPos, &str)], from: Vec3, way: Vec3, game_mode| {
            let map = world(blocks);
            let mut player = player(from);
            let step = player.apply(to(from + way), &map, game_mode);
            assert!(step.is_ok_and(|step| step != Step::Rejected));
            let ticks = (0..200).take_while(|_| {
                player.tick();
                !player.floats_too_long()
            });
            let ticks = ticks.count();
            (ticks < 200).then_some(ticks)
        };
        let aside = Vec3::new(0.1, 0.0, 0.0);
        assert_eq!(floats(&[], at(0.5) + up, aside, SURVIVAL), Some(80));
        assert_eq!(floats(&[], at(0.5) + up, aside, GameMode::Creative), None);
        assert_eq!(floats(&[], at(0.5) + up, aside, GameMode::Spectator), None);
        assert_eq!(floats(&[], at(0.5), aside, SURVIVAL), None);
        assert_eq!(
            floats(&[], at(0.5) + up, aside * -1.0 - up * 0.1, SURVIVAL),
            None
        );
        let ladder = [block(0, 5, "ladder")];
        assert_eq!(floats(&ladder, at(0.5) + up, aside, SURVIVAL), None);
    }

    #[test]
    fn floating_ends_on_the_ground() {
        let map = world(&[]);
        let mut player = player(at(0.5) + Vec3::new(0.0, 5.0, 0.0));
        let in_the_air = to(at(0.6) + Vec3::new(0.0, 5.0, 0.0));
        for movement in [in_the_air, to(at(0.6)), in_the_air] {
            assert!(player.apply(movement, &map, SURVIVAL).is_ok());
            for _ in 0..60 {
                player.tick();
            }
            assert!(!player.floats_too_long());
        }
    }
}
