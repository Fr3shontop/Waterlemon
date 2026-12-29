//! A set of commands that is built like that of vanilla.

#![allow(clippy::expect_used)]

use waterlemon_commands::{Commands, Node, Selector, Value};
use waterlemon_common::{Rotation, Vec3};
use waterlemon_protocol::play::{ArgumentType, CommandNode, GameMode, NodeKind};
use waterlemon_protocol::text::Text;

type Test = Commands<&'static str, &'static [&'static str]>;

fn commands() -> Test {
    use ArgumentType::{BlockPosition, Item, Position, Profiles, Text, Time, Word};

    let literal = Node::literal;
    let argument = Node::argument;
    let who = |is_single, only_players| ArgumentType::Entities {
        is_single,
        only_players,
    };
    let integer = |min, max| ArgumentType::Integer { min, max };
    let teleport = |name| {
        let rotation = argument("rotation", ArgumentType::Rotation).runs("turned");
        literal(name)
            .needs("teleport")
            .then(argument("location", Position).runs("own position"))
            .then(argument("destination", who(true, false)).runs("own entity"))
            .then(
                argument("targets", who(false, false))
                    .then(
                        argument("location", Position)
                            .runs("position")
                            .then(rotation),
                    )
                    .then(argument("destination", who(true, false)).runs("entity")),
            )
    };
    let rotation = argument("rotation", ArgumentType::Rotation).runs("spawn");
    let mut commands = Test::default();
    for command in [
        literal("gamemode").needs("gamemode").then(
            argument("gamemode", ArgumentType::GameMode)
                .runs("own mode")
                .then(argument("target", who(false, true)).runs("mode")),
        ),
        literal("msg").then(
            argument("targets", who(false, true)).then(argument("message", Text).runs("msg")),
        ),
        teleport("teleport"),
        teleport("tp"),
        literal("time")
            .needs("time")
            .then(
                literal("set")
                    .then(argument("time", Time { min: 0 }).runs("set"))
                    .then(literal("day").runs("day")),
            )
            .then(literal("add").then(argument("time", Time { min: i32::MIN }).runs("add")))
            .then(literal("query").then(literal("gametime").runs("query"))),
        literal("give").needs("give").then(
            argument("targets", who(false, true)).then(
                argument("item", Item)
                    .runs("give")
                    .then(argument("count", integer(1, i32::MAX)).runs("give")),
            ),
        ),
        literal("kill")
            .needs("kill")
            .runs("kill")
            .then(argument("targets", who(false, false)).runs("kill")),
        literal("kick").needs("kick").then(
            argument("targets", who(false, true))
                .runs("kick")
                .then(argument("reason", Text).runs("kick")),
        ),
        literal("op")
            .needs("op")
            .then(argument("targets", Profiles).runs("op")),
        literal("ban").needs("ban").then(
            argument("targets", Profiles)
                .runs("ban")
                .then(argument("reason", Text).runs("ban")),
        ),
        literal("say")
            .needs("say")
            .then(argument("message", Text).runs("say")),
        literal("list")
            .runs("list")
            .then(literal("uuids").runs("uuids")),
        literal("stop").needs("stop").runs("stop"),
        literal("help")
            .runs("help")
            .then(argument("command", Text).runs("help")),
        literal("seed").needs("seed").runs("seed"),
        literal("setworldspawn")
            .needs("setworldspawn")
            .runs("spawn")
            .then(argument("pos", BlockPosition).runs("spawn").then(rotation)),
        literal("role").needs("role").then(
            literal("add").then(
                argument("role", Word)
                    .choices(&["admin", "Adult", "moderator", "admin"][..])
                    .runs("role"),
            ),
        ),
    ] {
        commands.add(command);
    }
    commands
}

fn everything(_: &str) -> bool {
    true
}

fn nothing(_: &str) -> bool {
    false
}

#[test]
fn mistakes_are_the_same_as_in_vanilla() {
    let commands = commands();
    let lines = include_str!("data/parser.txt").lines();
    let mut count = 0;
    for line in lines.filter(|line| !line.starts_with('#')) {
        let (input, expected) = line.split_once(" => ").expect("a result");
        let (may, input) = input.split_at(1);
        let may = if may == "+" { everything } else { nothing };
        let result = match commands.parse(input, &may) {
            Ok(_) => "ok".into(),
            Err(error) => {
                // Vanilla counts UTF-16 units.
                let position = input[..error.position].encode_utf16().count();
                format!("{} @ {position}", error.message)
            }
        };
        let expected = match expected.split_once('|') {
            Some((key, rest)) => {
                let (arguments, position) = rest.rsplit_once(" @ ").expect("a position");
                format!("{key}({}) @ {position}", arguments.replace('|', ", "))
            }
            None => expected.into(),
        };
        assert_eq!(result, expected, "{input}");
        count += 1;
    }
    assert!(count > 120, "{count}");
}

#[test]
fn commands_have_their_arguments() {
    let commands = commands();
    let name = |name: &str| Selector::Name(name.into());
    for (input, run, values) in [
        ("list", "list", vec![]),
        ("list uuids", "uuids", vec![]),
        (
            "gamemode creative",
            "own mode",
            vec![Value::GameMode(GameMode::Creative)],
        ),
        (
            "gamemode spectator @a",
            "mode",
            vec![
                Value::GameMode(GameMode::Spectator),
                Value::Entities(Selector::AllPlayers),
            ],
        ),
        (
            r#"msg "Player_1"  two  words "#,
            "msg",
            vec![
                Value::Entities(name("Player_1")),
                Value::Text(" two  words ".into()),
            ],
        ),
        ("op ąść", "op", vec![Value::Profiles(name("ąść"))]),
        ("time set day", "day", vec![]),
        ("time add 1.5s", "add", vec![Value::Time(30)]),
        ("time add -1d", "add", vec![Value::Time(-24000)]),
        ("time add 7t", "add", vec![Value::Time(7)]),
        // Halves are rounded up. These are the results of the official parser.
        ("time set 0.5", "set", vec![Value::Time(1)]),
        ("time set 0.49999997", "set", vec![Value::Time(0)]),
        ("time set 0.0001d", "set", vec![Value::Time(2)]),
        ("time add -0.5", "add", vec![Value::Time(0)]),
        ("time add -0.51", "add", vec![Value::Time(-1)]),
        ("time set 99999999999", "set", vec![Value::Time(i32::MAX)]),
        ("time add -99999999999", "add", vec![Value::Time(i32::MIN)]),
        (
            "give @p dirt 5",
            "give",
            vec![
                Value::Entities(Selector::NearestPlayer),
                Value::Item(
                    waterlemon_data::registries::ITEM
                        .id("minecraft:dirt")
                        .expect("dirt"),
                ),
                Value::Integer(5),
            ],
        ),
    ] {
        let result = commands.parse(input, &everything);
        assert_eq!(result, Ok((run, values)), "{input}");
    }
    let id = "00000000-0000-0000-0000-000000000007";
    for (text, selector) in [
        ("@r", Selector::RandomPlayer),
        ("@s", Selector::Own),
        ("@e", Selector::AllEntities),
        ("@n", Selector::NearestEntity),
        (id, Selector::Id(uuid::Uuid::from_u128(7))),
        (r#"'a "b" \' \\'"#, name(r#"a "b" ' \"#)),
    ] {
        let result = commands.parse(&format!("kill {text}"), &everything);
        assert_eq!(result, Ok(("kill", vec![Value::Entities(selector)])));
    }
}

#[test]
fn numbers_can_have_limits() {
    let mut commands = Commands::<(), ()>::default();
    let number = Node::argument("n", ArgumentType::Integer { min: 1, max: 5 });
    commands.add(Node::literal("a").then(number.runs(())));
    let time = Node::argument("t", ArgumentType::Time { min: 20 });
    commands.add(Node::literal("b").then(time.runs(())));
    for input in ["a 1", "a 5", "b 20", "b 1s"] {
        assert!(commands.parse(input, &everything).is_ok(), "{input}");
    }
    for (input, key, [limit, value]) in [
        ("a 0", "argument.integer.low", ["1", "0"]),
        ("a 6", "argument.integer.big", ["5", "6"]),
        ("b 19", "argument.time.tick_count_too_low", ["20", "19"]),
    ] {
        let error = commands.parse(input, &everything).expect_err(input);
        let expected = Text::translate(key, [limit, value].map(Text::literal));
        assert_eq!(error.message, expected, "{input}");
    }
}

/// Like in Brigadier, the library that vanilla uses.
#[test]
fn a_word_of_the_command_is_not_an_argument() {
    let mut commands = Commands::<i32, ()>::default();
    let word = Node::argument("word", ArgumentType::Word);
    commands.add(
        Node::literal("a")
            .then(Node::literal("b").then(Node::literal("c").runs(1)))
            .then(word.then(Node::literal("d").runs(2))),
    );
    assert_eq!(commands.parse("a b c", &everything), Ok((1, vec![])));
    let word = vec![Value::Text("x".into())];
    assert_eq!(commands.parse("a x d", &everything), Ok((2, word)));
    let error = commands.parse("a b d", &everything).expect_err("b is no x");
    assert_eq!(error.position, 4);
}

#[test]
fn coordinates_can_depend_on_the_place_and_the_view() {
    let commands = commands();
    let from = Vec3::new(10.25, 64.0, -5.5);
    let view = Rotation {
        yaw: 90.0,
        pitch: 0.0,
    };
    let position = |input: &str| {
        let (_, values) = commands.parse(input, &everything).expect(input);
        let [Value::Position(coordinates)] = values.as_slice() else {
            panic!("{values:?}");
        };
        coordinates.position(from, view)
    };
    let assert_near = |input: &str, x: f64, y: f64, z: f64| {
        let result = position(input);
        let distance = (result - Vec3::new(x, y, z)).length_squared();
        assert!(distance < 1e-6, "{input}: {result:?}");
    };
    // Whole numbers mean the middle of a block, but not for the height.
    assert_near("tp 1 2 3", 1.5, 2.0, 3.5);
    assert_near("tp -1 -2 -3.0", -0.5, -2.0, -3.0);
    assert_near("tp ~ ~1 ~-.5", 10.25, 65.0, -6.0);
    assert_near("setworldspawn 1 2 3", 1.0, 2.0, 3.0);
    // Yaw 90 looks to the west, so the left side is in the south.
    assert_near("tp ^ ^ ^2", 8.25, 64.0, -5.5);
    assert_near("tp ^1 ^3 ^", 10.25, 67.0, -4.5);

    let (_, values) = commands
        .parse("tp @s ~ ~ ~ ~10 -20", &everything)
        .expect("valid");
    let Some(Value::Rotation(turn)) = values.last() else {
        panic!("{values:?}");
    };
    let expected = Rotation {
        yaw: 100.0,
        pitch: -20.0,
    };
    assert_eq!(turn.rotation(view), expected);
}

#[test]
fn usage_shows_what_is_allowed() {
    let commands = commands();
    for (command, lines) in [
        ("gamemode", vec!["/gamemode <gamemode> [<target>]"]),
        ("give", vec!["/give <targets> <item> [<count>]"]),
        ("kill", vec!["/kill [<targets>]"]),
        ("msg", vec!["/msg <targets> <message>"]),
        ("list", vec!["/list [uuids]"]),
        ("stop", vec!["/stop"]),
        (
            "tp",
            vec![
                "/tp <location>",
                "/tp <destination>",
                "/tp <targets> (<location>|<destination>)",
            ],
        ),
        (
            "time",
            vec![
                "/time set (<time>|day)",
                "/time add <time>",
                "/time query gametime",
            ],
        ),
        ("nonsense", vec![]),
        ("", vec![]),
    ] {
        assert_eq!(commands.usage(Some(command), &everything), lines);
    }
    assert_eq!(commands.usage(Some("stop"), &nothing), [""; 0]);
    assert_eq!(
        commands.usage(None, &nothing),
        [
            "/msg <targets> <message>",
            "/list [uuids]",
            "/help [<command>]"
        ]
    );
    let names: Vec<_> = commands.names(&nothing).collect();
    assert_eq!(names, ["msg", "list", "help"]);
    let mut permissions = commands.permissions();
    assert_eq!(permissions.next(), Some("gamemode"));
    assert_eq!(permissions.count(), 13);
    let all = commands.usage(None, &everything);
    assert_eq!(all.len(), 17);
    assert!(all.contains(&"/time (set|add|query)".into()), "{all:?}");
}

#[test]
fn the_server_completes_words() {
    let commands = commands();
    let choices = |choices: &&[&str]| choices.iter().map(|text| (*text).into()).collect();
    for (input, start, length, texts) in [
        ("/s", 1, 1, vec!["say", "seed", "setworldspawn", "stop"]),
        ("/SE", 1, 2, vec!["seed", "setworldspawn"]),
        ("/li", 1, 2, vec!["list"]),
        ("li", 0, 2, vec!["list"]),
        // It is complete.
        ("/list", 1, 4, vec![]),
        ("/list ", 6, 0, vec!["uuids"]),
        ("/list u x", 6, 3, vec![]),
        ("/foo ", 1, 4, vec![]),
        ("/time ", 6, 0, vec!["add", "query", "set"]),
        ("/time set d", 10, 1, vec!["day"]),
        ("/role add ", 10, 0, vec!["admin", "Adult", "moderator"]),
        ("/role add ad", 10, 2, vec!["admin", "Adult"]),
        ("/role add admin", 10, 5, vec![]),
        ("/role add ż", 10, 1, vec![]),
        // The client knows the players and the game modes itself.
        ("/gamemode c", 10, 1, vec![]),
    ] {
        let suggestions = commands.suggest(input, &everything, choices);
        assert_eq!(suggestions.texts, texts, "{input}");
        assert_eq!(
            (suggestions.start, suggestions.length),
            (start, length),
            "{input}"
        );
    }
    let secret = |input| commands.suggest(input, &nothing, choices).texts;
    assert_eq!(secret("/s"), [""; 0]);
    assert_eq!(secret("/role add "), [""; 0]);
    assert_eq!(secret("/"), ["help", "list", "msg"]);
}

#[test]
fn many_suggestions_are_limited() {
    let mut commands = Commands::<(), ()>::default();
    commands.add(Node::literal("a").then(Node::argument("b", ArgumentType::Word).choices(())));
    let numbers = |(): &()| (0..5000).map(|number: i32| number.to_string()).collect();
    let texts = commands.suggest("/a ", &everything, numbers).texts;
    assert_eq!(texts.len(), 1000);
}

#[test]
fn clients_get_only_the_commands_that_they_may_use() {
    let commands = commands();
    let may = |permission: &str| permission == "role";
    let nodes = commands.nodes(&may, &nothing);

    let find = |name| {
        nodes
            .iter()
            .find(|node| node.kind == NodeKind::Literal(name))
    };
    let children = |node: &CommandNode<'_>| -> Vec<_> {
        let names = node.children.iter().map(|child| match nodes[*child].kind {
            NodeKind::Literal(name) | NodeKind::Argument { name, .. } => name,
            NodeKind::Root => "root",
        });
        names.collect()
    };
    assert_eq!(nodes[0].kind, NodeKind::Root);
    assert_eq!(children(&nodes[0]), ["msg", "list", "help", "role"]);
    assert!(find("stop").is_none());

    let list = find("list").expect("everybody may use it");
    assert!(list.is_executable && !list.is_restricted);
    assert_eq!(children(list), ["uuids"]);
    let msg = find("msg").expect("everybody may use it");
    assert!(!msg.is_executable);
    let role = find("role").expect("it is allowed");
    assert!(role.is_restricted);
    let add = find("add").expect("it is allowed");
    assert_eq!(children(add), ["role"]);
    let NodeKind::Argument { asks_server, .. } = nodes[add.children[0]].kind else {
        panic!("not an argument");
    };
    assert!(asks_server);

    // Nobody has to confirm what everybody may do.
    let nodes = commands.nodes(&may, &everything);
    assert!(nodes.iter().all(|node| !node.is_restricted));
}

#[test]
fn a_new_command_replaces_the_old_one() {
    let mut commands = Commands::<i32, ()>::default();
    commands.add(Node::literal("a").runs(1).then(Node::literal("b").runs(2)));
    commands.add(Node::literal("a").runs(3));
    assert_eq!(commands.parse("a", &everything), Ok((3, vec![])));
    assert!(commands.parse("a b", &everything).is_err());
}

#[test]
fn the_place_of_a_mistake_is_shown_like_in_vanilla() {
    let commands = commands();
    let place = |input: &str| {
        let error = commands.parse(input, &everything).expect_err(input);
        error.place(input)
    };
    let text = |before: &str, rest: &str| {
        let mut text = Text::literal("")
            .color("gray")
            .append(Text::literal(before));
        if !rest.is_empty() {
            text = text.append(Text::literal(rest).color("red").underlined());
        }
        let here = Text::translate("command.context.here", []);
        text.append(here.color("red").italic())
    };
    assert_eq!(place("foo bar"), text("", "foo bar"));
    assert_eq!(place("list x"), text("list ", "x"));
    assert_eq!(place("time"), text("time", ""));
    assert_eq!(place("gamemode"), text("gamemode", ""));
    assert_eq!(place("list uuids 7"), text("...ist uuids ", "7"));
    assert_eq!(
        place("kill ąśćżźółńęąśćżźółńę"),
        text("kill ", "ąśćżźółńęąśćżźółńę")
    );
}
