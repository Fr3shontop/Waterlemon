//! Configuration and Play packets, compared with bytes written by the official
//! 26.3 classes.
#![allow(clippy::expect_used)]

use proptest::prelude::*;
use uuid::Uuid;
use uuid::uuid;
use waterlemon_common::{BlockPos, ChunkPos, GameProfile, ProfileProperty, Rotation, Vec3};
use waterlemon_data::synchronized;
use waterlemon_nbt::{Compound, Tag};
use waterlemon_protocol::chunk::{
    BlockEntity, Chunk, Light, SECTION_BIOMES, SECTION_LIGHT_BYTES, Section, Values,
};
use waterlemon_protocol::configuration::{self, KnownPack};
use waterlemon_protocol::play::{
    self, ArgumentType, Click, ClickKind, Clientbound, CommandNode, DigAction, EntityData,
    ExpectedStack, GameMode, ItemStack, Login, Movement, NodeKind, Serverbound, SoundSource, Swing,
    UseOn,
};
use waterlemon_protocol::text::Text;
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
            Clientbound::Disconnect(&Text::translate("a", [Text::literal("b")])),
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
            Clientbound::Disconnect(&Text::translate(
                "multiplayer.disconnect.duplicate_login",
                [],
            )),
            "200a0800097472616e736c61746500266d756c7469706c617965722e646973636f6e6e6563742e6475\
            706c69636174655f6c6f67696e00",
        ),
    ] {
        assert_eq!(hex(packet.encode()), expected);
    }
}

#[test]
fn texts_match_vanilla() {
    let error = Text::literal("")
        .color("gray")
        .append(Text::literal("abc "))
        .append(Text::literal("rest").color("red").underlined())
        .append(
            Text::translate("command.context.here", [])
                .color("red")
                .italic(),
        );
    let reason = Text::translate(
        "multiplayer.disconnect.banned.reason",
        [Text::literal("griefing")],
    );
    for (name, packet) in [
        ("styled_text", Clientbound::Message(&error)),
        ("disconnect", Clientbound::Disconnect(&reason)),
    ] {
        let packet = packet.encode().expect("a short message");
        let vanilla = bytes(official(&format!("c {name}")));
        // The order of the fields has no meaning.
        let read = |bytes: &[u8]| {
            let mut rest = &bytes[1..];
            let text = Tag::read(&mut rest, 10_000).expect("valid NBT");
            (bytes[0], text, rest.to_vec())
        };
        assert_eq!(read(&packet), read(&vanilla), "{name}");
    }
}

/// The commands `first` with numbers, `second` with a permission and `third`
/// with one argument of every other type.
#[test]
fn commands_match_vanilla() {
    let integer = |min, max| ArgumentType::Integer { min, max };
    let entities = |is_single, only_players| ArgumentType::Entities {
        is_single,
        only_players,
    };
    let node = |kind, is_executable, children| CommandNode {
        kind,
        is_executable,
        is_restricted: false,
        children,
    };
    let argument = |name, kind| NodeKind::Argument {
        name,
        kind,
        asks_server: false,
    };
    let role = NodeKind::Argument {
        name: "role",
        kind: ArgumentType::Word,
        asks_server: true,
    };
    let mut nodes = vec![
        node(NodeKind::Root, false, vec![1, 2, 3]),
        node(NodeKind::Literal("first"), true, vec![4, 5, 6]),
        CommandNode {
            is_restricted: true,
            ..node(NodeKind::Literal("second"), false, vec![7])
        },
        node(NodeKind::Literal("third"), false, (8..20).collect()),
        node(argument("count", integer(1, 64)), true, vec![]),
        node(argument("low", integer(5, i32::MAX)), false, vec![]),
        node(argument("any", integer(i32::MIN, i32::MAX)), false, vec![]),
        node(role, false, vec![20]),
    ];
    let types = [
        entities(true, false),
        entities(false, false),
        entities(true, true),
        entities(false, true),
        ArgumentType::Profiles,
        ArgumentType::Position,
        ArgumentType::BlockPosition,
        ArgumentType::Rotation,
        ArgumentType::Time { min: 0 },
        ArgumentType::Time { min: -5 },
        ArgumentType::GameMode,
        ArgumentType::Item,
    ];
    let names: Vec<_> = (0..types.len()).map(|index| format!("t{index}")).collect();
    let third = names.iter().zip(types);
    nodes.extend(third.map(|(name, kind)| node(argument(name, kind), false, vec![])));
    nodes.push(node(argument("text", ArgumentType::Text), true, vec![]));

    let packet = Clientbound::Commands(&nodes).encode();
    assert_eq!(hex(packet), official("c commands"));

    let suggestions = Clientbound::Suggestions {
        id: 4,
        start: 6,
        length: 2,
        texts: &["admin".into(), "adult".into()],
    };
    assert_eq!(hex(suggestions.encode()), official("c command_suggestions"));

    let level = Clientbound::PermissionLevel {
        player: 7,
        level: 2,
    };
    assert_eq!(hex(level.encode()), "22000000071a");
}

/// The reference packet has sections with every number of bits, different height
/// maps, block entities and light.
#[test]
fn chunk_matches_vanilla() {
    fn values<const N: usize>(id: impl Fn(usize) -> usize) -> Box<[u16; N]> {
        Box::new(std::array::from_fn(|index| {
            u16::try_from(id(index)).expect("a small ID")
        }))
    }
    fn indices<const N: usize>(index: impl Fn(usize) -> usize) -> Box<[u8; N]> {
        Box::new(std::array::from_fn(|position| {
            u8::try_from(index(position)).expect("a small index")
        }))
    }
    const PLAINS: Values<'_, SECTION_BIOMES> = Values::One(41);
    // The palettes of vanilla contain air and plains, even if they are not used.
    let layers = indices(|index| [1, 2, 3, 0][(index / 256).min(3)]);
    let first_ids: Vec<_> = (0..16).collect();
    let first = indices(|index| index % 16);
    let with_water: Vec<_> = (80..95).chain([0, 95, 96]).collect();
    let water = indices(|index| index % 17 + usize::from(index % 17 >= 15));
    let many = values(|index| 1000 + index % 257);
    let four_biomes = indices(|index| [0, 1, 2, 4][index % 4]);
    let all_biomes = values(|index| index);
    let light: Box<[u8; SECTION_LIGHT_BYTES]> = Box::new(std::array::from_fn(|i| i as u8));

    let empty = Section {
        blocks: Values::One(0),
        biomes: PLAINS,
        non_air: 0,
        fluids: 0,
        sky_light: Light::Uniform(15),
        block_light: Light::Uniform(0),
    };
    let mut sections = [empty; 24];
    sections[0] = Section {
        blocks: Values::Few {
            palette: &[0, 88, 10, 9],
            indices: &layers,
        },
        non_air: 768,
        sky_light: Light::Uniform(0),
        ..empty
    };
    sections[1] = Section {
        blocks: Values::Few {
            palette: &first_ids,
            indices: &first,
        },
        biomes: Values::Few {
            palette: &[0, 1, 2, 41, 3],
            indices: &four_biomes,
        },
        non_air: 3840,
        sky_light: Light::Each(&light),
        ..empty
    };
    sections[2] = Section {
        blocks: Values::Few {
            palette: &with_water,
            indices: &water,
        },
        biomes: Values::Many(&all_biomes),
        non_air: 4096,
        fluids: 2650,
        sky_light: Light::Uniform(7),
        block_light: Light::Each(&light),
    };
    sections[3] = Section {
        blocks: Values::Many(&many),
        non_air: 4096,
        ..empty
    };
    let packet = Clientbound::Chunk {
        position: ChunkPos { x: -3, z: 200 },
        chunk: &Chunk {
            sections: &sections,
            heights: [
                &values(|column| column),
                &values(|column| column / 2),
                &values(|_| 3),
            ],
            block_entities: &[
                BlockEntity {
                    x: 3,
                    y: -61,
                    z: 15,
                    kind: 1,
                    data: Compound::new(),
                },
                BlockEntity {
                    x: 15,
                    y: 319,
                    z: 0,
                    kind: 8,
                    data: Compound::from([("a".into(), Tag::Int(7))]),
                },
            ],
        },
    }
    .encode()
    .expect("a valid packet");

    let expected = include_bytes!("data/chunk.dat");
    let difference = packet.iter().zip(expected).position(|(a, b)| a != b);
    assert_eq!(difference, None, "the first different byte");
    assert_eq!(packet.len(), expected.len());
}

#[test]
fn light_updates_contain_every_section() {
    let levels: Box<[u8; SECTION_LIGHT_BYTES]> = Box::new(std::array::from_fn(|i| i as u8));
    let section = |sky_light, block_light| Section {
        blocks: Values::One(0),
        biomes: Values::One(41),
        non_air: 0,
        fluids: 0,
        sky_light,
        block_light,
    };
    let (dark, bright, mixed) = (Light::Uniform(0), Light::Uniform(15), Light::Each(&levels));
    let packet = Clientbound::Light {
        position: ChunkPos { x: -3, z: 200 },
        // The last one is left out in packets with whole chunks.
        sections: &[
            section(mixed, dark),
            section(bright, mixed),
            section(bright, dark),
        ],
    };

    // Recorded from `ClientboundLightUpdatePacket`.
    let layer = |levels: &[u8]| [&[0x80, 0x10], levels].concat();
    let (mixed, bright) = (layer(&levels[..]), layer(&[0xFF; SECTION_LIGHT_BYTES]));
    let expected = [
        &b"\x31\xfd\xff\xff\xff\x0f\xc8\x01"[..],
        b"\x01\x1e\x01\x04\x01\x01\x01\x1b",
        b"\x04",
        &mixed,
        &bright,
        &bright,
        &bright,
        b"\x01",
        &mixed,
    ];
    assert!(packet.encode().expect("a valid packet") == expected.concat());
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
        assert_decoded(&packet, expected);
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

/// Checks that the packet is decoded and that no byte of it may be missing.
fn assert_decoded(packet: &[u8], expected: Serverbound) {
    let is_ignored = expected == Serverbound::Ignored;
    assert_eq!(Serverbound::decode(packet), Ok(expected));
    if !is_ignored {
        for length in 0..packet.len() {
            let result = Serverbound::decode(&packet[..length]);
            assert_eq!(result, Err(DecodeError::UnexpectedEnd));
        }
    }
}

/// Packets that the official 26.3 classes have written.
fn official(name: &str) -> &'static str {
    let mut lines = include_str!("data/play.txt").lines();
    let line = lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(": "));
    line.unwrap_or_else(|| panic!("no packet {name}"))
}

const BLOCK: BlockPos = BlockPos {
    x: -3,
    y: 70,
    z: 1000,
};
const STONE: ItemStack = ItemStack {
    item: 1,
    count: 3,
    damage: 0,
};
const PICKAXE: ItemStack = ItemStack {
    item: 1047,
    count: 1,
    damage: 200,
};

#[test]
fn actions_of_players_are_decoded() {
    let dig = |action| Serverbound::Dig {
        action,
        block: BLOCK,
        sequence: 9,
    };
    for (name, expected) in [
        ("player_action START_DESTROY_BLOCK", dig(DigAction::Start)),
        (
            "player_action CHANGE_DESTROY_DIRECTION",
            Serverbound::Ignored,
        ),
        ("player_action ABORT_DESTROY_BLOCK", dig(DigAction::Abort)),
        ("player_action STOP_DESTROY_BLOCK", dig(DigAction::Stop)),
        (
            "player_action DROP_ALL_ITEMS",
            Serverbound::Drop { whole_stack: true },
        ),
        (
            "player_action DROP_ITEM",
            Serverbound::Drop { whole_stack: false },
        ),
        ("player_action RELEASE_USE_ITEM", Serverbound::Ignored),
        (
            "player_action SWAP_ITEM_WITH_OFFHAND",
            Serverbound::SwapHands,
        ),
        ("player_action STAB", Serverbound::Ignored),
        (
            "use_item_on",
            Serverbound::UseOn(UseOn {
                is_off_hand: true,
                block: BLOCK,
                side: 1,
                cursor: Vec3 {
                    x: 0.5,
                    y: 0.25,
                    z: 0.75,
                },
                sequence: 300,
            }),
        ),
        ("use_item", Serverbound::Use { sequence: 5 }),
        ("container_close", Serverbound::CloseContainer),
        (
            "creative_slot",
            Serverbound::CreativeSlot {
                slot: 36,
                stack: Some(STONE),
            },
        ),
        (
            "creative_slot damaged",
            Serverbound::CreativeSlot {
                slot: -1,
                stack: Some(PICKAXE),
            },
        ),
        (
            "creative_slot named",
            Serverbound::CreativeSlot {
                slot: 5,
                stack: Some(ItemStack { count: 2, ..STONE }),
            },
        ),
        (
            "creative_slot empty",
            Serverbound::CreativeSlot {
                slot: 5,
                stack: None,
            },
        ),
        ("chat", Serverbound::Chat("hello".into())),
        ("chat signed", Serverbound::Chat("hello".into())),
        ("chat_command", Serverbound::ChatCommand("list".into())),
        ("attack", Serverbound::Attack { entity: 300 }),
        ("punch", Serverbound::Swing),
        ("input", Serverbound::Sneak(true)),
        ("input sprint", Serverbound::Sneak(false)),
        ("respawn", Serverbound::Respawn),
        ("stats", Serverbound::Ignored),
        ("loaded", Serverbound::Loaded),
        ("carried_item", Serverbound::HoldSlot(8)),
        ("abilities", Serverbound::Fly(true)),
        (
            "suggestion",
            Serverbound::Suggest {
                id: 4,
                input: "/gam".into(),
            },
        ),
        (
            "change_game_mode",
            Serverbound::ChangeGameMode(GameMode::Spectator),
        ),
        ("pick_item", Serverbound::Ignored),
    ] {
        let packet = bytes(official(&format!("s {name}")));
        assert_decoded(&packet, expected);
    }
}

#[test]
fn clicks_are_decoded() {
    let packet = bytes(official("s container_click"));
    let pickaxe = ExpectedStack {
        item: PICKAXE.item,
        count: 1,
        components: 1,
    };
    let stone = ExpectedStack {
        item: STONE.item,
        count: 3,
        components: 0,
    };
    assert_eq!(
        Serverbound::decode(&packet),
        Ok(Serverbound::Click(Click {
            container: 0,
            state: 7,
            slot: 36,
            button: 1,
            kind: ClickKind::Drag,
            changed: vec![(36, Some(pickaxe))],
            cursor: Some(stone),
        }))
    );
    assert!(ExpectedStack::matches(Some(pickaxe), Some(PICKAXE)));
    assert!(ExpectedStack::matches(Some(stone), Some(STONE)));
    assert!(!ExpectedStack::matches(Some(pickaxe), Some(STONE)));
    assert!(!ExpectedStack::matches(None, Some(STONE)));

    let packet = bytes(official("s container_click outside"));
    let Ok(Serverbound::Click(click)) = Serverbound::decode(&packet) else {
        panic!("not a click");
    };
    assert_eq!((click.slot, click.kind), (-999, ClickKind::Pickup));
    assert_eq!((click.changed, click.cursor), (Vec::new(), None));
}

#[test]
fn senseless_actions_are_rejected() {
    let changed = |name: &str, index: usize, value: u8| {
        let mut packet = bytes(official(name));
        packet[index] = value;
        Serverbound::decode(&packet)
    };
    let invalid = |name| Err(DecodeError::InvalidValue(name));
    let action = "s player_action STAB";
    assert_eq!(changed(action, 1, 9), invalid("action"));
    assert_eq!(changed("s use_item_on", 10, 6), invalid("side"));
    assert_eq!(changed("s container_click outside", 6, 7), invalid("click"));
    // More changed slots than allowed: 129.
    let mut packet = bytes(official("s container_click outside"));
    packet.splice(7..8, [0x81, 1]);
    assert_eq!(
        Serverbound::decode(&packet),
        Err(DecodeError::TooManyElements { max: 128 })
    );
    // The number of a change is never negative.
    let mut packet = bytes(official(action));
    packet.pop();
    packet.extend([0xFF, 0xFF, 0xFF, 0xFF, 0x0F]);
    assert_eq!(Serverbound::decode(&packet), invalid("sequence"));
    // 256 items
    let packet = [57, 0, 36, 0x80, 2, 1, 0, 0];
    assert_eq!(Serverbound::decode(&packet), invalid("item count"));
    let long = "a".repeat(257);
    let packet = [&[9, 0x81, 2], long.as_bytes(), &[0; 30]].concat();
    assert_eq!(
        Serverbound::decode(&packet),
        Err(DecodeError::StringTooLong { max: 256 })
    );
}

#[test]
fn packets_about_blocks_and_entities_match_vanilla() {
    let uuid = Uuid::from_u128(0x0011_2233_4455_6677_8899_AABB_CCDD_EEFF);
    let position = Vec3 {
        x: 1.5,
        y: -60.0,
        z: 2.5,
    };
    let still = Vec3 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    let rotation = Rotation {
        yaw: 90.0,
        pitch: -45.0,
    };
    let entity = 300;
    let movement = Some([4096, -1, 300]);
    let data = |data| vec![data];
    let entity_data = [
        (
            "flags",
            data(EntityData::Flags {
                is_sneaking: true,
                is_sprinting: false,
                is_invisible: false,
            }),
        ),
        (
            "spectator",
            data(EntityData::Flags {
                is_sneaking: false,
                is_sprinting: false,
                is_invisible: true,
            }),
        ),
        ("pose", data(EntityData::Pose { is_sneaking: true })),
        ("item", data(EntityData::Item(PICKAXE))),
        ("health", data(EntityData::Health(12.5))),
        ("start_pos", data(EntityData::Start(BLOCK))),
    ];
    let mut packets: Vec<_> = entity_data
        .iter()
        .map(|(name, data)| {
            let packet = Clientbound::EntityData { entity, data };
            (format!("data {name}"), packet)
        })
        .collect();
    let mut add = |name: &str, packet| packets.push((name.into(), packet));

    add(
        "block_ack",
        Clientbound::AcknowledgeChanges { sequence: 300 },
    );
    let block = BLOCK;
    add("block_update", Clientbound::BlockUpdate { block, state: 9 });
    let dirt = BlockPos {
        x: -15,
        y: 66,
        z: 995,
    };
    let bedrock = BlockPos {
        x: -1,
        y: 64,
        z: 996,
    };
    let blocks = [(dirt, 10), (bedrock, 88)];
    let update = Clientbound::SectionUpdate {
        section: [-1, 4, 62],
        blocks: &blocks,
    };
    add("section_update", update);
    for (name, stage) in [
        ("block_destruction", Some(7)),
        ("block_destruction none", None),
    ] {
        let packet = Clientbound::BlockDestruction {
            entity,
            block,
            stage,
        };
        add(name, packet);
    }
    add("level_event", Clientbound::BlockBroken { block, state: 9 });
    let add_entity = |kind, motion, rotation, data| Clientbound::AddEntity {
        entity,
        uuid,
        kind,
        position,
        motion,
        rotation,
        data,
    };
    let looking = Rotation {
        yaw: 0.0,
        pitch: 0.0,
    };
    add("add_entity still", add_entity(52, still, looking, 9));
    let motion = |x, y, z| Clientbound::EntityMotion {
        entity,
        motion: Vec3 { x, y, z },
    };
    add("motion fast", motion(-4.5, 0.0, 9.25));
    add("motion slow", motion(-0.5, 0.25, 0.75));
    add("remove_entities", Clientbound::RemoveEntities(&[1, 300]));
    let sync = Clientbound::SyncEntity {
        entity,
        position,
        rotation,
        on_ground: true,
    };
    add("position_sync", sync);
    for (name, movement, rotation, on_ground) in [
        ("move pos", movement, None, true),
        ("move posrot", movement, Some(rotation), false),
        ("move rot", None, Some(rotation), true),
    ] {
        let packet = Clientbound::MoveEntity {
            entity,
            movement,
            rotation,
            on_ground,
        };
        add(name, packet);
    }
    add("rotate_head", Clientbound::RotateHead { entity, yaw: 90.0 });
    add("entity_event", Clientbound::Death { entity });
    let slots = [(0, Some(STONE)), (5, None)];
    let equipment = Clientbound::Equipment {
        entity,
        slots: &slots,
    };
    add("equipment", equipment);
    let take = Clientbound::TakeItem {
        item: entity,
        collector: 7,
        count: 3,
    };
    add("take_item", take);
    for (name, swing) in [("swing", Swing::MainHand), ("swing off", Swing::OffHand)] {
        add(name, Clientbound::Swing { entity, swing });
    }
    for (name, attacker) in [("damage", None), ("damage by", Some(7))] {
        let packet = Clientbound::Damage {
            entity,
            kind: 10,
            attacker,
        };
        add(name, packet);
    }
    let sound = |sound, source, pitch| Clientbound::Sound {
        sound,
        source,
        position,
        volume: 1.0,
        pitch,
    };
    add("sound", sound(1605, SoundSource::Blocks, 0.8));
    add("sound of player", sound(1306, SoundSource::Players, 1.0));
    add("critical", Clientbound::CriticalHit { entity });
    add("vanish", Clientbound::Vanish { entity });
    add(
        "hurt_animation",
        Clientbound::HurtAnimation { entity, yaw: -90.5 },
    );
    add("item_broken", Clientbound::ItemBroken { entity, slot: 4 });

    for (name, packet) in packets {
        let mut expected = official(&format!("c {name}")).to_owned();
        if name.starts_with("sound") {
            // The seed is always 0.
            expected.replace_range(expected.len() - 2.., "00");
        }
        assert_eq!(hex(packet.encode()), expected, "{name}");
    }

    // This one has another direction for the head.
    let motion = Vec3 {
        x: 0.1,
        y: 0.2,
        z: -0.05,
    };
    let looking = Rotation {
        yaw: 90.0,
        pitch: -45.0,
    };
    let packet = add_entity(72, motion, looking, 0).encode();
    let mut expected = bytes(official("c add_entity"));
    let head = expected.len() - 2;
    expected[head] = 0x40;
    assert_eq!(packet.expect("a packet"), expected);
}

#[test]
fn packets_about_the_own_player_match_vanilla() {
    let player = Uuid::from_u128(0x0011_2233_4455_6677_8899_AABB_CCDD_EEFF);
    let name = |name: &str| Text::literal(name);
    let death = Text::translate("death.attack.fall", [name("Player_1")]);
    let chat = Text::translate("chat.type.text", [name("Player_1"), name("hello")]);
    let abilities = |game_mode, is_flying| Clientbound::Abilities {
        game_mode,
        is_flying,
    };
    let login = Login {
        player_id: 0,
        dimension: "minecraft:overworld",
        dimension_type: 0,
        max_players: 20,
        view_distance: 10,
        simulation_distance: 10,
        hashed_seed: 0x1122_3344_5566_7788,
        game_mode: GameMode::Survival,
        is_flat: true,
        portal_cooldown: 5,
        sea_level: -63,
        online_mode: true,
    };
    let slots = [None, Some(STONE), Some(PICKAXE)];
    for (name, packet) in [
        (
            "health",
            Clientbound::Health {
                health: 12.5,
                food: 20,
            },
        ),
        (
            "combat_kill",
            Clientbound::Died {
                player: 300,
                message: &death,
            },
        ),
        ("respawn", Clientbound::Respawn(&login)),
        ("abilities creative", abilities(GameMode::Creative, false)),
        ("abilities survival", abilities(GameMode::Survival, false)),
        ("abilities flying", abilities(GameMode::Survival, true)),
        ("game_mode", Clientbound::ChangeGameMode(GameMode::Creative)),
        (
            "container_content",
            Clientbound::Inventory {
                state: 300,
                slots: &slots,
                cursor: Some(STONE),
            },
        ),
        (
            "container_slot",
            Clientbound::Slot {
                state: 300,
                slot: 36,
                stack: Some(PICKAXE),
            },
        ),
        ("cursor", Clientbound::Cursor(Some(STONE))),
        ("held_slot", Clientbound::HeldSlot(4)),
        ("system_chat", Clientbound::Message(&chat)),
        ("info_remove", Clientbound::PlayerLeft(player)),
        (
            "info_mode",
            Clientbound::PlayerGameMode {
                player,
                game_mode: GameMode::Creative,
            },
        ),
        (
            "spawn_position",
            Clientbound::SpawnPosition {
                dimension: "minecraft:overworld",
                block: BLOCK,
            },
        ),
    ] {
        let packet = packet.encode().expect("a packet");
        let expected = bytes(official(&format!("c {name}")));
        // Vanilla has another order of the fields in a text.
        let text = match name {
            "combat_kill" => 3,
            "system_chat" => 1,
            _ => packet.len(),
        };
        assert_eq!(packet[..text], expected[..text], "{name}");
        let read = |packet: &[u8]| {
            let mut rest = &packet[text..];
            let tag = (!rest.is_empty()).then(|| Tag::read(&mut rest, 10_000).expect("a text"));
            (tag, rest.to_vec())
        };
        assert_eq!(read(&packet), read(&expected), "{name}");
    }
}
