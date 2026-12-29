//! Breaking blocks.

use waterlemon_common::BlockPos;
use waterlemon_protocol::play::{Clientbound, DigAction, GameMode};
use waterlemon_world::BlockState;

use super::Game;
use crate::physics::{self, Liquid};
use crate::player::Player;
use crate::world::World;
use crate::{blocks, drops};

/// Which part of the work the client has to do until it says that a block is
/// broken. It may count a little faster than the server.
const ENOUGH: f32 = 0.7;

/// A block that a player breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Digging {
    block: BlockPos,
    /// The tick in which it began
    start: i64,
    /// The cracks that others see, from 0 to 9
    stage: u8,
}

impl Game {
    pub(super) fn dig(&mut self, id: i32, action: DigAction, block: BlockPos, sequence: i32) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        player.handled_action = player.handled_action.max(Some(sequence));
        let is_same = |digging: &Digging| digging.block == block;
        let state = self.world.block(block);
        match action {
            DigAction::Abort => self.stop_digging(id),
            _ if state.is_air() || !player.can_build() || !player.can_reach(block) => {}
            DigAction::Start if progress(player, &self.world, state) >= 1.0 => {
                self.stop_digging(id);
                self.break_block(id, block);
            }
            DigAction::Start => {
                self.stop_digging(id);
                if let Some(player) = self.players.get_mut(&id) {
                    player.digging = Some(Digging {
                        block,
                        start: self.world.ticks,
                        stage: 0,
                    });
                }
                self.show_cracks(id, block, Some(0));
            }
            DigAction::Stop => {
                if let Some(digging) = player.digging.take_if(|digging| is_same(digging)) {
                    let ticks = self.world.ticks - digging.start + 1;
                    if progress(player, &self.world, state) * ticks as f32 >= ENOUGH {
                        self.show_cracks(id, block, None);
                        self.break_block(id, block);
                    } else {
                        // The rest happens without the player.
                        player.unfinished = Some(digging);
                    }
                }
            }
        }
    }

    /// Lets the cracks grow and finishes what the client has finished too early.
    pub(super) fn keep_digging(&mut self, id: i32) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        let world = &self.world;
        let work = |digging: &Digging| {
            let ticks = world.ticks - digging.start + 1;
            progress(player, world, world.block(digging.block)) * ticks as f32
        };
        let unfinished = player.unfinished;
        let digging = player.digging.or(unfinished);
        let is_ready = unfinished.is_some_and(|digging| work(&digging) >= 1.0);
        let stage = digging.map(|digging| (work(&digging) * 10.0).min(9.0) as u8);

        if let Some(digging) = unfinished
            && world.block(digging.block).is_air()
        {
            player.unfinished = None;
        }
        if let Some(digging) = player.digging
            && world.block(digging.block).is_air()
        {
            return self.stop_digging(id);
        }
        if let (Some(digging), Some(stage)) = (digging, stage)
            && digging.stage != stage
        {
            let both = [&mut player.digging, &mut player.unfinished];
            for digging in both.into_iter().flatten() {
                digging.stage = stage;
            }
            self.show_cracks(id, digging.block, Some(stage));
        }
        if is_ready && let Some(digging) = unfinished {
            if let Some(player) = self.players.get_mut(&id) {
                player.unfinished = None;
            }
            self.show_cracks(id, digging.block, None);
            self.break_block(id, digging.block);
        }
    }

    pub(super) fn stop_digging(&mut self, id: i32) {
        let digging = self
            .players
            .get_mut(&id)
            .and_then(|player| player.digging.take());
        if let Some(digging) = digging {
            self.show_cracks(id, digging.block, None);
        }
    }

    /// Shows the cracks to all others, the client of the player has its own.
    fn show_cracks(&mut self, id: i32, block: BlockPos, stage: Option<u8>) {
        let cracks = Clientbound::BlockDestruction {
            entity: id,
            block,
            stage,
        };
        self.world.show(block.into(), Some(id), &cracks);
    }

    /// Breaks a block with the held tool.
    fn break_block(&mut self, id: i32, pos: BlockPos) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        let state = self.world.block(pos);
        let facts = state.block_facts();
        let hand = player.inventory.hand_mut(false);
        let tool = hand.as_ref().and_then(|stack| stack.facts().tool.as_ref());
        if player.game_mode == GameMode::Creative {
            if tool.is_some_and(|tool| !tool.breaks_in_creative) {
                return;
            }
            // Otherwise the other half would leave an item.
            if let Some(side) = blocks::other_part(state) {
                let other = self.world.block(pos.next(side));
                if other.block_id() == state.block_id() {
                    self.world.break_block(pos.next(side), Some(id), Vec::new());
                }
            }
            self.world.break_block(pos, Some(id), Vec::new());
            return;
        }
        let is_correct = is_correct(player, state);
        let hand = player.inventory.hand_mut(false);
        let drops = if is_correct {
            drops::drops(state, hand.as_ref(), &mut self.world.random)
        } else {
            Vec::new()
        };
        if self.world.break_block(pos, Some(id), drops)
            && facts.hardness != 0.0
            && let Some(stack) = hand
            && let Some(tool) = &stack.facts().tool
            && !stack.wear(tool.damage_per_block)
        {
            *hand = None;
        }
    }
}

/// Whether the block leaves its items for the held tool.
fn is_correct(player: &Player, state: BlockState) -> bool {
    let held = player.inventory.hand(false);
    let tool = held.and_then(|stack| stack.facts().tool.as_ref());
    !state.block_facts().needs_tool || tool.is_some_and(|tool| tool.is_correct(state.block_id()))
}

/// Which part of a block the player breaks in one tick.
fn progress(player: &Player, world: &World, state: BlockState) -> f32 {
    let hardness = state.block_facts().hardness;
    if player.game_mode == GameMode::Creative {
        return 1.0;
    } else if hardness < 0.0 {
        return 0.0;
    }
    let held = player.inventory.hand(false);
    let tool = held.and_then(|stack| stack.facts().tool.as_ref());
    let mut speed = tool.map_or(1.0, |tool| tool.speed(state.block_id()));
    let eyes = physics::body(player.eyes(), 0.01, 0.01);
    if physics::depth(&world.chunks.map, &eyes, Liquid::Water) > 0.0 {
        speed *= 0.2;
    }
    if !player.position.is_on_ground() {
        speed /= 5.0;
    }
    let work = if is_correct(player, state) {
        30.0
    } else {
        100.0
    };
    speed / hardness / work
}
