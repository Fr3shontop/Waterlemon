//! Verifies players with a local HTTP server that plays the role of Mojang.
#![allow(clippy::expect_used)]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use uuid::uuid;
use waterlemon_auth::{SessionError, SessionService};
use waterlemon_common::{GameProfile, ProfileProperty};

const JOINED: &str = r#"{"id": "069a79f444e94726a5befca90e38aaf5", "name": "Player_1", "properties": [
    {"name": "textures", "value": "dmFsdWU=", "signature": "c2ln"}], "profileActions": []}"#;

/// Answers consecutive requests with the given responses. `{base}` in a body
/// becomes the address of this server. Returns the discovery address and the
/// requested paths.
fn mojang(responses: Vec<(u16, String)>) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let base = format!("http://{}", listener.local_addr().expect("a bound socket"));
    let (sender, requests) = channel();
    let discovery_url = format!("{base}/discovery");
    thread::spawn(move || {
        for (status, body) in responses {
            let (mut stream, _) = listener.accept().expect("a connection");
            let head: Vec<_> = BufReader::new(&stream)
                .lines()
                .map(|line| line.expect("a header"))
                .take_while(|line| !line.is_empty())
                .collect();
            let path = head[0].split(' ').nth(1).expect("a path").to_owned();
            sender.send(path).expect("the test is running");
            let body = body.replace("{base}", &base);
            // The client may stop reading a response that is too long.
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (discovery_url, requests)
}

fn discovery() -> (u16, String) {
    let body =
        r#"{"discovery": {"session": {"endpoints": {"verify": {"uri": "{base}/hasJoined"}}}}}"#;
    (200, body.into())
}

#[test]
fn player_who_joined_with_the_same_secret_is_verified() {
    let (url, requests) = mojang(vec![discovery(), (200, JOINED.into())]);

    let profile = SessionService::new(&url)
        .verify("Player_1", "-1f")
        .expect("an answer");

    let textures = ProfileProperty {
        name: "textures".into(),
        value: "dmFsdWU=".into(),
        signature: Some("c2ln".into()),
    };
    assert_eq!(
        profile,
        Some(GameProfile {
            id: uuid!("069a79f4-44e9-4726-a5be-fca90e38aaf5"),
            name: "Player_1".into(),
            properties: vec![textures],
        })
    );
    assert_eq!(
        requests.iter().collect::<Vec<_>>(),
        ["/discovery", "/hasJoined?username=Player_1&serverId=-1f"]
    );
}

#[test]
fn player_unknown_to_mojang_is_not_verified() {
    let (url, _requests) = mojang(vec![discovery(), (204, String::new())]);

    let profile = SessionService::new(&url)
        .verify("Player_1", "1f")
        .expect("an answer");

    assert_eq!(profile, None);
}

#[test]
fn name_cannot_add_query_parameters() {
    let (url, requests) = mojang(vec![discovery(), (204, String::new())]);

    SessionService::new(&url)
        .verify("a&serverId=2#", "1f")
        .expect("an answer");

    assert_eq!(
        requests.iter().nth(1).as_deref(),
        Some("/hasJoined?username=a%26serverId%3D2%23&serverId=1f")
    );
}

#[test]
fn failures_are_errors_and_not_a_verdict() {
    for (name, response) in [
        ("server error", (500, String::new())),
        ("rate limit", (429, String::new())),
        ("unexpected success", (202, String::new())),
        ("not JSON", (200, "<html>".into())),
        ("no ID", (200, "{}".into())),
        (
            "too long",
            (200, JOINED.replace("dmFsdWU=", &"a".repeat(2_000_000))),
        ),
    ] {
        let (url, _requests) = mojang(vec![discovery(), response]);
        assert!(
            SessionService::new(&url).verify("Player_1", "1f").is_err(),
            "{name}"
        );
    }
}

#[test]
fn broken_discovery_is_an_error() {
    for body in ["{}", "<html>"] {
        let (url, _requests) = mojang(vec![(200, body.into())]);
        let error = SessionService::new(&url).verify("Player_1", "1f");
        assert!(matches!(error, Err(SessionError::Request(_))), "{error:?}");
    }
}

#[test]
fn service_address_is_remembered_until_it_fails() {
    let not_joined = || (204, String::new());
    let (url, requests) = mojang(vec![
        discovery(),
        not_joined(),
        (500, String::new()),
        discovery(),
        not_joined(),
    ]);
    let service = SessionService::new(&url);

    let answers = [(); 3].map(|()| service.verify("a", "1").is_ok());

    assert_eq!(answers, [true, false, true]);
    let paths: Vec<_> = requests
        .iter()
        .map(|path| path.starts_with("/discovery"))
        .collect();
    assert_eq!(paths, [true, false, false, true, false]);
}
