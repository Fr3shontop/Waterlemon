//! Handshake and Status packets, compared with bytes of the official 26.3
//! client code.
#![allow(clippy::expect_used)]

use proptest::prelude::*;
use waterlemon_protocol::handshake::{Intent, Intention};
use waterlemon_protocol::status::{Clientbound, Players, ServerStatus, Serverbound, Version};
use waterlemon_protocol::{DecodeError, EncodeError, frame};

/// Protocol 777, `localhost`, port 25565, intent Status.
const INTENTION: &[u8] = b"\x00\x89\x06\x09localhost\x63\xDD\x01";
const PING: &[u8] = &[1, 0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF];
const TIME: i64 = 0x0123_4567_89AB_CDEF;

fn status(description: &str) -> ServerStatus {
    ServerStatus {
        version: Version {
            name: "26.3".into(),
            protocol: 777,
        },
        players: Players { max: 20, online: 3 },
        description: description.into(),
    }
}

#[test]
fn intention_fields_are_read_in_order() {
    assert_eq!(
        Intention::decode(INTENTION),
        Ok(Intention {
            protocol_version: 777,
            host_name: "localhost",
            port: 25565,
            intent: Intent::Status
        })
    );
}

#[test]
fn intention_selects_the_next_state() {
    let with_intent = |id: u8| [&INTENTION[..INTENTION.len() - 1], &[id]].concat();

    for (id, intent) in [
        (1, Intent::Status),
        (2, Intent::Login),
        (3, Intent::Transfer),
    ] {
        let payload = with_intent(id);
        assert_eq!(
            Intention::decode(&payload).map(|packet| packet.intent),
            Ok(intent)
        );
    }
    for id in [0, 4] {
        assert_eq!(
            Intention::decode(&with_intent(id)),
            Err(DecodeError::UnknownIntent(id.into()))
        );
    }
}

#[test]
fn host_name_longer_than_255_characters_is_rejected() {
    let packet =
        |length: usize| [&[0, 1, 0xFF, 0x01][..], &vec![b'a'; length], &[0, 1, 1]].concat();
    assert!(Intention::decode(&packet(255)).is_ok());

    let mut too_long = packet(256);
    too_long[2..4].copy_from_slice(&[0x80, 0x02]);
    assert_eq!(
        Intention::decode(&too_long),
        Err(DecodeError::StringTooLong { max: 255 })
    );
}

#[test]
fn status_requests_are_recognized() {
    assert_eq!(Serverbound::decode(&[0]), Ok(Serverbound::StatusRequest));
    assert_eq!(
        Serverbound::decode(PING),
        Ok(Serverbound::PingRequest { time: TIME })
    );
}

#[test]
fn truncated_packets_are_rejected() {
    for length in 0..INTENTION.len() {
        assert_eq!(
            Intention::decode(&INTENTION[..length]),
            Err(DecodeError::UnexpectedEnd),
            "{length}"
        );
    }
    for length in 0..PING.len() {
        assert_eq!(
            Serverbound::decode(&PING[..length]),
            Err(DecodeError::UnexpectedEnd),
            "{length}"
        );
    }
}

#[test]
fn bytes_after_the_last_field_are_rejected() {
    let extended = |packet: &[u8]| [packet, &[0, 0]].concat();

    assert_eq!(
        Intention::decode(&extended(INTENTION)),
        Err(DecodeError::TrailingBytes(2))
    );
    assert_eq!(
        Serverbound::decode(&extended(&[0])),
        Err(DecodeError::TrailingBytes(2))
    );
    assert_eq!(
        Serverbound::decode(&extended(PING)),
        Err(DecodeError::TrailingBytes(2))
    );
}

#[test]
fn unknown_packet_ids_are_rejected() {
    assert_eq!(Intention::decode(&[1]), Err(DecodeError::UnknownPacket(1)));
    assert_eq!(
        Serverbound::decode(&[2]),
        Err(DecodeError::UnknownPacket(2))
    );
}

#[test]
fn status_response_contains_the_json_expected_by_the_client() {
    let packet = Clientbound::StatusResponse(&status("A \"melon\""))
        .encode()
        .expect("a short status");

    // Packet ID 0, then a string whose length fits in one byte.
    assert_eq!(packet[0], 0);
    assert_eq!(usize::from(packet[1]), packet.len() - 2);
    let json: serde_json::Value = serde_json::from_slice(&packet[2..]).expect("valid JSON");
    assert_eq!(
        json,
        serde_json::json!({
            "version": { "name": "26.3", "protocol": 777 },
            "players": { "max": 20, "online": 3 },
            "description": "A \"melon\"",
        })
    );
}

#[test]
fn status_that_the_client_would_reject_cannot_be_encoded() {
    // The client accepts 32767 UTF-16 units of JSON, not bytes.
    let polish = "ż".repeat(32_000);
    assert!(
        Clientbound::StatusResponse(&status(&polish))
            .encode()
            .is_ok()
    );

    let error = Clientbound::StatusResponse(&status(&"a".repeat(32_767))).encode();
    assert!(
        matches!(error, Err(EncodeError::StringTooLong { max: 32_767, .. })),
        "{error:?}"
    );
}

#[test]
fn pong_repeats_the_time_from_the_ping() {
    let packet = Clientbound::PongResponse { time: TIME }
        .encode()
        .expect("a pong");

    assert_eq!(packet, PING);
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_cause_a_panic(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
        let _ = Intention::decode(&bytes);
        let _ = Serverbound::decode(&bytes);
        if let Ok(Some(frame::Frame { payload, rest })) = frame::split(&bytes, 32) {
            prop_assert!((1..=32).contains(&payload.len()));
            prop_assert!(bytes.ends_with(rest));
        }
    }
}
