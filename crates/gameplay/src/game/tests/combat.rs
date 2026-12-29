use waterlemon_data::registries::SOUND_EVENT;
use waterlemon_data::synchronized::DAMAGE_TYPE;
use waterlemon_protocol::play::EntityData;
use waterlemon_protocol::text::Text;

use super::super::combat::INVALID_TARGET;
use super::tracking::added;
use super::*;
use crate::health::Health;
use crate::item::Stack;

const GROUND: f64 = -60.0;
const START: Vec3 = Vec3::new(0.5, GROUND, 0.5);

fn turned(yaw: f32) -> Rotation {
    Rotation { yaw, pitch: 0.0 }
}

impl World {
    fn points(&mut self, id: i32) -> f32 {
        self.player(id).health.points()
    }

    fn assert_points(&mut self, id: i32, expected: f32) {
        let points = self.points(id);
        assert!((points - expected).abs() < 1.0e-3, "{points} {expected}");
    }

    /// Puts a player somewhere without a way.
    fn put(&mut self, id: i32, position: Vec3, yaw: f32) {
        self.player(id).position = PlayerPosition::new(position, turned(yaw));
    }
}

impl Client {
    /// Climbs up, goes to a column and falls down there.
    fn fall(&self, x: f64, height: f64, ground: f64) {
        let go = |x, y| {
            self.send(Serverbound::Move(Movement {
                position: Some(Vec3::new(x, y, 0.5)),
                rotation: None,
            }));
        };
        let steps = (height / 8.0).ceil() as i32;
        let part = |step: i32| ground + height * f64::from(step) / f64::from(steps);
        for step in 0..=steps {
            go(0.5, part(step));
        }
        for step in (0..=steps).rev() {
            go(x, part(step));
        }
    }

    fn hit(&self, entity: i32) {
        self.send(Serverbound::Attack { entity });
        self.send(Serverbound::Swing);
    }

    /// The sounds of players that the client has got.
    fn sounds(&self) -> Vec<&'static str> {
        let packets = self.received.iter().filter_map(|message| match message {
            Outgoing::Packet(packet) if packet[0] == 119 => Some(Fields(&packet[1..])),
            _ => None,
        });
        let sounds = packets.map(|mut packet| {
            let sound = packet.var_int() as usize - 1;
            assert_eq!(packet.var_int(), 7, "the volume control of players");
            let name = SOUND_EVENT.entries[sound];
            name.strip_prefix("minecraft:entity.player.").expect(name)
        });
        sounds.collect()
    }
}

fn damage(kind: &str, entity: i32, attacker: Option<i32>) -> Clientbound<'static> {
    let kind = DAMAGE_TYPE.id(kind).expect("a kind of damage");
    Clientbound::Damage {
        entity,
        kind,
        attacker,
    }
}

/// Two players, 2 blocks from each other. The first one looks at the second one
/// and has not moved the arm for a long time.
fn duel() -> (World, TempDir, [Client; 2]) {
    let (mut world, dir) = World::new();
    let mut clients = [1, 2].map(|number| world.enter(number));
    world.put(1, START, -90.0);
    world.put(2, Vec3::new(2.5, GROUND, 0.5), 0.0);
    world.ticks(25);
    for client in &mut clients {
        client.receive();
        client.received.clear();
    }
    (world, dir, clients)
}

#[test]
fn falls_hurt() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    let mut other = world.enter(2);
    client.fall(0.5, 3.9, GROUND);
    world.game.tick();
    world.assert_points(1, 20.0);
    client.fall(0.5, 10.0, GROUND);
    world.game.tick();
    world.assert_points(1, 13.0);
    client.receive();
    other.receive();
    let hurt = damage("minecraft:fall", 1, None);
    let health = Clientbound::Health {
        health: 13.0,
        food: 20,
    };
    assert!(client.find(&hurt).is_some() && client.find(&health).is_some());
    assert!(other.find(&hurt).is_some() && other.find(&health).is_none());
    let data = Clientbound::EntityData {
        entity: 1,
        data: &[EntityData::Health(13.0)],
    };
    assert!(other.find(&data).is_some());
    // The client of the player makes these sounds by itself.
    assert_eq!(client.sounds(), [""; 0]);
    assert_eq!(other.sounds(), ["big_fall", "hurt"]);
}

#[test]
fn some_blocks_break_a_fall() {
    for (block, top, expected) in [
        ("stone", 1.0, 10.0),
        ("hay_block", 1.0, 18.0),
        ("honey_block", 0.9375, 18.0),
        ("slime_block", 1.0, 20.0),
        ("red_bed", 0.5625, 17.0),
        ("powder_snow", 0.0, 20.0),
        ("cobweb", 0.0, 20.0),
        ("water", 0.0, 20.0),
    ] {
        let (mut world, _dir) = World::new();
        let client = world.enter(1);
        world.set(BlockPos { x: 2, y: -60, z: 0 }, block);
        client.fall(2.5, 13.0, GROUND + top);
        world.game.tick();
        let points = world.points(1);
        assert!((points - expected).abs() < 1.0e-3, "{block} {points}");
    }
}

#[test]
fn only_mortals_get_hurt() {
    for game_mode in [GameMode::Creative, GameMode::Spectator] {
        let (mut world, _dir, [attacker, client]) = duel();
        world.player(2).game_mode = game_mode;
        world.put(2, START, 0.0);
        client.fall(0.5, 20.0, GROUND);
        attacker.hit(2);
        world.game.tick();
        world.assert_points(2, 20.0);
        // Nobody survives below the world.
        world.put(2, Vec3::new(0.5, -129.0, 0.5), 0.0);
        world.game.tick();
        world.assert_points(2, 16.0);
    }
}

#[test]
fn void_kills_after_some_time() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    let mut after = |y: f64, ticks| {
        world.put(1, Vec3::new(0.5, y, 0.5), 0.0);
        world.ticks(ticks);
        world.points(1)
    };
    assert!(after(-128.0, 1) > 19.0);
    assert!((after(-128.5, 1) - 16.0).abs() < 1.0e-3);
    assert!((after(-128.5, 9) - 16.0).abs() < 1.0e-3);
    assert!((after(-128.5, 1) - 12.0).abs() < 1.0e-3);
    assert!(after(-128.5, 30) < 1.0e-3);
    client.receive();
    let message = Text::translate("death.attack.outOfWorld", [Text::literal("Player_1")]);
    assert!(client.find(&Clientbound::Message(&message)).is_some());
}

#[test]
fn hits_hurt_and_push() {
    let (mut world, _dir, [mut attacker, mut victim]) = duel();
    attacker.hit(2);
    world.game.tick();
    world.assert_points(2, 19.0);
    attacker.receive();
    victim.receive();
    let hurt = damage("minecraft:player_attack", 2, Some(1));
    let push = Clientbound::EntityMotion {
        entity: 2,
        motion: Vec3::new(0.4, 0.4, 0.0),
    };
    // From the right side of somebody who looks to the south
    let tilt = Clientbound::HurtAnimation {
        entity: 2,
        yaw: 180.0,
    };
    for packet in [&hurt, &push, &tilt] {
        assert!(victim.find(packet).is_some(), "{packet:?}");
    }
    assert!(attacker.find(&hurt).is_some() && attacker.find(&push).is_none());
    assert_eq!(attacker.sounds(), ["hurt", "attack.strong"]);
    assert_eq!(victim.sounds(), ["attack.strong"]);
}

#[test]
fn hits_need_time_to_be_strong() {
    for (weapon, ticks, expected) in [
        (None, 0, 0.208),
        (None, 5, 1.0),
        (Some("diamond_sword"), 6, 2.914_24),
        (Some("diamond_sword"), 12, 7.0),
        (Some("diamond_axe"), 20, 9.0),
    ] {
        let (mut world, _dir, [attacker, _victim]) = duel();
        if let Some(weapon) = weapon {
            world.hold(1, weapon, 1);
        }
        world.ticks(25);
        attacker.send(Serverbound::Swing);
        world.ticks(ticks);
        attacker.hit(2);
        // Only the first one can be strong.
        attacker.send(Serverbound::Attack { entity: 2 });
        world.game.tick();
        world.assert_points(2, 20.0 - expected);
    }
}

#[test]
fn hits_cost_strength_even_if_the_client_does_not_swing() {
    let (mut world, _dir, [attacker, _victim]) = duel();
    world.hold(1, "diamond_axe", 1);
    world.ticks(25);
    attacker.send(Serverbound::Attack { entity: 2 });
    world.ticks(11);
    world.assert_points(2, 11.0);
    // An axe needs 20 ticks.
    attacker.send(Serverbound::Attack { entity: 2 });
    world.game.tick();
    let strength: f32 = 11.5 / 20.0;
    world.assert_points(2, 11.0 - 9.0 * (0.2 + 0.8 * strength * strength));
}

#[test]
fn another_weapon_needs_time_first() {
    let (mut world, _dir, [attacker, _victim]) = duel();
    world.hold(1, "diamond_sword", 1);
    world.game.tick();
    attacker.hit(2);
    world.game.tick();
    assert!(world.points(2) > 18.0);
}

#[test]
fn sprinting_pushes_farther() {
    let (mut world, _dir, [mut attacker, mut victim]) = duel();
    attacker.send(Serverbound::Sprint(true));
    attacker.hit(2);
    world.game.tick();
    victim.receive();
    let push = Clientbound::EntityMotion {
        entity: 2,
        motion: Vec3::new(0.7, 0.4, 0.0),
    };
    assert!(victim.find(&push).is_some());
    assert!(!world.player(1).is_sprinting);
    attacker.receive();
    assert_eq!(
        attacker.sounds(),
        ["attack.knockback", "hurt", "attack.strong"]
    );
}

#[test]
fn hits_in_a_fall_are_critical() {
    let (mut world, _dir, [mut attacker, mut victim]) = duel();
    let jump = |height| {
        let position = Some(START + Vec3::new(0.0, height, 0.0));
        attacker.send(Serverbound::Move(Movement {
            position,
            rotation: None,
        }));
    };
    jump(1.2);
    jump(0.8);
    attacker.hit(2);
    world.game.tick();
    world.assert_points(2, 18.5);
    let critical = Clientbound::CriticalHit { entity: 2 };
    for client in [&mut attacker, &mut victim] {
        client.receive();
        assert!(client.find(&critical).is_some());
    }
    assert_eq!(attacker.sounds(), ["hurt", "attack.crit"]);

    // Sprinting players push instead.
    let (mut world, _dir, [mut attacker, _victim]) = duel();
    attacker.send(Serverbound::Sprint(true));
    for height in [1.2, 0.8] {
        attacker.send(Serverbound::Move(Movement {
            position: Some(START + Vec3::new(0.0, height, 0.0)),
            rotation: None,
        }));
    }
    attacker.hit(2);
    world.game.tick();
    world.assert_points(2, 19.0);
    attacker.receive();
    assert!(attacker.find(&critical).is_none());
}

#[test]
fn victims_in_a_jump_fly_on() {
    let (mut world, _dir, [attacker, mut victim]) = duel();
    victim.send(Serverbound::Move(Movement {
        position: Some(Vec3::new(2.5, GROUND + 0.42, 0.5)),
        rotation: None,
    }));
    world.game.tick();
    attacker.hit(2);
    world.game.tick();
    victim.receive();
    let push = Clientbound::EntityMotion {
        entity: 2,
        motion: Vec3::new(0.4, 0.42 * 0.98, 0.0),
    };
    assert!(victim.find(&push).is_some());
}

#[test]
fn armor_protects_and_wears_out() {
    let (mut world, _dir, [attacker, mut victim]) = duel();
    world.hold(1, "diamond_sword", 1);
    let armor = ["helmet", "chestplate", "leggings", "boots"];
    for (slot, piece) in (5..).zip(armor) {
        let piece = stack(&format!("iron_{piece}"), 1);
        assert!(world.player(2).inventory.set(slot, Some(piece)));
    }
    let chestplate = world.player(2).inventory.equipment_mut(4);
    let chestplate = chestplate.expect("a slot").as_mut();
    chestplate.expect("a chestplate").damage = 239;
    world.ticks(25);
    attacker.hit(2);
    world.game.tick();
    // 15 points of armor, but strong hits go through some of it.
    world.assert_points(2, 20.0 - 7.0 * (1.0 - 11.5 / 25.0));
    let damage = |piece: &Option<Stack>| piece.as_ref().map(|piece| piece.damage);
    let armor: Vec<_> = world
        .player(2)
        .inventory
        .armor()
        .iter()
        .map(damage)
        .collect();
    assert_eq!(armor, [Some(1), None, Some(1), Some(1)]);
    victim.receive();
    let broken = Clientbound::ItemBroken { entity: 2, slot: 4 };
    assert!(victim.find(&broken).is_some());
}

#[test]
fn armor_does_not_help_in_a_fall() {
    let (mut world, _dir) = World::new();
    let client = world.enter(1);
    let chestplate = Some(stack("diamond_chestplate", 1));
    assert!(world.player(1).inventory.set(6, chestplate.clone()));
    client.fall(0.5, 10.0, GROUND);
    world.game.tick();
    world.assert_points(1, 13.0);
    // It does not wear out either.
    let worn = world.player(1).inventory.equipment_mut(4);
    assert_eq!(*worn.expect("a slot"), chestplate);
}

#[test]
fn weapons_wear_out() {
    let (mut world, _dir, [mut attacker, _victim]) = duel();
    world.hold(1, "wooden_sword", 1);
    world
        .player(1)
        .inventory
        .hand_mut(false)
        .as_mut()
        .expect("a sword")
        .damage = 57;
    for (expected, is_broken) in [(Some(58), false), (None, true)] {
        attacker.hit(2);
        world.game.tick();
        let hand = world.player(1).inventory.hand(false);
        assert_eq!(hand.map(|sword| sword.damage), expected);
        attacker.receive();
        let broken = Clientbound::ItemBroken { entity: 1, slot: 0 };
        assert_eq!(attacker.find(&broken).is_some(), is_broken);
        world.ticks(20);
    }
}

#[test]
fn victims_have_to_be_near() {
    for (game_mode, x, is_hurt) in [
        (GameMode::Survival, 6.7, true),
        (GameMode::Survival, 6.9, false),
        (GameMode::Creative, 8.7, true),
        (GameMode::Creative, 8.9, false),
        (GameMode::Spectator, 2.5, false),
    ] {
        let (mut world, _dir, [attacker, _victim]) = duel();
        world.player(1).game_mode = game_mode;
        world.put(2, Vec3::new(x, GROUND, 0.5), 0.0);
        attacker.hit(2);
        attacker.send(Serverbound::Attack { entity: 99 });
        world.game.tick();
        assert_eq!(world.points(2) < 20.0, is_hurt, "{game_mode:?} {x}");
    }
}

#[test]
fn impossible_targets_end_the_session() {
    for is_item in [true, false] {
        let (mut world, _dir, [mut attacker, _victim]) = duel();
        let target = if is_item {
            world.drop_item("stone", 1, Vec3::new(2.0, GROUND, 0.5), Vec3::ZERO)
        } else {
            1
        };
        attacker.hit(target);
        world.game.tick();
        attacker.receive();
        assert_eq!(attacker.reason_to_leave(), Some(INVALID_TARGET));
    }
}

#[test]
fn dead_players_lose_everything_and_start_again() {
    let (mut world, _dir, [mut attacker, mut victim]) = duel();
    world.hold(2, "diamond", 5);
    assert!(
        world
            .player(2)
            .inventory
            .set(8, Some(stack("iron_boots", 1)))
    );
    world.player(2).health.lose(19.5);
    attacker.hit(2);
    world.game.tick();
    let mut items = world.items();
    items.sort_unstable();
    assert_eq!(items, [("diamond", 5), ("iron_boots", 1)]);
    let names = ["Player_2", "Player_1"].map(Text::literal);
    let message = Text::translate("death.attack.player", names);
    attacker.receive();
    victim.receive();
    let died = Clientbound::Died {
        player: 2,
        message: &message,
    };
    assert!(victim.find(&died).is_some() && attacker.find(&died).is_none());
    for client in [&attacker, &victim] {
        assert!(client.find(&Clientbound::Message(&message)).is_some());
        assert!(client.find(&Clientbound::Death { entity: 2 }).is_some());
    }
    assert_eq!(attacker.sounds(), ["death", "attack.strong"]);

    // The dead do nothing and nobody can hurt them.
    let position = world.player(2).position.position();
    victim.walk_to(3.5, 0.5);
    attacker.hit(2);
    world.ticks(18);
    assert_eq!(world.player(2).position.position(), position);
    assert_eq!(world.items().len(), 2);
    let vanish = Clientbound::Vanish { entity: 2 };
    attacker.receive();
    assert!(attacker.find(&vanish).is_none());
    world.ticks(1);
    attacker.receive();
    assert!(attacker.find(&vanish) < attacker.find(&Clientbound::RemoveEntities(&[2])));
    assert!(attacker.find(&vanish).is_some() && !world.player(1).seen.contains(&2));

    victim.received.clear();
    attacker.received.clear();
    victim.send(Serverbound::Respawn);
    victim.send(Serverbound::Respawn);
    world.ticks(2);
    world.assert_points(2, 20.0);
    assert_eq!(world.player(2).position.position(), START);
    assert_eq!(world.held(2), None);
    victim.receive();
    let ids = victim.received.iter().filter_map(|message| match message {
        Outgoing::Packet(packet) => Some(packet[0]),
        _ => None,
    });
    let ids: Vec<_> = ids
        .filter(|id| [84, 73, 99, 65, 39, 106, 18].contains(id))
        .collect();
    // Respawn, position, spawn, abilities, start of the chunks; then the
    // inventory and the health.
    assert_eq!(ids[..5], [84, 73, 99, 65, 39]);
    let health = Clientbound::Health {
        health: 20.0,
        food: 20,
    };
    assert!(ids.contains(&18) && victim.find(&health).is_some());
    attacker.receive();
    assert!(attacker.find(&added(2, START)).is_some());
}

#[test]
fn quick_respawn_shows_a_new_body() {
    let (mut world, _dir, [mut attacker, victim]) = duel();
    victim.send(Serverbound::Respawn);
    world.game.tick();
    // The living stay where they are.
    assert_eq!(world.player(2).position.position().x, 2.5);
    world.player(2).health.lose(19.5);
    attacker.hit(2);
    world.game.tick();
    attacker.receive();
    attacker.received.clear();
    victim.send(Serverbound::Respawn);
    world.ticks(2);
    attacker.receive();
    let gone = attacker.find(&Clientbound::RemoveEntities(&[2]));
    assert!(gone.is_some() && gone < attacker.find(&added(2, START)));
}

#[test]
fn spawn_point_is_loaded_for_the_dead_only_while_they_wait() {
    let (mut world, _dir) = World::new();
    let client = world.enter(1);
    world.player(1).position = PlayerPosition::new(Vec3::new(800.5, GROUND, 0.5), turned(0.0));
    world.game.follow(1);
    let spawn = ChunkPos { x: 0, z: 0 };
    let is_loaded = |world: &World| world.game.world.chunks.map.get(spawn).is_some();
    let unloaded = wait_for(|| {
        world.game.tick();
        (!is_loaded(&world)).then_some(())
    });
    unloaded.expect("nobody needs the chunk");
    world.player(1).health.lose(20.0);
    client.send(Serverbound::Respawn);
    let alive = wait_for(|| {
        world.game.tick();
        (!world.player(1).health.is_dead()).then_some(())
    });
    alive.expect("a new life");
    assert!(is_loaded(&world));
    assert_eq!(world.player(1).position.position(), START);
}

#[test]
fn deep_falls_have_their_own_message() {
    for (height, key) in [
        (4.5, "death.attack.fall"),
        (6.0, "death.fell.accident.generic"),
    ] {
        let (mut world, _dir) = World::new();
        let mut client = world.enter(1);
        world.player(1).health.lose(19.5);
        client.fall(0.5, height, GROUND);
        world.game.tick();
        client.receive();
        let message = Text::translate(key, [Text::literal("Player_1")]);
        assert!(client.find(&Clientbound::Message(&message)).is_some());
    }
}

#[test]
fn players_are_safe_until_they_see_the_world() {
    let (mut world, _dir, [attacker, victim]) = duel();
    world.player(2).wait_for_client();
    attacker.hit(2);
    victim.walk_to(3.5, 0.5);
    world.ticks(60);
    world.assert_points(2, 20.0);
    assert_eq!(world.player(2).position.position().x, 2.5);
    attacker.hit(2);
    world.game.tick();
    assert!(world.points(2) < 20.0);

    world.player(2).health = Health::default();
    world.player(2).wait_for_client();
    victim.send(Serverbound::Loaded);
    victim.walk_to(3.5, 0.5);
    world.game.tick();
    assert_eq!(world.player(2).position.position().x, 3.5);
}
