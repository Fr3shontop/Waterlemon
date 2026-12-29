use std::collections::BTreeMap;

use waterlemon_data::registries::ENTITY_TYPE;
use waterlemon_protocol::play::{EntityData, Swing};

use super::*;

const SOUTH: Rotation = Rotation {
    yaw: 0.0,
    pitch: 0.0,
};
const START: Vec3 = Vec3::new(0.5, -60.0, 0.5);

/// The first packet about a new player whose arm hangs down.
fn added(player: i32, position: Vec3) -> Clientbound<'static> {
    Clientbound::AddEntity {
        entity: player,
        uuid: Uuid::from_u128(player as u128),
        kind: ENTITY_TYPE.id("minecraft:player").expect("a player"),
        position,
        motion: Vec3::ZERO,
        rotation: SOUTH,
        data: 0,
    }
}

fn info(profile: &GameProfile) -> Clientbound<'_> {
    Clientbound::PlayerInfo {
        profile,
        game_mode: GameMode::Survival,
    }
}

fn flags(is_sneaking: bool, is_sprinting: bool) -> EntityData {
    EntityData::Flags {
        is_sneaking,
        is_sprinting,
        is_invisible: false,
    }
}

/// Where a client believes an entity to be.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    position: Vec3,
    yaw: u8,
    pitch: u8,
    head: u8,
}

/// The fields of a packet.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let (bytes, rest) = self.0.split_first_chunk().expect("a complete packet");
        self.0 = rest;
        *bytes
    }

    fn u8(&mut self) -> u8 {
        self.bytes::<1>()[0]
    }

    fn var_int(&mut self) -> i32 {
        let mut value = 0;
        for shift in (0..32).step_by(7) {
            let byte = self.u8();
            value |= i32::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                break;
            }
        }
        value
    }

    fn position(&mut self) -> Vec3 {
        let [x, y, z] = [(); 3].map(|()| f64::from_be_bytes(self.bytes()));
        Vec3::new(x, y, z)
    }

    /// A movement in steps, from the position that the client knows.
    fn movement(&mut self, from: Vec3) -> Vec3 {
        let [x, y, z] = [from.x, from.y, from.z].map(|start| {
            let step = i16::from_be_bytes(self.bytes());
            if step == 0 {
                start
            } else {
                ((start * 4096.0 + 0.5).floor() + f64::from(step)) / 4096.0
            }
        });
        Vec3::new(x, y, z)
    }
}

impl Client {
    /// Does with all packets what the official client does.
    fn picture(&self) -> BTreeMap<i32, Seen> {
        let mut picture = BTreeMap::new();
        for message in &self.received {
            let Outgoing::Packet(packet) = message else {
                continue;
            };
            let mut packet = Fields(packet);
            let id = packet.u8();
            match id {
                // minecraft:add_entity
                1 => {
                    let entity = packet.var_int();
                    let (_uuid, _kind) = (packet.bytes::<16>(), packet.var_int());
                    let position = packet.position();
                    let [.., pitch, yaw, head, _] = *packet.0 else {
                        panic!("a packet that is too short");
                    };
                    let seen = Seen {
                        position,
                        yaw,
                        pitch,
                        head,
                    };
                    assert_eq!(picture.insert(entity, seen), None, "{entity} is known");
                }
                // minecraft:move_entity_pos, _pos_rot, _rot
                54 | 55 | 57 => {
                    let seen = picture.get_mut(&packet.var_int()).expect("known");
                    let _is_on_ground = packet.u8();
                    if id != 57 {
                        seen.position = packet.movement(seen.position);
                    }
                    if id != 54 {
                        (seen.yaw, seen.pitch) = (packet.u8(), packet.u8());
                    }
                }
                // minecraft:entity_position_sync
                35 => {
                    let seen = picture.get_mut(&packet.var_int()).expect("known");
                    assert_eq!(packet.var_int(), 0);
                    seen.position = packet.position();
                    let [yaw, pitch] = [(); 2].map(|()| f32::from_be_bytes(packet.bytes()));
                    let steps = |angle: f32| (angle * 256.0 / 360.0).floor() as i32 as u8;
                    (seen.yaw, seen.pitch) = (steps(yaw), steps(pitch));
                }
                // minecraft:rotate_head
                85 => {
                    let seen = picture.get_mut(&packet.var_int()).expect("known");
                    seen.head = packet.u8();
                }
                // minecraft:remove_entities
                78 => {
                    for _ in 0..packet.var_int() {
                        let entity = packet.var_int();
                        assert!(picture.remove(&entity).is_some(), "{entity} is not known");
                    }
                }
                _ => {}
            }
        }
        picture
    }
}

#[test]
fn players_see_each_other() {
    let (mut world, _dir) = World::new();
    let mut first = world.enter(1);
    let mut second = world.join(2);
    world.game.tick();
    first.receive();
    second.receive();
    let profiles = [1, 2].map(|id| world.player(id).profile.clone());
    for (client, own, other) in [(&first, 1, 2), (&second, 2, 1)] {
        let profile = &profiles[other as usize - 1];
        // The client needs the skin first.
        let known = client.find(&info(profile)).expect("the profile");
        let seen = client.find(&added(other, START)).expect("the entity");
        assert!(known < seen);
        let data = [
            flags(false, false),
            EntityData::Pose { is_sneaking: false },
            EntityData::WholeSkin,
        ];
        let data = Clientbound::EntityData {
            entity: other,
            data: &data,
        };
        assert!(client.find(&data) > Some(seen));
        assert!(client.find(&added(own, START)).is_none());
    }
    // The own skin is complete as well.
    assert!(second.find(&info(&profiles[1])).is_some());
    let own = Clientbound::EntityData {
        entity: 2,
        data: &[EntityData::WholeSkin],
    };
    assert!(second.find(&own).is_some());
}

#[test]
fn everybody_learns_who_leaves() {
    let (mut world, _dir) = World::new();
    let mut first = world.enter(1);
    let second = world.enter(2);
    drop(second);
    world.ticks(2);
    first.receive();
    let left = Clientbound::PlayerLeft(Uuid::from_u128(2));
    let gone = Clientbound::RemoveEntities(&[2]);
    assert!(first.find(&left).is_some() && first.find(&gone).is_some());
    assert_eq!(first.picture(), BTreeMap::new());
}

#[test]
fn movements_are_visible_to_others() {
    let (mut world, _dir) = World::new();
    let mut first = world.enter(1);
    let mut second = world.enter(2);
    first.receive();
    first.received.clear();

    second.walk_to(1.5, 0.25);
    world.ticks(2);
    first.receive();
    let step = Clientbound::MoveEntity {
        entity: 2,
        movement: Some([4096, 0, -1024]),
        rotation: None,
        on_ground: true,
    };
    assert!(first.find(&step).is_some());

    second.send(Serverbound::Move(Movement {
        position: None,
        rotation: Some(Rotation {
            yaw: 90.0,
            pitch: -45.0,
        }),
    }));
    world.ticks(2);
    first.receive();
    let turn = Clientbound::MoveEntity {
        entity: 2,
        movement: None,
        rotation: Some(Rotation {
            yaw: 90.0,
            pitch: -45.0,
        }),
        on_ground: true,
    };
    let head = Clientbound::RotateHead {
        entity: 2,
        yaw: 90.0,
    };
    assert!(first.find(&turn).is_some() && first.find(&head).is_some());

    // Too far for the short form
    second.walk_to(-7.5, 0.25);
    world.ticks(2);
    first.receive();
    let jump = Clientbound::SyncEntity {
        entity: 2,
        position: Vec3::new(-7.5, -60.0, 0.25),
        rotation: Rotation {
            yaw: 90.0,
            pitch: -45.0,
        },
        on_ground: true,
    };
    assert!(first.find(&jump).is_some());

    // Nothing happens, so there is nothing to say most of the time.
    first.received.clear();
    world.ticks(50);
    first.receive();
    let about_entities = [54, 55, 57, 35, 85, 101, 103, 104];
    let count = first.received.iter().filter(|message| {
        matches!(message, Outgoing::Packet(packet) if about_entities.contains(&packet[0]))
    });
    assert!(count.count() <= 1);
    // Nobody hears about himself.
    second.receive();
    assert!(second.find(&step).is_none());
}

#[test]
fn distant_players_disappear_and_come_back() {
    let (mut world, _dir) = World::new();
    let mut first = world.enter(1);
    let second = world.enter(2);
    let mut go = |x: f64| {
        second.walk_to(x, 0.5);
        world.ticks(2);
        first.receive();
        first.picture().get(&2).map(|seen| seen.position.x)
    };
    // The view distance is 1 chunk.
    assert_eq!(go(9.5), Some(9.5));
    assert_eq!(go(16.5), Some(16.5));
    assert_eq!(go(16.75), None);
    assert_eq!(go(18.5), None);
    assert_eq!(go(16.0), Some(16.0));
}

#[test]
fn hands_armor_and_sneaking_are_visible() {
    let (mut world, _dir) = World::new();
    let mut first = world.enter(1);
    let mut second = world.enter(2);
    world.hold(2, "stone", 3);
    second.send(Serverbound::Sneak(true));
    second.send(Serverbound::Sprint(true));
    world.game.tick();
    first.receive();
    let stone = stack("stone", 3).view();
    let hand = Clientbound::Equipment {
        entity: 2,
        slots: &[(0, Some(stone))],
    };
    let data = Clientbound::EntityData {
        entity: 2,
        data: &[flags(true, true), EntityData::Pose { is_sneaking: true }],
    };
    assert!(first.find(&hand).is_some() && first.find(&data).is_some());

    // Who comes later sees the same.
    let mut third = world.join(3);
    world.game.tick();
    third.receive();
    assert!(third.find(&hand).is_some());

    second.send(Serverbound::SwapHands);
    world.game.tick();
    first.receive();
    let swapped = Clientbound::Equipment {
        entity: 2,
        slots: &[(0, None), (1, Some(stone))],
    };
    assert!(first.find(&swapped).is_some());
    second.receive();
    assert!(second.find(&hand).is_none());
}

#[test]
fn others_see_a_swinging_arm() {
    let (mut world, _dir) = World::new();
    let mut first = world.enter(1);
    let mut second = world.enter(2);
    second.send(Serverbound::Swing);
    world.game.tick();
    first.receive();
    second.receive();
    let swing = Clientbound::Swing {
        entity: 2,
        swing: Swing::MainHand,
    };
    assert!(first.find(&swing).is_some() && second.find(&swing).is_none());
}

#[test]
fn only_spectators_see_spectators() {
    let (mut world, _dir) = World::new();
    let mut clients = [1, 2, 3].map(|number| world.enter(number));
    for id in [2, 3] {
        world.player(id).game_mode = GameMode::Spectator;
    }
    world.ticks(2);
    let sees = [1, 2, 3].map(|id| {
        let mut seen: Vec<_> = world.player(id).seen.iter().copied().collect();
        seen.sort_unstable();
        seen
    });
    assert_eq!(sees, [vec![], vec![1, 3], vec![1, 2]]);
    clients[0].receive();
    assert_eq!(clients[0].picture(), BTreeMap::new());
}

#[test]
fn items_on_the_ground_are_visible() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    let position = Vec3::new(3.25, -58.0, 3.5);
    let motion = Vec3::new(0.1, 0.2, 0.0);
    let item = world.drop_item("diamond", 5, position, motion);
    let entity = world.game.world.entities[&item].clone();
    world.game.tick();
    client.receive();
    let add = |client: &Client| {
        let ids = client.received.iter().filter_map(|message| match message {
            Outgoing::Packet(packet) if packet[0] == 1 => Some(packet.to_vec()),
            _ => None,
        });
        ids.collect::<Vec<_>>()
    };
    let packets = add(&client);
    assert_eq!(packets.len(), 1);
    // The ID, the UUID and the kind
    assert_eq!(i32::from(packets[0][1]), item);
    assert_eq!(packets[0][2..18], *entity.uuid.as_bytes());
    let kind = ENTITY_TYPE.id("minecraft:item").expect("an item");
    assert_eq!(u16::from(packets[0][18]), kind);
    let data = Clientbound::EntityData {
        entity: item,
        data: &[EntityData::Item(stack("diamond", 5).view())],
    };
    assert!(client.find(&data).is_some());

    // After some time it lies still where the client shows it.
    world.ticks(120);
    client.receive();
    let real = world.game.world.entities[&item].position;
    let seen = client.picture()[&item].position;
    assert!((real - seen).length_squared() < 1.0e-5, "{real:?} {seen:?}");
    client.received.clear();
    world.ticks(100);
    client.receive();
    let about_items = [54, 55, 57, 35, 101, 103];
    let count = client.received.iter().filter(
        |message| matches!(message, Outgoing::Packet(packet) if about_items.contains(&packet[0])),
    );
    assert!(count.count() <= 2);

    // Another stack comes next to it.
    world.drop_item("diamond", 2, real, Vec3::ZERO);
    world.ticks(45);
    assert_eq!(world.items(), [("diamond", 7)]);
    assert_eq!(world.player(1).seen.len(), 1);
}

#[test]
fn falling_blocks_are_visible() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    let start = BlockPos { x: 3, y: -55, z: 3 };
    world.set(start, "sand");
    world.ticks(3);
    client.receive();
    assert_eq!(client.picture().len(), 1);
    let (id, _) = world.game.world.entities.iter().next().expect("a block");
    let data = Clientbound::EntityData {
        entity: *id,
        data: &[EntityData::Start(start)],
    };
    assert!(client.find(&data).is_some());
    world.ticks(40);
    client.receive();
    assert_eq!(world.block(BlockPos { y: -60, ..start }), state("sand"));
    assert_eq!(client.picture(), BTreeMap::new());
}

/// Lets several players walk around, look, leave their view and come back.
/// Afterwards every client must know exactly where the others are.
#[test]
fn clients_always_know_where_the_others_are() {
    let (mut world, _dir) = World::new();
    let mut clients: Vec<_> = (1..=4)
        .map(|number| {
            let client = world.join(number);
            client.stand();
            client
        })
        .collect();
    let mut random = Random::new(7);
    let mut within = |limit: f64| (random.fraction() * 2.0 - 1.0) * limit;
    for _ in 0..600 {
        for (id, client) in (1..).zip(&clients) {
            if within(1.0) > 0.3 {
                let position = world.player(id).position.position();
                let mut step = |from: f64| (from + within(1.7)).clamp(-22.0, 22.0);
                let position = Vec3::new(step(position.x), -60.0, step(position.z));
                let rotation = Rotation {
                    yaw: within(400.0) as f32,
                    pitch: within(90.0) as f32,
                };
                client.send(Serverbound::Move(Movement {
                    position: Some(position),
                    rotation: Some(rotation),
                }));
            }
        }
        world.game.tick();
        for client in &mut clients {
            client.receive();
        }
    }
    // Small steps only show after some time.
    world.ticks(130);
    let mut seen = 0;
    for (id, client) in (1..).zip(&mut clients) {
        client.receive();
        let picture = client.picture();
        let keys: Vec<_> = picture.keys().copied().collect();
        let mut expected: Vec<_> = world.player(id).seen.iter().copied().collect();
        expected.sort_unstable();
        assert_eq!(keys, expected);
        seen += picture.len();
        for (other, seen) in picture {
            let position = &world.player(other).position;
            let difference = (position.position() - seen.position).length_squared();
            assert!(difference < 1.0e-6, "{id} sees {other} {difference} away");
            let steps = |angle: f32| (angle * 256.0 / 360.0).floor() as i32 as u8;
            let rotation = position.rotation();
            let expected = (steps(rotation.yaw), steps(rotation.pitch));
            assert_eq!((seen.yaw, seen.pitch), expected);
            assert_eq!(seen.head, expected.0);
        }
    }
    assert!(seen > 0);
}
