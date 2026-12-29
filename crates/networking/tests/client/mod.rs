//! A client for tests that speaks the protocol by itself.
#![allow(clippy::expect_used, dead_code)]

use std::net::SocketAddr;
use std::time::Duration;

use rsa::PublicKey;
use rsa::pkcs8::DecodePublicKey;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc::Sender;
use tokio::time::timeout;
use uuid::{Uuid, uuid};
use waterlemon_gameplay::{GameThread, NewPlayer};
use waterlemon_networking::{Authentication, Server, Settings};
use waterlemon_permissions::{Permissions, Roles};
use waterlemon_protocol::encryption::{Decryptor, Encryptor};
use waterlemon_protocol::play::GameMode;
use waterlemon_protocol::status::{Players, ServerStatus, Version};
use waterlemon_protocol::{compression, frame};
use waterlemon_world::{Generator, Storage};

/// Captured from the official 26.3 client code, except for the intent: Login.
pub const HANDSHAKE: &[u8] = b"\x00\x89\x06\x09localhost\x63\xDD\x02";
pub const ACKNOWLEDGED: &[u8] = &[3];
/// The answer of the official 26.3 client.
const KNOWN_PACKS: &[u8] = b"\x07\x01\x09minecraft\x04core\x0426.3";
/// The same for both sides.
const FINISH_CONFIGURATION: &[u8] = &[3];
pub const ID: Uuid = uuid!("069a79f4-44e9-4726-a5be-fca90e38aaf5");
const SECRET: [u8; 16] = [7; 16];
const THRESHOLD: usize = 256;

/// The distance in chunks at which the server stops to send them: the view
/// distance of 2 and one more.
pub const SENT_DISTANCE: i32 = 3;

/// A running game in a temporary world.
pub struct Game {
    thread: Option<GameThread>,
    /// Deleted at the end of the test.
    dir: TempDir,
}

impl Game {
    pub fn start() -> (Self, Sender<NewPlayer>) {
        let dir = tempfile::tempdir().expect("a writable directory");
        let (storage, level) = Storage::open(dir.path(), Generator::Flat).expect("a new world");
        let settings = waterlemon_gameplay::Settings {
            view_distance: 2,
            max_players: 20,
            online_mode: false,
            game_mode: GameMode::Survival,
        };
        let permissions = Permissions::load(dir.path().join("players.toml"), Roles::default());
        let permissions = permissions.expect("no file yet");
        let (thread, link) =
            GameThread::start(storage, level, settings, permissions).expect("a thread");
        let game = Self {
            thread: Some(thread),
            dir,
        };
        (game, link.players)
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            thread.stop().expect("a working disk");
        }
    }
}

pub fn settings(
    authentication: Authentication,
    max_players: u16,
    game: Sender<NewPlayer>,
) -> Settings {
    Settings {
        status: ServerStatus {
            version: Version {
                name: "26.3".into(),
                protocol: 777,
            },
            players: Players {
                max: max_players,
                online: 0,
            },
            description: "A melon".into(),
        },
        authentication,
        game,
    }
}

/// Starts a server that runs until the end of the test.
pub async fn start(authentication: Authentication, max_players: u16) -> SocketAddr {
    let (game, players) = Game::start();
    let settings = settings(authentication, max_players, players);
    let server = Server::bind("127.0.0.1:0", settings)
        .await
        .expect("a free port");
    let address = server.local_address();
    tokio::spawn(async move {
        let _game = game;
        server.run(std::future::pending::<()>()).await;
    });
    address
}

pub fn hello(name: &str) -> Vec<u8> {
    let length = u8::try_from(name.len()).expect("a short name");
    [&[0, length], name.as_bytes(), ID.as_bytes()].concat()
}

pub struct Client {
    pub stream: TcpStream,
    received: Vec<u8>,
    ciphers: Option<(Encryptor, Decryptor)>,
    pub compressed: bool,
}

impl Client {
    pub async fn connect(address: SocketAddr) -> Self {
        let stream = TcpStream::connect(address)
            .await
            .expect("the server accepts connections");
        Self {
            stream,
            received: Vec::new(),
            ciphers: None,
            compressed: false,
        }
    }

    /// Connects and introduces the player.
    pub async fn login(address: SocketAddr) -> Self {
        let mut client = Self::connect(address).await;
        client.introduce("Player_1").await;
        client
    }

    /// Asks to play under this name.
    pub async fn introduce(&mut self, name: &str) {
        self.send(HANDSHAKE).await;
        self.send(&hello(name)).await;
    }

    /// Enters the Play state of a server in offline mode.
    pub async fn join(address: SocketAddr, name: &str) -> Self {
        let mut client = Self::connect(address).await;
        client.introduce(name).await;
        client.finish().await;
        client.configure().await;
        client
    }

    /// Goes through the Configuration state like a client with the vanilla
    /// data. Returns the received packets.
    pub async fn configure(&mut self) -> Vec<Vec<u8>> {
        let mut packets = Vec::new();
        while packets.last().map(Vec::as_slice) != Some(FINISH_CONFIGURATION) {
            let packet = self.receive().await.expect("a packet");
            if packet[0] == 15 {
                self.send(KNOWN_PACKS).await;
            }
            packets.push(packet);
        }
        self.send(FINISH_CONFIGURATION).await;
        packets
    }

    pub async fn send(&mut self, packet: &[u8]) {
        let mut bytes = if self.compressed {
            frame::encode(&compression::encode(packet, THRESHOLD).expect("a short packet"))
        } else {
            frame::encode(packet)
        }
        .expect("a short packet");
        if let Some((encryptor, _)) = &mut self.ciphers {
            encryptor.encrypt(&mut bytes);
        }
        self.stream
            .write_all(&bytes)
            .await
            .expect("the server reads");
    }

    /// Returns the next packet, or `None` after a clean end of the connection.
    pub async fn receive(&mut self) -> Option<Vec<u8>> {
        loop {
            if let Some(frame) =
                frame::split(&self.received, frame::MAX_LENGTH).expect("a valid frame")
            {
                let payload = frame.payload.to_vec();
                self.received = frame.rest.to_vec();
                return Some(if self.compressed {
                    compression::decode(&payload, THRESHOLD, compression::MAX_LENGTH)
                        .expect("a valid packet")
                } else {
                    payload
                });
            }
            let mut bytes = [0; 1024];
            let count = timeout(Duration::from_secs(60), self.stream.read(&mut bytes))
                .await
                .expect("an answer")
                .expect("no reset, it could lose the last packet");
            if count == 0 {
                assert_eq!(self.received, b"");
                return None;
            }
            if let Some((_, decryptor)) = &mut self.ciphers {
                decryptor.decrypt(&mut bytes[..count]);
            }
            self.received.extend(&bytes[..count]);
        }
    }

    /// Answers the encryption request and encrypts the rest of the connection.
    pub async fn encrypt(&mut self) {
        let request = self.receive().await.expect("an encryption request");
        // ID, empty server ID, key length 162, key, challenge length, challenge.
        assert_eq!(request[..4], [1, 0, 0xA2, 0x01]);
        let (key, rest) = request[4..].split_at(162);
        assert_eq!((rest[0], rest.len(), rest[5]), (4, 6, 1));
        let key = PublicKey::from_public_key_der(key).expect("a valid key");
        let encrypt = |data| key.pkcs1v15_encrypt(data).expect("short data");

        // Both arrays have 128 bytes.
        let answer = [
            &[1, 0x80, 0x01][..],
            &encrypt(&SECRET),
            &[0x80, 0x01],
            &encrypt(&rest[1..5]),
        ];
        self.send(&answer.concat()).await;
        self.ciphers = Some((Encryptor::new(&SECRET), Decryptor::new(&SECRET)));
    }

    /// Finishes a login that the server accepted. Returns the packet with the
    /// profile.
    pub async fn finish(&mut self) -> Vec<u8> {
        assert_eq!(self.receive().await.as_deref(), Some(&[3, 0x80, 0x02][..]));
        self.compressed = true;
        let finished = self.receive().await.expect("the profile");
        self.send(ACKNOWLEDGED).await;
        // Real clients immediately send their settings.
        self.send(b"\x00\x05en_us\x0a\x00\x01\x7f\x01\x00\x01\x00")
            .await;
        finished
    }

    #[track_caller]
    pub fn assert_disconnected(packet: Option<Vec<u8>>, id: u8, reason: &str) {
        let packet = packet.expect("a reason");
        assert_eq!(packet[0], id);
        let text = String::from_utf8_lossy(&packet);
        assert!(text.contains(reason), "{text}");
    }

    /// Expects a disconnect with this translation key in the Login state.
    pub async fn expect_refusal(&mut self, reason: &str) {
        Self::assert_disconnected(self.receive().await, 0, reason);
        self.expect_end().await;
    }

    pub async fn expect_end(&mut self) {
        self.stream.shutdown().await.expect("an open connection");
        assert_eq!(self.receive().await, None);
    }
}
