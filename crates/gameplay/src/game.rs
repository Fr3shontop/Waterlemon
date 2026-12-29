//! What happens in every tick.

mod digging;
mod placing;

use std::collections::BTreeMap;
use std::sync::Arc;

use tokio::sync::mpsc::Receiver;
use tokio::sync::mpsc::error::TryRecvError;
use tracing::{debug, info};
use waterlemon_common::{BlockPos, ChunkPos, GameProfile, Random, Rotation, Vec3};
use waterlemon_protocol::play::{Clientbound, Login, Serverbound};
use waterlemon_world::{Chunk, Generator, HeightMap, Level, Storage, StorageError};

use crate::chunks::{Chunks, Request};
use crate::movement::{InvalidMovement, PlayerPosition, Step};
use crate::player::{Player, encode};
use crate::view::{at_offset, nearest_first};
use crate::world::World;
use crate::{ChunkBatch, DIMENSION, MAX_WAITING_PACKETS, NewPlayer, Outgoing, Settings};
pub use digging::Digging;

/// The client counts the time by itself, this only corrects it.
const TIME_INTERVAL: i64 = 20;
/// How often everything that changed is saved, in ticks. A crash of the
/// computer loses at most this much.
const SAVE_INTERVAL: i64 = 1200;

const INVALID_MOVEMENT: &str = "multiplayer.disconnect.invalid_player_movement";
const FLYING: &str = "multiplayer.disconnect.flying";
const DUPLICATE_LOGIN: &str = "multiplayer.disconnect.duplicate_login";

/// The world and everything in it.
pub struct Game {
    settings: Settings,
    world: World,
    joins: Receiver<NewPlayer>,
    /// Players whose first chunk is not loaded yet.
    arriving: Vec<NewPlayer>,
    /// By the ID of their entity.
    players: BTreeMap<i32, Player>,
    /// How far the chunks reach that players get. The client only shows a chunk
    /// when it has all chunks around it, so this is one more than it shows.
    sent_radius: u8,
    /// The chunks around a player that have to be loaded, starting with the
    /// nearest. Again one more, because light needs all neighbours.
    around: Vec<ChunkPos>,
}

impl Game {
    pub fn new(
        storage: Storage,
        level: Level,
        settings: Settings,
        joins: Receiver<NewPlayer>,
    ) -> Self {
        let sent_radius = settings.view_distance.saturating_add(1);
        Self {
            sent_radius,
            around: nearest_first(sent_radius.saturating_add(1)),
            settings,
            world: World::new(Chunks::new(storage), level, Random::unpredictable()),
            joins,
            arriving: Vec::new(),
            players: BTreeMap::new(),
        }
    }

    pub fn tick(&mut self) {
        self.world.level.time += 1;
        self.world.level.day_time += 1;
        self.accept_players();
        self.receive_packets();
        self.world.chunks.tick(self.world.level.time);
        self.world.tick();
        self.tick_players();
        self.send_changes();
        self.update_views();
        if self.world.level.time % TIME_INTERVAL == 0 {
            let time = self.time_packet();
            self.broadcast(&time);
        }
        if self.world.ticks % SAVE_INTERVAL == 0 {
            self.world.chunks.save_all(&self.world.level);
        }
        self.flush();
    }

    /// Saves everything.
    pub fn close(self) -> Result<(), StorageError> {
        info!("saving the world");
        self.world.chunks.close(&self.world.level)
    }

    /// Lets the waiting players in as soon as they have a place to stand on.
    fn accept_players(&mut self) {
        while let Ok(player) = self.joins.try_recv() {
            self.world
                .chunks
                .need(self.world.level.spawn.into(), &[HERE]);
            self.arriving.push(player);
        }
        if self.arriving.is_empty() {
            return;
        }
        let spawn = ChunkPos::from(self.world.level.spawn);
        let state = self.world.chunks.request(spawn);
        if matches!(state, Request::Waiting | Request::Rejected) {
            return;
        }
        let chunk = self.world.chunks.map.get(spawn).map(|(chunk, _)| chunk);
        let place = chunk.map_or(self.world.level.spawn, |chunk| {
            place_to_stand(chunk, self.world.level.spawn)
        });
        for player in std::mem::take(&mut self.arriving) {
            self.add_player(player, place);
            self.world.chunks.release(spawn, &[HERE]);
        }
    }

    fn add_player(&mut self, new: NewPlayer, place: BlockPos) {
        // The network has already told the older session to end.
        let older = self
            .players
            .iter()
            .find_map(|(id, player)| (player.profile.id == new.profile.id).then_some(*id));
        if let Some(id) = older {
            self.disconnect(id, DUPLICATE_LOGIN);
        }

        let id = self.world.next_id();
        let position = Vec3 {
            x: f64::from(place.x) + 0.5,
            y: place.y.into(),
            z: f64::from(place.z) + 0.5,
        };
        let rotation = Rotation {
            yaw: 0.0,
            pitch: 0.0,
        };
        let position = PlayerPosition::new(position, rotation);
        let game_mode = self.settings.game_mode;
        let mut player = Player::new(new, position, self.sent_radius, game_mode);
        let GameProfile { name, id: uuid, .. } = &player.profile;
        info!(player = name, id = %uuid, "joined");

        player.send(&Clientbound::Login(&Login {
            player_id: id,
            dimension: DIMENSION.name,
            dimension_type: DIMENSION.type_id,
            max_players: self.settings.max_players,
            view_distance: self.settings.view_distance,
            simulation_distance: self.settings.view_distance,
            hashed_seed: 0,
            game_mode,
            is_flat: self.world.level.generator == Generator::Flat,
            portal_cooldown: 0,
            sea_level: self.world.level.generator.sea_level(),
            online_mode: self.settings.online_mode,
        }));
        let teleport = player.position.teleport();
        player.send(&teleport);
        let profile = player.profile.clone();
        player.send(&Clientbound::PlayerInfo {
            profile: &profile,
            game_mode,
        });
        player.send(&self.time_packet());
        player.send(&Clientbound::ChunksLoadStart);
        player.send(&Clientbound::ChunkCenter(player.view.center()));
        self.world.chunks.need(player.view.center(), &self.around);
        self.players.insert(id, player);
    }

    /// Tells the player why the connection ends and removes the player.
    fn disconnect(&mut self, id: i32, reason: &'static str) {
        if let Some(player) = self.players.get_mut(&id) {
            player.send_message(Outgoing::Disconnect(reason));
            // Fails only if the player is already gone.
            let _ = player.flush();
        }
        self.remove_player(id);
    }

    fn remove_player(&mut self, id: i32) {
        self.stop_digging(id);
        if let Some(player) = self.players.remove(&id) {
            self.world
                .chunks
                .release(player.view.center(), &self.around);
        }
    }

    fn receive_packets(&mut self) {
        let ids: Vec<_> = self.players.keys().copied().collect();
        for id in ids {
            // The queue may be filled again in the meantime.
            for _ in 0..MAX_WAITING_PACKETS {
                let Some(player) = self.players.get_mut(&id) else {
                    break;
                };
                match player.packets.try_recv() {
                    Ok(packet) => self.handle(id, packet),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => self.remove_player(id),
                }
            }
        }
    }

    fn handle(&mut self, id: i32, packet: Serverbound) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        let map = &self.world.chunks.map;
        let game_mode = player.game_mode;
        let moved = match packet {
            Serverbound::AcceptTeleport { id, movement } => player
                .position
                .confirm_teleport(id, movement, map, game_mode),
            Serverbound::Move(movement) => player.position.apply(movement, map, game_mode),
            Serverbound::ChunkBatchReceived { chunks_per_tick } => {
                return player.batches.confirmed(chunks_per_tick);
            }
            Serverbound::Dig {
                action,
                block,
                sequence,
            } => return self.dig(id, action, block, sequence),
            Serverbound::UseOn(action) => return self.use_on(id, action),
            Serverbound::Sneak(is_sneaking) => {
                player.is_sneaking = is_sneaking;
                return;
            }
            // The network handles the first one.
            _ => return,
        };
        match moved {
            Ok(Step::Done | Step::Landed(_)) => {}
            Ok(Step::Rejected) => {
                let teleport = player.position.teleport();
                player.send(&teleport);
            }
            Err(InvalidMovement) => {
                self.disconnect(id, INVALID_MOVEMENT);
                return;
            }
        }
        let (from, to) = (player.view.center(), player.position.chunk());
        if from != to {
            player.send(&Clientbound::ChunkCenter(to));
            for outside in player.view.move_to(to) {
                player.send(&Clientbound::ForgetChunk(outside));
            }
            player.is_loading = true;
            self.world.chunks.need(to, &self.around);
            self.world.chunks.release(from, &self.around);
        }
    }

    fn tick_players(&mut self) {
        let ids: Vec<_> = self.players.keys().copied().collect();
        for id in ids {
            self.keep_digging(id);
            if let Some(player) = self.players.get_mut(&id) {
                player.position.tick();
                if player.position.floats_too_long() {
                    self.disconnect(id, FLYING);
                }
            }
        }
    }

    /// Tells the players what has changed in the world in this tick.
    fn send_changes(&mut self) {
        for (chunk, blocks) in self.world.take_changed() {
            let packets = self.block_updates(chunk, blocks);
            for player in self.players.values_mut() {
                if player.view.has(chunk) {
                    for packet in &packets {
                        player.send_encoded(Arc::clone(packet));
                    }
                }
            }
        }
        for effect in self.world.take_effects() {
            for (id, player) in &mut self.players {
                if Some(*id) != effect.except && player.view.has(effect.chunk) {
                    player.send_encoded(Arc::clone(&effect.packet));
                }
            }
        }
        for player in self.players.values_mut() {
            // The client forgets what it has shown in advance, so it must know
            // the real blocks before.
            if let Some(sequence) = player.handled_action.take() {
                player.send(&Clientbound::AcknowledgeChanges { sequence });
            }
        }
    }

    /// The packets with the present state of some blocks of a chunk.
    fn block_updates(
        &self,
        chunk: ChunkPos,
        blocks: impl IntoIterator<Item = BlockPos>,
    ) -> Vec<Arc<[u8]>> {
        let mut sections: BTreeMap<i32, Vec<(BlockPos, u16)>> = BTreeMap::new();
        for pos in blocks {
            let state = self.world.block(pos).id();
            sections.entry(pos.y >> 4).or_default().push((pos, state));
        }
        let packets = sections.iter().map(|(y, blocks)| match &blocks[..] {
            [(block, state)] => encode(&Clientbound::BlockUpdate {
                block: *block,
                state: *state,
            }),
            blocks => encode(&Clientbound::SectionUpdate {
                section: [chunk.x, *y, chunk.z],
                blocks,
            }),
        });
        packets.flatten().collect()
    }

    /// Loads the chunks around the players and sends those that are ready.
    fn update_views(&mut self) {
        for player in self.players.values_mut() {
            let center = player.view.center();
            if player.is_loading {
                player.is_loading = false;
                for offset in &self.around {
                    match self.world.chunks.request(at_offset(center, *offset)) {
                        Request::Loaded => {}
                        Request::Waiting | Request::Failed => player.is_loading = true,
                        Request::Rejected => {
                            player.is_loading = true;
                            break;
                        }
                    }
                }
            }
            let allowed = player.batches.allowed();
            if allowed == 0 || player.view.is_complete() {
                continue;
            }
            let map = &self.world.chunks.map;
            let chunks: Vec<_> = player
                .view
                .take_missing(&self.around, allowed, |pos| map.is_surrounded(pos))
                .into_iter()
                .filter_map(|pos| Some((pos, Arc::clone(map.get(pos)?.0))))
                .collect();
            if !chunks.is_empty() {
                player.batches.sent();
                player.send_message(Outgoing::Chunks(ChunkBatch(chunks)));
            }
        }
    }

    fn time_packet(&self) -> Clientbound<'static> {
        Clientbound::SetTime {
            game_time: self.world.level.time,
            clock: DIMENSION.clock_id,
            clock_time: self.world.level.day_time,
        }
    }

    fn broadcast(&mut self, packet: &Clientbound<'_>) {
        if let Some(packet) = encode(packet) {
            for player in self.players.values_mut() {
                player.send_encoded(Arc::clone(&packet));
            }
        }
    }

    fn flush(&mut self) {
        let gone: Vec<_> = self
            .players
            .iter_mut()
            .filter_map(|(id, player)| (!player.flush()).then_some(*id))
            .collect();
        for id in gone {
            debug!(id, "the player is gone or reads too slowly");
            self.remove_player(id);
        }
    }
}

/// Only the chunk itself.
const HERE: ChunkPos = ChunkPos { x: 0, z: 0 };

/// Finds the place in the chunk that is the nearest to `wanted`, not in water
/// and not on a tree.
fn place_to_stand(chunk: &Chunk, wanted: BlockPos) -> BlockPos {
    let corner = (wanted.x & !15, wanted.z & !15);
    let top = |map: HeightMap, column: usize| chunk.min_y() + i32::from(chunk.heights(map)[column]);
    let places = (0..256_i32).filter_map(|column| {
        let (x, z) = (column % 16, column / 16);
        let y = top(HeightMap::MotionBlocking, column as usize);
        let is_tree = y != top(HeightMap::MotionBlockingNoLeaves, column as usize);
        let ground = chunk.block(x, y - 1, z)?.facts();
        let is_good = !is_tree && ground.water == 0 && ground.lava == 0;
        is_good.then_some(BlockPos {
            x: corner.0 + x,
            y,
            z: corner.1 + z,
        })
    });
    places
        .min_by_key(|place| (place.x - wanted.x).pow(2) + (place.z - wanted.z).pow(2))
        .unwrap_or(BlockPos {
            y: top(
                HeightMap::MotionBlocking,
                ((wanted.z & 15) * 16 + (wanted.x & 15)) as usize,
            ),
            ..wanted
        })
}

#[cfg(test)]
mod tests;
