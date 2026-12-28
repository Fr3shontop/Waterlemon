//! Logs in over TCP the way a client does.
#![allow(clippy::expect_used)]

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use rsa::PublicKey;
use rsa::pkcs8::DecodePublicKey;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use uuid::{Uuid, uuid};
use waterlemon_auth::{ServerKey, SessionService};
use waterlemon_networking::{Authentication, Server};
use waterlemon_protocol::encryption::{Decryptor, Encryptor};
use waterlemon_protocol::status::{Players, ServerStatus, Version};
use waterlemon_protocol::{compression, frame};

/// Captured from the official 26.3 client code, except for the intent: Login.
const HANDSHAKE: &[u8] = b"\x00\x89\x06\x09localhost\x63\xDD\x02";
const ACKNOWLEDGED: &[u8] = &[3];
const ID: Uuid = uuid!("069a79f4-44e9-4726-a5be-fca90e38aaf5");
const OFFLINE_ID: Uuid = uuid!("914e9094-dd43-376a-a052-b63bf94389aa");
const SECRET: [u8; 16] = [7; 16];
const THRESHOLD: usize = 256;

async fn start(authentication: Authentication) -> SocketAddr {
    let status = ServerStatus {
        version: Version {
            name: "26.3".into(),
            protocol: 777,
        },
        players: Players { max: 0, online: 0 },
        description: String::new(),
    };
    let server = Server::bind("127.0.0.1:0", &status, authentication)
        .await
        .expect("a free port");
    let address = server.local_address();
    tokio::spawn(server.run());
    address
}

/// Starts an online server that uses a local replacement of Mojang, which
/// answers one verification. Also returns the requested paths.
async fn start_online(answer: (u16, &'static str)) -> (SocketAddr, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let base = format!("http://{}", listener.local_addr().expect("a bound socket"));
    let discovery = format!(
        r#"{{"discovery":{{"session":{{"endpoints":{{"verify":{{"uri":"{base}/verify"}}}}}}}}}}"#
    );
    let (sender, requests) = channel();
    thread::spawn(move || {
        for (status, body) in [(200, discovery.as_str()), answer] {
            let (mut stream, _) = listener.accept().expect("a connection");
            let head: Vec<_> = BufReader::new(&stream)
                .lines()
                .map(|line| line.expect("a header"))
                .take_while(|line| !line.is_empty())
                .collect();
            // Not every test looks at the requests.
            let _ = sender.send(head[0].clone());
            write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .expect("the server reads");
        }
    });
    let key = Arc::new(ServerKey::generate().expect("a key"));
    let sessions = Arc::new(SessionService::new(&base));
    (
        start(Authentication::Online { key, sessions }).await,
        requests,
    )
}

fn hello(name: &str) -> Vec<u8> {
    let length = u8::try_from(name.len()).expect("a short name");
    [&[0, length], name.as_bytes(), ID.as_bytes()].concat()
}

struct Client {
    stream: TcpStream,
    received: Vec<u8>,
    ciphers: Option<(Encryptor, Decryptor)>,
    compressed: bool,
}

impl Client {
    async fn connect(address: SocketAddr) -> Self {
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
    async fn login(address: SocketAddr) -> Self {
        let mut client = Self::connect(address).await;
        client.send(HANDSHAKE).await;
        client.send(&hello("Player_1")).await;
        client
    }

    async fn send(&mut self, packet: &[u8]) {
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
    async fn receive(&mut self) -> Option<Vec<u8>> {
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
            let count = timeout(Duration::from_secs(5), self.stream.read(&mut bytes))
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
    async fn encrypt(&mut self) {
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
    async fn finish(&mut self) -> Vec<u8> {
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
    fn assert_disconnected(packet: Option<Vec<u8>>, id: u8, reason: &str) {
        let packet = packet.expect("a reason");
        assert_eq!(packet[0], id);
        let text = String::from_utf8_lossy(&packet);
        assert!(text.contains(reason), "{text}");
    }

    /// Expects a disconnect with this translation key in the Login state.
    async fn expect_refusal(&mut self, reason: &str) {
        Self::assert_disconnected(self.receive().await, 0, reason);
        self.expect_end().await;
    }

    async fn expect_end(&mut self) {
        self.stream.shutdown().await.expect("an open connection");
        assert_eq!(self.receive().await, None);
    }
}

#[tokio::test]
async fn offline_player_reaches_configuration() {
    let mut client = Client::login(start(Authentication::Offline).await).await;

    let finished = client.finish().await;

    // The profile has no properties. A session ID follows it.
    assert_eq!(
        finished[..27],
        [&[2], &OFFLINE_ID.as_bytes()[..], b"\x08Player_1\0"].concat()[..27]
    );
    assert_eq!(finished.len(), 1 + 16 + 9 + 1 + 16);
    Client::assert_disconnected(client.receive().await, 2, "not supported");
    client.expect_end().await;
}

#[tokio::test]
async fn online_player_is_verified_and_encrypted() {
    let joined = r#"{"id":"069a79f444e94726a5befca90e38aaf5","properties":[{"name":"textures","value":"skin"}]}"#;
    let (address, requests) = start_online((200, joined)).await;
    let mut client = Client::login(address).await;

    client.encrypt().await;
    let finished = client.finish().await;

    assert_eq!(finished[1..17], *ID.as_bytes());
    assert!(String::from_utf8_lossy(&finished).contains("skin"));
    Client::assert_disconnected(client.receive().await, 2, "not supported");
    let verification = requests.iter().nth(1).expect("a verification");
    assert!(
        verification.starts_with("GET /verify?username=Player_1&serverId="),
        "{verification}"
    );
}

#[tokio::test]
async fn unverified_player_is_refused() {
    for (answer, reason) in [
        ((204, ""), "multiplayer.disconnect.unverified_username"),
        ((503, ""), "multiplayer.disconnect.authservers_down"),
    ] {
        let mut client = Client::login(start_online(answer).await.0).await;
        client.encrypt().await;
        client.expect_refusal(reason).await;
    }
}

#[tokio::test]
async fn wrong_encryption_answer_ends_the_connection() {
    let mut client = Client::login(start_online((204, "")).await.0).await;
    client.receive().await.expect("an encryption request");

    client.send(&[1, 1, 0, 1, 0]).await;

    client.expect_end().await;
}

#[tokio::test]
async fn client_with_another_version_is_told_which_one_to_use() {
    let address = start(Authentication::Offline).await;
    for (protocol, reason) in [
        ([0x88, 0x06], "multiplayer.disconnect.incompatible"),
        ([0xF1, 0x05], "multiplayer.disconnect.outdated_client"),
    ] {
        let mut client = Client::connect(address).await;
        let mut handshake = HANDSHAKE.to_vec();
        handshake[1..3].copy_from_slice(&protocol);
        client.send(&handshake).await;
        client.send(&hello("Player_1")).await;

        let packet = client.receive().await;
        assert!(String::from_utf8_lossy(packet.as_deref().unwrap_or_default()).contains("26.3"));
        Client::assert_disconnected(packet, 0, reason);
        client.expect_end().await;
    }
}

#[tokio::test]
async fn transfer_from_another_server_is_refused() {
    let mut client = Client::connect(start(Authentication::Offline).await).await;
    let mut handshake = HANDSHAKE.to_vec();
    *handshake.last_mut().expect("the intent") = 3;

    client.send(&handshake).await;

    client
        .expect_refusal("multiplayer.disconnect.transfers_disabled")
        .await;
}

#[tokio::test]
async fn invalid_names_are_refused() {
    let address = start(Authentication::Offline).await;
    for name in ["", "with space", "new\nline", "żółw", "\x7F"] {
        let mut client = Client::connect(address).await;
        client.send(HANDSHAKE).await;
        client.send(&hello(name)).await;
        client.expect_end().await;
    }
}

#[tokio::test]
async fn packets_in_the_wrong_order_end_the_connection() {
    let address = start(Authentication::Offline).await;
    let hello = hello("Player_1");
    for (name, packets) in [
        ("key before hello", vec![&[1, 0, 0][..]]),
        ("acknowledgement before hello", vec![ACKNOWLEDGED]),
        ("unrequested query answer", vec![&[2, 0, 0]]),
        ("unrequested cookie", vec![&[4, 1, b'a', 0]]),
        ("unknown packet", vec![&[9]]),
        ("status request", vec![&[0]]),
    ] {
        let mut client = Client::connect(address).await;
        client.send(HANDSHAKE).await;
        for packet in packets {
            client.send(packet).await;
        }
        assert_eq!(client.receive().await, None, "{name}");
    }

    // The server expects an acknowledgement here.
    let mut client = Client::login(address).await;
    assert!(client.receive().await.is_some());
    client.compressed = true;
    assert!(client.receive().await.is_some());
    client.send(&hello).await;
    assert_eq!(client.receive().await, None);
}

#[tokio::test]
async fn hello_is_not_accepted_instead_of_the_key() {
    let mut client = Client::login(start_online((204, "")).await.0).await;
    client.receive().await.expect("an encryption request");

    client.send(&hello("Player_2")).await;

    client.expect_end().await;
}
