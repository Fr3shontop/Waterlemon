use super::*;

const BLOCK: BlockPos = BlockPos { x: 2, y: -60, z: 0 };

impl Client {
    fn dig(&self, action: DigAction, sequence: i32) {
        let block = BLOCK;
        self.send(Serverbound::Dig {
            action,
            block,
            sequence,
        });
    }
}

/// Lets a player dig until the block is gone and returns the number of ticks.
/// The client needs one more, because it does not count the first one.
fn ticks_to_break(name: &str, prepare: impl Fn(&mut World)) -> Option<usize> {
    let (mut world, _dir) = World::new();
    let client = world.enter(1);
    world.set(BLOCK, name);
    prepare(&mut world);
    client.dig(DigAction::Start, 1);
    // The server goes on by itself if the client believes that it is ready too
    // early.
    client.dig(DigAction::Stop, 2);
    (1..200).find(|_| {
        world.game.tick();
        world.block(BLOCK) != state(name)
    })
}

#[test]
fn breaking_a_block_takes_as_long_as_in_vanilla() {
    let with = |tool: &'static str| move |world: &mut World| world.hold(1, tool, 1);
    for (name, tool, expected) in [
        ("dirt", "stick", Some(14)),
        ("dirt", "wooden_shovel", Some(7)),
        ("stone", "stick", Some(149)),
        ("stone", "wooden_pickaxe", Some(22)),
        ("stone", "diamond_pickaxe", Some(5)),
        ("obsidian", "diamond_pickaxe", Some(187)),
        ("cobweb", "iron_sword", Some(7)),
        ("torch", "stick", Some(1)),
        ("bedrock", "diamond_pickaxe", None),
    ] {
        assert_eq!(ticks_to_break(name, with(tool)), expected, "{name} {tool}");
    }
}

#[test]
fn digging_is_harder_in_the_air_and_under_water() {
    let in_the_air = |world: &mut World| {
        let step = Movement {
            position: Some(Vec3::new(0.5, -59.8, 0.5)),
            rotation: None,
        };
        let map = &world.game.world.chunks.map;
        let player = world.game.players.get_mut(&1).expect("a player");
        assert!(player.position.apply(step, map, GameMode::Survival).is_ok());
    };
    assert_eq!(ticks_to_break("dirt", in_the_air), Some(74));
    let under_water = |world: &mut World| {
        for y in -60..=-58 {
            world.set(BlockPos { x: 0, y, z: 0 }, "water");
        }
    };
    assert_eq!(ticks_to_break("dirt", under_water), Some(74));
}

#[test]
fn client_may_finish_a_little_earlier() {
    // Dirt needs 15 ticks, of which 70 % are enough.
    for (ticks, is_enough) in [(9, false), (10, true)] {
        let (mut world, _dir) = World::new();
        let client = world.enter(1);
        world.set(BLOCK, "dirt");
        client.dig(DigAction::Start, 1);
        world.ticks(ticks);
        client.dig(DigAction::Stop, 2);
        world.game.tick();
        assert_eq!(world.block(BLOCK).is_air(), is_enough, "{ticks}");
        assert_eq!(world.items().len(), usize::from(is_enough));
        world.ticks(5);
        assert!(world.block(BLOCK).is_air());
        assert_eq!(world.items(), [("dirt", 1)]);
    }
}

#[test]
fn who_stops_breaks_nothing() {
    let (mut world, _dir) = World::new();
    let client = world.enter(1);
    world.set(BLOCK, "dirt");
    client.dig(DigAction::Start, 1);
    world.ticks(5);
    client.dig(DigAction::Abort, 2);
    world.ticks(50);
    // Nor does somebody who did not start.
    client.dig(DigAction::Stop, 3);
    world.ticks(50);
    assert_eq!(world.block(BLOCK), BlockState::DIRT);
}

#[test]
fn stone_leaves_something_only_for_the_right_tool() {
    for (tool, expected) in [
        ("stick", &[][..]),
        ("wooden_pickaxe", &[("cobblestone", 1)]),
    ] {
        let (mut world, _dir) = World::new();
        let client = world.enter(1);
        world.set(BLOCK, "stone");
        world.hold(1, tool, 1);
        client.dig(DigAction::Start, 1);
        world.ticks(120);
        client.dig(DigAction::Stop, 2);
        world.game.tick();
        assert!(world.block(BLOCK).is_air());
        assert_eq!(world.items(), expected, "{tool}");
    }
}

#[test]
fn tools_wear_out() {
    let (mut world, _dir) = World::new();
    let client = world.enter(1);
    world.hold(1, "wooden_pickaxe", 1);
    let damage = |world: &mut World| {
        world
            .player(1)
            .inventory
            .hand(false)
            .map(|stack| stack.damage)
    };
    let break_block = |world: &mut World, name: &str| {
        world.set(BLOCK, name);
        client.dig(DigAction::Start, 1);
        client.dig(DigAction::Stop, 2);
        world.ticks(30);
        assert!(world.block(BLOCK).is_air());
    };
    break_block(&mut world, "stone");
    assert_eq!(damage(&mut world), Some(1));
    // Soft blocks do not harm it.
    break_block(&mut world, "torch");
    assert_eq!(damage(&mut world), Some(1));

    let tool = world.player(1).inventory.hand_mut(false);
    tool.as_mut().expect("a pickaxe").damage = 58;
    break_block(&mut world, "stone");
    assert_eq!(damage(&mut world), None);
}

#[test]
fn creative_players_break_everything_at_once_and_leave_nothing() {
    let (mut world, _dir) = World::new();
    let client = world.enter(1);
    world.player(1).game_mode = GameMode::Creative;
    world.set(BLOCK, "bedrock");
    client.dig(DigAction::Start, 1);
    world.game.tick();
    assert!(world.block(BLOCK).is_air());
    assert_eq!(world.items(), []);

    // Both halves disappear without a trace.
    let upper = BlockPos { y: -59, ..BLOCK };
    for (low, high) in [
        ("oak_door[half=lower]", "oak_door[half=upper]"),
        ("tall_grass[half=lower]", "tall_grass[half=upper]"),
    ] {
        for block in [BLOCK, upper] {
            world.set(BLOCK, low);
            world.set(upper, high);
            client.send(Serverbound::Dig {
                action: DigAction::Start,
                block,
                sequence: 2,
            });
            world.game.tick();
            assert!(world.block(BLOCK).is_air() && world.block(upper).is_air());
            assert_eq!(world.items(), []);
        }
    }

    world.hold(1, "iron_sword", 1);
    world.set(BLOCK, "stone");
    client.dig(DigAction::Start, 1);
    world.game.tick();
    assert_eq!(world.block(BLOCK), BlockState::STONE);
}

#[test]
fn some_players_cannot_break_blocks() {
    for game_mode in [GameMode::Adventure, GameMode::Spectator] {
        let (mut world, _dir) = World::new();
        let client = world.enter(1);
        world.player(1).game_mode = game_mode;
        world.set(BLOCK, "torch");
        client.dig(DigAction::Start, 1);
        client.dig(DigAction::Stop, 2);
        world.ticks(5);
        assert_eq!(world.block(BLOCK), state("torch"));
    }
}

#[test]
fn distant_blocks_cannot_be_broken() {
    let (mut world, _dir) = World::new();
    let client = world.enter(1);
    // The eyes are at 0.5 and may be 5.5 blocks away.
    for (x, is_near) in [(6, false), (5, true), (-5, true), (-6, false)] {
        let block = BlockPos { x, y: -59, z: 0 };
        world.set(block, "torch");
        client.send(Serverbound::Dig {
            action: DigAction::Start,
            block,
            sequence: 1,
        });
        // Does not wait for the torch to fall.
        world.game.receive_packets();
        assert_eq!(world.block(block).is_air(), is_near, "{x}");
    }
}

#[test]
fn others_see_the_cracks_and_the_end_of_a_block() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    let mut other = world.enter(2);
    client.receive();
    client.received.clear();
    world.set(BLOCK, "dirt");
    client.dig(DigAction::Start, 7);
    world.game.tick();
    let cracks = |stage| Clientbound::BlockDestruction {
        entity: 1,
        block: BLOCK,
        stage,
    };
    other.receive();
    assert!(other.find(&cracks(Some(0))).is_some());
    world.ticks(6);
    other.receive();
    for stage in 1..=5 {
        assert!(other.find(&cracks(Some(stage))).is_some(), "{stage}");
    }
    assert!(other.find(&cracks(Some(6))).is_none());
    assert!(other.find(&cracks(None)).is_none());

    world.ticks(5);
    client.dig(DigAction::Stop, 8);
    world.game.tick();
    client.receive();
    other.receive();
    let gone = Clientbound::BlockUpdate {
        block: BLOCK,
        state: 0,
    };
    let broken = Clientbound::BlockBroken {
        block: BLOCK,
        state: BlockState::DIRT.id(),
    };
    assert!(other.find(&cracks(None)).is_some());
    assert!(other.find(&broken).is_some() && other.find(&gone).is_some());
    // The client of the breaker showed all of it already.
    assert!(client.find(&cracks(Some(0))).is_none());
    assert!(client.find(&broken).is_none());
    // Otherwise the block would come back for a moment.
    let acknowledged = Clientbound::AcknowledgeChanges { sequence: 8 };
    assert!(client.find(&gone).is_some());
    assert!(client.find(&acknowledged) > client.find(&gone));
}

#[test]
fn cracks_disappear_with_the_player() {
    let (mut world, _dir) = World::new();
    let client = world.enter(1);
    let mut other = world.enter(2);
    world.set(BLOCK, "stone");
    client.dig(DigAction::Start, 1);
    world.ticks(3);
    drop(client);
    world.ticks(2);
    other.receive();
    let end = Clientbound::BlockDestruction {
        entity: 1,
        block: BLOCK,
        stage: None,
    };
    assert!(other.find(&end).is_some());
}
