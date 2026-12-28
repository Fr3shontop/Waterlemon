//! Talks to a running server over TCP, the way a client's server list does.
#![allow(clippy::expect_used)]

use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{Instant, sleep, timeout};
use waterlemon_networking::Server;
use waterlemon_protocol::status::{Players, ServerStatus, Version};

/// Captured from the official 26.3 client code: protocol 777, `localhost`, port
/// 25565, intent Status.
const HANDSHAKE: &[u8] = b"\x10\x00\x89\x06\x09localhost\x63\xDD\x01";
const STATUS_REQUEST: &[u8] = &[1, 0];
/// The pong has the same bytes.
const PING: &[u8] = &[9, 1, 0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF];

fn status() -> ServerStatus {
    ServerStatus {
        version: Version {
            name: "26.3".into(),
            protocol: 777,
        },
        players: Players { max: 20, online: 3 },
        description: "A melon".into(),
    }
}

async fn start() -> SocketAddr {
    let server = Server::bind("127.0.0.1:0", &status())
        .await
        .expect("a free port");
    let address = server.local_address();
    tokio::spawn(server.run());
    address
}

async fn connect(address: SocketAddr) -> TcpStream {
    TcpStream::connect(address)
        .await
        .expect("the server accepts connections")
}

/// Reads until the server disconnects. Closing a connection with unread data
/// resets it, which is as good as a normal end here.
async fn read_to_end(stream: &mut TcpStream) -> Vec<u8> {
    let mut received = Vec::new();
    let _ = stream.read_to_end(&mut received).await;
    received
}

/// Sends the bytes and returns everything the server answered before it
/// disconnected.
async fn exchange(address: SocketAddr, sent: &[u8]) -> Vec<u8> {
    let mut stream = connect(address).await;
    stream.write_all(sent).await.expect("the server reads");
    timeout(Duration::from_secs(5), read_to_end(&mut stream))
        .await
        .expect("the server disconnects")
}

/// Checks a status response and returns the bytes after it.
#[track_caller]
fn after_status_response(received: &[u8]) -> &[u8] {
    // Every length here fits in one byte: frame, packet ID, string.
    let [frame_length, 0, json_length, rest @ ..] = received else {
        panic!("not a status response: {received:x?}");
    };
    assert_eq!(frame_length - 2, *json_length);
    let (json, rest) = rest.split_at(usize::from(*json_length));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(json).expect("valid JSON"),
        serde_json::json!({
            "version": { "name": "26.3", "protocol": 777 },
            "players": { "max": 20, "online": 3 },
            "description": "A melon",
        })
    );
    rest
}

#[tokio::test]
async fn answers_status_and_ping_then_disconnects() {
    let address = start().await;

    let received = exchange(address, &[HANDSHAKE, STATUS_REQUEST, PING].concat()).await;

    assert_eq!(after_status_response(&received), PING);
}

#[tokio::test]
async fn packets_may_arrive_in_pieces() {
    let mut stream = connect(start().await).await;
    stream.set_nodelay(true).expect("a socket option");

    for byte in [HANDSHAKE, STATUS_REQUEST, PING].concat() {
        stream.write_all(&[byte]).await.expect("the server reads");
        sleep(Duration::from_millis(1)).await;
    }

    let received = timeout(Duration::from_secs(5), read_to_end(&mut stream))
        .await
        .expect("the server disconnects");
    assert_eq!(after_status_response(&received), PING);
}

#[tokio::test]
async fn ping_works_without_a_status_request() {
    assert_eq!(
        exchange(start().await, &[HANDSHAKE, PING].concat()).await,
        PING
    );
}

#[tokio::test]
async fn second_status_request_ends_the_connection() {
    let sent = [HANDSHAKE, STATUS_REQUEST, STATUS_REQUEST, PING].concat();

    assert_eq!(
        after_status_response(&exchange(start().await, &sent).await),
        b""
    );
}

#[tokio::test]
async fn login_is_refused_until_it_is_implemented() {
    let mut handshake = HANDSHAKE.to_vec();
    for intent in [2, 3] {
        *handshake.last_mut().expect("the intent") = intent;
        assert_eq!(exchange(start().await, &handshake).await, b"");
    }
}

#[tokio::test]
async fn invalid_data_ends_only_that_connection() {
    let address = start().await;
    let after_handshake = |bytes: &[u8]| [HANDSHAKE, bytes].concat();
    let cases = [
        ("empty frame", vec![0]),
        ("overlong frame length", vec![0xFF, 0xFF, 0xFF]),
        // Only the length is sent: the server must not wait for the content.
        ("2 MiB frame", vec![0xFF, 0xFF, 0x7F]),
        ("frame over the limit", vec![0x81, 0x08]),
        ("HTTP", b"GET / HTTP/1.1\r\nHost: localhost:25565\r\nUser-Agent: a web browser\r\nAccept: */*\r\n\r\n".to_vec()),
        ("ping before the handshake", PING.to_vec()),
        ("unknown packet", after_handshake(&[1, 2])),
        ("ping without its time", after_handshake(&[1, 1])),
        ("extra bytes", after_handshake(&[2, 0, 0])),
    ];

    for (name, sent) in cases {
        assert_eq!(exchange(address, &sent).await, b"", "{name}");
    }

    let received = exchange(address, &[HANDSHAKE, STATUS_REQUEST, PING].concat()).await;
    assert_eq!(after_status_response(&received), PING);
}

#[tokio::test(start_paused = true)]
async fn slow_client_is_disconnected_after_30_seconds() {
    let address = start().await;
    let started = Instant::now();
    let (mut reader, mut writer) = connect(address).await.into_split();
    // Every byte arrives in time, but the whole handshake would take 2 minutes.
    tokio::spawn(async move {
        for byte in HANDSHAKE {
            let _ = writer.write_all(&[*byte]).await;
            sleep(Duration::from_secs(7)).await;
        }
    });

    let _ = reader.read_to_end(&mut Vec::new()).await;

    assert_eq!(started.elapsed().as_secs(), 30);
}

#[tokio::test]
async fn connections_over_the_limit_wait_for_a_free_slot() {
    let address = start().await;
    let mut idle = Vec::new();
    for _ in 0..256 {
        idle.push(connect(address).await);
    }
    let mut waiting = connect(address).await;
    waiting
        .write_all(&[HANDSHAKE, PING].concat())
        .await
        .expect("the system queues it");

    let mut pong = [0; PING.len()];
    let early = timeout(Duration::from_millis(300), waiting.read_exact(&mut pong)).await;
    assert!(early.is_err(), "answered over the limit");

    idle.pop();
    timeout(Duration::from_secs(5), waiting.read_exact(&mut pong))
        .await
        .expect("a free slot")
        .expect("a pong");
    assert_eq!(pong, PING);
}

#[tokio::test]
async fn localhost_means_ipv4_like_for_the_client() {
    let server = Server::bind("localhost:0", &status())
        .await
        .expect("a free port");

    assert_eq!(server.local_address().ip().to_string(), "127.0.0.1");
}

#[tokio::test]
async fn occupied_port_is_reported_with_the_address() {
    let occupied = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let address = occupied.local_addr().expect("a bound socket").to_string();

    let error = Server::bind(&address, &status())
        .await
        .err()
        .expect("the port is taken");

    assert!(error.to_string().contains(&address), "{error}");
}

#[tokio::test]
async fn status_too_long_for_the_client_is_reported_before_listening() {
    let status = ServerStatus {
        description: "a".repeat(40_000),
        ..status()
    };

    assert!(Server::bind("127.0.0.1:0", &status).await.is_err());
}
