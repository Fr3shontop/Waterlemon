//! Login packets, compression and encryption, compared with bytes written by
//! the official 26.3 classes.
#![allow(clippy::expect_used)]

use proptest::prelude::*;
use uuid::{Uuid, uuid};
use waterlemon_common::{GameProfile, ProfileProperty};
use waterlemon_protocol::compression::{self, CompressionError};
use waterlemon_protocol::encryption::{Decryptor, Encryptor};
use waterlemon_protocol::login::{Clientbound, Serverbound};
use waterlemon_protocol::text::Translation;
use waterlemon_protocol::{DecodeError, EncodeError, configuration};

const ID: Uuid = uuid!("069a79f4-44e9-4726-a5be-fca90e38aaf5");
const SECRET: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn property(name: &str, value: &str, signature: Option<&str>) -> ProfileProperty {
    ProfileProperty {
        name: name.into(),
        value: value.into(),
        signature: signature.map(Into::into),
    }
}

fn login_finished(properties: Vec<ProfileProperty>) -> Result<Vec<u8>, EncodeError> {
    let profile = GameProfile {
        id: ID,
        name: "Player_1".into(),
        properties,
    };
    let session_id = uuid!("00112233-4455-6677-8899-aabbccddeeff");
    Clientbound::LoginFinished {
        profile: &profile,
        session_id,
    }
    .encode()
}

#[test]
fn serverbound_packets_are_recognized() {
    let hello = [&b"\x00\x08Player_1"[..], ID.as_bytes()].concat();
    assert_eq!(
        Serverbound::decode(&hello),
        Ok(Serverbound::Hello {
            name: "Player_1",
            profile_id: ID
        })
    );
    assert_eq!(
        Serverbound::decode(&[1, 2, 10, 11, 1, 12]),
        Ok(Serverbound::Key {
            secret: &[10, 11],
            challenge: &[12]
        })
    );
    assert_eq!(
        Serverbound::decode(&[2, 5, 0]),
        Ok(Serverbound::CustomQueryAnswer)
    );
    assert_eq!(
        Serverbound::decode(&[3]),
        Ok(Serverbound::LoginAcknowledged)
    );
    assert_eq!(
        Serverbound::decode(&[4, 1, b'a', 0]),
        Ok(Serverbound::CookieResponse)
    );
}

#[test]
fn malformed_serverbound_packets_are_rejected() {
    let hello = [&b"\x00\x08Player_1"[..], ID.as_bytes()].concat();
    let long_name = [&b"\x00\x11"[..], &[b'a'; 17], ID.as_bytes()].concat();
    for (packet, error) in [
        (&hello[..hello.len() - 1], DecodeError::UnexpectedEnd),
        (&long_name, DecodeError::StringTooLong { max: 16 }),
        (&[1, 2, 10], DecodeError::UnexpectedEnd),
        (
            &[1, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F],
            DecodeError::NegativeLength,
        ),
        (&[3, 0], DecodeError::TrailingBytes(1)),
        (&[5], DecodeError::UnknownPacket(5)),
    ] {
        assert_eq!(Serverbound::decode(packet), Err(error));
    }
}

#[test]
fn clientbound_packets_match_vanilla() {
    let encode = |packet: Clientbound| hex(&packet.encode().expect("a valid packet"));

    assert_eq!(
        encode(Clientbound::Hello {
            public_key: &[1, 2, 3],
            challenge: &[4, 5, 6, 7]
        }),
        "010003010203040405060701"
    );
    assert_eq!(
        encode(Clientbound::Compression { threshold: 256 }),
        "038002"
    );
    let reason = Translation {
        key: "multiplayer.disconnect.incompatible",
        arguments: &["26.3"],
    };
    assert_eq!(
        encode(Clientbound::Disconnect(reason)),
        "00437b227472616e736c617465223a226d756c7469706c617965722e646973636f6e6e6563742e696e636f6d70617469626c65222c2277697468223a5b2232362e33225d7d"
    );
    let properties = vec![
        property("textures", "dmFsdWU=", Some("c2ln")),
        property("plain", "x", None),
    ];
    assert_eq!(
        hex(&login_finished(properties).expect("a valid profile")),
        "02069a79f444e94726a5befca90e38aaf508506c617965725f310208746578747572657308646d46736457553d010463326c6e05706c61696e01780000112233445566778899aabbccddeeff"
    );
}

#[test]
fn configuration_disconnect_matches_vanilla() {
    // NBT encodes the emoji as two surrogates, unlike UTF-8.
    let packet = configuration::Clientbound::Disconnect(Translation {
        key: "aż🍉",
        arguments: &[],
    })
    .encode();

    assert_eq!(
        hex(&packet.expect("a short reason")),
        "020a0800097472616e736c617465000961c5bceda0bcedbd8900"
    );
}

#[test]
fn values_the_client_would_reject_cannot_be_encoded() {
    assert!(login_finished(vec![property("a", "b", None); 16]).is_ok());
    assert!(login_finished(vec![property("a", "b", None); 17]).is_err());
    assert!(login_finished(vec![property(&"a".repeat(65), "b", None)]).is_err());
    assert!(login_finished(vec![property("a", "b", Some(&"c".repeat(1025)))]).is_err());
    assert!(
        configuration::Clientbound::Disconnect(Translation {
            key: &"a".repeat(65_536),
            arguments: &[]
        })
        .encode()
        .is_err()
    );
}

#[test]
fn encryption_matches_vanilla_across_packets() {
    let (mut first, mut second) = (*b"first packet, ", *b"second");
    let mut encryptor = Encryptor::new(&SECRET);
    encryptor.encrypt(&mut first);
    encryptor.encrypt(&mut second);
    assert_eq!(
        (hex(&first), hex(&second)),
        ("6c40cd732c4f3fc05a11aaa8dcb2".into(), "ecb4c04431d6".into())
    );

    // The network may split the stream differently than the sender did.
    let mut stream = [&first[..], &second].concat();
    let mut decryptor = Decryptor::new(&SECRET);
    let (start, end) = stream.split_at_mut(3);
    decryptor.decrypt(start);
    decryptor.decrypt(end);
    assert_eq!(stream, b"first packet, second");
}

#[test]
fn only_packets_from_the_threshold_up_are_compressed() {
    let short = compression::encode(b"short", 16).expect("a short packet");
    assert_eq!(short, b"\0short");

    let long = [b'a'; 16];
    let encoded = compression::encode(&long, 16).expect("a short packet");
    assert_eq!(encoded[0], 16);
    assert_eq!(
        compression::decode(&encoded, 16, 100).expect("own output"),
        long
    );
}

#[test]
fn packets_compressed_by_vanilla_are_decoded() {
    let vanilla = [
        0x64, 0x78, 0x9C, 0x4B, 0x4C, 0xA4, 0x3D, 0x00, 0x00, 0x7A, 0x47, 0x25, 0xE5,
    ];

    assert_eq!(
        compression::decode(&vanilla, 16, 100).expect("valid data"),
        [b'a'; 100]
    );
    assert_eq!(
        compression::decode(b"\0short", 16, 100).expect("valid data"),
        b"short"
    );

    assert!(matches!(
        compression::decode(&vanilla, 101, 200),
        Err(CompressionError::BelowThreshold { .. })
    ));
    assert!(matches!(
        compression::decode(&vanilla, 16, 99),
        Err(CompressionError::TooLong {
            length: 100,
            max: 99
        })
    ));
    assert!(matches!(
        compression::decode(&vanilla[..9], 16, 100),
        Err(CompressionError::Zlib(_))
    ));
    // The real length is 100. A smaller or larger one is a lie.
    for declared in [99, 101] {
        let mut lie = vanilla;
        lie[0] = declared;
        assert!(
            matches!(
                compression::decode(&lie, 16, 200),
                Err(CompressionError::WrongLength { .. })
            ),
            "{declared}"
        );
    }
}

#[test]
fn invalid_uncompressed_lengths_are_rejected() {
    assert!(matches!(
        compression::decode(&[], 16, 100),
        Err(CompressionError::MissingLength)
    ));
    assert!(matches!(
        compression::decode(&[0x80; 5], 16, 100),
        Err(CompressionError::MissingLength)
    ));
    // -1 must not turn into a huge allocation.
    assert!(matches!(
        compression::decode(&[0xFF, 0xFF, 0xFF, 0xFF, 0x0F], 16, 100),
        Err(CompressionError::TooLong { .. })
    ));
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_cause_a_panic(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
        let _ = Serverbound::decode(&bytes);
        if let Ok(packet) = compression::decode(&bytes, 0, 32) {
            prop_assert!(packet.len() <= 64);
        }
    }

    #[test]
    fn compression_round_trips(packet in prop::collection::vec(any::<u8>(), 1..600), threshold in 0..600_usize) {
        let encoded = compression::encode(&packet, threshold).expect("a short packet");
        prop_assert_eq!(compression::decode(&encoded, threshold, 600).expect("own output"), packet);
    }
}
