//! Enters the world over TCP the way a client does.
#![allow(clippy::expect_used)]

mod client;

use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};
use waterlemon_networking::{Authentication, Server};

use client::{Client, Game, SENT_DISTANCE, settings, start};

// Packet IDs of the Play state.
const BATCH_FINISHED: u8 = 11;
const BATCH_START: u8 = 12;
const SUGGESTIONS: u8 = 15;
const COMMANDS: u8 = 16;
const DISCONNECT: u8 = 32;
/// Here it says what the player may do.
const ENTITY_EVENT: u8 = 34;
const FORGET_CHUNK: u8 = 38;
const GAME_EVENT: u8 = 39;
const CHUNK: u8 = 46;
const LOGIN: u8 = 50;
const ABILITIES: u8 = 65;
const PLAYER_INFO: u8 = 71;
const POSITION: u8 = 73;
const CHUNK_CENTER: u8 = 96;
const SPAWN_POSITION: u8 = 99;
const ENTITY_DATA: u8 = 101;
const HELD_SLOT: u8 = 107;
const TIME: u8 = 115;
const MESSAGE: u8 = 124;
const INVENTORY: u8 = 18;
const HEALTH: u8 = 106;
/// What a client sends as soon as it shows the world
const LOADED: u8 = 44;

/// Packets that can come at any moment: the time, messages and everything about
/// the players in the list and their entities.
const AT_ANY_MOMENT: [u8; 12] = [
    TIME,
    MESSAGE,
    PLAYER_INFO,
    ENTITY_DATA,
    // Entities appear, move in several ways, turn and disappear.
    1,
    35,
    54,
    55,
    57,
    85,
    78,
    // A player leaves the list.
    70,
];

/// What else a new player gets before the first chunks.
const WELCOME: [u8; 11] = [
    LOGIN,
    ABILITIES,
    HELD_SLOT,
    POSITION,
    SPAWN_POSITION,
    GAME_EVENT,
    CHUNK_CENTER,
    ENTITY_EVENT,
    COMMANDS,
    HEALTH,
    INVENTORY,
];

/// Chunks that a player gets: a square around the own chunk.
const CHUNKS: usize = (2 * SENT_DISTANCE as usize + 1).pow(2);

async fn server() -> SocketAddr {
    start(Authentication::Offline, 20).await
}

/// Two coordinates of a chunk, in the order of the packet.
fn coordinates(packet: &[u8]) -> (i32, i32) {
    let read = |start: usize| {
        let bytes = packet[start..start + 4].try_into().expect("4 bytes");
        i32::from_be_bytes(bytes)
    };
    (read(1), read(5))
}

/// A report that the player stands at this position.
fn move_to(x: f64, z: f64) -> Vec<u8> {
    [
        &[30][..],
        &x.to_be_bytes(),
        &(-60.0_f64).to_be_bytes(),
        &z.to_be_bytes(),
        &[1],
    ]
    .concat()
}

impl Client {
    /// Returns the next packet, except for those that can come at any moment.
    async fn next(&mut self) -> Vec<u8> {
        loop {
            let packet = self.receive().await.expect("a packet");
            if !AT_ANY_MOMENT.contains(&packet[0]) {
                return packet;
            }
        }
    }

    async fn expect_welcome(&mut self) {
        for id in WELCOME {
            assert_eq!(self.next().await[0], id);
        }
    }

    /// Reads one group of chunks and returns their positions.
    async fn batch(&mut self) -> Vec<(i32, i32)> {
        assert_eq!(self.next().await, [BATCH_START]);
        let mut chunks = Vec::new();
        loop {
            let packet = self.next().await;
            if packet[0] != CHUNK {
                let count = u8::try_from(chunks.len()).expect("a small group");
                assert_eq!(packet, [BATCH_FINISHED, count]);
                return chunks;
            }
            chunks.push(coordinates(&packet));
        }
    }

    /// Tells the server that the last chunks are processed.
    async fn acknowledge_batch(&mut self, chunks_per_tick: f32) {
        let packet = [&[11][..], &chunks_per_tick.to_be_bytes()].concat();
        self.send(&packet).await;
    }

    /// Confirms a teleport and stays there.
    async fn confirm_teleport(&mut self, id: u8, x: f64, z: f64) {
        let packet = [
            &[0, id][..],
            &x.to_be_bytes(),
            &(-60.0_f64).to_be_bytes(),
            &z.to_be_bytes(),
            &[0; 8],
        ];
        self.send(&packet.concat()).await;
    }

    /// Joins and handles everything until the player stands in the world with
    /// all chunks.
    async fn enter(address: SocketAddr, name: &str) -> Self {
        let mut client = Self::join(address, name).await;
        client.expect_welcome().await;
        client.confirm_teleport(1, 0.5, 0.5).await;
        let mut chunks = 0;
        while chunks < CHUNKS {
            chunks += client.batch().await.len();
            client.acknowledge_batch(64.0).await;
        }
        client.send(&[LOADED]).await;
        client
    }

    /// Makes sure that the server sends nothing except for packets that can
    /// come at any moment.
    async fn expect_silence(&mut self) {
        let packet = timeout(Duration::from_millis(300), self.next()).await;
        assert!(packet.is_err(), "unexpected packet: {packet:x?}");
    }

    async fn expect_disconnect(&mut self, reason: &str) {
        Self::assert_disconnected(Some(self.next().await), DISCONNECT, reason);
        self.expect_end().await;
    }
}

#[tokio::test]
async fn player_gets_the_registries_and_enters_the_world() {
    let address = server().await;
    // Loads the chunks, so that their order does not depend on the disk.
    let _other = Client::enter(address, "Player_2").await;
    let mut client = Client::login(address).await;
    client.finish().await;
    let configuration = client.configure().await;

    let ids: Vec<_> = configuration.iter().map(|packet| packet[0]).collect();
    // The brand, features and known packs, 32 registries, tags and the end.
    let expected = [&[1, 13, 15][..], &[7; 32], &[14, 3]].concat();
    assert_eq!(ids, expected);

    let mut packets = Vec::new();
    while packets
        .last()
        .is_none_or(|packet: &Vec<u8>| packet[0] != INVENTORY)
    {
        let packet = client.receive().await.expect("a packet");
        packets.push(packet);
    }
    let ids: Vec<_> = packets.iter().map(|packet| packet[0]).collect();
    // The players who are already there come before the own entry.
    let expected = [
        LOGIN,
        ABILITIES,
        HELD_SLOT,
        POSITION,
        PLAYER_INFO,
        TIME,
        SPAWN_POSITION,
        GAME_EVENT,
        CHUNK_CENTER,
        ENTITY_DATA,
        ENTITY_EVENT,
        COMMANDS,
        PLAYER_INFO,
        MESSAGE,
        HEALTH,
        INVENTORY,
    ];
    assert_eq!(ids, expected);
    let has = |index: usize, text| String::from_utf8_lossy(&packets[index]).contains(text);
    assert!(has(0, "minecraft:overworld"));
    let position = &packets[3];
    assert_eq!(position[1], 1);
    assert_eq!(position[2..10], 0.5_f64.to_be_bytes());
    assert_eq!(position[10..18], (-60.0_f64).to_be_bytes());
    assert!(has(4, "Player_2") && has(12, "Player_1"));
    assert_eq!(packets[7], [GAME_EVENT, 13, 0, 0, 0, 0]);
    assert_eq!(packets[8], [CHUNK_CENTER, 0, 0]);
    // Only what everybody may use.
    assert!(has(11, "help") && !has(11, "gamemode"));
    assert!(has(13, "multiplayer.player.joined") && has(13, "Player_1"));
    // The player's own chunk comes first.
    assert_eq!(client.batch().await[0], (0, 0));
}

#[tokio::test]
async fn chunks_wait_until_the_client_is_ready() {
    let address = server().await;
    let _other = Client::enter(address, "Player_2").await;
    let mut client = Client::join(address, "Player_1").await;
    client.expect_welcome().await;

    let mut chunks = client.batch().await;
    assert_eq!(chunks.len(), 9);
    client.expect_silence().await;

    // After the first answer, ten groups may be on the way at the same time.
    client.acknowledge_batch(1.0).await;
    for _ in 0..10 {
        let batch = client.batch().await;
        assert_eq!(batch.len(), 1);
        chunks.extend(batch);
    }
    client.expect_silence().await;

    // Nonsense must neither stop the server nor speed it up.
    for (chunks_per_tick, expected) in [(f32::NAN, 1), (-5.0, 1), (0.1, 1), (4.0, 4), (1e9, 23)] {
        client.acknowledge_batch(chunks_per_tick).await;
        let batch = client.batch().await;
        assert_eq!(batch.len(), expected, "{chunks_per_tick}");
        chunks.extend(batch);
    }
    client.acknowledge_batch(64.0).await;
    client.expect_silence().await;

    let square = -SENT_DISTANCE..=SENT_DISTANCE;
    assert!(
        chunks
            .iter()
            .all(|(x, z)| square.contains(x) && square.contains(z))
    );
    let different: HashSet<_> = chunks.into_iter().collect();
    assert_eq!(different.len(), CHUNKS);
}

#[tokio::test]
async fn walking_into_another_chunk_moves_the_view() {
    let mut client = Client::enter(server().await, "Player_1").await;

    client.send(&move_to(-7.0, 0.5)).await;

    // Chunk -1, a VarInt with 5 bytes.
    let center = [CHUNK_CENTER, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F, 0];
    assert_eq!(client.next().await, center);
    let mut forgotten = HashSet::new();
    for _ in -SENT_DISTANCE..=SENT_DISTANCE {
        let packet = client.next().await;
        assert_eq!(packet[0], FORGET_CHUNK);
        // This packet starts with Z.
        let (z, x) = coordinates(&packet);
        assert_eq!(x, SENT_DISTANCE);
        forgotten.insert(z);
    }
    assert_eq!(forgotten.len(), 7);
    let mut new = Vec::new();
    while new.len() < 7 {
        new.extend(client.batch().await);
        client.acknowledge_batch(64.0).await;
    }
    assert!(new.iter().all(|(x, _)| *x == -SENT_DISTANCE - 1));
    client.expect_silence().await;
}

#[tokio::test]
async fn impossible_movement_is_corrected() {
    let mut client = Client::enter(server().await, "Player_1").await;

    client.send(&move_to(3.0, 0.5)).await;
    client.send(&move_to(300.0, 0.5)).await;
    let correction = client.next().await;
    assert_eq!(correction[..2], [POSITION, 2]);
    assert_eq!(correction[2..10], 3.0_f64.to_be_bytes());

    // Positions from before the confirmation do not count.
    client.send(&move_to(301.0, 0.5)).await;
    client.expect_silence().await;
    client.confirm_teleport(2, 3.0, 0.5).await;
    client.send(&move_to(302.0, 0.5)).await;
    assert_eq!(client.next().await[..2], [POSITION, 3]);
}

#[tokio::test]
async fn positions_that_are_not_numbers_end_the_session() {
    let mut client = Client::enter(server().await, "Player_1").await;

    client.send(&move_to(f64::NAN, 0.5)).await;

    client
        .expect_disconnect("multiplayer.disconnect.invalid_player_movement")
        .await;
}

#[tokio::test]
async fn unrequested_keep_alive_ends_the_session() {
    let mut client = Client::enter(server().await, "Player_1").await;

    client.send(&[28, 0, 0, 0, 0, 0, 0, 0, 1]).await;

    client.expect_disconnect("disconnect.timeout").await;
}

#[tokio::test]
async fn invalid_packets_end_only_that_session() {
    let address = server().await;
    let mut witness = Client::enter(address, "Player_2").await;
    for (name, packet) in [
        ("unknown packet", &[69][..]),
        ("half a movement", &[30, 0, 0]),
        ("extra bytes", &[11, 0, 0, 0, 0, 0]),
    ] {
        let mut client = Client::enter(address, "Player_1").await;
        client.send(packet).await;
        while let Some(packet) = client.receive().await {
            assert!(AT_ANY_MOMENT.contains(&packet[0]), "{name}");
        }
        witness.send(&move_to(1.0, 0.5)).await;
        assert!(witness.receive().await.is_some(), "{name}");
    }
}

#[tokio::test]
async fn unsupported_packets_and_long_mod_messages_are_ignored() {
    let mut client = Client::login(server().await).await;
    client.finish().await;
    let message = |id| [&[id, 3][..], b"a:b", &[7; 32_767]].concat();
    client.send(&message(2)).await;
    client.configure().await;
    client.send(&message(22)).await;
    // A new name for an item in an anvil and the end of a client tick.
    client.send(b"\x31\x02hi").await;
    client.send(&[13]).await;

    client.expect_welcome().await;
    client.batch().await;
    client.acknowledge_batch(1.0).await;
    assert_eq!(client.batch().await.len(), 1);
}

#[tokio::test]
async fn commands_are_completed_and_run() {
    let mut client = Client::enter(server().await, "Player_1").await;

    client.send(b"\x0f\x07\x07/help l").await;
    let expected = b"\x0f\x07\x06\x01\x01\x04list\0";
    assert_eq!(client.next().await, expected);
    assert_eq!(expected[0], SUGGESTIONS);

    client.send(b"\x07\x04list").await;
    loop {
        let packet = client.receive().await.expect("an answer");
        let text = String::from_utf8_lossy(&packet);
        if packet[0] == MESSAGE && text.contains("commands.list.players") {
            assert!(text.contains("Player_1"));
            break;
        }
    }
}

#[tokio::test]
async fn joining_again_ends_the_older_session() {
    let address = server().await;
    let mut other = Client::enter(address, "Player_2").await;
    let mut older = Client::enter(address, "Player_1").await;
    let mut newer = Client::enter(address, "Player_1").await;

    older
        .expect_disconnect("multiplayer.disconnect.duplicate_login")
        .await;
    for client in [&mut newer, &mut other] {
        client.send(&move_to(300.0, 0.5)).await;
        assert_eq!(client.next().await[0], POSITION);
    }
}

#[tokio::test]
async fn full_server_refuses_players_until_one_leaves() {
    let address = start(Authentication::Offline, 1).await;
    let player = Client::enter(address, "Player_1").await;
    assert!(status(address).await.contains(r#"{"max":1,"online":1}"#));

    let mut refused = Client::connect(address).await;
    refused.introduce("Player_2").await;
    refused
        .expect_refusal("multiplayer.disconnect.server_full")
        .await;

    drop(player);
    timeout(Duration::from_secs(60), async {
        while !status(address).await.contains(r#"{"max":1,"online":0}"#) {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("a free place");
    Client::enter(address, "Player_2").await;
}

/// Returns the status that the server list would show.
async fn status(address: SocketAddr) -> String {
    let mut client = Client::connect(address).await;
    client.send(b"\x00\x89\x06\x09localhost\x63\xDD\x01").await;
    client.send(&[0]).await;
    let packet = client.receive().await.expect("a status");
    String::from_utf8_lossy(&packet).into_owned()
}

#[tokio::test]
async fn client_without_the_vanilla_data_is_refused() {
    let mut client = Client::login(server().await).await;
    client.finish().await;
    for _ in 0..3 {
        client.receive().await.expect("the start of Configuration");
    }

    // No known packs.
    client.send(&[7, 0]).await;

    let packet = client.receive().await;
    assert!(String::from_utf8_lossy(packet.as_deref().unwrap_or_default()).contains("26.3"));
    Client::assert_disconnected(packet, 2, "multiplayer.disconnect.incompatible");
    client.expect_end().await;
}

#[tokio::test]
async fn world_cannot_be_entered_before_the_registries_arrived() {
    let mut client = Client::login(server().await).await;
    client.finish().await;
    for _ in 0..3 {
        client.receive().await.expect("the start of Configuration");
    }

    client.send(&[3]).await;

    client.expect_end().await;
}

#[tokio::test]
async fn stopping_the_server_says_goodbye_to_the_players() {
    let (_game, joins) = Game::start();
    let settings = settings(Authentication::Offline, 20, joins);
    let server = Server::bind("127.0.0.1:0", settings)
        .await
        .expect("a free port");
    let address = server.local_address();
    let (stop, stopped) = oneshot::channel();
    let server = tokio::spawn(server.run(stopped));
    let mut players = [
        Client::enter(address, "Player_1").await,
        Client::enter(address, "Player_2").await,
    ];

    stop.send("the reason").expect("a running server");

    for player in &mut players {
        player
            .expect_disconnect("multiplayer.disconnect.server_shutdown")
            .await;
    }
    let result = timeout(Duration::from_secs(60), server)
        .await
        .expect("the server stops")
        .expect("no panic");
    assert_eq!(result, Ok("the reason"));
    assert!(TcpStream::connect(address).await.is_err());
}
