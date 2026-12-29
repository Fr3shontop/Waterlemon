//! Commands about the world: the time, the spawn point and saving.

use waterlemon_commands::Value;
use waterlemon_common::BlockPos;
use waterlemon_protocol::play::{ArgumentType, Clientbound};
use waterlemon_protocol::text::Text;
use waterlemon_world::SaveCheck;

use super::{Answer, CommandNode, Source, argument, command, literal, number, text, unexpected};
use crate::DIMENSION;
use crate::game::Game;
use crate::movement::PlayerPosition;

/// The name of the only clock
const CLOCK: &str = "minecraft:overworld";
/// The length of a day in ticks
const DAY: i64 = 24_000;

/// A save that somebody waits for.
pub struct Saving {
    source: Source,
    /// `None` if the storage had no room for something
    check: Option<SaveCheck>,
}

pub fn commands() -> Vec<CommandNode> {
    let set_time = argument("time", ArgumentType::Time { min: 0 }).runs(set_time);
    let add_time = argument("time", ArgumentType::Time { min: i32::MIN }).runs(add_time);
    vec![
        command("time")
            .then(
                literal("set")
                    .then(set_time)
                    .then(
                        literal("day")
                            .runs(|game, source, _| game.go_to_time(source, "minecraft:day", 1000)),
                    )
                    .then(
                        literal("noon").runs(|game, source, _| {
                            game.go_to_time(source, "minecraft:noon", 6000)
                        }),
                    )
                    .then(
                        literal("night").runs(|game, source, _| {
                            game.go_to_time(source, "minecraft:night", 13_000)
                        }),
                    )
                    .then(literal("midnight").runs(|game, source, _| {
                        game.go_to_time(source, "minecraft:midnight", 18_000)
                    })),
            )
            .then(literal("add").then(add_time))
            .then(
                literal("query")
                    .then(literal("gametime").runs(show_age))
                    .then(literal("time").runs(show_time)),
            ),
        command("setworldspawn")
            .runs(set_spawn)
            .then(argument("pos", ArgumentType::BlockPosition).runs(set_spawn)),
        command("seed").runs(show_seed),
        command("save-all").runs(save_all),
    ]
}

fn set_time(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let [Value::Time(time)] = values else {
        return Err(unexpected(values));
    };
    let time = i64::from(*time);
    if time == game.world.level.day_time {
        let arguments = [Text::literal(CLOCK), number(time)];
        return Err(Text::translate(
            "commands.time.set.already_at_time",
            arguments,
        ));
    }
    game.change_time(time);
    game.report_time(source);
    Ok(())
}

fn add_time(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let [Value::Time(time)] = values else {
        return Err(unexpected(values));
    };
    let time = game.world.level.day_time.saturating_add((*time).into());
    game.change_time(time.max(0));
    game.report_time(source);
    Ok(())
}

fn show_age(game: &mut Game, source: Source, _: &[Value]) -> Answer {
    let age = number(game.world.level.time);
    game.answer(
        source,
        &Text::translate("commands.time.query.gametime", [age]),
    );
    Ok(())
}

fn show_time(game: &mut Game, source: Source, _: &[Value]) -> Answer {
    let arguments = [Text::literal(CLOCK), number(game.world.level.day_time)];
    let message = Text::translate("commands.time.query.absolute", arguments);
    game.answer(source, &message);
    Ok(())
}

fn set_spawn(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let (from, view) = game.place_of(source);
    let position = match values {
        [] => from,
        [Value::Position(place)] => place.position(from, view),
        _ => return Err(unexpected(values)),
    };
    let spawn = BlockPos::from(position);
    let is_inside = (DIMENSION.min_y..DIMENSION.top()).contains(&spawn.y);
    if !is_inside || !PlayerPosition::is_possible(position, view) {
        return Err(text("argument.pos.outofworld"));
    }
    game.world.level.spawn = spawn;
    game.broadcast(&Clientbound::SpawnPosition {
        dimension: DIMENSION.name,
        block: spawn,
    });
    let place = [spawn.x, spawn.y, spawn.z].map(number);
    let [x, y, z] = place;
    // The direction in which new players look cannot be changed.
    let arguments = [x, y, z, number(0), number(0), Text::literal(DIMENSION.name)];
    game.report(
        source,
        &Text::translate("commands.setworldspawn.success", arguments),
    );
    Ok(())
}

fn show_seed(game: &mut Game, source: Source, _: &[Value]) -> Answer {
    let seed = Text::literal(format!("[{}]", game.world.level.generator.seed()));
    game.answer(source, &Text::translate("commands.seed.success", [seed]));
    Ok(())
}

fn save_all(game: &mut Game, source: Source, _: &[Value]) -> Answer {
    if game.saving.is_some() {
        return Err(Text::literal("The world is being saved already"));
    }
    game.answer(source, &text("commands.save.saving"));
    let has_everything = game.save();
    let check = game.world.chunks.check_saved();
    game.saving = Some(Saving {
        source,
        check: check.filter(|_| has_everything),
    });
    Ok(())
}

impl Game {
    /// Goes on to the next time of the day with this name.
    fn go_to_time(&mut self, source: Source, name: &'static str, time_of_day: i64) -> Answer {
        let time = self.world.level.day_time;
        let way = (time_of_day - time).rem_euclid(DAY);
        let arguments = [CLOCK, name].map(Text::literal);
        if way == 0 {
            let key = "commands.time.set.already_at_time_marker";
            return Err(Text::translate(key, arguments));
        }
        self.change_time(time.saturating_add(way));
        let message = Text::translate("commands.time.set.time_marker", arguments);
        self.report(source, &message);
        Ok(())
    }

    fn change_time(&mut self, time: i64) {
        self.world.level.day_time = time;
        let packet = self.time_packet();
        self.broadcast(&packet);
    }

    fn report_time(&mut self, source: Source) {
        let arguments = [Text::literal(CLOCK), number(self.world.level.day_time)];
        let message = Text::translate("commands.time.set.absolute", arguments);
        self.report(source, &message);
    }

    /// Tells who asked for it when the world is on the disk.
    pub(in crate::game) fn finish_saving(&mut self) {
        let Some(saving) = &mut self.saving else {
            return;
        };
        let is_failed = match &mut saving.check {
            None => true,
            Some(check) => match check.unsaved() {
                Some(unsaved) => unsaved > 0,
                None => return,
            },
        };
        let source = match saving.source {
            Source::Player(id) if !self.players.contains_key(&id) => Source::Console,
            source => source,
        };
        self.saving = None;
        if is_failed {
            self.answer(source, &text("commands.save.failed").color("red"));
        } else {
            self.report(source, &text("commands.save.success"));
        }
    }
}
