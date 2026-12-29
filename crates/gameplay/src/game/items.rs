//! What players do with their items.

use std::f64::consts::TAU;

use waterlemon_common::{BlockPos, Vec3};
use waterlemon_protocol::play::{Click, Clientbound, GameMode, ItemStack};

use super::Game;
use crate::entities::{Entity, Kind};
use crate::item::{Stack, take};
use crate::physics;

/// Ticks until an item can be picked up that somebody has thrown away.
const PICKUP_DELAY: i16 = 40;
/// How many stacks a player can throw away in creative mode at once.
const MAX_CREATIVE_THROWS: u32 = 74;
/// How far from the body players pick up items
const REACH: Vec3 = Vec3::new(1.0, 0.5, 1.0);
/// The ID of the player's own inventory
const OWN_INVENTORY: i32 = 0;

impl Game {
    /// Throws a stack in the direction in which the player looks.
    fn throw(&mut self, id: i32, stack: Stack) {
        self.throw_item(
            id,
            Kind::Item {
                stack,
                pickup_delay: PICKUP_DELAY,
                owner: None,
            },
        );
    }

    pub(super) fn throw_item(&mut self, id: i32, item: Kind) {
        let Some(player) = self.players.get(&id) else {
            return;
        };
        let random = &mut self.world.random;
        let direction = player.position.rotation().direction();
        let (turn, speed) = (random.fraction() * TAU, random.fraction() * 0.02);
        let lift = (random.fraction() - random.fraction()) * 0.1 + 0.1;
        let noise = Vec3::new(turn.cos() * speed, lift, turn.sin() * speed);
        self.drop_item(id, item, direction * 0.3 + noise);
    }

    /// Lets a stack fly away from a player.
    pub(super) fn drop_from(&mut self, id: i32, stack: Stack, motion: Vec3) {
        let item = Kind::Item {
            stack,
            pickup_delay: PICKUP_DELAY,
            owner: None,
        };
        self.drop_item(id, item, motion);
    }

    fn drop_item(&mut self, id: i32, item: Kind, motion: Vec3) {
        if let Some(player) = self.players.get(&id) {
            let start = player.eyes() - Vec3::new(0.0, 0.3, 0.0);
            let entity = Entity::new(item, start, motion, &mut self.world.random);
            self.world.spawn(entity);
        }
    }

    /// Wears an item in one of the slots of `minecraft:set_equipment`.
    pub(super) fn wear(&mut self, id: i32, slot: u8, amount: u16) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        if amount == 0 || player.game_mode == GameMode::Creative {
            return;
        }
        if let Some(place) = player.inventory.equipment_mut(slot)
            && place.as_mut().is_some_and(|stack| !stack.wear(amount))
        {
            *place = None;
            let packet = Clientbound::ItemBroken { entity: id, slot };
            self.world.show(player.position.chunk(), None, &packet);
        }
    }

    /// Throws one item from the main hand or all of them.
    pub(super) fn throw_held(&mut self, id: i32, whole_stack: bool) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        if player.game_mode == GameMode::Spectator {
            return;
        }
        let count = if whole_stack { u8::MAX } else { 1 };
        let stack = take(player.inventory.hand_mut(false), count);
        player.shown.has_changed_hand(&player.inventory);
        if let Some(stack) = stack {
            self.throw(id, stack);
        }
    }

    pub(super) fn click(&mut self, id: i32, click: &Click) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        if click.container != OWN_INVENTORY {
            return;
        }
        if player.game_mode == GameMode::Spectator || player.health.is_dead() {
            player.shown.forget();
            return;
        }
        let is_creative = player.game_mode == GameMode::Creative;
        let thrown = player.inventory.click(click, is_creative);
        player.shown.clicked(&player.inventory, click);
        for stack in thrown {
            self.throw(id, stack);
        }
    }

    /// Puts items back that are neither in a slot nor worn.
    pub(super) fn close_inventory(&mut self, id: i32) {
        let player = self.players.get_mut(&id);
        let rest = player.map_or_else(Vec::new, |player| player.inventory.close());
        for stack in rest {
            self.throw(id, stack);
        }
    }

    /// Gives a creative player any stack. A negative slot throws it away.
    pub(super) fn set_creative_slot(&mut self, id: i32, slot: i16, stack: Option<ItemStack>) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        let is_empty = stack.is_none();
        let stack = stack.and_then(Stack::from_client);
        if player.game_mode != GameMode::Creative || stack.is_none() && !is_empty {
            return;
        }
        if slot >= 0 {
            if player.inventory.set(slot, stack) {
                player.shown.has_set(&player.inventory, slot);
            }
        } else if let Some(stack) = stack
            && player.creative_throws.allows(MAX_CREATIVE_THROWS)
        {
            self.throw(id, stack);
        }
    }

    /// Gives the player the items on the ground next to him.
    pub(super) fn pick_up(&mut self, id: i32) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        if player.game_mode == GameMode::Spectator || player.health.is_dead() {
            return;
        }
        let reach = physics::grown(&player.body(), REACH);
        let is_near = |entity: &Entity| {
            let is_ready = match entity.kind {
                Kind::Item {
                    pickup_delay,
                    owner,
                    ..
                } => pickup_delay == 0 && owner.is_none_or(|owner| owner == player.profile.id),
                Kind::FallingBlock { .. } => false,
            };
            is_ready && physics::overlap(&reach, &entity.body())
        };
        let entities = self.world.entities.iter();
        let near = entities.filter(|(_, entity)| is_near(entity));
        let near: Vec<_> = near.map(|(item, _)| *item).collect();
        for item in near {
            let Some(entity) = self.world.entities.get_mut(&item) else {
                continue;
            };
            let Kind::Item { stack, .. } = &mut entity.kind else {
                continue;
            };
            let count = stack.count;
            // In creative mode it does not matter whether there is room.
            if let Some(rest) = player.inventory.add(stack.clone())
                && player.game_mode != GameMode::Creative
            {
                *stack = rest;
                continue;
            }
            let chunk = BlockPos::from(entity.position).into();
            self.world.entities.remove(&item);
            let packet = Clientbound::TakeItem {
                item,
                collector: id,
                count,
            };
            self.world.show(chunk, None, &packet);
        }
    }
}
