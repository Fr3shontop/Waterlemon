use waterlemon_protocol::play::{SoundSource, Swing};

use super::*;

const TOP: usize = 1;
const NORTH: usize = 2;
const WEST: usize = 4;
/// The ground below the place where most tests put something.
const GROUND: BlockPos = BlockPos { x: 2, y: -61, z: 0 };
const PLACE: BlockPos = BlockPos { x: 2, y: -60, z: 0 };
const ABOVE: BlockPos = BlockPos { x: 2, y: -59, z: 0 };

/// A click on the middle of a side.
fn click(block: BlockPos, side: usize) -> UseOn {
    let [x, y, z] = Direction::ALL[side]
        .offset()
        .map(|step| 0.5 + f64::from(step) / 2.0);
    UseOn {
        is_off_hand: false,
        block,
        side,
        cursor: Vec3::new(x, y, z),
        sequence: 1,
    }
}

struct Builder {
    world: World,
    client: Client,
    _dir: TempDir,
}

impl Builder {
    /// A player at the spawn who looks to the south.
    fn new() -> Self {
        let (mut world, dir) = World::new();
        let client = world.enter(1);
        Self {
            world,
            client,
            _dir: dir,
        }
    }

    fn look(&mut self, yaw: f32, pitch: f32) {
        self.client.send(Serverbound::Move(Movement {
            position: None,
            rotation: Some(Rotation { yaw, pitch }),
        }));
    }

    fn sneak(&mut self, is_sneaking: bool) {
        self.client.send(Serverbound::Sneak(is_sneaking));
    }

    /// Clicks with the held item.
    fn click(&mut self, action: UseOn) {
        self.client.send(Serverbound::UseOn(action));
        self.world.game.tick();
    }

    /// Clicks with a new stack of two and returns whether one is gone.
    fn place(&mut self, name: &str, action: UseOn) -> bool {
        self.world.hold(1, name, 2);
        self.click(action);
        self.world.held(1) == Some((name, 1))
    }

    fn assert_block(&self, pos: BlockPos, name: &str) {
        assert_eq!(self.world.block(pos), state(name));
    }
}

#[test]
fn blocks_are_placed_next_to_the_clicked_one() {
    let mut game = Builder::new();
    assert!(game.place("stone", click(GROUND, TOP)));
    game.assert_block(PLACE, "stone");
    assert!(game.place("dirt", click(PLACE, WEST)));
    game.assert_block(BlockPos { x: 1, ..PLACE }, "dirt");
    // The last one leaves an empty hand.
    game.world.hold(1, "stone", 1);
    game.click(click(PLACE, TOP));
    game.assert_block(ABOVE, "stone");
    assert_eq!(game.world.held(1), None);
    // An empty hand and a stick place nothing.
    game.click(click(ABOVE, NORTH));
    assert!(!game.place("stick", click(ABOVE, NORTH)));
    game.assert_block(BlockPos { z: -1, ..ABOVE }, "air");
}

#[test]
fn others_see_and_hear_the_new_block() {
    let mut game = Builder::new();
    let mut other = game.world.enter(2);
    assert!(game.place("stone", click(GROUND, TOP)));
    game.client.receive();
    other.receive();
    let update = Clientbound::BlockUpdate {
        block: PLACE,
        state: BlockState::STONE.id(),
    };
    let facts = BlockState::STONE.block_facts();
    let sound = Clientbound::Sound {
        sound: facts.place_sound,
        source: SoundSource::Blocks,
        position: PLACE.center(),
        volume: 1.0,
        pitch: 0.8,
    };
    assert!(other.find(&update).is_some() && other.find(&sound).is_some());
    assert!(game.client.find(&sound).is_none());
    let acknowledged = Clientbound::AcknowledgeChanges { sequence: 1 };
    assert!(game.client.find(&acknowledged) > game.client.find(&update));
}

#[test]
fn creative_players_keep_their_items() {
    let mut game = Builder::new();
    game.world.player(1).game_mode = GameMode::Creative;
    assert!(!game.place("stone", click(GROUND, TOP)));
    game.assert_block(PLACE, "stone");
}

#[test]
fn some_players_cannot_place_blocks() {
    let mut game = Builder::new();
    for game_mode in [GameMode::Adventure, GameMode::Spectator] {
        game.world.player(1).game_mode = game_mode;
        assert!(!game.place("stone", click(GROUND, TOP)));
        game.assert_block(PLACE, "air");
    }
}

#[test]
fn impossible_clicks_change_nothing() {
    let mut game = Builder::new();
    let distant = BlockPos { x: 9, ..GROUND };
    let beside = Vec3::new(0.5, 1.6, 0.5);
    let nowhere = Vec3::new(f64::NAN, 1.0, 0.5);
    for action in [
        click(distant, TOP),
        UseOn {
            cursor: beside,
            ..click(GROUND, TOP)
        },
        UseOn {
            cursor: nowhere,
            ..click(GROUND, TOP)
        },
        UseOn {
            side: 6,
            ..click(GROUND, TOP)
        },
    ] {
        assert!(!game.place("stone", action));
    }
    game.assert_block(PLACE, "air");
    game.client.receive();
    let acknowledged = Clientbound::AcknowledgeChanges { sequence: 1 };
    assert!(game.client.find(&acknowledged).is_some());
}

#[test]
fn nobody_is_buried_by_a_new_block() {
    let mut game = Builder::new();
    let below = BlockPos { x: 0, y: -61, z: 0 };
    assert!(!game.place("stone", click(below, TOP)));
    game.assert_block(SPAWN, "air");
    // A torch is not in anybody's way, and neither are ghosts.
    assert!(game.place("torch", click(below, TOP)));
    game.world.set(SPAWN, "air");
    game.world.player(1).game_mode = GameMode::Spectator;
    let mut other = game.world.enter(2);
    other.walk_to(3.5, 0.5);
    game.world.game.tick();
    other.receive();
    other.send(Serverbound::UseOn(click(below, TOP)));
    game.world.hold(2, "stone", 1);
    game.world.game.tick();
    game.assert_block(SPAWN, "stone");
}

#[test]
fn grass_makes_room_for_blocks() {
    let mut game = Builder::new();
    game.world.set(PLACE, "short_grass");
    // Not on top of it but instead of it
    assert!(game.place("stone", click(PLACE, TOP)));
    game.assert_block(PLACE, "stone");
    game.assert_block(ABOVE, "air");
    // Grass does not replace itself.
    game.world.set(PLACE, "short_grass");
    assert!(!game.place("short_grass", click(PLACE, TOP)));
    game.assert_block(ABOVE, "air");
    // The next block is occupied.
    game.world.set(ABOVE, "dirt");
    game.world.set(PLACE, "stone");
    assert!(!game.place("stone", click(PLACE, TOP)));
    game.assert_block(ABOVE, "dirt");
    // The side of a clicked grass still decides about the direction of a log.
    game.world.set(PLACE, "short_grass");
    assert!(game.place("oak_log", click(PLACE, WEST)));
    game.assert_block(PLACE, "oak_log[axis=x]");
}

#[test]
fn some_blocks_take_in_more_of_the_same() {
    for (before, item, side, after) in [
        ("oak_slab", "oak_slab", TOP, "oak_slab[type=double]"),
        ("oak_slab[type=top]", "oak_slab", 0, "oak_slab[type=double]"),
        ("candle", "candle", TOP, "candle[candles=2]"),
        ("snow", "snow", TOP, "snow[layers=2]"),
        ("snow[layers=7]", "snow", TOP, "snow[layers=8]"),
        (
            "sea_pickle[pickles=3]",
            "sea_pickle",
            WEST,
            "sea_pickle[pickles=4]",
        ),
        (
            "pink_petals",
            "pink_petals",
            TOP,
            "pink_petals[flower_amount=2]",
        ),
        ("snow", "stone", TOP, "stone"),
    ] {
        let mut game = Builder::new();
        game.world.set(PLACE, before);
        assert!(game.place(item, click(PLACE, side)), "{before}");
        game.assert_block(PLACE, after);
    }
    // These are full or the click means something else.
    for (before, item, side) in [
        ("oak_slab", "oak_slab", 0),
        ("oak_slab[type=double]", "oak_slab", TOP),
        ("snow[layers=8]", "snow", TOP),
        ("snow[layers=2]", "stone", TOP),
        ("candle[candles=4]", "candle", TOP),
        ("oak_slab", "stone_slab", TOP),
    ] {
        let mut game = Builder::new();
        game.world.set(PLACE, before);
        game.place(item, click(PLACE, side));
        game.assert_block(PLACE, before);
    }
}

#[test]
fn slabs_grow_from_the_block_next_to_them() {
    let mut game = Builder::new();
    game.world.set(PLACE, "oak_slab");
    game.world.set(BlockPos { x: 1, ..PLACE }, "stone");
    let east = click(BlockPos { x: 1, ..PLACE }, 5);
    assert!(game.place("oak_slab", east));
    game.assert_block(PLACE, "oak_slab[type=double]");
}

#[test]
fn sneaking_players_do_not_add_candles() {
    let mut game = Builder::new();
    game.world.set(PLACE, "candle");
    game.sneak(true);
    game.place("candle", click(PLACE, TOP));
    game.assert_block(PLACE, "candle");
}

#[test]
fn blocks_turn_to_the_player() {
    let mut game = Builder::new();
    for (yaw, facing) in [
        (0.0, "south"),
        (90.0, "west"),
        (180.0, "north"),
        (-90.0, "east"),
    ] {
        game.look(yaw, 0.0);
        assert!(game.place("oak_stairs", click(GROUND, TOP)));
        game.assert_block(PLACE, &format!("oak_stairs[facing={facing}]"));
        game.world.set(PLACE, "air");
    }
    game.look(0.0, 80.0);
    assert!(game.place("piston", click(GROUND, TOP)));
    game.assert_block(PLACE, "piston[facing=up]");
    game.world.set(PLACE, "air");
    // Signs have 16 directions.
    game.look(24.0, 0.0);
    assert!(game.place("oak_sign", click(GROUND, TOP)));
    game.assert_block(PLACE, "oak_sign[rotation=9]");
}

#[test]
fn torches_look_for_something_to_hold_on_to() {
    let mut game = Builder::new();
    let wall = BlockPos { x: 3, ..ABOVE };
    game.world.set(wall, "stone");
    assert!(game.place("torch", click(wall, WEST)));
    game.assert_block(ABOVE, "wall_torch[facing=west]");
    // Nothing holds it below a block, but there is a wall.
    game.world.set(ABOVE, "air");
    let ceiling = BlockPos { y: -58, ..ABOVE };
    game.world.set(ceiling, "stone");
    assert!(game.place("torch", click(ceiling, 0)));
    game.assert_block(ABOVE, "wall_torch[facing=west]");
    game.world.set(ABOVE, "air");
    game.world.set(wall, "air");
    assert!(!game.place("torch", click(ceiling, 0)));
    game.assert_block(ABOVE, "air");
}

#[test]
fn doors_need_room_for_both_halves() {
    let mut game = Builder::new();
    assert!(game.place("oak_door", click(GROUND, TOP)));
    game.assert_block(PLACE, "oak_door[half=lower,facing=south]");
    game.assert_block(ABOVE, "oak_door[half=upper,facing=south]");
    // Another one next to it opens to the other side.
    let left = BlockPos { x: 3, ..GROUND };
    assert!(game.place("oak_door", click(left, TOP)));
    let left = BlockPos { x: 3, ..PLACE };
    game.assert_block(left, "oak_door[half=lower,facing=south,hinge=left]");
    let right = BlockPos { x: 1, ..GROUND };
    assert!(game.place("oak_door", click(right, TOP)));
    let right = BlockPos { x: 1, ..PLACE };
    game.assert_block(right, "oak_door[half=lower,facing=south,hinge=right]");

    let mut game = Builder::new();
    game.world.set(ABOVE, "stone");
    assert!(!game.place("oak_door", click(GROUND, TOP)));
    game.assert_block(PLACE, "air");
}

#[test]
fn hinge_of_a_door_depends_on_the_click_and_the_walls() {
    // The player looks to the south, so the left side is in the east.
    let (east, west) = (BlockPos { x: 3, ..PLACE }, BlockPos { x: 1, ..PLACE });
    for (wall, x, hinge) in [
        (None, 0.8, "left"),
        (None, 0.2, "right"),
        (Some(east), 0.2, "left"),
        (Some(west), 0.8, "right"),
    ] {
        let mut game = Builder::new();
        if let Some(wall) = wall {
            game.world.set(wall, "stone");
        }
        let action = UseOn {
            cursor: Vec3::new(x, 1.0, 0.5),
            ..click(GROUND, TOP)
        };
        assert!(game.place("oak_door", action));
        game.assert_block(
            PLACE,
            &format!("oak_door[half=lower,facing=south,hinge={hinge}]"),
        );
    }
}

#[test]
fn beds_have_two_parts() {
    let mut game = Builder::new();
    assert!(game.place("red_bed", click(GROUND, TOP)));
    let head = BlockPos { z: 1, ..PLACE };
    game.assert_block(PLACE, "red_bed[part=foot,facing=south]");
    game.assert_block(head, "red_bed[part=head,facing=south]");
    game.world.game.tick();
    game.assert_block(head, "red_bed[part=head,facing=south]");
}

#[test]
fn water_stays_in_new_blocks() {
    let mut game = Builder::new();
    game.world.set(PLACE, "water");
    assert!(game.place("oak_slab", click(GROUND, TOP)));
    game.assert_block(PLACE, "oak_slab[waterlogged=true]");
    game.world.set(PLACE, "water[level=3]");
    assert!(game.place("oak_slab", click(GROUND, TOP)));
    game.assert_block(PLACE, "oak_slab");
    // Seagrass grows only in water.
    game.world.set(PLACE, "air");
    game.world.set(GROUND, "sand");
    assert!(!game.place("seagrass", click(GROUND, TOP)));
    game.world.set(PLACE, "water");
    assert!(game.place("seagrass", click(GROUND, TOP)));
    game.assert_block(PLACE, "seagrass");
}

#[test]
fn sugar_cane_grows_next_to_water() {
    let mut game = Builder::new();
    game.world.set(GROUND, "sand");
    assert!(!game.place("sugar_cane", click(GROUND, TOP)));
    game.world.set(GROUND.next(Direction::East), "water");
    assert!(game.place("sugar_cane", click(GROUND, TOP)));
    game.assert_block(PLACE, "sugar_cane");
}

#[test]
fn new_blocks_fit_to_their_neighbors() {
    let mut game = Builder::new();
    let next = BlockPos { x: 3, ..PLACE };
    game.world.set(next, "stone");
    assert!(game.place("oak_fence", click(GROUND, TOP)));
    game.assert_block(PLACE, "oak_fence[east=true]");
    game.world.set(PLACE, "air");
    assert!(game.place("cobblestone_wall", click(GROUND, TOP)));
    game.assert_block(PLACE, "cobblestone_wall[east=low]");
    game.world.set(PLACE, "air");
    game.world.set(next, "oak_stairs[facing=north]");
    game.look(-90.0, 0.0);
    assert!(game.place("oak_stairs", click(GROUND, TOP)));
    game.assert_block(PLACE, "oak_stairs[facing=east,shape=outer_left]");
}

#[test]
fn doors_open_by_hand() {
    let mut game = Builder::new();
    let mut other = game.world.enter(2);
    game.world.set(ABOVE, "oak_door[half=upper]");
    game.world.set(PLACE, "oak_door[half=lower]");
    game.click(click(ABOVE, NORTH));
    game.assert_block(PLACE, "oak_door[half=lower,open=true]");
    game.assert_block(ABOVE, "oak_door[half=upper,open=true]");
    // A stack in the hand does not matter.
    assert!(!game.place("stone", click(PLACE, NORTH)));
    game.assert_block(PLACE, "oak_door[half=lower]");
    game.client.receive();
    other.receive();
    let (_, closing) = state("oak_door").block_facts().open_sounds.expect("sounds");
    let has_heard = |client: &Client| {
        let sounds = client.received.iter().filter(|message| {
            matches!(message, Outgoing::Packet(packet) if packet[0] == SOUND
                && packet[1..3] == var_int(closing + 1)[..])
        });
        sounds.count()
    };
    assert_eq!((has_heard(&other), has_heard(&game.client)), (1, 0));

    // Who sneaks places something instead.
    game.sneak(true);
    assert!(game.place("stone", click(PLACE, NORTH)));
    game.assert_block(BlockPos { z: -1, ..PLACE }, "stone");
    game.assert_block(PLACE, "oak_door[half=lower]");
}

/// ID of `minecraft:sound`
const SOUND: u8 = 119;

fn var_int(value: u16) -> [u8; 2] {
    assert!((128..16384).contains(&value));
    [(value & 0x7F) as u8 | 0x80, (value >> 7) as u8]
}

#[test]
fn iron_doors_stay_closed_and_gates_open_away_from_the_player() {
    let mut game = Builder::new();
    game.world.set(ABOVE, "iron_door[half=upper]");
    game.world.set(PLACE, "iron_door[half=lower]");
    game.click(click(PLACE, NORTH));
    game.assert_block(PLACE, "iron_door[half=lower]");

    game.world.set(ABOVE, "air");
    game.world.set(PLACE, "oak_fence_gate[facing=north]");
    game.click(click(PLACE, NORTH));
    game.assert_block(PLACE, "oak_fence_gate[facing=south,open=true]");
    game.click(click(PLACE, NORTH));
    game.assert_block(PLACE, "oak_fence_gate[facing=south]");
    game.world.set(PLACE, "oak_trapdoor");
    game.click(click(PLACE, NORTH));
    game.assert_block(PLACE, "oak_trapdoor[open=true]");
}

#[test]
fn off_hand_places_blocks_as_well() {
    let mut game = Builder::new();
    let hand = game.world.player(1).inventory.hand_mut(true);
    *hand = Some(stack("dirt", 5));
    game.click(UseOn {
        is_off_hand: true,
        ..click(GROUND, TOP)
    });
    game.assert_block(PLACE, "dirt");
    let hand = game.world.player(1).inventory.hand(true);
    assert_eq!(hand.map(|stack| stack.count), Some(4));
}

#[test]
fn world_ends_at_its_highest_block() {
    let mut game = Builder::new();
    let top = BlockPos { x: 0, y: 319, z: 1 };
    game.world.set(top, "stone");
    let place = Vec3::new(0.5, 320.0, 0.5);
    game.world.player(1).position = PlayerPosition::new(
        place,
        Rotation {
            yaw: 0.0,
            pitch: 0.0,
        },
    );
    assert!(!game.place("dirt", click(top, TOP)));
    game.assert_block(top, "stone");
    assert!(game.place("dirt", click(top, 3)));
    game.assert_block(BlockPos { z: 2, ..top }, "dirt");
}

#[test]
fn client_gets_the_stack_again_after_a_refused_placement() {
    let mut game = Builder::new();
    game.world.hold(1, "stone", 2);
    game.world.game.tick();
    // The player stands there, but the client may have used up an item.
    let below = BlockPos { x: 0, ..GROUND };
    game.click(click(below, TOP));
    assert_eq!(game.world.held(1), Some(("stone", 2)));
    game.client.receive();
    let again = Clientbound::Slot {
        state: 3,
        slot: 36,
        stack: Some(stack("stone", 2).view()),
    };
    assert!(game.client.find(&again).is_some());
}

#[test]
fn others_see_who_places_and_opens() {
    let mut game = Builder::new();
    let mut other = game.world.enter(2);
    let mut swings = |world: &mut World, swing| {
        world.game.tick();
        other.receive();
        let packet = Clientbound::Swing { entity: 1, swing };
        let is_seen = other.find(&packet).is_some();
        other.received.clear();
        is_seen
    };
    assert!(game.place("stone", click(GROUND, TOP)));
    assert!(swings(&mut game.world, Swing::MainHand));
    // Nothing happens because the block is there already.
    assert!(!game.place("stone", click(GROUND, TOP)));
    assert!(!swings(&mut game.world, Swing::MainHand));

    game.client.send(Serverbound::SwapHands);
    game.click(UseOn {
        is_off_hand: true,
        ..click(PLACE, TOP)
    });
    game.assert_block(ABOVE, "stone");
    assert!(swings(&mut game.world, Swing::OffHand));

    let door = BlockPos { x: 3, y: -60, z: 2 };
    game.world.set(door, "oak_trapdoor");
    game.click(click(door, TOP));
    assert!(swings(&mut game.world, Swing::MainHand));
    game.client.receive();
    let own = Clientbound::Swing {
        entity: 1,
        swing: Swing::MainHand,
    };
    assert!(game.client.find(&own).is_none());
}
