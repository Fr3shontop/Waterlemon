//! The players in the game.

use std::collections::HashSet;
use std::sync::Arc;

use tokio::sync::mpsc::{Receiver, Sender};
use tracing::error;
use waterlemon_common::{BlockPos, GameProfile, Vec3};
use waterlemon_data::Aabb;
use waterlemon_nbt::Compound;
use waterlemon_protocol::play::{Clientbound, GameMode, Serverbound};

use crate::game::Digging;
use crate::health::Health;
use crate::inventory::{Inventory, ShownInventory};
use crate::movement::{PlayerPosition, SNEAKING_HEIGHT, WIDTH};
use crate::nbt::SavedPlayer;
use crate::view::ChunkView;
use crate::{NewPlayer, Outgoing, physics};

/// Chunks in the first group, before the client tells how many it can handle.
/// The same as in vanilla.
const FIRST_BATCH: usize = 9;
const MAX_BATCH: usize = 64;
/// The limit once the client has told how fast it is.
const MAX_OPEN_BATCHES: u8 = 10;

pub struct Player {
    pub profile: GameProfile,
    pub packets: Receiver<Serverbound>,
    outgoing: Sender<Vec<Outgoing>>,
    /// What gets sent at the end of the tick.
    pending: Vec<Outgoing>,
    pub position: PlayerPosition,
    pub view: ChunkView,
    /// Not all chunks around the player are loaded.
    pub is_loading: bool,
    pub batches: Batches,
    pub game_mode: GameMode,
    pub is_sneaking: bool,
    pub is_sprinting: bool,
    pub is_flying: bool,
    pub health: Health,
    /// The player is dead and waits for the chunk with the spawn point.
    pub is_respawning: bool,
    /// The health that the client knows
    shown_health: Option<f32>,
    /// Ticks until the player takes part even if the client does not say that
    /// it shows the world
    loading: u8,
    /// Ticks since the arm has moved
    pub since_swing: u16,
    /// The item in the main hand one tick ago
    last_held: Option<u16>,
    pub inventory: Inventory,
    /// What the client knows of the inventory
    pub shown: ShownInventory,
    /// The entities that the client knows
    pub seen: HashSet<i32>,
    /// Stacks from nowhere that the player has thrown away in creative mode
    pub creative_throws: Throttle,
    pub messages: Throttle,
    /// The last command that the client wants to complete, with the ID of its
    /// request
    pub question: Option<(i32, String)>,
    /// The block that the player breaks at the moment
    pub digging: Option<Digging>,
    /// A block that the client believes to be broken although it needs a little
    /// more time
    pub unfinished: Option<Digging>,
    /// The number of the last action with a block. The client waits for the
    /// result.
    pub handled_action: Option<i32>,
    /// Saved values that the server does not use
    pub other: Compound,
}

/// Clients that do not report that they show the world get so much time.
const MAX_LOADING_TICKS: u8 = 60;
/// Nobody gets hungry yet.
const FOOD: u8 = 20;

/// Counts how often a player does something and forgets one time per second.
#[derive(Debug, Default)]
pub struct Throttle(u32);

impl Throttle {
    const TICKS: u32 = 20;

    /// Counts one more time. Returns `false` if there were `limit` already.
    pub fn allows(&mut self, limit: u32) -> bool {
        let is_allowed = self.0 < limit * Self::TICKS;
        if is_allowed {
            self.0 += Self::TICKS;
        }
        is_allowed
    }

    pub fn tick(&mut self) {
        self.0 = self.0.saturating_sub(1);
    }
}

/// The part of the distance to a block that is not checked. The client may be a
/// little ahead of the server.
const REACH_TOLERANCE: f64 = 1.0;

impl Player {
    /// Lets a player begin at a place or go on there. `radius` is that of the
    /// chunks that the client gets and `game_mode` that of new players.
    pub fn new(
        new: NewPlayer,
        saved: SavedPlayer,
        position: PlayerPosition,
        radius: u8,
        game_mode: GameMode,
    ) -> Self {
        Self {
            profile: new.profile,
            packets: new.packets,
            outgoing: new.outgoing,
            pending: Vec::new(),
            view: ChunkView::new(position.chunk(), radius),
            position,
            is_loading: true,
            batches: Batches::default(),
            game_mode: saved.game_mode.unwrap_or(game_mode),
            is_sneaking: false,
            is_sprinting: false,
            is_flying: saved.is_flying,
            health: saved.health,
            is_respawning: false,
            shown_health: None,
            loading: MAX_LOADING_TICKS,
            since_swing: 0,
            last_held: None,
            inventory: saved.inventory,
            shown: ShownInventory::default(),
            seen: HashSet::new(),
            creative_throws: Throttle::default(),
            messages: Throttle::default(),
            question: None,
            digging: None,
            unfinished: None,
            handled_action: None,
            other: saved.other,
        }
    }

    pub fn body(&self) -> Aabb {
        let height = if self.is_sneaking {
            SNEAKING_HEIGHT
        } else {
            1.8
        };
        physics::body(self.position.position(), WIDTH, height)
    }

    pub fn eyes(&self) -> Vec3 {
        let height = if self.is_sneaking { 1.27 } else { 1.62 };
        self.position.position() + Vec3::new(0.0, height, 0.0)
    }

    /// Whether the player is alive and the client shows the world.
    pub fn is_active(&self) -> bool {
        self.loading == 0 && !self.health.is_dead()
    }

    /// Protects the player until the client shows the world.
    pub fn wait_for_client(&mut self) {
        self.loading = MAX_LOADING_TICKS;
        self.shown_health = None;
    }

    pub fn has_loaded(&mut self) {
        self.loading = 0;
    }

    /// The strength of a hit now, at most 1. It takes some time after every
    /// movement of the arm, depending on the weapon.
    pub fn strength(&self) -> f32 {
        let held = self.inventory.hand(false);
        let speed = 4.0 + held.map_or(0.0, |stack| stack.facts().attack_speed);
        ((f32::from(self.since_swing) + 0.5) * speed / 20.0).min(1.0)
    }

    /// Must be called once per tick.
    pub fn tick(&mut self) {
        self.creative_throws.tick();
        self.messages.tick();
        self.position.tick();
        self.health.tick();
        self.loading = self.loading.saturating_sub(1);
        self.since_swing = self.since_swing.saturating_add(1);
        let held = self.inventory.hand(false).map(|stack| stack.item);
        if held != self.last_held {
            self.last_held = held;
            self.since_swing = 0;
        }
    }

    /// Whether the player may break and place blocks.
    pub fn can_build(&self) -> bool {
        matches!(self.game_mode, GameMode::Survival | GameMode::Creative)
    }

    pub fn can_reach(&self, block: BlockPos) -> bool {
        let reach = if self.game_mode == GameMode::Creative {
            5.0
        } else {
            4.5
        };
        let corner = block.corner();
        let end = corner + Vec3::new(1.0, 1.0, 1.0);
        let block = Aabb {
            min: [corner.x, corner.y, corner.z],
            max: [end.x, end.y, end.z],
        };
        let limit: f64 = reach + REACH_TOLERANCE;
        physics::distance_squared(&block, self.eyes()) < limit * limit
    }

    /// Sends the health if it has changed.
    pub fn show_health(&mut self) {
        let health = self.health.points();
        if self.shown_health != Some(health) {
            self.shown_health = Some(health);
            self.send(&Clientbound::Health { health, food: FOOD });
        }
    }

    /// Sends what has changed in the inventory.
    pub fn show_inventory(&mut self) {
        let Self {
            inventory,
            shown,
            pending,
            ..
        } = self;
        shown.update(inventory, |packet| {
            pending.extend(encode(packet).map(Outgoing::Packet));
        });
    }

    pub fn send(&mut self, packet: &Clientbound<'_>) {
        if let Some(packet) = encode(packet) {
            self.send_encoded(packet);
        }
    }

    pub fn send_encoded(&mut self, packet: Arc<[u8]>) {
        self.pending.push(Outgoing::Packet(packet));
    }

    pub fn send_message(&mut self, message: Outgoing) {
        self.pending.push(message);
    }

    /// Passes everything to the network. Returns `false` if the player is gone
    /// or does not read fast enough.
    pub fn flush(&mut self) -> bool {
        self.pending.is_empty()
            || self
                .outgoing
                .try_send(std::mem::take(&mut self.pending))
                .is_ok()
    }
}

/// Encodes a packet that may go to many players.
pub fn encode(packet: &Clientbound<'_>) -> Option<Arc<[u8]>> {
    match packet.encode() {
        Ok(packet) => Some(packet.into()),
        Err(error) => {
            // Only a mistake in the server can cause this.
            error!(%error, "a packet cannot be encoded");
            None
        }
    }
}

/// How many chunks a client can handle. Like in vanilla, it confirms every
/// group of chunks.
#[derive(Debug)]
pub struct Batches {
    /// Chunks that the client can handle in one tick.
    size: usize,
    /// Groups that the client has not confirmed yet.
    open: u8,
    max_open: u8,
}

impl Default for Batches {
    fn default() -> Self {
        Self {
            size: FIRST_BATCH,
            open: 0,
            max_open: 1,
        }
    }
}

impl Batches {
    /// The number of chunks that may be sent now.
    pub fn allowed(&self) -> usize {
        if self.open < self.max_open {
            self.size
        } else {
            0
        }
    }

    pub fn sent(&mut self) {
        self.open += 1;
    }

    pub fn confirmed(&mut self, chunks_per_tick: f32) {
        // Negative values and those that are not numbers become 0.
        self.size = (chunks_per_tick as usize).clamp(1, MAX_BATCH);
        self.open = self.open.saturating_sub(1);
        self.max_open = MAX_OPEN_BATCHES;
    }
}
