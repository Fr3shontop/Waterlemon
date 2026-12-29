//! Clicks on blocks: opening doors and placing new blocks.

use waterlemon_common::{BlockPos, Direction, Vec3};
use waterlemon_protocol::play::{Clientbound, GameMode, SoundSource, Swing, UseOn};
use waterlemon_world::BlockState;

use super::Game;
use crate::entities::Kind;
use crate::placement::{self, Placing};
use crate::{blocks, item, physics};

impl Game {
    /// Handles a click with one of the hands on a block.
    pub(super) fn use_on(&mut self, id: i32, click: UseOn) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        player.handled_action = player.handled_action.max(Some(click.sequence));
        // The client may have used up an item already.
        player
            .shown
            .forget_hand(&player.inventory, click.is_off_hand);
        let from_center = click.cursor - Vec3::new(0.5, 0.5, 0.5);
        let is_near = |distance: f64| distance.abs() <= 1.0;
        let is_possible = player.can_reach(click.block)
            && !player.position.is_teleporting()
            && is_near(from_center.x)
            && is_near(from_center.y)
            && is_near(from_center.z);
        let Some(side) = Direction::ALL.get(click.side) else {
            return;
        };
        if !is_possible || player.game_mode == GameMode::Spectator {
            return;
        }
        let inventory = &player.inventory;
        let holds_something = [false, true]
            .iter()
            .any(|hand| inventory.hand(*hand).is_some());
        let looks_for_place = player.is_sneaking && holds_something;
        let can_open = !looks_for_place && !click.is_off_hand;
        if can_open && self.open(id, click.block) || self.place(id, &click, *side) {
            let hand = if click.is_off_hand {
                Swing::OffHand
            } else {
                Swing::MainHand
            };
            self.swing(id, hand);
        }
    }

    /// Opens or closes a door, a trapdoor or a gate. Returns `false` if the
    /// block is none of them.
    fn open(&mut self, id: i32, pos: BlockPos) -> bool {
        let state = self.world.block(pos);
        let (Some((open, close)), Some(player)) =
            (state.block_facts().open_sounds, self.players.get(&id))
        else {
            return false;
        };
        let is_open = state.property("open") == Some("true");
        let mut new = state.with("open", if is_open { "false" } else { "true" });
        let looks = Direction::from_yaw(player.position.rotation().yaw);
        // Gates never open towards the player.
        if !is_open
            && state.property("in_wall").is_some()
            && state.property("facing") == Some(looks.opposite().name())
        {
            new = new.and_then(|new| new.with("facing", looks.name()));
        }
        let Some(new) = new else {
            return false;
        };
        if self.world.change_block(pos, new) {
            let sound = Clientbound::Sound {
                sound: if is_open { close } else { open },
                source: SoundSource::Blocks,
                position: pos.center(),
                volume: 1.0,
                pitch: 0.9 + self.world.random.fraction() as f32 * 0.1,
            };
            self.world.show(pos.into(), Some(id), &sound);
        }
        true
    }

    /// Places a block from the hand. Returns `false` if there is no room for it.
    fn place(&mut self, id: i32, click: &UseOn, side: Direction) -> bool {
        let Some(player) = self.players.get(&id) else {
            return false;
        };
        let Some(stack) = player.inventory.hand(click.is_off_hand) else {
            return false;
        };
        let facts = stack.facts();
        let (Some(block), true) = (facts.block, player.can_build()) else {
            return false;
        };
        let (is_sneaking, rotation) = (player.is_sneaking, player.position.rotation());
        let grows = |pos, side| {
            let state = self.world.block(pos);
            let is_layer = state
                .property("type")
                .or(state.property("layers"))
                .is_some();
            let can_grow = state.block_id() == block && (!is_sneaking || is_layer);
            let is_upper_half = click.cursor.y > 0.5;
            let more = || placement::with_one_more(state, side, is_upper_half);
            can_grow.then(more).flatten()
        };
        let is_free = |pos| {
            let state = self.world.block(pos);
            // Only the thinnest layer of snow makes room.
            let is_thin = matches!(state.property("layers"), None | Some("1"));
            state.facts().is_replaceable && state.block_id() != block && is_thin
        };
        let new_at = |pos| {
            let how = Placing {
                pos,
                side,
                cursor: click.cursor,
                rotation,
                replaces_clicked: pos == click.block,
            };
            placement::new_state(facts, &how, |pos| self.world.block(pos))
        };
        let next = click.block.next(side);
        let (pos, state) = if let Some(state) = grows(click.block, Some(side)) {
            (click.block, Some(state))
        } else if is_free(click.block) {
            (click.block, new_at(click.block))
        } else if let Some(state) = grows(next, None) {
            (next, Some(state))
        } else if is_free(next) {
            (next, new_at(next))
        } else {
            return false;
        };
        let Some(state) = state else {
            return false;
        };
        // The other half of a door or a bed
        let other = blocks::other_part(state)
            .filter(|_| self.world.block(pos).block_id() != block)
            .map(|side| pos.next(side));
        if other.is_some_and(|other| !self.world.is_changeable(other)) {
            return false;
        }
        if self.is_occupied(pos, state) || !self.world.change_block(pos, state) {
            return false;
        }
        if let Some(other) = other {
            let state = blocks::opposite_part(state);
            let is_wet = placement::holds_water(self.world.block(other));
            self.world
                .change_block(other, placement::with_water(state, is_wet));
        }

        let facts = state.block_facts();
        let sound = Clientbound::Sound {
            sound: facts.place_sound,
            source: SoundSource::Blocks,
            position: pos.center(),
            volume: (facts.sound_volume + 1.0) / 2.0,
            pitch: facts.sound_pitch * 0.8,
        };
        self.world.show(pos.into(), Some(id), &sound);
        if let Some(player) = self.players.get_mut(&id)
            && player.game_mode != GameMode::Creative
        {
            item::take(player.inventory.hand_mut(click.is_off_hand), 1);
        }
        true
    }

    /// Whether somebody stands where the block would be.
    fn is_occupied(&self, pos: BlockPos, state: BlockState) -> bool {
        let players = self.players.values();
        let players = players.filter(|player| player.game_mode != GameMode::Spectator);
        let entities = self.world.entities.values();
        let falling = entities.filter(|entity| matches!(entity.kind, Kind::FallingBlock { .. }));
        let bodies: Vec<_> = players
            .map(|player| player.body())
            .chain(falling.map(|entity| entity.body()))
            .collect();
        physics::shape_at(pos, state)
            .any(|part| bodies.iter().any(|body| physics::overlap(&part, body)))
    }
}
