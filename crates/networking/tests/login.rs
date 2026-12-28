//! Logs in over TCP the way a client does.
#![allow(clippy::expect_used)]

mod client;

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use uuid::{Uuid, uuid};
use waterlemon_auth::{ServerKey, SessionService};
use waterlemon_networking::Authentication;

use client::{ACKNOWLEDGED, Client, HANDSHAKE, ID, hello, start};

const OFFLINE_ID: Uuid = uuid!("914e9094-dd43-376a-a052-b63bf94389aa");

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
        start(Authentication::Online { key, sessions }, 20).await,
        requests,
    )
}

#[tokio::test]
async fn offline_player_reaches_configuration() {
    let mut client = Client::login(start(Authentication::Offline, 20).await).await;

    let finished = client.finish().await;

    // The profile has no properties. A session ID follows it.
    assert_eq!(
        finished[..27],
        [&[2], &OFFLINE_ID.as_bytes()[..], b"\x08Player_1\0"].concat()[..27]
    );
    assert_eq!(finished.len(), 1 + 16 + 9 + 1 + 16);
    let brand = client.receive().await.expect("a packet");
    assert_eq!(brand, b"\x01\x0Fminecraft:brand\x0AWaterlemon");
    for id in [13, 15] {
        assert_eq!(client.receive().await.expect("a packet")[0], id);
    }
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
    let brand = client.receive().await.expect("a packet");
    assert_eq!(brand, b"\x01\x0Fminecraft:brand\x0AWaterlemon");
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
    let address = start(Authentication::Offline, 20).await;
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
    let mut client = Client::connect(start(Authentication::Offline, 20).await).await;
    let mut handshake = HANDSHAKE.to_vec();
    *handshake.last_mut().expect("the intent") = 3;

    client.send(&handshake).await;

    client
        .expect_refusal("multiplayer.disconnect.transfers_disabled")
        .await;
}

#[tokio::test]
async fn invalid_names_are_refused() {
    let address = start(Authentication::Offline, 20).await;
    for name in ["", "with space", "new\nline", "żółw", "\x7F"] {
        let mut client = Client::connect(address).await;
        client.send(HANDSHAKE).await;
        client.send(&hello(name)).await;
        client.expect_end().await;
    }
}

#[tokio::test]
async fn packets_in_the_wrong_order_end_the_connection() {
    let address = start(Authentication::Offline, 20).await;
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
