use std::fs;

use waterlemon_commands::CommandError;
use waterlemon_nbt::Tag;
use waterlemon_protocol::play::EntityData;

use super::super::chat::{ILLEGAL_CHARACTERS, SPAM};
use super::super::commands::{MAX_COMMAND_LENGTH, MAX_KNOWN, all_commands, english};
use super::*;
use crate::movement::MAX_HORIZONTAL;

const SUGGESTIONS: u8 = 15;
const COMMANDS: u8 = 16;
const PLAYER_POSITION: u8 = 73;
const MESSAGE: u8 = 124;

/// The new messages, as a client in English shows them.
fn shown(client: &mut Client) -> Vec<String> {
    let old = client.received.len();
    client.receive();
    let texts = client.received[old..].iter().filter_map(|message| {
        let Outgoing::Packet(packet) = message else {
            return None;
        };
        let (id, mut text) = packet.split_first()?;
        let text = (*id == MESSAGE).then(|| Tag::read(&mut text, 100_000).expect("valid NBT"))?;
        Some(plain(&text.expect("a text")))
    });
    texts.collect()
}

/// Reads a text component of a packet.
fn plain(text: &Tag) -> String {
    use Tag::{Compound, List, String as Text};

    let fields = match text {
        Text(text) => return text.clone(),
        Compound(fields) => fields,
        other => panic!("not a text: {other:?}"),
    };
    let list = |name: &str| match fields.get(name) {
        Some(List(texts)) => texts.iter().map(plain).collect(),
        _ => Vec::new(),
    };
    let own = match (fields.get("text"), fields.get("translate")) {
        (Some(Text(text)), _) => text.clone(),
        (_, Some(Text(key))) => {
            let arguments = list("with");
            let mut text = english(key)
                .unwrap_or_else(|| panic!("no text for {key}"))
                .into_owned();
            for (index, argument) in arguments.iter().enumerate() {
                text = text.replace(&format!("{{{index}}}"), argument);
            }
            text
        }
        _ => panic!("no text: {fields:?}"),
    };
    own + &list("extra").concat()
}

/// What the game has told the administrator since the last time.
fn answers() -> Vec<String> {
    let log = take_log();
    let lines = log.lines().filter_map(|line| {
        let line = line
            .trim_start()
            .strip_prefix("INFO waterlemon_gameplay::game::")?;
        line.split_once(": ").map(|(_, message)| message.into())
    });
    lines.collect()
}

impl World {
    /// Runs a command in the console and returns what it answers.
    fn console(&mut self, command: &str) -> Vec<String> {
        take_log();
        self.console.try_send(command.into()).expect("room");
        self.game.tick();
        answers()
    }

    /// Runs a command of a player and returns the new messages.
    fn command(&mut self, client: &mut Client, command: &str) -> Vec<String> {
        client.receive();
        client.received.clear();
        client.send(Serverbound::ChatCommand(command.into()));
        self.game.tick();
        // Commands can be tried in any number here.
        self.forget_messages();
        shown(client)
    }

    /// Stops the game properly.
    fn close(self) {
        self.game.close().expect("a working disk");
    }

    fn forget_messages(&mut self) {
        for player in self.game.players.values_mut() {
            player.messages = Default::default();
        }
    }

    fn op(&mut self, name: &str) {
        let answer = self.console(&format!("op {name}"));
        assert_eq!(answer, [format!("{name} has the role admin now")]);
    }

    fn position(&self, id: i32) -> Vec3 {
        self.game.players[&id].position.position()
    }
}

impl Client {
    fn count_teleports(&self) -> usize {
        let is_teleport = |message: &&Outgoing| matches!(message, Outgoing::Packet(packet) if packet[0] == PLAYER_POSITION);
        self.received.iter().filter(is_teleport).count()
    }
}

fn assert_near(position: Vec3, x: f64, y: f64, z: f64) {
    let distance = (position - Vec3::new(x, y, z)).length_squared();
    assert!(distance < 1e-9, "{position:?}");
}

#[test]
fn players_may_only_do_what_is_allowed() {
    let (mut world, dir) = World::new();
    let [mut player, mut other] = [1, 2].map(|number| world.enter(number));
    let commands = [
        "ban Player_2",
        "banlist",
        "deop Player_2",
        "gamemode creative",
        "gamemode creative Player_2",
        "give Player_1 stone",
        "kick Player_2",
        "kill",
        "kill Player_2",
        "op Player_1",
        "pardon Player_2",
        "role add Player_1 admin",
        "role list",
        "save-all",
        "say hello",
        "seed",
        "setworldspawn",
        "stop",
        "teleport 1 2 3",
        "tick query",
        "time set 5",
        "tp Player_2",
        "nonsense",
    ];
    let before = world.game.world.level.clone();
    for command in commands {
        let answer = world.command(&mut player, command);
        assert_eq!(answer.len(), 2, "{command}: {answer:?}");
        assert_eq!(
            answer[0], "There is no such command, or something is missing:",
            "{command}"
        );
        let rest: String = command.into();
        assert_eq!(answer[1], format!("{rest}<--[HERE]"));
        assert_eq!(shown(&mut other), [""; 0], "{command}");
    }
    let after = &world.game.world.level;
    assert_eq!(after.spawn, before.spawn);
    assert_eq!(after.day_time - before.day_time, commands.len() as i64);
    assert_eq!(world.game.players.len(), 2);
    assert_eq!(world.game.players[&1].game_mode, GameMode::Survival);
    assert!(!dir.path().join("players.toml").exists());

    // Nobody can mention everybody.
    let answer = world.command(&mut player, "msg @a spam");
    assert_eq!(answer[0], "You may not use selectors");
    assert_eq!(shown(&mut other), [""; 0]);
    // This is not seen as a hint that the command exists.
    let known = world.command(&mut player, "stop");
    let unknown = world.command(&mut player, "stap");
    assert_eq!(known[0], unknown[0]);
}

/// Every command that exists needs a permission of its own.
#[test]
fn one_permission_allows_one_command() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let mut world = World::with_roles(
        dir.path(),
        "default = ['server.join', 'command.seed']\nhelper = ['command.time']",
    );
    let mut client = world.enter(1);
    assert_eq!(world.command(&mut client, "seed"), ["Seed: [0]"]);
    assert_eq!(
        world.command(&mut client, "help"),
        [
            "There is no such command, or something is missing:",
            "help<--[HERE]"
        ]
    );
    let answer = world.command(&mut client, "time set 5");
    assert_eq!(
        answer[0],
        "There is no such command, or something is missing:"
    );

    let answer = world.console("role add Player_1 helper");
    assert_eq!(answer, ["Player_1 has the role helper now"]);
    let answer = world.command(&mut client, "time set 5");
    assert_eq!(answer, ["minecraft:overworld is at 5 ticks now"]);
    let answer = world.command(&mut client, "time query gametime");
    assert!(answer[0].starts_with("The world is "), "{answer:?}");

    let answer = world.console("role remove Player_1 helper");
    assert_eq!(answer, ["Player_1 no longer has the role helper"]);
    let answer = world.command(&mut client, "time set 5");
    assert_eq!(
        answer[0],
        "There is no such command, or something is missing:"
    );
}

/// A typing error would otherwise be noticed only when somebody needs it.
#[test]
fn permissions_that_do_not_exist_are_reported() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    take_log();
    let roles = "helper = ['command.time', 'server.*', 'command.tme', 'comand.*', '*']";
    World::with_roles(dir.path(), roles);
    let log = take_log();
    let warnings = log
        .lines()
        .filter(|line| line.contains("no such permission"));
    let warnings: Vec<_> = warnings.collect();
    assert_eq!(warnings.len(), 2, "{log}");
    assert!(warnings.iter().all(|line| line.contains("helper")));
    assert!(log.contains("command.tme") && log.contains("comand.*"));
}

#[test]
fn clients_know_what_their_player_may_use() {
    let (mut world, _dir) = World::new();
    let mut clients = [1, 2].map(|number| world.join(number));
    let level = |client: &Client, id: i32, level: u8| {
        let packet = Clientbound::PermissionLevel { player: id, level };
        client.find(&packet).is_some()
    };
    for (client, id) in clients.iter().zip([1, 2]) {
        assert!(level(client, id, 0));
        assert!(client.has_packet(COMMANDS));
    }
    let size = |client: &Client| {
        let packets = client.received.iter().rev();
        let mut commands = packets.filter_map(|message| match message {
            Outgoing::Packet(packet) if packet[0] == COMMANDS => Some(packet.len()),
            _ => None,
        });
        commands.next().expect("the commands")
    };
    let few = size(&clients[0]);
    clients
        .iter_mut()
        .for_each(|client| client.received.clear());
    world.op("Player_1");
    clients.iter_mut().for_each(|client| {
        client.receive();
    });
    assert!(level(&clients[0], 1, 2));
    assert!(size(&clients[0]) > 4 * few);
    // The client forgets it when its player respawns.
    world.console("kill Player_1");
    clients[0].receive();
    clients[0].received.clear();
    clients[0].send(Serverbound::Respawn);
    world.ticks(3);
    clients[0].receive();
    assert!(level(&clients[0], 1, 2));
    // The other player sees nothing of it.
    assert!(!clients[1].has_packet(COMMANDS));

    clients[0].received.clear();
    world.console("deop Player_1");
    clients[0].receive();
    assert!(level(&clients[0], 1, 0));
    assert_eq!(size(&clients[0]), few);
}

#[test]
fn mistakes_are_shown_with_their_place() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    world.op("Player_1");
    client.receive();
    client.received.clear();
    client.send(Serverbound::ChatCommand("time set 1000 now".into()));
    world.game.tick();
    client.receive();
    let red = Text::translate("command.unknown.argument", []).color("red");
    assert!(client.find(&Clientbound::Message(&red)).is_some());
    let input = "time set 1000 now";
    let error = CommandError {
        message: red,
        position: 14,
    };
    let place = error.place(input);
    assert!(client.find(&Clientbound::Message(&place)).is_some());

    assert_eq!(
        world.console("time set 1000 now"),
        ["This argument is wrong:", "... set 1000 now<--[HERE]"]
    );
    // A slash is not needed, but many type it.
    assert_eq!(
        world.console("/time set 7"),
        ["minecraft:overworld is at 7 ticks now"]
    );
    assert_eq!(world.console(""), [""; 0]);
    assert_eq!(world.console("   "), [""; 0]);
    assert_eq!(
        world.console("help x")[0],
        "There is no such command, or you may not use it"
    );
    let long = "x".repeat(MAX_COMMAND_LENGTH + 1);
    assert_eq!(world.console(&long), ["The command is too long"]);
}

#[test]
fn help_shows_the_own_commands() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    assert_eq!(
        world.command(&mut client, "help"),
        [
            "/help [<command>]",
            "/list [uuids]",
            "/msg <targets> <message>",
            "/tell <targets> <message>",
            "/w <targets> <message>",
        ]
    );
    assert_eq!(world.command(&mut client, "help list"), ["/list [uuids]"]);
    // Only the first word counts.
    assert_eq!(world.command(&mut client, "help list x"), ["/list [uuids]"]);
    let answer = world.command(&mut client, "help stop");
    assert_eq!(answer, ["There is no such command, or you may not use it"]);
    let all = world.console("help");
    assert!(all.len() > 20, "{all:?}");
    assert!(all.contains(&"/stop".into()));
}

#[test]
fn everybody_can_see_who_is_online() {
    let (mut world, _dir) = World::new();
    assert_eq!(world.console("list"), ["0 of 20 players are online: "]);
    let mut clients = [1, 2].map(|number| world.enter(number));
    let expected = ["2 of 20 players are online: Player_1, Player_2"];
    assert_eq!(world.console("list"), expected);
    assert_eq!(world.command(&mut clients[1], "list"), expected);
    let id = world.game.players[&1].profile.id;
    let answer = world.command(&mut clients[1], "list uuids");
    assert!(
        answer[0].contains(&format!("Player_1 ({id})")),
        "{answer:?}"
    );
}

#[test]
fn messages_reach_only_their_receivers() {
    let (mut world, _dir) = World::new();
    let mut clients = [1, 2, 3].map(|number| world.enter(number));
    clients.iter_mut().for_each(|client| {
        client.receive();
        client.received.clear();
    });
    take_log();
    for command in ["msg", "tell", "w"] {
        let answer = world.command(&mut clients[0], &format!("{command} player_2 a  secret"));
        assert_eq!(answer, ["To Player_2: a  secret"]);
        assert_eq!(shown(&mut clients[1]), ["From Player_1: a  secret"]);
        assert_eq!(shown(&mut clients[2]), [""; 0]);
        assert_eq!(take_log(), "");
    }
    let answer = world.command(&mut clients[0], "msg Player_4 hello");
    assert_eq!(answer, ["There is no such player"]);
    // Clients draw some characters instead of showing them.
    let answer = world.command(&mut clients[0], "msg Player_2 \u{a7}ka");
    assert_eq!(answer, [""; 0]);
    assert!(clients[0].had_to_leave(ILLEGAL_CHARACTERS));

    assert_eq!(
        world.console("msg @a hello"),
        ["To Player_2: hello", "To Player_3: hello"]
    );
    assert_eq!(
        shown(&mut clients[2]),
        ["Player_1 left", "From Server: hello"]
    );
    assert_eq!(world.console("say to all"), ["[Server] to all"]);
    assert_eq!(shown(&mut clients[2]), ["[Server] to all"]);
    assert_eq!(
        world.console("say a\u{a7}b"),
        ["Some characters are not allowed"]
    );
}

#[test]
fn many_commands_are_spam() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    for _ in 0..10 {
        client.send(Serverbound::ChatCommand("list".into()));
    }
    world.game.tick();
    client.receive();
    assert!(client.had_to_leave(SPAM));
}

#[test]
fn others_with_the_permission_see_what_was_changed() {
    let (mut world, _dir) = World::new();
    let mut clients = [1, 2, 3].map(|number| world.enter(number));
    world.op("Player_1");
    world.op("Player_2");
    clients.iter_mut().for_each(|client| {
        shown(client);
        client.received.clear();
    });
    take_log();
    let answer = world.command(&mut clients[0], "time set 9");
    assert_eq!(answer, ["minecraft:overworld is at 9 ticks now"]);
    let expected = "[Player_1: minecraft:overworld is at 9 ticks now]";
    let log = take_log();
    assert!(log.contains(expected), "{log}");
    assert_eq!(shown(&mut clients[1]), [expected]);
    assert_eq!(shown(&mut clients[2]), [""; 0]);

    // Questions are not interesting for others.
    world.command(&mut clients[0], "time query time");
    assert_eq!(shown(&mut clients[1]), [""; 0]);
    world.console("time set 10");
    let expected = "[Server: minecraft:overworld is at 10 ticks now]";
    assert_eq!(shown(&mut clients[1]), [expected]);
}

#[test]
fn game_modes_change_for_everybody() {
    let (mut world, _dir) = World::new();
    let mut clients = [1, 2].map(|number| world.enter(number));
    world.op("Player_1");
    clients.iter_mut().for_each(|client| {
        shown(client);
        client.received.clear();
    });
    let answer = world.command(&mut clients[0], "gamemode creative");
    assert_eq!(answer, ["Your game mode is Creative now"]);
    let id = world.game.players[&1].profile.id;
    assert_eq!(world.game.players[&1].game_mode, GameMode::Creative);
    assert!(
        clients[0]
            .find(&Clientbound::ChangeGameMode(GameMode::Creative))
            .is_some()
    );
    let abilities = Clientbound::Abilities {
        game_mode: GameMode::Creative,
        is_flying: false,
    };
    assert!(clients[0].find(&abilities).is_some());
    shown(&mut clients[1]);
    for client in &clients {
        let changed = Clientbound::PlayerGameMode {
            player: id,
            game_mode: GameMode::Creative,
        };
        assert!(client.find(&changed).is_some());
    }

    // It is the case already.
    assert_eq!(world.command(&mut clients[0], "gamemode creative"), [""; 0]);
    let answer = world.command(&mut clients[0], "gamemode spectator @a");
    assert_eq!(
        answer,
        [
            "Your game mode is Spectator now",
            "The game mode of Player_2 is Spectator now"
        ]
    );
    assert_eq!(
        shown(&mut clients[1]),
        ["Your game mode changed to Spectator"]
    );
    assert!(world.game.players[&2].is_flying);
    world.console("gamemode survival Player_2");
    assert!(!world.game.players[&2].is_flying);
    assert_eq!(
        world.console("gamemode creative"),
        ["Only a player can do this"]
    );
}

/// The client has a key for it.
#[test]
fn the_key_for_the_game_mode_needs_the_permission() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    client.send(Serverbound::ChangeGameMode(GameMode::Creative));
    world.game.tick();
    assert_eq!(world.game.players[&1].game_mode, GameMode::Survival);
    world.op("Player_1");
    shown(&mut client);
    client.received.clear();
    client.send(Serverbound::ChangeGameMode(GameMode::Creative));
    world.game.tick();
    assert_eq!(world.game.players[&1].game_mode, GameMode::Creative);
    assert_eq!(shown(&mut client), ["Your game mode is Creative now"]);
}

#[test]
fn spectators_stop_what_they_did() {
    let (mut world, _dir) = World::new();
    let client = world.enter(1);
    let block = BlockPos { x: 1, y: -61, z: 0 };
    client.send(Serverbound::Dig {
        action: DigAction::Start,
        block,
        sequence: 1,
    });
    world.game.tick();
    assert!(world.game.players[&1].digging.is_some());
    world.console("gamemode spectator Player_1");
    assert!(world.game.players[&1].digging.is_none());
}

#[test]
fn players_can_be_teleported() {
    let (mut world, _dir) = World::new();
    let mut clients = [1, 2, 3].map(|number| world.enter(number));
    world.op("Player_1");
    let answer = world.command(&mut clients[0], "tp 5 -50 5.25");
    assert_eq!(
        answer,
        ["Player_1 is at 5.500000, -50.000000, 5.250000 now"]
    );
    assert_near(world.position(1), 5.5, -50.0, 5.25);
    assert_eq!(clients[0].count_teleports(), 1);

    let answer = world.command(&mut clients[0], "teleport @s ~ ~2 ~ 90 ~-10");
    assert_eq!(
        answer,
        ["Player_1 is at 5.500000, -48.000000, 5.250000 now"]
    );
    assert_near(world.position(1), 5.5, -48.0, 5.25);
    let view = world.game.players[&1].position.rotation();
    assert_eq!((view.yaw, view.pitch), (90.0, -10.0));

    assert_eq!(
        world.console("tp Player_2 Player_1"),
        ["Player_2 is at Player_1 now"]
    );
    assert_near(world.position(2), 5.5, -48.0, 5.25);
    assert_eq!(world.game.players[&2].position.rotation(), view);
    assert_eq!(
        world.console("tp @a 0 -60 0"),
        ["3 players are at 0.500000, -60.000000, 0.500000 now"]
    );
    assert_eq!(
        world.command(&mut clients[0], "tp Player_3")[0],
        "Player_1 is at Player_3 now"
    );
    // Not from where the console is.
    assert_eq!(world.console("tp 1 2 3"), ["Only a player can do this"]);
    assert_eq!(
        world.console("tp Player_4 1 2 3"),
        ["There is no such player"]
    );

    for (command, answer) in [
        ("tp @s 30000001 0 0", "This place is too far away"),
        ("tp @s 0 20000001 0", "This place is too far away"),
        (
            &format!("tp @s {} 0 0", "9".repeat(400)),
            "This place is too far away",
        ),
    ] {
        let before = world.position(1);
        assert_eq!(world.command(&mut clients[0], command)[0], answer);
        assert_eq!(world.position(1), before);
    }
}

/// The chunks there must be loaded first, and nobody falls in the meantime.
#[test]
fn a_far_teleport_works_like_a_near_one() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    client.speed = Some(64.0);
    world.console("tp Player_1 5000 -60 -5000");
    assert_near(world.position(1), 5000.5, -60.0, -4999.5);
    let chunk = ChunkPos { x: 312, z: -313 };
    world.run(&mut client, |client| client.chunks().contains(&chunk));
    // It is sent only once, although the chunks were not there at first.
    assert_eq!(client.count_teleports(), 1);
    client.accept_teleport(2, Vec3::new(5000.5, -60.0, -4999.5));
    client.walk_to(5001.0, -4999.5);
    world.ticks(2);
    assert_near(world.position(1), 5001.0, -60.0, -4999.5);
    let player = &world.game.players[&1];
    assert!((player.health.points() - 20.0).abs() < 1e-6);
}

#[test]
fn a_teleport_ends_a_fall() {
    let (mut world, _dir) = World::new();
    let client = world.enter(1);
    let fall = |y: f64| {
        client.send(Serverbound::Move(Movement {
            position: Some(Vec3::new(0.5, y, 0.5)),
            rotation: None,
        }));
    };
    (0..9).for_each(|step| fall(-60.0 + f64::from(step)));
    world.game.tick();
    world.console("tp Player_1 0 -60 0");
    client.accept_teleport(2, Vec3::new(0.5, -60.0, 0.5));
    world.ticks(3);
    let player = &world.game.players[&1];
    assert!((player.health.points() - 20.0).abs() < 1e-6);
}

#[test]
fn selectors_find_the_right_players() {
    let (mut world, _dir) = World::new();
    let mut clients = [1, 2, 3].map(|number| world.enter(number));
    world.op("Player_1");
    world.console("tp Player_2 3 -60 0");
    world.console("tp Player_3 9 -60 0");
    let mut names = |selector: &str| {
        let answer = world.command(&mut clients[0], &format!("gamemode survival {selector}"));
        let _ = answer;
        let answer = world.command(&mut clients[0], &format!("gamemode adventure {selector}"));
        world.console("gamemode survival @a");
        answer
    };
    let own = "Your game mode is Adventure now";
    let other = |number: u32| format!("The game mode of Player_{number} is Adventure now");
    assert_eq!(names("@s"), [own]);
    assert_eq!(names("@p"), [own]);
    assert_eq!(names("@a"), [own.into(), other(2), other(3)]);
    assert_eq!(names("PLAYER_3"), [other(3)]);
    let id = world.game.players[&2].profile.id;
    let mut names = |world: &mut World, selector: &str| {
        let answer = world.command(&mut clients[0], &format!("kill {selector}"));
        answer.last().cloned().expect("an answer")
    };
    assert_eq!(names(&mut world, &id.to_string()), "Player_2 died");
    // Dead players are not a target of these.
    assert_eq!(names(&mut world, "@n"), "Player_1 died");
    assert_eq!(names(&mut world, "@r"), "Player_3 died");
    assert_eq!(names(&mut world, "@r"), "Nobody was found");
    assert_eq!(names(&mut world, "@e"), "Nobody was found");
    assert_eq!(world.console("kill @s"), ["Nobody was found"]);
}

/// From the console, the nearest one is that at the spawn point.
#[test]
fn entities_can_be_killed() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    world.op("Player_1");
    assert_eq!(
        world.command(&mut client, "kill"),
        ["Player_1 was killed by a command", "Player_1 died"]
    );
    assert!(world.game.players[&1].health.is_dead());
    // Only once, also when another hit would hurt again.
    world.ticks(11);
    assert_eq!(world.command(&mut client, "kill"), ["Player_1 died"]);
    client.send(Serverbound::Respawn);
    world.ticks(3);

    // Nothing can protect from it.
    world.console("gamemode creative Player_1");
    world.console("give Player_1 stone 5");
    let death = ["Player_1 was killed by a command", "Player_1 died"];
    assert_eq!(world.console("kill Player_1"), death);
    assert!(world.game.players[&1].health.is_dead());
    assert!(!world.items().is_empty());
    assert_eq!(world.console("kill @e"), ["Stone died"]);
    assert_eq!(world.items(), []);
    for (name, x) in [("stone", 0.0), ("dirt", 5.0)] {
        world.drop_item(name, 1, Vec3::new(x, -60.0, 0.0), Vec3::ZERO);
    }
    assert_eq!(world.console("kill @n"), ["Stone died"]);
    world.drop_item("stone", 1, Vec3::new(-5.0, -60.0, 0.0), Vec3::ZERO);
    assert_eq!(world.console("kill @e"), ["2 entities died"]);
    assert_eq!(world.items(), []);
    assert_eq!(world.console("kill"), ["Only a player can do this"]);
}

#[test]
fn items_can_be_given() {
    let (mut world, _dir) = World::new();
    let mut clients = [1, 2].map(|number| world.enter(number));
    world.op("Player_1");
    assert_eq!(
        world.command(&mut clients[0], "give @s stone"),
        ["Player_1 got 1 [Stone]"]
    );
    assert_eq!(world.held(1), Some(("stone", 1)));
    assert_eq!(
        world.console("give @a iron_pickaxe 2"),
        ["2 players got 2 [Iron Pickaxe]"]
    );
    assert_eq!(world.held(2), Some(("iron_pickaxe", 1)));

    // What does not fit lies on the ground. Nobody else can take it, although
    // the other player stands at the same place.
    let answer = world.console("give Player_1 dirt 6400");
    assert_eq!(answer, ["Player_1 got 6400 [Dirt]"]);
    let count = |world: &World| -> u32 {
        world
            .items()
            .iter()
            .map(|(_, count)| u32::from(*count))
            .sum()
    };
    let on_the_ground = count(&world);
    let stacks = world.player(1).inventory.take_all().into_iter();
    let dirt = stacks.filter(|stack| stack.name() == "minecraft:dirt");
    let inventory: u32 = dirt.map(|stack| u32::from(stack.count)).sum();
    assert_eq!(on_the_ground + inventory, 6400);
    assert_eq!(world.held(2), Some(("iron_pickaxe", 1)));
    assert_eq!(world.player(2).inventory.take_all().len(), 2);
    world.game.world.entities.clear();
    world.console("gamemode creative Player_1");
    world.console("give Player_1 cobblestone 6400");
    assert_eq!(world.items(), []);
    let answer = world.console("give Player_1 dirt 6401");
    assert_eq!(answer, ["At most 6400 [Dirt] can be given at once"]);
    let answer = world.console("give Player_1 iron_pickaxe 101");
    assert_eq!(answer, ["At most 100 [Iron Pickaxe] can be given at once"]);
    assert_eq!(
        world.console("give Player_1 nonsense")[0],
        "There is no item 'minecraft:nonsense'"
    );
}

#[test]
fn the_time_can_be_changed() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    client.receive();
    client.received.clear();
    let answer = world.console("time set 5d");
    assert_eq!(answer, ["minecraft:overworld is at 120000 ticks now"]);
    client.receive();
    let level = &world.game.world.level;
    let packet = Clientbound::SetTime {
        game_time: level.time,
        clock: DIMENSION.clock_id,
        clock_time: 120_000,
    };
    assert!(client.find(&packet).is_some());
    assert_eq!(
        world.console("time query time"),
        ["minecraft:overworld is at 120001 ticks"]
    );
    assert_eq!(
        world.console("time add 10s"),
        ["minecraft:overworld is at 120202 ticks now"]
    );
    assert_eq!(
        world.console("time add -300000"),
        ["minecraft:overworld is at 0 ticks now"]
    );

    // A marker is always in the future.
    for (marker, time) in [
        ("day", 1000),
        ("noon", 6000),
        ("night", 13_000),
        ("midnight", 18_000),
        ("day", 25_000),
        ("day", 49_000),
    ] {
        let answer = world.console(&format!("time set {marker}"));
        let expected = format!("minecraft:overworld is at minecraft:{marker} now");
        assert_eq!(answer, [expected]);
        assert_eq!(world.game.world.level.day_time, time, "{marker}");
    }
    let time = world.game.world.level.time;
    assert_eq!(
        world.console("time query gametime"),
        [format!("The world is {} ticks old", time + 1)]
    );
}

#[test]
fn players_can_be_kicked() {
    let (mut world, _dir) = World::new();
    let mut clients = [1, 2].map(|number| world.enter(number));
    world.op("Player_1");
    let answer = world.command(&mut clients[0], "kick Player_2 too  loud");
    assert_eq!(answer, ["Player_2 left", "Player_2 was kicked: too  loud"]);
    clients[1].receive();
    assert_eq!(clients[1].farewell(), Some(&Text::literal("too  loud")));
    assert_eq!(world.game.players.len(), 1);
    let answer = world.console("kick Player_1");
    assert_eq!(answer, ["Player_1 was kicked: no reason was given"]);
    clients[0].receive();
    assert!(clients[0].had_to_leave("multiplayer.disconnect.kicked"));
    assert_eq!(world.console("kick @a"), ["There is no such player"]);
}

#[test]
fn bans_keep_players_out() {
    let (mut world, dir) = World::new();
    let mut clients = [1, 2].map(|number| world.enter(number));
    world.op("Player_1");
    let answer = world.command(&mut clients[0], "ban Player_2 two  words");
    assert_eq!(answer, ["Player_2 left", "Player_2 is banned: two  words"]);
    clients[1].receive();
    assert!(clients[1].had_to_leave("multiplayer.disconnect.banned"));
    let mut again = world.knock(2);
    world.ticks(5);
    again.receive();
    let reason = [Text::literal("two  words")];
    let farewell = Text::translate("multiplayer.disconnect.banned.reason", reason);
    assert_eq!(again.farewell(), Some(&farewell));
    assert_eq!(world.game.players.len(), 1);

    assert_eq!(
        world.console("ban Player_2"),
        ["Nothing changed, the player was banned before"]
    );
    assert_eq!(
        world.console("banlist"),
        [
            "Number of bans: 1",
            "Player_2 was banned by Player_1: two  words"
        ]
    );
    // It is still there after a restart.
    drop((clients, again));
    world.close();
    let mut world = World::open(dir.path());
    let mut again = world.knock(2);
    world.ticks(5);
    again.receive();
    assert_eq!(again.farewell(), Some(&farewell));

    assert_eq!(
        world.console("pardon player_2"),
        ["Player_2 is no longer banned"]
    );
    assert_eq!(
        world.console("pardon Player_2"),
        ["Nothing changed, the player is not banned"]
    );
    assert_eq!(world.console("banlist"), ["Nobody is banned"]);
    world.enter(2);
    assert_eq!(
        world.console("ban Player_2"),
        ["Player_2 is banned: no reason was given"]
    );
    assert_eq!(world.console("ban @r"), ["There is no such player"]);
}

/// Players who were on the server before, or who tried to join, are known.
#[test]
fn players_do_not_have_to_be_online() {
    let (mut world, dir) = World::new();
    world.game.settings.online_mode = true;
    drop(world.enter(5));
    world.ticks(2);
    assert_eq!(
        world.console("ban Player_5"),
        ["Player_5 is banned: no reason was given"]
    );
    assert_eq!(world.console("ban Player_6"), ["The player is unknown"]);
    let id = Uuid::from_u128(77);
    let answer = world.console(&format!("ban {id}"));
    assert_eq!(answer, [format!("{id} is banned: no reason was given")]);

    // Without verified accounts, the ID only depends on the name.
    world.game.settings.online_mode = false;
    assert_eq!(
        world.console("op Player_6"),
        ["Player_6 has the role admin now"]
    );
    let file = fs::read_to_string(dir.path().join("players.toml")).expect("the file");
    let offline = GameProfile::offline("Player_6").id;
    assert!(file.contains(&offline.to_string()), "{file}");
    assert_eq!(world.console("op \u{17c}"), ["The player is unknown"]);
    assert_eq!(
        world.console("op a2345678901234567"),
        ["The player is unknown"]
    );
}

/// The data of a player are loaded before the player enters.
#[test]
fn a_ban_also_ends_a_session_that_has_just_begun() {
    let (mut world, _dir) = World::new();
    let mut client = world.knock(1);
    let answer = world.console(&format!("ban {}", Uuid::from_u128(1)));
    assert_eq!(answer, ["Player_1 is banned: no reason was given"]);
    assert!(world.game.players.is_empty() && world.game.arriving.is_empty());
    client.receive();
    assert!(client.had_to_leave("multiplayer.disconnect.banned"));
}

#[test]
fn the_oldest_names_are_forgotten() {
    let (mut world, _dir) = World::new();
    world.game.settings.online_mode = true;
    for number in 0..=MAX_KNOWN as u128 {
        world.game.remember(&GameProfile {
            id: Uuid::from_u128(number),
            name: format!("Player_{number}"),
            properties: Vec::new(),
        });
    }
    assert_eq!(world.game.known.len(), MAX_KNOWN);
    assert_eq!(world.console("ban Player_0"), ["The player is unknown"]);
    let answer = world.console("ban Player_1");
    assert_eq!(answer, ["Player_1 is banned: no reason was given"]);
}

/// Accounts can get the old name of another one.
#[test]
fn a_name_means_the_last_player_who_had_it() {
    let (mut world, _dir) = World::new();
    world.game.settings.online_mode = true;
    drop(world.enter(1));
    world.op("Player_1");
    world.ticks(2);
    drop(world.knock_as(2, "Player_1"));
    world.ticks(20);
    let answer = world.console("ban player_1");
    assert_eq!(answer, ["Player_1 is banned: no reason was given"]);
    let is_banned = |id| world.game.permissions.ban_of(Uuid::from_u128(id)).is_some();
    assert_eq!([1, 2].map(is_banned), [false, true]);
}

#[test]
fn joining_can_need_a_role() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let mut world = World::with_roles(dir.path(), "default = []\nmember = ['server.join']");
    let mut client = world.knock(1);
    world.ticks(5);
    client.receive();
    assert!(client.had_to_leave("multiplayer.disconnect.not_whitelisted"));
    // The name is known from the attempt.
    let answer = world.console("role add Player_1 member");
    assert_eq!(answer, ["Player_1 has the role member now"]);
    let mut client = world.enter(1);
    // Nobody has to leave because of the loss of a role, only because of a ban.
    world.console("role remove Player_1 member");
    client.receive();
    assert_eq!(client.farewell(), None);
}

#[test]
fn roles_can_be_changed() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    let same = "Nothing changed, the player has this role already";
    let missing = "Nothing changed, the player does not have this role";
    for (command, answer) in [
        (
            "role add Player_1 moderator",
            "Player_1 has the role moderator now",
        ),
        ("role add Player_1 moderator", same),
        ("role add Player_1 nonsense", "There is no role nonsense"),
        ("op Player_1", "Player_1 has the role admin now"),
        ("op Player_1", same),
        (
            "role list Player_1",
            "Player_1 has these roles: admin, moderator",
        ),
        ("deop Player_1", "Player_1 no longer has the role admin"),
        ("deop Player_1", missing),
        (
            "role remove Player_1 moderator",
            "Player_1 no longer has the role moderator",
        ),
        ("role remove Player_1 moderator", missing),
        (
            "role list Player_1",
            "Player_1 has no role apart from default",
        ),
        ("role list", "These roles exist: admin, default, moderator"),
        (
            "role add Player_1 default",
            "Every player has the role default",
        ),
    ] {
        assert_eq!(world.console(command), [answer], "{command}");
    }
    // Who has a role that may see it reads what others change.
    let expected = [
        "[Server: Player_1 has the role moderator now]",
        "[Server: Player_1 has the role admin now]",
        "[Server: Player_1 no longer has the role admin]",
    ];
    assert_eq!(shown(&mut client), expected);
}

/// Otherwise a role that may give roles would be the same as `admin`.
#[test]
fn nobody_can_give_more_than_they_have() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let roles = "chief = ['command.role', 'command.kick', 'command.op', 'command.ban', \
        'server.selectors']\n\
        helper = ['command.kick']\nplugin = ['shop.*']";
    let mut world = World::with_roles(dir.path(), roles);
    let mut clients = [1, 2, 3].map(|number| world.enter(number));
    world.console("role add Player_1 chief");
    let mut try_it = |command: &str| {
        let answer = world.command(&mut clients[0], command);
        answer.last().cloned().expect("an answer")
    };
    let refused = "You may not do this, because you do not have all permissions of the role ";
    assert_eq!(try_it("op Player_1"), format!("{refused}admin"));
    assert_eq!(try_it("role add Player_2 admin"), format!("{refused}admin"));
    assert_eq!(
        try_it("role add Player_2 plugin"),
        format!("{refused}plugin")
    );
    assert_eq!(
        try_it("role add Player_2 moderator"),
        format!("{refused}moderator")
    );
    assert_eq!(
        try_it("role add Player_2 helper"),
        "Player_2 has the role helper now"
    );
    assert_eq!(
        try_it("role add Player_2 chief"),
        "Player_2 has the role chief now"
    );
    world.op("Player_3");
    let mut try_it = |command: &str| {
        let answer = world.command(&mut clients[0], command);
        answer.last().cloned().expect("an answer")
    };
    // The same counts for taking roles away and for getting rid of somebody.
    assert_eq!(
        try_it("role remove Player_3 admin"),
        format!("{refused}admin")
    );
    assert_eq!(try_it("kick Player_3"), format!("{refused}admin"));
    assert_eq!(try_it("ban Player_3"), format!("{refused}admin"));
    // Nothing happens to anybody then.
    assert_eq!(try_it("kick @a"), format!("{refused}admin"));
    assert_eq!(try_it("ban @a"), format!("{refused}admin"));
    assert_eq!(
        try_it("ban Player_2"),
        "Player_2 is banned: no reason was given"
    );
    assert_eq!(world.game.players.len(), 2);
    let answer = world.command(&mut clients[2], "kick Player_1");
    assert_eq!(answer[1], "Player_1 was kicked: no reason was given");
}

#[test]
fn the_spawn_point_can_be_moved() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    world.op("Player_1");
    client.receive();
    client.received.clear();
    let answer = world.command(&mut client, "setworldspawn 5 -60 7");
    assert_eq!(answer, ["New players start at 5, -60, 7 now"]);
    let spawn = BlockPos { x: 5, y: -60, z: 7 };
    assert_eq!(world.game.world.level.spawn, spawn);
    let packet = Clientbound::SpawnPosition {
        dimension: DIMENSION.name,
        block: spawn,
    };
    assert!(client.find(&packet).is_some());
    client.walk_to(3.7, -2.2);
    world.game.tick();
    world.command(&mut client, "setworldspawn");
    let spawn = BlockPos {
        x: 3,
        y: -60,
        z: -3,
    };
    assert_eq!(world.game.world.level.spawn, spawn);
    for place in ["0 5000 0", "0 -65 0", "30000001 0 0", "0 0 -30000002"] {
        let answer = world.console(&format!("setworldspawn {place}"));
        assert_eq!(answer, ["This place is not in the world"], "{place}");
        assert_eq!(world.game.world.level.spawn, spawn);
    }
}

#[test]
fn everything_can_be_saved_at_once() {
    let (mut world, dir) = World::new();
    let mut client = world.enter(1);
    world.op("Player_1");
    client.walk_to(1.5, 0.5);
    world.game.tick();
    assert_eq!(world.command(&mut client, "save-all"), ["Saving the world"]);
    assert_eq!(
        world.console("save-all"),
        ["The world is being saved already"]
    );
    let saved = wait_for(|| {
        world.game.tick();
        Some(shown(&mut client)).filter(|messages| !messages.is_empty())
    });
    assert_eq!(saved.expect("an answer"), ["The world is saved"]);
    let id = world.game.players[&1].profile.id;
    let path = dir.path().join(format!("players/data/{id}.dat"));
    assert!(path.is_file());

    // A problem is not hidden.
    fs::remove_file(&path).expect("a file");
    fs::create_dir_all(path.with_extension("dat_new")).expect("a directory");
    world.console("save-all");
    let log = wait_for(|| {
        world.game.tick();
        Some(take_log()).filter(|log| log.contains("the reason is in the log"))
    });
    let log = log.expect("an answer");
    assert!(log.contains("The world could not be saved"), "{log}");
}

#[test]
fn saving_ends_also_without_the_player_who_asked_for_it() {
    let (mut world, _dir) = World::new();
    let mut clients = [1, 2].map(|number| world.enter(number));
    world.op("Player_1");
    world.op("Player_2");
    shown(&mut clients[1]);
    let [client, mut other] = clients;
    client.send(Serverbound::ChatCommand("save-all".into()));
    world.game.tick();
    drop(client);
    let message = wait_for(|| {
        world.game.tick();
        let mut messages = shown(&mut other).into_iter();
        messages.find(|message| message.contains("The world is saved"))
    });
    let message = message.expect("a message about the end");
    assert_eq!(message, "[Server: The world is saved]");
}

#[test]
fn the_speed_of_the_server_can_be_checked() {
    let (mut world, _dir) = World::new();
    assert_eq!(
        world.console("tick query"),
        ["There are no ticks to show yet"]
    );
    let ms = std::time::Duration::from_millis;
    for duration in [10, 20, 60] {
        world.game.metrics.add(ms(0), ms(duration));
    }
    assert_eq!(
        world.console("tick query"),
        [
            "The game runs normally",
            "Target: 20.0 ticks per second. Average per tick: 30.0 ms of 50.0 ms",
            "Median: 20.0 ms, 95%: 60.0 ms, 99%: 60.0 ms, of the last 3 ticks"
        ]
    );
    for _ in 0..9 {
        world.game.metrics.add(ms(0), ms(100));
    }
    assert_eq!(
        world.console("tick query")[0],
        "The game runs, but too slowly"
    );
}

#[test]
fn the_server_can_be_stopped() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    assert!(!world.link.is_closed());
    world.command(&mut client, "stop");
    assert!(!world.link.is_closed());
    world.op("Player_1");
    assert_eq!(world.command(&mut client, "stop"), ["The server stops"]);
    // The server waits for this and ends all sessions.
    assert!(world.link.is_closed());
}

#[test]
fn the_server_completes_names() {
    let (mut world, _dir) = World::new();
    let mut clients = [1, 2].map(|number| world.enter(number));
    world.op("Player_1");
    world.console(&format!("ban {}", Uuid::from_u128(9)));
    world.console("role add Player_2 moderator");
    let mut ask = |world: &mut World, client: usize, input: &str| {
        let client = &mut clients[client];
        client.receive();
        client.received.clear();
        client.send(Serverbound::Suggest {
            id: 5,
            input: input.into(),
        });
        world.game.tick();
        client.receive();
        let mut answers = client.received.iter().filter_map(|message| match message {
            Outgoing::Packet(packet) if packet[0] == SUGGESTIONS => Some(packet.clone()),
            _ => None,
        });
        answers.next_back()
    };
    let expected = |start, length, texts: &[&str]| {
        let texts: Vec<_> = texts.iter().map(|text| (*text).into()).collect();
        let packet = Clientbound::Suggestions {
            id: 5,
            start,
            length,
            texts: &texts,
        };
        Some(packet.encode().expect("a valid packet").into())
    };
    for (input, start, length, texts) in [
        ("/role add Player_1 ", 19, 0, &["admin", "moderator"][..]),
        ("/role remove Player_2 m", 22, 1, &["moderator"]),
        ("/pardon ", 8, 0, &["00000000-0000-0000-0000-000000000009"]),
        ("/deop ", 6, 0, &["Player_1"]),
        ("/op ", 4, 0, &["Player_2"]),
        ("/help sa", 6, 2, &["save-all", "say"]),
    ] {
        assert_eq!(
            ask(&mut world, 0, input),
            expected(start, length, texts),
            "{input}"
        );
    }
    // Nobody learns more than they may see. Clients still get an answer.
    assert_eq!(ask(&mut world, 1, "/op "), expected(1, 3, &[]));
    assert_eq!(ask(&mut world, 1, "/help sa"), expected(6, 2, &[]));
    let long = format!("/help {}", "x".repeat(MAX_COMMAND_LENGTH));
    assert_eq!(ask(&mut world, 0, &long), None);
}

/// A client sends one for every key. Only the last one is interesting.
#[test]
fn many_requests_get_one_answer_per_tick() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    client.receive();
    client.received.clear();
    for id in 0..50 {
        client.send(Serverbound::Suggest {
            id,
            input: "/l".into(),
        });
    }
    world.game.tick();
    client.receive();
    let packet = Clientbound::Suggestions {
        id: 49,
        start: 1,
        length: 1,
        texts: &["list".into()],
    };
    assert!(client.find(&packet).is_some());
    let is_answer = |message: &&Outgoing| matches!(message, Outgoing::Packet(packet) if packet[0] == SUGGESTIONS);
    assert_eq!(client.received.iter().filter(is_answer).count(), 1);
}

/// The console must not need the language files of a client.
#[test]
fn every_message_has_an_english_text() {
    let sources = [
        include_str!("../commands.rs"),
        include_str!("../commands/admin.rs"),
        include_str!("../commands/players.rs"),
        include_str!("../commands/world.rs"),
        include_str!("../chat.rs"),
        include_str!("../combat.rs"),
        include_str!("../../../../commands/src/arguments.rs"),
        include_str!("../../../../commands/src/reader.rs"),
        include_str!("../../../../commands/src/lib.rs"),
    ];
    let commands = all_commands();
    let permissions: Vec<_> = commands.permissions().collect();
    let mut count = 0;
    for source in sources {
        for text in source.split('"').skip(1).step_by(2) {
            let is_key = ["argument.", "arguments.", "chat.", "command.", "commands."]
                .iter()
                .chain(&["death.", "gameMode.", "parsing."])
                .any(|start| text.starts_with(start) && !text.contains(['{', ' ', '*']));
            if is_key && !permissions.contains(&text) {
                assert!(english(text).is_some(), "{text}");
                count += 1;
            }
        }
    }
    assert!(count > 80, "{count}");
    for reason in ["kicked", "banned", "banned.reason.default"] {
        assert!(english(&format!("multiplayer.disconnect.{reason}")).is_some());
    }
    for kind in ["int", "float", "double"] {
        for problem in ["expected", "invalid"] {
            assert!(english(&format!("parsing.{kind}.{problem}")).is_some());
        }
    }
    assert_eq!(
        english("item.minecraft.iron_ingot").as_deref(),
        Some("Iron Ingot")
    );
    assert_eq!(english("nonsense"), None);
}

#[test]
fn changed_names_are_noticed() {
    let (mut world, dir) = World::new();
    drop(world.enter(1));
    world.op("Player_1");
    let old = fs::read_to_string(dir.path().join("players.toml")).expect("the file");
    assert!(old.contains("Player_1"));
    world.ticks(3);
    let client = world.knock_as(1, "Renamed");
    world.ticks(2);
    drop(client);
    world.close();
    let new = fs::read_to_string(dir.path().join("players.toml")).expect("the file");
    assert_eq!(new, old.replace("Player_1", "Renamed"));
}

#[test]
fn a_dead_player_who_is_moved_stays_dead() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    world.console("kill Player_1");
    world.console("tp Player_1 5 -60 5");
    assert!(world.game.players[&1].health.is_dead());
    client.send(Serverbound::Respawn);
    world.ticks(3);
    client.receive();
    assert!(!world.game.players[&1].health.is_dead());
    let skin = Clientbound::EntityData {
        entity: 1,
        data: &[EntityData::WholeSkin],
    };
    assert!(client.find(&skin).is_some());
    let far = MAX_HORIZONTAL + 1.0;
    let answer = world.console(&format!("tp Player_1 {far:.1} 0 0"));
    assert_eq!(answer, ["This place is too far away"]);
}
