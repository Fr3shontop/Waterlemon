use waterlemon_protocol::text::Text;

use super::super::chat::{ILLEGAL_CHARACTERS, SPAM};
use super::*;

fn said(name: &str, message: &str) -> Text {
    let arguments = [name, message].map(Text::literal);
    Text::translate("chat.type.text", arguments)
}

fn say(client: &Client, message: &str) {
    client.send(Serverbound::Chat(message.into()));
}

#[test]
fn messages_reach_everybody() {
    let (mut world, _dir) = World::new();
    let mut clients = [1, 2].map(|number| world.enter(number));
    say(&clients[1], "Hello! Zażółć 🍉");
    world.game.tick();
    let expected = said("Player_2", "Hello! Zażółć 🍉");
    for client in &mut clients {
        client.receive();
        assert!(client.find(&Clientbound::Message(&expected)).is_some());
    }
}

#[test]
fn everybody_reads_who_joins_and_leaves() {
    let (mut world, _dir) = World::new();
    let mut first = world.enter(1);
    let second = world.join(2);
    let about = |key| Text::translate(key, [Text::literal("Player_2")]).color("yellow");
    let joined = about("multiplayer.player.joined");
    first.receive();
    for client in [&first, &second] {
        assert!(client.find(&Clientbound::Message(&joined)).is_some());
    }
    drop(second);
    world.ticks(2);
    first.receive();
    let left = about("multiplayer.player.left");
    assert!(first.find(&Clientbound::Message(&left)).is_some());
}

#[test]
fn messages_without_forbidden_characters() {
    for message in ["§4red", "two\nlines", "\u{7F}", "\0"] {
        let (mut world, _dir) = World::new();
        let mut client = world.enter(1);
        say(&client, message);
        world.game.tick();
        client.receive();
        assert!(client.had_to_leave(ILLEGAL_CHARACTERS));
    }
}

#[test]
fn too_many_messages_end_the_session() {
    let (mut world, _dir) = World::new();
    let mut client = world.enter(1);
    let mut talk = |count: usize, ticks: usize| {
        for _ in 0..count {
            say(&client, "spam");
        }
        world.ticks(ticks);
        client.receive();
        client.had_to_leave(SPAM)
    };
    assert!(!talk(9, 20));
    // One message per second is always possible.
    for _ in 0..30 {
        assert!(!talk(1, 20));
    }
    assert!(talk(2, 1));
}
