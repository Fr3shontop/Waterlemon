use std::fs;

use waterlemon_common::TARGET_VERSION;
use waterlemon_nbt::{Compound, Tag};
use waterlemon_world::Unsaved;

use super::*;

const GROUND: f64 = -60.0;
const START: Vec3 = Vec3::new(0.5, GROUND, 0.5);

impl World {
    /// Stops the game and starts it again.
    fn restart(self, dir: &TempDir) -> Self {
        self.game.close().expect("a working disk");
        Self::open(dir.path())
    }

    /// Lets a player in, but does not wait for the chunks.
    fn arrive(&mut self, number: u128) -> Client {
        let mut client = self.knock(number);
        self.run(&mut client, |client| !client.received.is_empty());
        client
    }

    /// Lets time pass until no chunk is loaded.
    fn unload(&mut self) {
        self.ticks(240);
        assert!(self.game.world.chunks.map.is_empty());
    }
}

fn number(number: u128) -> Uuid {
    Uuid::from_u128(number)
}

fn text(text: &str) -> Tag {
    Tag::String(text.into())
}

/// Changes the files while no game runs.
fn write(dir: &Path, unsaved: Vec<Unsaved>) {
    let (storage, level) = Storage::open(dir, Generator::Flat).expect("a world");
    storage.close(unsaved, &level).expect("a working disk");
}

/// Reads the files while no game runs.
fn read<T>(
    dir: &TempDir,
    ask: impl Fn(&Storage) -> bool,
    get: impl Fn(&Storage) -> Option<T>,
) -> T {
    let (storage, level) = Storage::open(dir.path(), Generator::Flat).expect("a world");
    assert!(ask(&storage));
    let answer = (0..2000).find_map(|_| {
        sleep(Duration::from_millis(5));
        get(&storage)
    });
    storage.close(Vec::new(), &level).expect("a working disk");
    answer.expect("an answer")
}

fn read_player(dir: &TempDir, id: u128) -> Compound {
    let loaded = read(dir, |s| s.load_player(number(id)), Storage::loaded_player);
    loaded.data.expect("usable data").expect("a saved player")
}

fn read_entities(dir: &TempDir, pos: ChunkPos) -> Vec<Compound> {
    read(dir, |storage| storage.load(pos), Storage::loaded).entities
}

/// Makes everything about a player special that gets saved.
fn change(world: &mut World, id: i32) -> Compound {
    let player = world.player(id);
    let rotation = Rotation {
        yaw: 90.0,
        pitch: -12.5,
    };
    player.position = PlayerPosition::new(Vec3::new(40.5, GROUND, -7.25), rotation);
    player.position.resume_fall(2.5);
    player.game_mode = GameMode::Creative;
    player.is_flying = true;
    player.health.lose(13.0);
    player.inventory.select(4);
    *player.inventory.hand_mut(false) = Some(stack("stone", 5));
    let head = player.inventory.equipment_mut(5).expect("a slot");
    *head = Some(stack("iron_helmet", 1));
    player.to_nbt()
}

#[test]
fn players_continue_where_they_left() {
    let (mut world, dir) = World::new();
    let client = world.enter(1);
    let before = change(&mut world, 1);
    drop(client);
    world.game.tick();
    assert!(world.game.players.is_empty());

    let mut client = world.arrive(1);
    assert_eq!(world.player(2).to_nbt(), before);
    let position = Clientbound::PlayerPosition {
        teleport_id: 1,
        position: Vec3::new(40.5, GROUND, -7.25),
        rotation: Rotation {
            yaw: 90.0,
            pitch: -12.5,
        },
    };
    let abilities = Clientbound::Abilities {
        game_mode: GameMode::Creative,
        is_flying: true,
    };
    let center = Clientbound::ChunkCenter(ChunkPos { x: 2, z: -1 });
    let health = Clientbound::Health {
        health: 7.0,
        food: 20,
    };
    for packet in [
        &position,
        &abilities,
        &Clientbound::HeldSlot(4),
        &center,
        &health,
    ] {
        assert!(client.find(packet).is_some(), "{packet:?}");
    }
    // The chunks around that place are loaded and not those at the spawn point.
    client.speed = Some(64.0);
    client.send(Serverbound::ChunkBatchReceived {
        chunks_per_tick: 64.0,
    });
    world.run(&mut client, |client| client.chunks().len() == VISIBLE);

    let mut world = world.restart(&dir);
    let _client = world.arrive(1);
    let mut after = world.player(1).to_nbt();
    // A bit of the health may have come back.
    let Some(Tag::Float(health)) = after.insert("Health".into(), Tag::Float(7.0)) else {
        panic!("no health");
    };
    assert!((7.0..12.0).contains(&health), "{health}");
    assert_eq!(after, before);
}

#[test]
fn players_are_saved_from_time_to_time() {
    let (mut world, dir) = World::new();
    let mut client = world.enter(1);
    world.hold(1, "stone", 7);
    for _ in 0..=SAVE_INTERVAL {
        world.game.tick();
        client.receive();
    }
    // Not closed, like after a crash.
    drop(world);
    let mut world = World::open(dir.path());
    let _client = world.arrive(1);
    assert_eq!(world.held(1), Some(("stone", 7)));
}

#[test]
fn another_session_continues_the_one_before() {
    let (mut world, _dir) = World::new();
    let mut older = world.enter(1);
    let before = change(&mut world, 1);
    let _newer = world.arrive(1);
    older.receive();
    assert_eq!(older.reason_to_leave(), Some(DUPLICATE_LOGIN));
    assert_eq!(world.game.players.len(), 1);
    assert_eq!(world.player(2).to_nbt(), before);
}

#[test]
fn only_the_last_of_several_new_sessions_counts() {
    for ticks in 0..6 {
        let (mut world, _dir) = World::new();
        let mut older = world.knock(1);
        world.ticks(ticks);
        let _newer = world.arrive(1);
        older.receive();
        assert_eq!(older.reason_to_leave(), Some(DUPLICATE_LOGIN));
        world.ticks(50);
        assert_eq!(world.game.players.len(), 1);
    }
}

#[test]
fn values_that_the_server_does_not_know_are_kept() {
    let dir = tempfile::tempdir().expect("a writable directory");
    let item = |id: &str, more: &[(&str, Tag)]| {
        let mut item = Compound::from([("id".into(), text(id)), ("count".into(), Tag::Int(3))]);
        item.extend(
            more.iter()
                .map(|(name, value)| ((*name).into(), value.clone())),
        );
        Tag::Compound(item)
    };
    let wand = item("mod:wand", &[("Slot", Tag::Byte(0))]);
    let stone = item("minecraft:stone", &[("Slot", Tag::Byte(1))]);
    let hat = item("mod:hat", &[]);
    let saved = Compound::from([
        ("DataVersion".into(), Tag::Int(TARGET_VERSION.data_version)),
        ("XpLevel".into(), Tag::Int(30)),
        (
            "Inventory".into(),
            Tag::List(vec![wand.clone(), stone.clone()]),
        ),
        (
            "equipment".into(),
            Tag::Compound(Compound::from([("head".into(), hat.clone())])),
        ),
    ]);
    write(dir.path(), vec![Unsaved::Player(number(1), saved)]);

    let mut world = World::open(dir.path());
    let _client = world.arrive(1);
    let inventory = &mut world.player(1).inventory;
    assert_eq!(inventory.hand(false), None);
    inventory.select(1);
    assert_eq!(world.held(1), Some(("stone", 3)));
    world.game.close().expect("a working disk");
    let after = read_player(&dir, 1);
    assert_eq!(after["XpLevel"], Tag::Int(30));
    assert_eq!(after["Inventory"], Tag::List(vec![wand, stone]));
    let equipment = Compound::from([("head".into(), hat)]);
    assert_eq!(after["equipment"], Tag::Compound(equipment));
}

#[test]
fn players_with_unusable_data_stay_outside() {
    let dir = tempfile::tempdir().expect("a writable directory");
    let saved = Compound::from([("DataVersion".into(), Tag::Int(4000))]);
    write(dir.path(), vec![Unsaved::Player(number(1), saved)]);
    let path = dir.path().join(format!("players/data/{}.dat", number(1)));
    let before = fs::read(&path).expect("a file");

    let mut world = World::open(dir.path());
    let mut client = world.arrive(1);
    client.receive();
    assert_eq!(client.reason_to_leave(), Some(INVALID_DATA));
    assert!(world.game.players.is_empty());
    let _other = world.arrive(2);
    world.game.close().expect("a working disk");
    assert_eq!(fs::read(&path).expect("a file"), before);
}

#[test]
fn players_without_a_usable_place_start_at_the_spawn_point() {
    let place = |x: f64| Tag::List([x, GROUND, 0.5].map(Tag::Double).into());
    let turn = |yaw: f32| Tag::List([yaw, 0.0].map(Tag::Float).into());
    for (name, value) in [
        ("Pos", place(f64::NAN)),
        ("Pos", place(4.0e7)),
        ("Pos", Tag::List(vec![Tag::Double(1.0)])),
        ("Rotation", turn(f32::INFINITY)),
        ("Dimension", text("minecraft:the_nether")),
    ] {
        let dir = tempfile::tempdir().expect("a writable directory");
        let mut saved = Compound::from([
            ("DataVersion".into(), Tag::Int(TARGET_VERSION.data_version)),
            ("Dimension".into(), text("minecraft:overworld")),
            ("Pos".into(), place(20.5)),
            ("Rotation".into(), turn(45.0)),
            ("SelectedItemSlot".into(), Tag::Int(3)),
        ]);
        let case = format!("{name} {value:?}");
        let is_wrong = saved.insert(name.into(), value);
        assert!(is_wrong.is_some());
        write(dir.path(), vec![Unsaved::Player(number(1), saved)]);
        let mut world = World::open(dir.path());
        let _client = world.arrive(1);
        assert_eq!(world.player(1).position.position(), START, "{case}");
        // The rest is not lost.
        assert_eq!(world.player(1).inventory.selected(), 3);
    }
}

#[test]
fn place_that_cannot_be_loaded_is_replaced_by_the_spawn_point() {
    let (mut world, dir) = World::new();
    let client = world.enter(1);
    let far = Vec3::new(1000.5, GROUND, 0.5);
    world.player(1).position = PlayerPosition::new(far, Rotation::default());
    drop(client);
    let mut world = world.restart(&dir);
    // A directory in place of the region file
    let regions = dir.path().join("dimensions/minecraft/overworld/region");
    fs::create_dir(regions.join("r.1.0.mca")).expect("a writable directory");
    let _client = world.arrive(1);
    assert_eq!(world.player(1).position.position(), START);
}

#[test]
fn dead_players_stay_dead_until_they_want_a_new_life() {
    let (mut world, dir) = World::new();
    let client = world.enter(1);
    world.player(1).health.lose(20.0);
    drop(client);
    let mut world = world.restart(&dir);
    let mut client = world.arrive(1);
    // Shows the death screen.
    let health = Clientbound::Health {
        health: 0.0,
        food: 20,
    };
    assert!(client.find(&health).is_some());
    // Nobody sees the body any more.
    assert!(world.player(1).health.is_gone());
    client.send(Serverbound::Respawn);
    world.run(&mut client, |client| {
        client
            .find(&Clientbound::Health {
                health: 20.0,
                food: 20,
            })
            .is_some()
    });
    assert!(!world.player(1).health.is_gone());
}

#[test]
fn items_on_the_ground_come_back_with_their_chunks() {
    let (mut world, dir) = World::new();
    let client = world.enter(1);
    let item = world.drop_item("stone", 5, Vec3::new(7.5, GROUND, 0.5), Vec3::ZERO);
    world.ticks(50);
    let before = world.game.world.entities[&item].clone();
    drop(client);
    world.unload();
    assert!(world.game.world.entities.is_empty());

    let is_same = |world: &World| {
        let entities: Vec<_> = world.game.world.entities.values().collect();
        let [after] = entities[..] else {
            panic!("{entities:?}");
        };
        assert!(after.age > before.age, "{}", after.age);
        // Items at rest gather some gravity between two checks of the ground.
        assert_eq!((after.motion.x, after.motion.z), (0.0, 0.0));
        let after = Entity {
            age: before.age,
            motion: before.motion,
            ..after.clone()
        };
        assert_eq!(after, before);
    };
    let _client = world.join(2);
    is_same(&world);
    let mut world = world.restart(&dir);
    let _client = world.join(2);
    is_same(&world);
}

#[test]
fn entities_are_saved_from_time_to_time_and_only_where_they_are() {
    let (mut world, dir) = World::new();
    let _client = world.enter(1);
    let taken = world.drop_item("dirt", 1, Vec3::new(7.5, GROUND, 9.5), Vec3::ZERO);
    let moved = world.drop_item("stone", 5, Vec3::new(8.5, GROUND, 0.5), Vec3::ZERO);
    let time = world.game.world.ticks;
    world.ticks((SAVE_INTERVAL - time % SAVE_INTERVAL) as usize);
    let entities = &mut world.game.world.entities;
    entities.remove(&taken).expect("an item");
    let item = entities.get_mut(&moved).expect("an item");
    item.position.x += 16.0;
    world.ticks(SAVE_INTERVAL as usize);
    // Not closed, like after a crash.
    drop(world);
    World::open(dir.path())
        .game
        .close()
        .expect("a working disk");

    assert_eq!(read_entities(&dir, HERE), []);
    let entities = read_entities(&dir, ChunkPos { x: 1, z: 0 });
    let [entity] = &entities[..] else {
        panic!("{entities:?}");
    };
    assert_eq!(entity["id"], text("minecraft:item"));
}

#[test]
fn unknown_entities_stay_as_they_are() {
    let dir = tempfile::tempdir().expect("a writable directory");
    let place = Tag::List([1.5, GROUND, 2.5].map(Tag::Double).into());
    let entity =
        |id: &str| Compound::from([("id".into(), text(id)), ("Pos".into(), place.clone())]);
    let mut foreign = entity("minecraft:item");
    let item = Compound::from([("id".into(), text("mod:wand"))]);
    foreign.insert("Item".into(), Tag::Compound(item));
    let unknown = [entity("minecraft:cow"), foreign];
    write(
        dir.path(),
        vec![Unsaved::Entities(HERE, unknown.clone().into())],
    );
    let path = dir
        .path()
        .join("dimensions/minecraft/overworld/entities/r.0.0.mca");
    let before = fs::read(&path).expect("a file");

    let mut world = World::open(dir.path());
    let client = world.join(1);
    assert!(world.game.world.entities.is_empty());
    world.game.save();
    drop(client);
    world.unload();
    // Nothing is written as long as nothing else is there.
    let mut world = world.restart(&dir);
    assert_eq!(fs::read(&path).expect("a file"), before);

    let _client = world.join(1);
    world.drop_item("stone", 5, Vec3::new(9.5, GROUND, 9.5), Vec3::ZERO);
    world.game.close().expect("a working disk");
    let after = read_entities(&dir, HERE);
    assert_eq!(after.len(), 3);
    assert_eq!(after[..2], unknown);
}

#[test]
fn copies_of_an_entity_are_left_out() {
    let (mut world, dir) = World::new();
    let _client = world.enter(1);
    let item = world.drop_item("stone", 5, Vec3::new(8.5, GROUND, 0.5), Vec3::ZERO);
    let mut copy = world.game.world.entities[&item].clone();
    copy.position.x += 16.0;
    world.game.world.spawn(copy);
    let mut world = world.restart(&dir);
    let _client = world.join(2);
    assert_eq!(world.items(), [("stone", 5)]);
}
