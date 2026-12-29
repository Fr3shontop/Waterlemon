//! The players in the game.

use std::sync::Arc;

use tokio::sync::mpsc::{Receiver, Sender};
use tracing::error;
use waterlemon_common::GameProfile;
use waterlemon_protocol::play::{Clientbound, Serverbound};

use crate::movement::PlayerPosition;
use crate::view::ChunkView;
use crate::{NewPlayer, Outgoing};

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
}

impl Player {
    pub fn new(new: NewPlayer, position: PlayerPosition, radius: u8) -> Self {
        Self {
            profile: new.profile,
            packets: new.packets,
            outgoing: new.outgoing,
            pending: Vec::new(),
            view: ChunkView::new(position.chunk(), radius),
            position,
            is_loading: true,
            batches: Batches::default(),
        }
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
