#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::sync::Once;

use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use proptest::{collection, num, option};
use tempfile::TempDir;
use tokio::sync::mpsc::{Sender, channel};
use uuid::Uuid;
use waterlemon_common::{Direction, GameProfile};
use waterlemon_protocol::play::{DigAction, GameMode, Movement, UseOn};
use waterlemon_world::BlockState;

use super::*;
use crate::entities::{Entity, Kind};
use crate::testing::{stack, state, wait_for};
use crate::{MAX_WAITING_COMMANDS, MAX_WAITING_TICKS};

mod chat;
mod combat;
mod commands;
mod digging;
mod items;
mod placing;
mod saving;
mod tracking;

/// The client gets one more chunk in every direction.
const VIEW_DISTANCE: u8 = 1;
const VISIBLE: usize = 25;
/// And again one more has to be loaded.
const LOADED: usize = 49;
const SPAWN: BlockPos = BlockPos { x: 0, y: -60, z: 0 };
/// The chunk of the spawn point
const HERE: ChunkPos = ChunkPos { x: 0, z: 0 };

/// A game whose ticks happen only when the test wants them.
struct World {
    game: Game,
    link: Sender<NewPlayer>,
    console: Sender<String>,
}

thread_local! {
    /// What the game has logged during this test
    static LOG: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

struct Log;

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        LOG.with_borrow_mut(|log| log.extend_from_slice(bytes));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Returns what was logged since the last time.
fn take_log() -> String {
    let log = LOG.take();
    String::from_utf8(log).expect("valid UTF-8")
}

struct Client {
    packets: Sender<Serverbound>,
    outgoing: Receiver<Vec<Outgoing>>,
    /// Everything received so far.
    received: Vec<Outgoing>,
    /// Confirms every group of chunks with this speed.
    speed: Option<f32>,
}

impl World {
    fn open(dir: &Path) -> Self {
        Self::with_roles(dir, "")
    }

    /// Changes the default roles by the configuration in `roles`.
    fn with_roles(dir: &Path, roles: &str) -> Self {
        static START_LOG: Once = Once::new();
        START_LOG.call_once(|| {
            let log = tracing_subscriber::fmt().with_writer(|| Log);
            log.with_ansi(false).without_time().init();
        });
        // The storage of a dropped game ends with its last request.
        let world = wait_for(|| match Storage::open(dir, Generator::Flat) {
            Err(StorageError::InUse(_)) => None,
            result => Some(result.expect("a valid world")),
        });
        let (storage, level) = world.expect("a free world");
        let settings = Settings {
            view_distance: VIEW_DISTANCE,
            max_players: 20,
            online_mode: false,
            game_mode: GameMode::Survival,
        };
        let roles = toml::from_str(roles).expect("valid roles");
        let permissions = Permissions::load(dir.join("players.toml"), roles);
        let permissions = permissions.expect("a valid file");
        let (link, joins) = channel(8);
        let (console, commands) = channel(MAX_WAITING_COMMANDS);
        Self {
            game: Game::new(storage, level, settings, permissions, joins, commands),
            link,
            console,
        }
    }

    fn new() -> (Self, TempDir) {
        let dir = tempfile::tempdir().expect("a writable directory");
        (Self::open(dir.path()), dir)
    }

    /// Asks to join. The player enters in one of the next ticks.
    fn knock(&self, number: u128) -> Client {
        self.knock_as(number, &format!("Player_{number}"))
    }

    fn knock_as(&self, id: u128, name: &str) -> Client {
        let (packets, received) = channel(MAX_WAITING_PACKETS);
        let (sender, outgoing) = channel(MAX_WAITING_TICKS);
        let player = NewPlayer {
            profile: GameProfile {
                id: Uuid::from_u128(id),
                name: name.into(),
                properties: Vec::new(),
            },
            packets: received,
            outgoing: sender,
        };
        self.link.try_send(player).expect("room for a player");
        Client {
            packets,
            outgoing,
            received: Vec::new(),
            speed: None,
        }
    }

    /// Runs ticks until the client got what it waits for.
    fn run(&mut self, client: &mut Client, is_done: impl Fn(&Client) -> bool) {
        let result = wait_for(|| {
            if is_done(client) {
                return Some(());
            }
            self.game.tick();
            client.receive();
            None
        });
        result.expect("what the client waits for");
    }

    /// Lets a player join and waits for all chunks.
    fn join(&mut self, number: u128) -> Client {
        let mut client = self.knock(number);
        client.speed = Some(64.0);
        self.run(&mut client, |client| client.chunks().len() == VISIBLE);
        client.send(Serverbound::Loaded);
        client
    }

    /// Lets a player join who can move and has nothing to read yet. The ID of
    /// the first one is 1.
    fn enter(&mut self, number: u128) -> Client {
        let mut client = self.join(number);
        client.stand();
        self.game.tick();
        client.receive();
        client.received.clear();
        client
    }

    fn ticks(&mut self, count: usize) {
        for _ in 0..count {
            self.game.tick();
        }
    }

    fn player(&mut self, id: i32) -> &mut Player {
        self.game.players.get_mut(&id).expect("a player")
    }

    /// Gives a player something to hold.
    fn hold(&mut self, id: i32, name: &str, count: u8) {
        *self.player(id).inventory.hand_mut(false) = Some(stack(name, count));
    }

    fn held(&mut self, id: i32) -> Option<(&'static str, u8)> {
        let held = self.player(id).inventory.hand(false);
        held.map(|stack| (&stack.name()["minecraft:".len()..], stack.count))
    }

    fn block(&self, pos: BlockPos) -> BlockState {
        self.game.world.block(pos)
    }

    fn set(&mut self, pos: BlockPos, name: &str) {
        assert!(self.game.world.change_block(pos, state(name)));
    }

    /// Drops an item that can be picked up at once.
    fn drop_item(&mut self, name: &str, count: u8, position: Vec3, motion: Vec3) -> i32 {
        let kind = Kind::Item {
            stack: stack(name, count),
            pickup_delay: 0,
            owner: None,
        };
        let world = &mut self.game.world;
        let item = Entity::new(kind, position, motion, &mut world.random);
        world.spawn(item)
    }

    /// The names and numbers of the items on the ground.
    fn items(&self) -> Vec<(&'static str, u8)> {
        let entities = self.game.world.entities.values();
        let items = entities.filter_map(|entity| match &entity.kind {
            Kind::Item { stack, .. } => Some((&stack.name()["minecraft:".len()..], stack.count)),
            Kind::FallingBlock { .. } => None,
        });
        items.collect()
    }
}

impl Client {
    fn send(&self, packet: Serverbound) {
        self.packets.try_send(packet).expect("the game runs");
    }

    fn receive(&mut self) {
        while let Ok(messages) = self.outgoing.try_recv() {
            for message in &messages {
                if let (Outgoing::Chunks(_), Some(chunks_per_tick)) = (message, self.speed) {
                    self.send(Serverbound::ChunkBatchReceived { chunks_per_tick });
                }
            }
            self.received.extend(messages);
        }
    }

    fn chunks(&self) -> Vec<ChunkPos> {
        let batches = self.received.iter().filter_map(|message| match message {
            Outgoing::Chunks(ChunkBatch(chunks)) => Some(chunks),
            _ => None,
        });
        batches.flatten().map(|(pos, _)| *pos).collect()
    }

    fn count_batches(&self) -> usize {
        let is_batch = |message: &&Outgoing| matches!(message, Outgoing::Chunks(_));
        self.received.iter().filter(is_batch).count()
    }

    /// The position of a packet among the received messages.
    fn find(&self, packet: &Clientbound<'_>) -> Option<usize> {
        let expected = packet.encode().expect("a valid packet");
        self.received.iter().position(
            |message| matches!(message, Outgoing::Packet(packet) if **packet == expected[..]),
        )
    }

    /// Whether a packet with this ID was received.
    fn has_packet(&self, id: u8) -> bool {
        self.received
            .iter()
            .any(|message| matches!(message, Outgoing::Packet(packet) if packet[0] == id))
    }

    fn walk_to(&self, x: f64, z: f64) {
        self.send(Serverbound::Move(Movement {
            position: Some(Vec3 { x, y: -60.0, z }),
            rotation: None,
        }));
    }

    /// Confirms the first teleport.
    fn stand(&self) {
        self.accept_teleport(1, Vec3::new(0.5, -60.0, 0.5));
    }

    fn accept_teleport(&self, id: i32, position: Vec3) {
        let rotation = Rotation {
            yaw: 0.0,
            pitch: 0.0,
        };
        self.send(Serverbound::AcceptTeleport {
            id,
            movement: Movement {
                position: Some(position),
                rotation: Some(rotation),
            },
        });
    }

    /// Why the game has ended the session.
    fn farewell(&self) -> Option<&Text> {
        match self.received.last() {
            Some(Outgoing::Disconnect(reason)) => Some(reason),
            _ => None,
        }
    }

    /// Whether the game has ended the session for this reason.
    fn had_to_leave(&self, key: &'static str) -> bool {
        self.farewell() == Some(&Text::translate(key, []))
    }
}

/// Where a client believes an entity to be.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    position: Vec3,
    yaw: u8,
    pitch: u8,
    head: u8,
}

/// The fields of a packet.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let (bytes, rest) = self.0.split_first_chunk().expect("a complete packet");
        self.0 = rest;
        *bytes
    }

    fn u8(&mut self) -> u8 {
        self.bytes::<1>()[0]
    }

    fn var_int(&mut self) -> i32 {
        let mut value = 0;
        for shift in (0..32).step_by(7) {
            let byte = self.u8();
            value |= i32::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                break;
            }
        }
        value
    }

    fn position(&mut self) -> Vec3 {
        let [x, y, z] = [(); 3].map(|()| f64::from_be_bytes(self.bytes()));
        Vec3::new(x, y, z)
    }

    /// A movement in steps, from the position that the client knows.
    fn movement(&mut self, from: Vec3) -> Vec3 {
        let [x, y, z] = [from.x, from.y, from.z].map(|start| {
            let step = i16::from_be_bytes(self.bytes());
            if step == 0 {
                start
            } else {
                ((start * 4096.0 + 0.5).floor() + f64::from(step)) / 4096.0
            }
        });
        Vec3::new(x, y, z)
    }
}

impl Client {
    /// Does with all packets what the official client does.
    fn picture(&self) -> BTreeMap<i32, Seen> {
        let mut picture = BTreeMap::new();
        for message in &self.received {
            let Outgoing::Packet(packet) = message else {
                continue;
            };
            let mut packet = Fields(packet);
            let id = packet.u8();
            match id {
                // minecraft:add_entity
                1 => {
                    let entity = packet.var_int();
                    let (_uuid, _kind) = (packet.bytes::<16>(), packet.var_int());
                    let position = packet.position();
                    let [.., pitch, yaw, head, _] = *packet.0 else {
                        panic!("a packet that is too short");
                    };
                    let seen = Seen {
                        position,
                        yaw,
                        pitch,
                        head,
                    };
                    assert_eq!(picture.insert(entity, seen), None, "{entity} is known");
                }
                // minecraft:move_entity_pos, _pos_rot, _rot
                54 | 55 | 57 => {
                    let seen = picture.get_mut(&packet.var_int()).expect("known");
                    let _is_on_ground = packet.u8();
                    if id != 57 {
                        seen.position = packet.movement(seen.position);
                    }
                    if id != 54 {
                        (seen.yaw, seen.pitch) = (packet.u8(), packet.u8());
                    }
                }
                // minecraft:entity_position_sync
                35 => {
                    let seen = picture.get_mut(&packet.var_int()).expect("known");
                    assert_eq!(packet.var_int(), 0);
                    seen.position = packet.position();
                    let [yaw, pitch] = [(); 2].map(|()| f32::from_be_bytes(packet.bytes()));
                    let steps = |angle: f32| (angle * 256.0 / 360.0).floor() as i32 as u8;
                    (seen.yaw, seen.pitch) = (steps(yaw), steps(pitch));
                }
                // minecraft:rotate_head
                85 => {
                    let seen = picture.get_mut(&packet.var_int()).expect("known");
                    seen.head = packet.u8();
                }
                // minecraft:remove_entities
                78 => {
                    for _ in 0..packet.var_int() {
                        let entity = packet.var_int();
                        assert!(picture.remove(&entity).is_some(), "{entity} is not known");
                    }
                }
                _ => {}
            }
        }
        picture
    }
}

#[test]
fn player_enters_the_world_and_gets_the_nearest_chunks_first() {
    let (mut world, _dir) = World::new();
    // Loads all chunks, so that the order does not depend on the disk.
    let _other = world.join(1);
    let mut client = world.knock(2);
    world.run(&mut client, |client| client.count_batches() == 1);

    let login = 50;
    assert!(matches!(&client.received[0], Outgoing::Packet(packet) if packet[0] == login));
    let teleport = Clientbound::PlayerPosition {
        teleport_id: 1,
        position: Vec3 {
            x: 0.5,
            y: -60.0,
            z: 0.5,
        },
        rotation: Rotation {
            yaw: 0.0,
            pitch: 0.0,
        },
    };
    let center = Clientbound::ChunkCenter(HERE);
    for packet in [&teleport, &center, &Clientbound::ChunksLoadStart] {
        assert!(client.find(packet).is_some(), "{packet:?}");
    }

    // The client has not confirmed the first group yet.
    for _ in 0..10 {
        world.game.tick();
    }
    client.receive();
    let first = client.chunks();
    assert_eq!((first.len(), first[0]), (9, HERE));
    assert!(first.iter().all(|pos| pos.x.abs() <= 1 && pos.z.abs() <= 1));

    client.speed = Some(3.0);
    client.send(Serverbound::ChunkBatchReceived {
        chunks_per_tick: 3.0,
    });
    world.run(&mut client, |client| client.chunks().len() == VISIBLE);
    let mut all = client.chunks();
    all.sort_by_key(|pos| (pos.x, pos.z));
    all.dedup();
    assert_eq!(all.len(), VISIBLE);
    let largest = client.received.iter().filter_map(|message| match message {
        Outgoing::Chunks(ChunkBatch(chunks)) => Some(chunks.len()),
        _ => None,
    });
    assert_eq!(largest.skip(1).max(), Some(3));
}

#[test]
fn walking_into_another_chunk_moves_the_view() {
    let (mut world, _dir) = World::new();
    let mut client = world.join(1);
    client.stand();
    client.received.clear();

    client.walk_to(8.0, 0.5);
    client.walk_to(16.0, 0.5);
    world.run(&mut client, |client| client.chunks().len() == 5);

    let center = Clientbound::ChunkCenter(ChunkPos { x: 1, z: 0 });
    assert!(client.find(&center).is_some());
    for z in -2..=2 {
        let old = Clientbound::ForgetChunk(ChunkPos { x: -2, z });
        assert!(client.find(&old) > client.find(&center));
        assert!(client.chunks().contains(&ChunkPos { x: 3, z }));
    }
}

#[test]
fn light_from_outside_reaches_the_edge_of_the_view() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    let lights = |client: &mut Client| {
        client.receive();
        // minecraft:light_update
        let is_light = |message: &&Outgoing| matches!(message, Outgoing::Packet(p) if p[0] == 49);
        let count = client.received.iter().filter(is_light).count();
        client.received.clear();
        count
    };
    // The client can calculate this itself, because it stays in the chunk.
    world.set(BlockPos::new(8, -60, 8), "redstone_torch");
    world.game.tick();
    assert_eq!(lights(&mut client), 0);

    // It has the chunks up to X = 47.
    world.set(BlockPos::new(46, -60, 8), "glowstone");
    world.game.tick();
    client.receive();
    let edge = ChunkPos { x: 2, z: 0 };
    let chunk = world
        .game
        .world
        .chunks
        .map
        .get(edge)
        .expect("a loaded chunk");
    let light = encode_light(edge, chunk).expect("a valid packet");
    let light = |message: &Outgoing| matches!(message, Outgoing::Packet(p) if *p == light);
    assert!(client.received.iter().any(light));
    // It shines into the two next to it as well, and into the one with X = 3,
    // which the client does not have.
    assert_eq!(lights(&mut client), 3);
    world.game.tick();
    assert_eq!(lights(&mut client), 0);
}

#[test]
fn chunks_are_unloaded_when_nobody_needs_them() {
    let (mut world, _dir) = World::new();
    let client = world.join(1);
    assert_eq!(world.game.world.chunks.map.len(), LOADED);

    drop(client);
    world.game.tick();
    assert!(world.game.players.is_empty());
    assert_eq!(world.game.world.chunks.map.len(), LOADED);
    for _ in 0..220 {
        world.game.tick();
    }
    assert!(world.game.world.chunks.map.is_empty());

    // They come back from the disk.
    let client = world.join(2);
    assert_eq!(client.chunks().len(), VISIBLE);
}

#[test]
fn changes_survive_unloading() {
    let (mut world, _dir) = World::new();
    let client = world.join(1);
    let block = BlockPos { x: 3, y: 0, z: -9 };
    world
        .game
        .world
        .chunks
        .map
        .set_block(block, BlockState::STONE);
    drop(client);
    for _ in 0..230 {
        world.game.tick();
    }
    assert!(world.game.world.chunks.map.is_empty());

    let _client = world.join(2);
    let map = &world.game.world.chunks.map;
    assert_eq!(map.block(block), Some(BlockState::STONE));
}

#[test]
fn world_is_saved_after_a_panic() {
    let (mut world, dir) = World::new();
    let _client = world.join(1);
    let block = BlockPos { x: 3, y: 0, z: -9 };
    world
        .game
        .world
        .chunks
        .map
        .set_block(block, BlockState::STONE);
    // The next tick overflows.
    world.game.world.ticks = i64::MAX;
    let (_running, stop) = std::sync::mpsc::channel();
    let result = crate::run(world.game, &stop);
    assert!(matches!(result, Err(crate::GameError::Panic)));

    let mut world = World::open(dir.path());
    world.join(1);
    let map = &world.game.world.chunks.map;
    assert_eq!(map.block(block), Some(BlockState::STONE));
}

#[test]
fn senseless_speed_does_not_stop_the_chunks() {
    for speed in [-5.0, 0.0, f32::NAN] {
        let (mut world, _dir) = World::new();
        let mut client = world.knock(1);
        client.speed = Some(speed);
        world.run(&mut client, |client| client.chunks().len() == VISIBLE);
    }
}

#[test]
fn chunk_stays_loaded_as_long_as_one_player_needs_it() {
    let (mut world, _dir) = World::new();
    let first = world.join(1);
    let mut second = world.join(2);
    drop(first);
    for _ in 0..300 {
        world.game.tick();
        second.receive();
    }
    assert_eq!(world.game.world.chunks.map.len(), LOADED);
}

#[test]
fn changed_blocks_survive_a_restart() {
    let (mut world, dir) = World::new();
    let _client = world.join(1);
    let time = world.game.world.level.time;
    let block = BlockPos { x: 3, y: 0, z: -9 };
    let map = &mut world.game.world.chunks.map;
    assert_eq!(
        map.set_block(block, BlockState::STONE),
        Some(BlockState::AIR)
    );
    world.game.close().expect("a working disk");

    let mut world = World::open(dir.path());
    assert_eq!(world.game.world.level.time, time);
    world.join(1);
    let map = &world.game.world.chunks.map;
    assert_eq!(map.block(block), Some(BlockState::STONE));
}

#[test]
fn changes_are_saved_from_time_to_time() {
    let (mut world, dir) = World::new();
    let mut client = world.join(1);
    let map = &mut world.game.world.chunks.map;
    map.set_block(SPAWN, BlockState::STONE);
    for _ in 0..SAVE_INTERVAL {
        world.game.tick();
        client.receive();
    }
    assert_eq!(world.game.world.chunks.map.unsaved().count(), 0);

    // Not closed, like after a crash.
    drop(world);
    let mut world = World::open(dir.path());
    assert!(world.game.world.level.time >= SAVE_INTERVAL);
    world.join(1);
    let map = &world.game.world.chunks.map;
    assert_eq!(map.block(SPAWN), Some(BlockState::STONE));
}

#[test]
fn newer_session_replaces_the_older_one() {
    let (mut world, _dir) = World::new();
    let mut older = world.join(1);
    let _newer = world.join(1);
    older.receive();
    assert!(older.had_to_leave(DUPLICATE_LOGIN));
    assert_eq!(world.game.players.len(), 1);
}

#[test]
fn positions_that_are_not_numbers_end_the_session() {
    let (mut world, _dir) = World::new();
    let mut client = world.join(1);
    client.walk_to(f64::NAN, 0.0);
    world.game.tick();
    client.receive();
    assert!(client.had_to_leave(INVALID_MOVEMENT));
    assert!(world.game.players.is_empty());
}

#[test]
fn players_cannot_float_in_the_air() {
    for (game_mode, stays) in [(GameMode::Survival, false), (GameMode::Creative, true)] {
        let (mut world, _dir) = World::new();
        let mut client = world.enter(1);
        world.player(1).game_mode = game_mode;
        let ticks = (0..90).take_while(|x| {
            let position = Vec3::new(f64::from(*x) / 100.0, -58.0, 0.5);
            client.send(Serverbound::Move(Movement {
                position: Some(position),
                rotation: None,
            }));
            world.game.tick();
            client.receive();
            client.farewell().is_none()
        });
        assert_eq!(ticks.count(), if stays { 90 } else { 80 });
        assert_eq!(client.had_to_leave(FLYING), !stays);
        assert_eq!(world.game.players.len(), usize::from(stays));
    }
}

#[test]
fn way_through_a_wall_ends_in_front_of_it() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    for y in [-60, -59] {
        world.set(BlockPos { x: 1, y, z: 0 }, "stone");
    }
    client.walk_to(2.5, 0.5);
    world.game.tick();
    client.receive();
    let back = Clientbound::PlayerPosition {
        teleport_id: 2,
        position: Vec3::new(0.5, -60.0, 0.5),
        rotation: Rotation {
            yaw: 0.0,
            pitch: 0.0,
        },
    };
    assert!(client.find(&back).is_some());
}

#[test]
fn player_who_does_not_read_is_removed() {
    let (mut world, _dir) = World::new();
    let _client = world.join(1);
    for _ in 0..=MAX_WAITING_TICKS as i64 * TIME_INTERVAL + TIME_INTERVAL {
        world.game.tick();
    }
    assert!(world.game.players.is_empty());
}

#[test]
fn time_goes_on_and_is_corrected_every_second() {
    let (mut world, _dir) = World::new();
    let mut client = world.join(1);
    client.received.clear();
    let time = world.game.world.level.time;
    for _ in 0..TIME_INTERVAL {
        world.game.tick();
    }
    client.receive();
    assert_eq!(world.game.world.level.time, time + TIME_INTERVAL);
    let set_time = 115;
    assert!(client.has_packet(set_time));
}

#[test]
fn session_ends_if_no_place_can_be_loaded() {
    let dir = tempfile::tempdir().expect("a writable directory");
    let mut world = World::open(dir.path());
    // A directory in place of the region file.
    let regions = dir.path().join("dimensions/minecraft/overworld/region");
    std::fs::create_dir(regions.join("r.0.0.mca")).expect("a writable directory");

    let mut client = world.knock(1);
    world.run(&mut client, |client| !client.received.is_empty());
    assert!(client.had_to_leave(NO_PLACE));
    assert!(world.game.players.is_empty());
}

#[test]
fn clients_blur_the_borders_of_biomes_like_the_generator() {
    let (mut world, _dir) = World::new();
    let generator = Generator::Terrain { seed: 42 };
    world.game.world.level.generator = generator;
    let login = world.game.login(1, GameMode::Survival);
    assert_eq!(login.hashed_seed, generator.hashed_seed());
}

#[test]
fn new_players_stand_on_dry_ground_without_trees() {
    let dir = TempDir::new().expect("a temporary directory");
    let generator = Generator::Terrain { seed: 1 };
    let (storage, _) = Storage::open(dir.path(), generator).expect("a new world");
    let mut trees = 0;
    // The edge of a forest
    for x in 48..60 {
        let wanted = BlockPos {
            x: x * 16,
            y: 0,
            z: 256,
        };
        assert!(storage.load(wanted.into()));
        let loaded = wait_for(|| storage.loaded()).expect("an answer");
        let chunk = loaded.chunk.expect("a chunk");
        let place = place_to_stand(&chunk, wanted);
        let block = |y| {
            chunk
                .block(place.x & 15, y, place.z & 15)
                .expect("in the world")
        };
        let is_leaves = |map| {
            chunk
                .heights(map)
                .iter()
                .map(|height| u32::from(*height))
                .sum::<u32>()
        };
        trees += u32::from(
            is_leaves(HeightMap::MotionBlocking) != is_leaves(HeightMap::MotionBlockingNoLeaves),
        );
        assert_eq!(ChunkPos::from(place), ChunkPos::from(wanted));
        assert!(!block(place.y).facts().motion_blocking);
        let ground = block(place.y - 1);
        let is_sea = chunk
            .heights(HeightMap::MotionBlocking)
            .iter()
            .all(|h| *h == 127);
        assert!(is_sea || !ground.to_string().contains("leaves") && ground.facts().water == 0);
    }
    assert!(trees > 5, "{trees}");
}

/// Numbers as they can arrive from the network, also infinite and NaN.
fn number() -> impl Strategy<Value = f64> {
    prop_oneof![num::f64::ANY, -100.0..100.0, Just(3.0e7), Just(-1.0e300)]
}

fn movement() -> impl Strategy<Value = Movement> {
    let position = (number(), number(), number()).prop_map(|(x, y, z)| Vec3 { x, y, z });
    let rotation = (num::f32::ANY, num::f32::ANY).prop_map(|(yaw, pitch)| Rotation { yaw, pitch });
    (option::of(position), option::of(rotation))
        .prop_map(|(position, rotation)| Movement { position, rotation })
}

fn packet() -> impl Strategy<Value = Serverbound> {
    prop_oneof![
        8 => movement().prop_map(Serverbound::Move),
        2 => (-1..4, movement()).prop_map(|(id, movement)| {
            Serverbound::AcceptTeleport { id, movement }
        }),
        1 => any::<i64>().prop_map(|id| Serverbound::KeepAlive { id }),
        1 => num::f32::ANY.prop_map(|chunks_per_tick| {
            Serverbound::ChunkBatchReceived { chunks_per_tick }
        }),
    ]
}

#[test]
fn no_packet_can_stop_the_game() {
    let (mut world, _dir) = World::new();
    let mut witness = world.join(1);
    let state = RefCell::new((&mut world, 1));
    let sequence = collection::vec((packet(), any::<bool>()), 1..40);
    let mut runner = TestRunner::new(ProptestConfig::with_cases(200));
    let result = runner.run(&sequence, |packets| {
        let (world, number) = &mut *state.borrow_mut();
        *number += 1;
        let mut client = world.knock(*number);
        for (packet, is_end_of_tick) in packets {
            // Fails after the game has removed the player.
            let _ = client.packets.try_send(packet);
            if is_end_of_tick {
                world.game.tick();
                client.receive();
            }
        }
        world.game.tick();
        Ok(())
    });
    result.expect("a game that goes on");
    // The others can still play.
    witness.receive();
    witness.walk_to(3.5, 0.5);
    let count = witness.received.len();
    world.run(&mut witness, |client| client.received.len() > count);
    assert_eq!(witness.farewell(), None);
}
