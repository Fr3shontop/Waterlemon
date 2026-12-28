//! Configuration and Play packets, compared with bytes written by the official
//! 26.3 classes.
#![allow(clippy::expect_used)]

use proptest::prelude::*;
use uuid::uuid;
use waterlemon_common::{ChunkPos, GameProfile, ProfileProperty, Rotation, Vec3};
use waterlemon_data::synchronized;
use waterlemon_nbt::Tag;
use waterlemon_protocol::chunk::{ChunkData, SECTION_BLOCKS, Section};
use waterlemon_protocol::configuration::{self, KnownPack};
use waterlemon_protocol::play::{self, Clientbound, GameMode, Login, Movement, Serverbound};
use waterlemon_protocol::text::Translation;
use waterlemon_protocol::{DecodeError, EncodeError};

const POSITION: Vec3 = Vec3 {
    x: 1.5,
    y: -60.0,
    z: 2.5,
};
const ROTATION: Rotation = Rotation {
    yaw: 90.0,
    pitch: -45.0,
};

fn hex(packet: Result<Vec<u8>, EncodeError>) -> String {
    let bytes = packet.expect("a valid packet");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|start| u8::from_str_radix(&hex[start..start + 2], 16).expect("hex digits"))
        .collect()
}

#[test]
fn configuration_packets_match_vanilla() {
    use configuration::Clientbound;

    for (packet, expected) in [
        (
            Clientbound::Brand("Waterlemon"),
            "010f6d696e6563726166743a6272616e640a57617465726c656d6f6e",
        ),
        (
            Clientbound::EnabledFeatures(&["minecraft:vanilla"]),
            "0d01116d696e6563726166743a76616e696c6c61",
        ),
        (
            Clientbound::SelectKnownPacks(&[KnownPack::VANILLA]),
            "0f01096d696e65637261667404636f72650432362e33",
        ),
        (
            Clientbound::RegistryData(&synchronized::WORLD_CLOCK),
            "07156d696e6563726166743a776f726c645f636c6f636b\
            02136d696e6563726166743a6f766572776f726c6400116d696e6563726166743a7468655f656e6400",
        ),
        (Clientbound::Finish, "03"),
        (
            Clientbound::Disconnect(Translation {
                key: "a",
                arguments: &["b"],
            }),
            "020a0800097472616e736c617465000161090004776974680800000001000162 00",
        ),
    ] {
        assert_eq!(hex(packet.encode()), expected.replace(' ', ""));
    }
}

#[test]
fn tags_are_grouped_by_registry() {
    let tags = [waterlemon_data::RegistryTags {
        registry: "a:b",
        tags: &[
            waterlemon_data::Tag {
                name: "a:c",
                entries: &[1, 300],
            },
            waterlemon_data::Tag {
                name: "a:d",
                entries: &[],
            },
        ],
    }];

    assert_eq!(
        hex(configuration::Clientbound::UpdateTags(&tags).encode()),
        "0e0103613a620203613a630201ac0203613a6400"
    );
}

#[test]
fn configuration_answers_are_decoded() {
    use configuration::Serverbound;

    let packs = bytes("0701096d696e65637261667404636f72650432362e33");
    assert_eq!(
        Serverbound::decode(&packs),
        Ok(Serverbound::SelectKnownPacks(vec![KnownPack::VANILLA]))
    );
    assert_eq!(Serverbound::decode(&[3]), Ok(Serverbound::Finish));
    let information = bytes("0005656e5f75730c01017f01000102");
    assert_eq!(Serverbound::decode(&information), Ok(Serverbound::Ignored));
    assert_eq!(
        Serverbound::decode(&[10]),
        Err(DecodeError::UnknownPacket(10))
    );
    assert_eq!(
        Serverbound::decode(&[7, 65]),
        Err(DecodeError::TooManyElements { max: 64 })
    );
    assert_eq!(
        Serverbound::decode(&[3, 0]),
        Err(DecodeError::TrailingBytes(1))
    );
}

#[test]
fn join_packets_match_vanilla() {
    let login = Login {
        player_id: 7,
        dimension: "minecraft:overworld",
        dimension_type: 0,
        max_players: 256,
        view_distance: 10,
        simulation_distance: 9,
        hashed_seed: 0x1122_3344_5566_7788,
        game_mode: GameMode::Adventure,
        is_flat: true,
        portal_cooldown: 5,
        sea_level: -63,
        online_mode: true,
    };
    let profile = GameProfile {
        id: uuid!("069a79f4-44e9-4726-a5be-fca90e38aaf5"),
        name: "Player_1".into(),
        properties: vec![ProfileProperty {
            name: "textures".into(),
            value: "dmFsdWU=".into(),
            signature: Some("c2ln".into()),
        }],
    };
    let position = Vec3 {
        x: 0.5,
        y: -60.0,
        z: -1.5,
    };

    for (packet, expected) in [
        (
            Clientbound::Login(&login),
            "32000000070001136d696e6563726166743a6f766572776f726c6480020a0900010000136d696e6563\
            726166743a6f766572776f726c641122334455667788020000010005c1ffffff0f0100",
        ),
        (
            Clientbound::PlayerInfo {
                profile: &profile,
                game_mode: GameMode::Adventure,
            },
            "470d01069a79f444e94726a5befca90e38aaf508506c617965725f31010874657874757265730864\
            6d46736457553d010463326c6e0201",
        ),
        (
            Clientbound::PlayerPosition {
                teleport_id: 3,
                position,
                rotation: ROTATION,
            },
            "49033fe0000000000000c04e000000000000bff8000000000000000000000000000000000000000000\
            00000000000000000042b40000c234000000000000",
        ),
        (
            Clientbound::SetTime {
                game_time: 300,
                clock: 0,
                clock_time: 6000,
            },
            "73000000000000012c0100f02e000000003f800000",
        ),
        (Clientbound::ChunksLoadStart, "270d00000000"),
    ] {
        assert_eq!(hex(packet.encode()), expected);
    }
}

#[test]
fn packets_sent_while_playing_match_vanilla() {
    let chunk = ChunkPos { x: -3, z: 200 };
    for (packet, expected) in [
        (Clientbound::ChunkCenter(chunk), "60fdffffff0fc801"),
        (Clientbound::ChunkBatchStart, "0c"),
        (Clientbound::ChunkBatchFinished { count: 9 }, "0b09"),
        (Clientbound::ForgetChunk(chunk), "26000000c8fffffffd"),
        (
            Clientbound::KeepAlive {
                id: 0x0102_0304_0506_0708,
            },
            "2d0102030405060708",
        ),
        (
            Clientbound::Disconnect(Translation {
                key: "multiplayer.disconnect.duplicate_login",
                arguments: &[],
            }),
            "200a0800097472616e736c61746500266d756c7469706c617965722e646973636f6e6e6563742e6475\
            706c69636174655f6c6f67696e00",
        ),
    ] {
        assert_eq!(hex(packet.encode()), expected);
    }
}

#[test]
fn message_with_arguments_matches_vanilla() {
    let packet = Clientbound::Disconnect(Translation {
        key: "multiplayer.disconnect.incompatible",
        arguments: &["26.3"],
    })
    .encode()
    .expect("a short message");
    let vanilla = b"\x0a\x09\0\x04with\x08\0\0\0\x01\0\x0426.3\x08\0\x09translate\0\x23multiplayer.disconnect.incompatible\0";

    // The order of the fields has no meaning.
    let read = |mut bytes: &[u8]| Tag::read(&mut bytes, 1024).expect("valid NBT");
    assert_eq!(packet[0], 32);
    assert_eq!(read(&packet[1..]), read(vanilla));
}

/// The reference packet has one section of every kind: four layers, 4 and 5
/// bits per block, numeric IDs without a palette and only air.
#[test]
fn chunk_matches_vanilla() {
    const PLAINS: u16 = 41;
    let section = |block: &dyn Fn(usize) -> usize| {
        let blocks: Vec<_> = (0..SECTION_BLOCKS)
            .map(|index| u16::try_from(block(index)).expect("a small ID"))
            .collect();
        let count = blocks.iter().filter(|block| **block != 0).count();
        let blocks: Box<[u16; SECTION_BLOCKS]> = blocks.try_into().expect("a whole section");
        (blocks, u16::try_from(count).expect("a small count"))
    };
    let layers = [0, 88, 10, 9];
    let mut content = vec![
        section(&|index| layers.get(index / 256).copied().unwrap_or(0)),
        section(&|index| index % 16),
        section(&|index| index % 17),
        section(&|index| 1000 + index % 257),
    ];
    content.resize_with(24, || section(&|_| 0));
    let sections: Vec<_> = content
        .iter()
        .map(|(blocks, non_air)| Section {
            blocks,
            non_air: *non_air,
            biome: PLAINS,
        })
        .collect();
    let mut surface = [0xFF; 2048];
    surface[..512].fill(0);

    let data = ChunkData::encode(
        &sections,
        &[4; 256],
        &[None, Some(surface), Some([0xFF; 2048])],
    )
    .expect("a valid chunk");
    let packet = Clientbound::Chunk {
        position: ChunkPos { x: -3, z: 200 },
        data: &data,
    }
    .encode()
    .expect("a valid packet");

    let expected = include_bytes!("data/chunk.dat");
    let difference = packet.iter().zip(expected).position(|(a, b)| a != b);
    assert_eq!(difference, None, "the first different byte");
    assert_eq!(packet.len(), expected.len());
}

#[test]
fn play_answers_are_decoded() {
    let position = Vec3 {
        x: 0.5,
        y: -60.0,
        z: -1.5,
    };
    for (hex, expected) in [
        (
            "00033fe0000000000000c04e000000000000bff800000000000042b40000c2340000",
            Serverbound::AcceptTeleport {
                id: 3,
                movement: Movement {
                    position: Some(position),
                    rotation: Some(ROTATION),
                },
            },
        ),
        (
            "0b41480000",
            Serverbound::ChunkBatchReceived {
                chunks_per_tick: 12.5,
            },
        ),
        (
            "1c0102030405060708",
            Serverbound::KeepAlive {
                id: 0x0102_0304_0506_0708,
            },
        ),
        (
            "1e3ff8000000000000c04e000000000000400400000000000001",
            Serverbound::Move(Movement {
                position: Some(POSITION),
                rotation: None,
            }),
        ),
        (
            "1f3ff8000000000000c04e000000000000400400000000000042b40000c234000002",
            Serverbound::Move(Movement {
                position: Some(POSITION),
                rotation: Some(ROTATION),
            }),
        ),
        (
            "2042b40000c234000003",
            Serverbound::Move(Movement {
                position: None,
                rotation: Some(ROTATION),
            }),
        ),
        ("2101", Serverbound::Ignored),
        ("0e05656e5f75730c01017f01000102", Serverbound::Ignored),
        ("44", Serverbound::Ignored),
    ] {
        let packet = bytes(hex);
        assert_eq!(Serverbound::decode(&packet), Ok(expected), "{hex}");
        if !matches!(expected, Serverbound::Ignored) {
            assert_eq!(
                Serverbound::decode(&packet[..packet.len() - 1]),
                Err(DecodeError::UnexpectedEnd)
            );
        }
    }
    for id in [69, -1] {
        let packet = if id == 69 {
            vec![69]
        } else {
            bytes("ffffffff0f")
        };
        assert_eq!(
            Serverbound::decode(&packet),
            Err(DecodeError::UnknownPacket(id))
        );
    }
}

proptest! {
    #[test]
    fn arbitrary_packets_never_cause_a_panic(packet in prop::collection::vec(any::<u8>(), 0..80)) {
        let _ = configuration::Serverbound::decode(&packet);
        let _ = play::Serverbound::decode(&packet);
    }
}
