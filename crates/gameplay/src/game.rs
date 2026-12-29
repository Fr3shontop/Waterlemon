//! What happens in every tick.

mod chat;
mod combat;
mod commands;
mod digging;
mod items;
mod placing;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use tokio::sync::mpsc::Receiver;
use tokio::sync::mpsc::error::TryRecvError;
use tracing::{debug, info};
use uuid::Uuid;
use waterlemon_common::{BlockPos, ChunkPos, GameProfile, Random, Rotation, Vec3};
use waterlemon_permissions::Permissions;
use waterlemon_protocol::play::{Clientbound, EntityData, GameMode, Login, Serverbound, Swing};
use waterlemon_protocol::text::Text;
use waterlemon_world::{Chunk, Generator, HeightMap, Level, Storage, StorageError, Unusable};

use crate::chunk_packet::encode_light;
use crate::chunks::{Chunks, Request};
use crate::entities::VOID_DEPTH;
use crate::metrics::TickMetrics;
use crate::movement::{InvalidMovement, PlayerPosition, Step};
use crate::nbt::SavedPlayer;
use crate::player::{Player, encode};
use crate::tracking::Tracked;
use crate::view::{at_offset, nearest_first};
use crate::world::World;
use crate::{ChunkBatch, DIMENSION, MAX_WAITING_PACKETS, NewPlayer, Outgoing, Settings};
use combat::Cause;
use commands::{CommandTree, Known, Saving};
pub use digging::Digging;

/// The client counts the time by itself, this only corrects it.
const TIME_INTERVAL: i64 = 20;
/// How often everything that changed is saved, in ticks. A crash of the
/// computer loses at most this much.
const SAVE_INTERVAL: i64 = 1200;

const INVALID_MOVEMENT: &str = "multiplayer.disconnect.invalid_player_movement";
const VOID_DAMAGE: f32 = 4.0;
const FLYING: &str = "multiplayer.disconnect.flying";
const DUPLICATE_LOGIN: &str = "multiplayer.disconnect.duplicate_login";
const INVALID_DATA: &str = "multiplayer.disconnect.invalid_player_data";
/// The reason is in the log.
const NO_PLACE: &str = "multiplayer.disconnect.generic";

/// The world and everything in it.
pub struct Game {
    settings: Settings,
    world: World,
    /// Must be told how long every tick takes.
    pub metrics: TickMetrics,
    permissions: Permissions,
    commands: CommandTree,
    /// Commands that were typed into the console
    console: Receiver<String>,
    /// Players who were here or tried to join, the last one at the end
    known: VecDeque<Known>,
    /// The save that somebody has asked for with a command
    saving: Option<Saving>,
    /// Closed when the server has to stop
    joins: Receiver<NewPlayer>,
    arriving: Vec<Arrival>,
    /// By the ID of their entity.
    players: BTreeMap<i32, Player>,
    /// What the clients know about players and other entities
    tracked: BTreeMap<i32, Tracked>,
    /// How far the chunks reach that players get. The client only shows a chunk
    /// when it has all chunks around it, so this is one more than it shows.
    sent_radius: u8,
    /// The chunks around a player that have to be loaded, starting with the
    /// nearest. Again one more, because light needs all neighbours.
    around: Vec<ChunkPos>,
}

/// A player whose data or first chunk is not loaded yet.
struct Arrival {
    player: NewPlayer,
    saved: Option<SavedPlayer>,
}

impl Arrival {
    fn refuse(self, reason: Text) {
        let messages = vec![Outgoing::Disconnect(reason)];
        // Fails only if the player is already gone.
        let _ = self.player.outgoing.try_send(messages);
    }
}

impl Game {
    pub fn new(
        storage: Storage,
        level: Level,
        settings: Settings,
        permissions: Permissions,
        joins: Receiver<NewPlayer>,
        console: Receiver<String>,
    ) -> Self {
        let commands = commands::all_commands();
        commands::check_roles(permissions.roles(), &commands);
        let sent_radius = settings.view_distance.saturating_add(1);
        Self {
            sent_radius,
            around: nearest_first(sent_radius.saturating_add(1)),
            settings,
            world: World::new(Chunks::new(storage), level, Random::unpredictable()),
            metrics: TickMetrics::default(),
            permissions,
            commands,
            console,
            known: VecDeque::new(),
            saving: None,
            joins,
            arriving: Vec::new(),
            players: BTreeMap::new(),
            tracked: BTreeMap::new(),
        }
    }

    pub fn tick(&mut self) {
        self.world.level.time += 1;
        self.world.level.day_time += 1;
        self.accept_players();
        self.respawn_players();
        self.receive_packets();
        self.run_console();
        self.complete_commands();
        self.finish_saving();
        self.world.update_chunks();
        self.world.tick();
        self.tick_players();
        self.send_changes();
        self.update_views();
        self.track_entities();
        if self.world.level.time % TIME_INTERVAL == 0 {
            let time = self.time_packet();
            self.broadcast(&time);
        }
        if self.world.ticks % SAVE_INTERVAL == 0 {
            self.save();
        }
        self.flush();
    }

    /// Saves everything.
    pub fn close(mut self) -> Result<(), StorageError> {
        info!("saving the world");
        self.save_permissions();
        let players = self.players.values();
        let players = players.map(|player| (player.profile.id, player.to_nbt()));
        let players = players.collect();
        self.world.close(players)
    }

    /// Asks the storage to save everything. Returns `false` if it has no room for
    /// something, which is saved the next time.
    fn save(&mut self) -> bool {
        // Usually this has happened already.
        self.save_permissions();
        let players = self.players.values();
        let players = players.map(|player| (player.profile.id, player.to_nbt()));
        let has_players = self.world.chunks.save_players(players);
        self.world.save() && has_players
    }

    /// Lets new players in as soon as their data and their place are loaded.
    fn accept_players(&mut self) {
        while let Ok(player) = self.joins.try_recv() {
            self.end_older_session(player.profile.id);
            self.remember(&player.profile);
            let refusal = self.refusal(player.profile.id);
            let arrival = Arrival {
                player,
                saved: None,
            };
            match refusal {
                Some(reason) => arrival.refuse(reason),
                None => self.arriving.push(arrival),
            }
        }
        for mut arrival in std::mem::take(&mut self.arriving) {
            if arrival.saved.is_none() {
                let data = self.world.chunks.player(arrival.player.profile.id);
                arrival.saved = match data {
                    None => None,
                    Some(Ok(None)) => Some(SavedPlayer::default()),
                    Some(Ok(Some(saved))) => Some(SavedPlayer::from_nbt(saved)),
                    Some(Err(Unusable)) => {
                        arrival.refuse(Text::translate(INVALID_DATA, []));
                        continue;
                    }
                };
            }
            let Some(saved) = &mut arrival.saved else {
                self.arriving.push(arrival);
                continue;
            };
            let place = saved.place.as_ref().map(PlayerPosition::chunk);
            let chunk = place.unwrap_or_else(|| self.world.level.spawn.into());
            match self.world.chunks.request(chunk) {
                Request::Loaded => {
                    let saved = std::mem::take(saved);
                    self.add_player(arrival.player, saved);
                }
                Request::Waiting | Request::Rejected => self.arriving.push(arrival),
                // Tries the spawn point next.
                Request::Failed if saved.place.take().is_some() => self.arriving.push(arrival),
                Request::Failed => arrival.refuse(Text::translate(NO_PLACE, [])),
            }
        }
    }

    /// Saves and removes a player whose next session starts. The network has
    /// already told the older one to end.
    fn end_older_session(&mut self, player: Uuid) {
        let mut players = self.players.iter();
        let older = players.find(|(_, older)| older.profile.id == player);
        if let Some(id) = older.map(|(id, _)| *id) {
            self.disconnect(id, DUPLICATE_LOGIN);
        }
        let arriving = &mut self.arriving;
        for older in arriving.extract_if(.., |older| older.player.profile.id == player) {
            older.refuse(Text::translate(DUPLICATE_LOGIN, []));
        }
    }

    /// Gives dead players a new life as soon as the spawn point is loaded.
    fn respawn_players(&mut self) {
        let players = self.players.iter();
        let waiting: Vec<_> = players
            .filter_map(|(id, player)| player.is_respawning.then_some(*id))
            .collect();
        let spawn = self.world.level.spawn.into();
        if !waiting.is_empty() && self.world.chunks.request(spawn) == Request::Loaded {
            for id in waiting {
                self.respawn(id);
            }
        }
    }

    /// The place for new and for dead players
    fn start_position(&self) -> Vec3 {
        let spawn = self.world.level.spawn;
        let chunk = self.world.chunks.map.get(spawn.into());
        let place = chunk.map_or(spawn, |chunk| place_to_stand(chunk, spawn));
        Vec3 {
            x: f64::from(place.x) + 0.5,
            y: place.y.into(),
            z: f64::from(place.z) + 0.5,
        }
    }

    /// The world as a client gets it when a life starts.
    fn login(&self, id: i32, game_mode: GameMode) -> Login<'static> {
        Login {
            player_id: id,
            dimension: DIMENSION.name,
            dimension_type: DIMENSION.type_id,
            max_players: self.settings.max_players,
            view_distance: self.settings.view_distance,
            simulation_distance: self.settings.view_distance,
            hashed_seed: self.world.level.generator.hashed_seed(),
            game_mode,
            is_flat: self.world.level.generator == Generator::Flat,
            portal_cooldown: 0,
            sea_level: self.world.level.generator.sea_level(),
            online_mode: self.settings.online_mode,
        }
    }

    fn add_player(&mut self, new: NewPlayer, mut saved: SavedPlayer) {
        let id = self.world.next_id();
        let place = saved.place.take();
        let position = place
            .unwrap_or_else(|| PlayerPosition::new(self.start_position(), Rotation::default()));
        let default = self.settings.game_mode;
        let mut player = Player::new(new, saved, position, self.sent_radius, default);
        let game_mode = player.game_mode;
        let GameProfile { name, id: uuid, .. } = &player.profile;
        info!(player = name, id = %uuid, "joined");

        player.send(&Clientbound::Login(&self.login(id, game_mode)));
        player.send(&Clientbound::Abilities {
            game_mode,
            is_flying: player.is_flying,
        });
        player.send(&Clientbound::HeldSlot(player.inventory.selected()));
        let teleport = player.position.teleport();
        player.send(&teleport);
        for other in self.players.values() {
            player.send(&Clientbound::PlayerInfo {
                profile: &other.profile,
                game_mode: other.game_mode,
            });
        }
        player.send(&self.time_packet());
        player.send(&Clientbound::SpawnPosition {
            dimension: DIMENSION.name,
            block: self.world.level.spawn,
        });
        player.send(&Clientbound::ChunksLoadStart);
        player.send(&Clientbound::ChunkCenter(player.view.center()));
        player.send(&Clientbound::EntityData {
            entity: id,
            data: &[EntityData::WholeSkin],
        });
        self.world.chunks.need(player.view.center(), &self.around);
        let profile = player.profile.clone();
        self.players.insert(id, player);
        self.show_commands(id);
        self.broadcast(&Clientbound::PlayerInfo {
            profile: &profile,
            game_mode,
        });
        self.announce_player("multiplayer.player.joined", &profile.name);
    }

    /// Ends the session because of what the client has done. The reason is a
    /// translation key.
    fn disconnect(&mut self, id: i32, reason: &'static str) {
        self.kick(id, Text::translate(reason, []));
    }

    /// Tells the player why the connection ends and removes the player.
    fn kick(&mut self, id: i32, reason: Text) {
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
            let saved = (player.profile.id, player.to_nbt());
            self.world.chunks.save_players([saved]);
            self.world
                .chunks
                .release(player.view.center(), &self.around);
            self.broadcast(&Clientbound::PlayerLeft(player.profile.id));
            self.announce_player("multiplayer.player.left", &player.profile.name);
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
        let needs_life = matches!(
            packet,
            Serverbound::Move(_)
                | Serverbound::Attack { .. }
                | Serverbound::Dig { .. }
                | Serverbound::UseOn(_)
                | Serverbound::Drop { .. }
                | Serverbound::SwapHands
                | Serverbound::Swing
        );
        if needs_life && !player.is_active() {
            return;
        }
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
            Serverbound::Attack { entity } => return self.attack(id, entity),
            Serverbound::Respawn => return self.ask_for_respawn(id),
            Serverbound::Loaded => return player.has_loaded(),
            Serverbound::Fly(is_flying) => {
                player.is_flying = is_flying && game_mode == GameMode::Creative;
                return;
            }
            Serverbound::Chat(message) => return self.chat(id, message),
            Serverbound::ChatCommand(command) => return self.chat_command(id, &command),
            Serverbound::Suggest { id, input } => {
                player.question = Some((id, input));
                return;
            }
            Serverbound::ChangeGameMode(mode) => return self.use_game_mode_key(id, mode),
            Serverbound::Drop { whole_stack } => return self.throw_held(id, whole_stack),
            Serverbound::Click(click) => return self.click(id, &click),
            Serverbound::CloseContainer => return self.close_inventory(id),
            Serverbound::CreativeSlot { slot, stack } => {
                return self.set_creative_slot(id, slot, stack);
            }
            Serverbound::HoldSlot(slot) => {
                player.inventory.select(slot);
                return;
            }
            Serverbound::SwapHands => {
                if player.game_mode != GameMode::Spectator {
                    player.inventory.swap_hands();
                }
                return;
            }
            Serverbound::Sneak(is_sneaking) => {
                player.is_sneaking = is_sneaking;
                return;
            }
            Serverbound::Sprint(is_sprinting) => {
                player.is_sprinting = is_sprinting;
                return;
            }
            Serverbound::Swing => return self.swing(id, Swing::MainHand),
            // The network handles the first one.
            _ => return,
        };
        match moved {
            Ok(Step::Done) => {}
            Ok(Step::Landed(height)) => self.land(id, height),
            Ok(Step::Rejected) => {
                let teleport = player.position.teleport();
                player.send(&teleport);
            }
            Err(InvalidMovement) => {
                self.disconnect(id, INVALID_MOVEMENT);
                return;
            }
        }
        self.follow(id);
    }

    /// Puts a player somewhere else.
    fn teleport(&mut self, id: i32, position: Vec3, rotation: Rotation) {
        if let Some(player) = self.players.get_mut(&id) {
            let packet = player.position.place(position, rotation);
            player.send(&packet);
            self.follow(id);
        }
    }

    /// Moves the view with the player.
    fn follow(&mut self, id: i32) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        if player.is_flying {
            player.position.stop_falling();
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
            self.pick_up(id);
            let Some(player) = self.players.get(&id) else {
                continue;
            };
            if player.position.position().y < f64::from(DIMENSION.min_y) - VOID_DEPTH {
                self.hurt(id, Cause::Void, VOID_DAMAGE);
            }
            if let Some(player) = self.players.get_mut(&id) {
                let was_gone = player.health.is_gone();
                player.tick();
                if player.health.is_gone() && !was_gone {
                    let packet = Clientbound::Vanish { entity: id };
                    self.world.show(player.position.chunk(), None, &packet);
                }
                if player.is_active() && player.position.floats_too_long() {
                    self.disconnect(id, FLYING);
                }
            }
        }
    }

    /// Moves an arm of a player for everybody else.
    fn swing(&mut self, id: i32, swing: Swing) {
        if let Some(player) = self.players.get_mut(&id) {
            player.since_swing = 0;
            let packet = Clientbound::Swing { entity: id, swing };
            self.world.show(player.position.chunk(), Some(id), &packet);
        }
    }

    /// Tells the players what has changed in the world in this tick.
    fn send_changes(&mut self) {
        let map = &mut self.world.chunks.map;
        for pos in map.take_relit() {
            let mut packet = None;
            for player in self.players.values_mut() {
                if player.view.is_at_edge(pos)
                    && let Some(chunk) = map.get(pos)
                    && let Some(packet) = packet.get_or_insert_with(|| encode_light(pos, chunk))
                {
                    player.send_encoded(Arc::clone(packet));
                }
            }
        }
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
            player.show_health();
            player.show_inventory();
        }
    }

    /// Tells the clients what the entities do that they can see.
    fn track_entities(&mut self) {
        let players = self.players.iter();
        let mut looks: Vec<_> = players
            .filter(|(_, player)| !player.health.is_gone())
            .map(|(id, player)| (*id, player.look(), false))
            .collect();
        for (id, entity) in &mut self.world.entities {
            let is_surprising = std::mem::take(&mut entity.is_surprising);
            looks.push((*id, entity.look(), is_surprising));
        }

        let ids: BTreeSet<_> = looks.iter().map(|(id, ..)| *id).collect();
        let gone: Vec<_> = self
            .tracked
            .keys()
            .filter(|id| !ids.contains(id))
            .copied()
            .collect();
        self.tracked.retain(|id, _| ids.contains(id));
        let mut lost: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
        for (watcher, player) in &mut self.players {
            let known = gone.iter().filter(|id| player.seen.remove(id));
            lost.insert(*watcher, known.copied().collect());
        }

        let view = f64::from(self.settings.view_distance) * 16.0;
        for (id, look, is_surprising) in looks {
            let tracked = self
                .tracked
                .entry(id)
                .or_insert_with(|| Tracked::new(look.clone()));
            let chunk = BlockPos::from(look.position).into();
            let range = look.entity_type.range.min(view);
            let is_visible = |watcher: &Player| {
                let way = look.position - watcher.position.position();
                way.horizontal_squared() <= range * range
                    && (!look.is_spectator || watcher.game_mode == GameMode::Spectator)
                    && watcher.view.has(chunk)
            };
            let mut introduction = None;
            for (watcher, player) in &mut self.players {
                if *watcher == id {
                    continue;
                }
                let is_visible = is_visible(player);
                if is_visible && player.seen.insert(id) {
                    for packet in introduction.get_or_insert_with(|| tracked.introduce(id)) {
                        player.send_encoded(Arc::clone(packet));
                    }
                } else if !is_visible && player.seen.remove(&id) {
                    lost.entry(*watcher).or_default().push(id);
                }
            }
            for packet in tracked.update(id, &look, is_surprising) {
                for player in self.players.values_mut() {
                    if player.seen.contains(&id) {
                        player.send_encoded(Arc::clone(&packet));
                    }
                }
            }
        }
        for (watcher, lost) in lost {
            if let Some(player) = self.players.get_mut(&watcher)
                && !lost.is_empty()
            {
                player.send(&Clientbound::RemoveEntities(&lost));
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
                .filter_map(|pos| Some((pos, Arc::clone(map.get(pos)?))))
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
