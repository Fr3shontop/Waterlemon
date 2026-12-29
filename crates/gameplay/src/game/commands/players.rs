//! Commands about the players: who is here, messages, places and items.

use waterlemon_commands::{Coordinates, Selector, Turn, Value};
use waterlemon_common::{Rotation, Vec3};
use waterlemon_protocol::play::{ArgumentType, Clientbound, GameMode};
use waterlemon_protocol::text::Text;

use super::{
    Answer, Choices, CommandNode, Source, alias, argument, command, entities, item_name, joined,
    literal, number, one_player, several_players, text, unexpected,
};
use crate::entities::Kind;
use crate::game::Game;
use crate::game::combat::Cause;
use crate::item::Stack;
use crate::movement::PlayerPosition;

/// More stacks cannot be given to a player at once.
const MAX_STACKS: i32 = 100;

pub fn commands() -> Vec<CommandNode> {
    let count = ArgumentType::Integer {
        min: 1,
        max: i32::MAX,
    };
    let message = |name| {
        let message = argument("message", ArgumentType::Text).runs(send_message);
        alias(name, "msg").then(argument("targets", several_players()).then(message))
    };
    let teleport = |name| {
        let location = || argument("location", ArgumentType::Position).runs(teleport);
        let destination = || argument("destination", one_player()).runs(teleport);
        let rotation = argument("rotation", ArgumentType::Rotation).runs(teleport);
        let targets = argument("targets", several_players())
            .then(location().then(rotation))
            .then(destination());
        alias(name, "teleport")
            .then(location())
            .then(destination())
            .then(targets)
    };
    vec![
        command("help").runs(help).then(
            argument("command", ArgumentType::Text)
                .choices(Choices::Commands)
                .runs(help),
        ),
        command("list")
            .runs(|game, source, _| game.list_players(source, false))
            .then(literal("uuids").runs(|game, source, _| game.list_players(source, true))),
        message("msg"),
        message("tell"),
        message("w"),
        command("say").then(argument("message", ArgumentType::Text).runs(say)),
        command("gamemode").then(
            argument("gamemode", ArgumentType::GameMode)
                .runs(change_game_mode)
                .then(argument("target", several_players()).runs(change_game_mode)),
        ),
        teleport("teleport"),
        teleport("tp"),
        command("give").then(
            argument("targets", several_players()).then(
                argument("item", ArgumentType::Item)
                    .runs(give)
                    .then(argument("count", count).runs(give)),
            ),
        ),
        command("kill")
            .runs(kill)
            .then(argument("targets", entities()).runs(kill)),
    ]
}

fn help(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let name = match values {
        [] => None,
        [Value::Text(command)] => command.split(' ').next(),
        _ => return Err(unexpected(values)),
    };
    let mut lines = {
        let may = |permission: &str| game.may(source, permission);
        game.commands.usage(name, &may)
    };
    if lines.is_empty() {
        return Err(text("commands.help.failed"));
    }
    if name.is_none() {
        lines.sort_unstable();
    }
    for line in lines {
        game.answer(source, &Text::literal(line));
    }
    Ok(())
}

fn send_message(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let [Value::Entities(who), Value::Text(message)] = values else {
        return Err(unexpected(values));
    };
    let sender = game.name(source);
    for id in game.find_players(source, who)? {
        let show = |key, name| {
            let message = Text::translate(key, [name, Text::literal(message)]);
            message.color("gray").italic()
        };
        let sent = show("commands.message.display.outgoing", game.entity_name(id));
        game.answer(source, &sent);
        let received = show("commands.message.display.incoming", sender.clone());
        game.answer(Source::Player(id), &received);
    }
    Ok(())
}

fn say(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let [Value::Text(message)] = values else {
        return Err(unexpected(values));
    };
    let arguments = [game.name(source), Text::literal(message)];
    game.announce(&Text::translate("chat.type.announcement", arguments));
    Ok(())
}

fn change_game_mode(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let (mode, players) = match values {
        [Value::GameMode(mode)] => (*mode, vec![game.own_id(source)?]),
        [Value::GameMode(mode), Value::Entities(who)] => (*mode, game.find_players(source, who)?),
        _ => return Err(unexpected(values)),
    };
    let name = Text::translate(format!("gameMode.{}", mode.name()), []);
    for id in players {
        if !game.set_game_mode(id, mode) {
            continue;
        }
        if source == Source::Player(id) {
            let message = Text::translate("commands.gamemode.success.self", [name.clone()]);
            game.report(source, &message);
        } else {
            let message = Text::translate("gameMode.changed", [name.clone()]);
            game.answer(Source::Player(id), &message);
            let arguments = [game.entity_name(id), name.clone()];
            let message = Text::translate("commands.gamemode.success.other", arguments);
            game.report(source, &message);
        }
    }
    Ok(())
}

fn teleport(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let (who, to, turn) = match values {
        [to] => (None, to, None),
        [Value::Entities(who), to] => (Some(who), to, None),
        [Value::Entities(who), to, Value::Rotation(turn)] => (Some(who), to, Some(turn)),
        _ => return Err(unexpected(values)),
    };
    let players = match who {
        Some(who) => game.find_players(source, who)?,
        None => vec![game.own_id(source)?],
    };
    match to {
        Value::Position(place) => game.teleport_to_place(source, &players, place, turn),
        Value::Entities(who) => game.teleport_to_player(source, &players, who),
        _ => Err(unexpected(values)),
    }
}

fn give(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let (who, item, count) = match values {
        [Value::Entities(who), Value::Item(item)] => (who, *item, 1),
        [
            Value::Entities(who),
            Value::Item(item),
            Value::Integer(count),
        ] => (who, *item, *count),
        _ => return Err(unexpected(values)),
    };
    let players = game.find_players(source, who)?;
    let name = Text::literal("[")
        .append(item_name(item))
        .append(Text::literal("]"));
    // Air is not an item that anybody could have.
    let Some(stack) = Stack::new(item, 1) else {
        return Err(Text::translate("argument.item.id.invalid", [name]));
    };
    let max = i32::from(stack.max_count()) * MAX_STACKS;
    if count > max {
        let arguments = [number(max), name];
        return Err(Text::translate(
            "commands.give.failed.toomanyitems",
            arguments,
        ));
    }
    for id in &players {
        game.give_items(*id, &stack, count);
    }
    let (key, who) = match players.as_slice() {
        [player] => ("commands.give.success.single", game.entity_name(*player)),
        players => ("commands.give.success.multiple", number(players.len())),
    };
    game.report(source, &Text::translate(key, [number(count), name, who]));
    Ok(())
}

fn kill(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let targets = match values {
        [] => vec![game.own_id(source)?],
        [Value::Entities(who)] => game.find_entities(source, who)?,
        _ => return Err(unexpected(values)),
    };
    let message = match targets.as_slice() {
        [one] => {
            let name = game.entity_name(*one);
            Text::translate("commands.kill.success.single", [name])
        }
        all => Text::translate("commands.kill.success.multiple", [number(all.len())]),
    };
    for id in targets {
        // Everything except for players just disappears.
        if game.world.entities.remove(&id).is_none() {
            game.hurt(id, Cause::Kill, f32::MAX);
        }
    }
    game.report(source, &message);
    Ok(())
}

/// The angles as clients show them.
fn normal(rotation: Rotation) -> Rotation {
    let yaw = (rotation.yaw + 180.0).rem_euclid(360.0) - 180.0;
    Rotation {
        yaw,
        pitch: rotation.pitch.clamp(-90.0, 90.0),
    }
}

impl Game {
    /// Does the same as `/gamemode` for a player who uses the key for it.
    pub(in crate::game) fn use_game_mode_key(&mut self, id: i32, mode: GameMode) {
        let source = Source::Player(id);
        if self.may(source, "command.gamemode") {
            // Fails only for somebody who is gone.
            let _ = change_game_mode(self, source, &[Value::GameMode(mode)]);
        }
    }

    fn list_players(&mut self, source: Source, with_ids: bool) -> Answer {
        let names = self.players.values().map(|player| {
            let name = Text::literal(&player.profile.name);
            if with_ids {
                let id = Text::literal(player.profile.id.to_string());
                Text::translate("commands.list.nameAndId", [name, id])
            } else {
                name
            }
        });
        let arguments = [
            number(self.players.len()),
            number(self.settings.max_players),
            joined(names),
        ];
        self.answer(source, &Text::translate("commands.list.players", arguments));
        Ok(())
    }

    /// Returns `false` if the player has this game mode already.
    fn set_game_mode(&mut self, id: i32, mode: GameMode) -> bool {
        let Some(player) = self.players.get_mut(&id) else {
            return false;
        };
        if player.game_mode == mode {
            return false;
        }
        player.game_mode = mode;
        player.is_flying = match mode {
            GameMode::Spectator => true,
            GameMode::Creative => player.is_flying,
            GameMode::Survival | GameMode::Adventure => false,
        };
        player.unfinished = None;
        player.send(&Clientbound::ChangeGameMode(mode));
        player.send(&Clientbound::Abilities {
            game_mode: mode,
            is_flying: player.is_flying,
        });
        let changed = Clientbound::PlayerGameMode {
            player: player.profile.id,
            game_mode: mode,
        };
        self.broadcast(&changed);
        self.stop_digging(id);
        true
    }

    fn teleport_to_place(
        &mut self,
        source: Source,
        players: &[i32],
        place: &Coordinates,
        turn: Option<&Turn>,
    ) -> Answer {
        let (from, view) = self.place_of(source);
        let position = place.position(from, view);
        let rotation = turn.map(|turn| normal(turn.rotation(view)));
        for id in players {
            let own = self.place_of(Source::Player(*id)).1;
            self.teleport_checked(*id, position, rotation.unwrap_or(own))?;
        }
        let Vec3 { x, y, z } = position;
        let [x, y, z] = [x, y, z].map(|value| Text::literal(format!("{value:.6}")));
        let (key, who) = match players {
            [one] => (
                "commands.teleport.success.location.single",
                self.entity_name(*one),
            ),
            all => (
                "commands.teleport.success.location.multiple",
                number(all.len()),
            ),
        };
        self.report(source, &Text::translate(key, [who, x, y, z]));
        Ok(())
    }

    fn teleport_to_player(&mut self, source: Source, players: &[i32], who: &Selector) -> Answer {
        let found = self.find_players(source, who)?;
        let [to] = found.as_slice() else {
            return Err(text("argument.player.toomany"));
        };
        let (position, rotation) = self.place_of(Source::Player(*to));
        for id in players {
            self.teleport_checked(*id, position, rotation)?;
        }
        let (key, who) = match players {
            [one] => (
                "commands.teleport.success.entity.single",
                self.entity_name(*one),
            ),
            all => (
                "commands.teleport.success.entity.multiple",
                number(all.len()),
            ),
        };
        let arguments = [who, self.entity_name(*to)];
        self.report(source, &Text::translate(key, arguments));
        Ok(())
    }

    fn teleport_checked(&mut self, id: i32, position: Vec3, rotation: Rotation) -> Answer {
        if !PlayerPosition::is_possible(position, rotation) {
            return Err(text("commands.teleport.invalidPosition"));
        }
        self.teleport(id, position, rotation);
        Ok(())
    }

    /// Gives items to a player. Those that do not fit lie on the ground, but only
    /// this player can pick them up.
    fn give_items(&mut self, id: i32, stack: &Stack, mut count: i32) {
        let mut has_room = false;
        while count > 0 {
            let part = u8::try_from(count).unwrap_or(u8::MAX);
            let part = part.min(stack.max_count());
            count -= i32::from(part);
            let Some(player) = self.players.get_mut(&id) else {
                return;
            };
            match player.inventory.add(stack.with_count(part)) {
                None => has_room = true,
                Some(rest) => {
                    let item = Kind::Item {
                        stack: rest,
                        pickup_delay: 0,
                        owner: Some(player.profile.id),
                    };
                    self.throw_item(id, item);
                }
            }
        }
        if has_room {
            let random = &mut self.world.random;
            let pitch = ((random.fraction() - random.fraction()) * 0.7 + 1.0) * 2.0;
            self.sound_at(id, "minecraft:entity.item.pickup", 0.2, pitch as f32, None);
        }
    }
}
