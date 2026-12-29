//! The game: a thread that owns the world and everything in it.
//!
//! Twenty times per second it handles what the players did, changes the world
//! and tells the players about it. Nothing in this thread waits for the network
//! or the disk.

mod blocks;
mod chunk_packet;
mod chunks;
mod drops;
mod entities;
mod game;
mod health;
mod inventory;
mod item;
mod metrics;
mod movement;
mod nbt;
mod physics;
mod placement;
mod player;
mod saving;
#[cfg(test)]
mod testing;
mod tracking;
mod view;
mod world;

use std::convert::Infallible;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tracing::{debug, warn};
use waterlemon_common::{ChunkPos, GameProfile};
use waterlemon_permissions::Permissions;
use waterlemon_protocol::EncodeError;
use waterlemon_protocol::play::{Clientbound, GameMode, Serverbound};
use waterlemon_protocol::text::Text;
use waterlemon_world::{Chunk, Dimension, Level, Storage, StorageError};

use crate::chunk_packet::encode_chunk;
use crate::game::Game;

/// Vanilla has 20 ticks per second as well.
const TICK: Duration = Duration::from_millis(50);
/// After a longer delay, the missed ticks are skipped.
const MAX_DELAY: Duration = Duration::from_secs(2);
/// The only dimension of the server.
const DIMENSION: Dimension = Dimension::OVERWORLD;
/// Players that wait for the next tick to join.
const MAX_JOINING: usize = 64;
/// Commands from the console that wait for the next tick.
const MAX_WAITING_COMMANDS: usize = 16;

/// Received packets of a player that wait for the next tick. When the queue is
/// full, the network stops reading from the player.
pub const MAX_WAITING_PACKETS: usize = 256;
/// Ticks whose packets wait until a player receives them. After that the player
/// is removed.
pub const MAX_WAITING_TICKS: usize = 600;

/// The rules of the game.
#[derive(Debug, Clone)]
pub struct Settings {
    /// How far players see, in chunks.
    pub view_distance: u8,
    /// Only shown to the clients.
    pub max_players: u16,
    /// Whether Mojang confirmed the players.
    pub online_mode: bool,
    /// For players who join for the first time. The others keep theirs.
    pub game_mode: GameMode,
}

/// A player who wants to join.
///
/// The player leaves when the sender of `packets` is dropped.
#[derive(Debug)]
pub struct NewPlayer {
    pub profile: GameProfile,
    /// Should have room for [`MAX_WAITING_PACKETS`].
    pub packets: mpsc::Receiver<Serverbound>,
    /// Gets everything of a tick at once and should have room for
    /// [`MAX_WAITING_TICKS`].
    pub outgoing: mpsc::Sender<Vec<Outgoing>>,
}

/// Something that a player gets from the game, in this order.
#[derive(Debug, Clone)]
pub enum Outgoing {
    /// An encoded packet.
    Packet(Arc<[u8]>),
    Chunks(ChunkBatch),
    /// Nothing comes after this.
    Disconnect(Text),
}

/// Chunks that are not encoded yet, because that takes long.
#[derive(Debug, Clone)]
pub struct ChunkBatch(Vec<(ChunkPos, Arc<Chunk>)>);

impl ChunkBatch {
    /// Returns the packets for these chunks. Takes about a millisecond for
    /// every chunk.
    pub fn encode(&self) -> Result<Vec<Vec<u8>>, EncodeError> {
        let count = u16::try_from(self.0.len()).unwrap_or(u16::MAX);
        let start = [Clientbound::ChunkBatchStart.encode()];
        let end = [Clientbound::ChunkBatchFinished { count }.encode()];
        let chunks = self
            .0
            .iter()
            .map(|(position, chunk)| encode_chunk(*position, chunk));
        start.into_iter().chain(chunks).chain(end).collect()
    }
}

/// Why the game ended.
#[derive(Debug, thiserror::Error)]
pub enum GameError {
    #[error("cannot start the thread of the game")]
    Thread(#[source] io::Error),
    #[error("the world was not saved completely")]
    Storage(#[from] StorageError),
    #[error("a mistake in the server stopped the game, the reason is in the log")]
    Panic,
}

/// The thread of the game. It stops when this is dropped.
#[derive(Debug)]
pub struct GameThread {
    /// Never used, but the game ends without it.
    running: Sender<Infallible>,
    thread: JoinHandle<Result<(), GameError>>,
}

/// How the rest of the server talks to the game.
#[derive(Debug)]
pub struct GameLink {
    /// Lets players join. It closes when the game has ended or when somebody
    /// stops the server with a command.
    pub players: mpsc::Sender<NewPlayer>,
    /// Runs commands with all permissions. The answers are in the log.
    pub console: mpsc::Sender<String>,
}

impl GameThread {
    /// Starts the game in an opened world.
    pub fn start(
        storage: Storage,
        level: Level,
        settings: Settings,
        permissions: Permissions,
    ) -> Result<(Self, GameLink), GameError> {
        let (players, joins) = mpsc::channel(MAX_JOINING);
        let (console, commands) = mpsc::channel(MAX_WAITING_COMMANDS);
        let (running, stop) = channel();
        let game = Game::new(storage, level, settings, permissions, joins, commands);
        let thread = thread::Builder::new()
            .name("game".into())
            .spawn(move || run(game, &stop))
            .map_err(GameError::Thread)?;
        Ok((Self { running, thread }, GameLink { players, console }))
    }

    /// Ends the game and waits until the world is saved. Blocks the thread.
    pub fn stop(self) -> Result<(), GameError> {
        drop(self.running);
        // Another panic can only come from saving the world.
        self.thread.join().unwrap_or(Err(GameError::Panic))
    }
}

/// Runs the game until `stop` is closed, then saves the world, even after a
/// panic.
fn run(mut game: Game, stop: &Receiver<Infallible>) -> Result<(), GameError> {
    // The panic may have left the current tick half done. If it happened during a
    // change of a block, the chunks around it are gone from the map and stay on
    // the disk as they were saved last.
    let result = catch_unwind(AssertUnwindSafe(|| run_ticks(&mut game, stop)));
    game.close()?;
    result.map_err(|_| GameError::Panic)
}

fn run_ticks(game: &mut Game, stop: &Receiver<Infallible>) {
    let mut next = Instant::now();
    while stop.try_recv() == Err(TryRecvError::Empty) {
        let start = Instant::now();
        game.tick();
        let delay = start.saturating_duration_since(next);
        if let Some(report) = game.metrics.add(delay, start.elapsed()) {
            debug!(
                average = ?report.average, longest = ?report.longest,
                longest_delay = ?report.longest_delay, "the ticks of the last minute"
            );
        }
        next += TICK;
        let now = Instant::now();
        let delay = now.saturating_duration_since(next);
        if delay > MAX_DELAY {
            let skipped = delay.as_millis() / TICK.as_millis();
            warn!(skipped, "the server is too slow, ticks are skipped");
            next = now;
        }
        thread::sleep(next.saturating_duration_since(now));
    }
}
