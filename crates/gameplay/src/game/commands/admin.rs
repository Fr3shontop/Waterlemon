//! Commands about roles and bans, and about the server itself.

use std::time::Duration;

use uuid::Uuid;
use waterlemon_commands::Value;
use waterlemon_permissions::{Ban, Roles};
use waterlemon_protocol::play::ArgumentType;
use waterlemon_protocol::text::Text;

use super::{
    Answer, Choices, CommandNode, Known, Source, argument, command, english, joined, literal,
    number, several_players, text, unexpected,
};
use crate::TICK;
use crate::game::Game;

pub fn commands() -> Vec<CommandNode> {
    let accounts = |choices: Option<Choices>| {
        let accounts = argument("targets", ArgumentType::Profiles);
        match choices {
            Some(choices) => accounts.choices(choices),
            None => accounts,
        }
    };
    let role = || argument("role", ArgumentType::Word).choices(Choices::Roles);
    vec![
        command("kick").then(
            argument("targets", several_players())
                .runs(kick)
                .then(argument("reason", ArgumentType::Text).runs(kick)),
        ),
        command("ban").then(
            accounts(None)
                .runs(ban)
                .then(argument("reason", ArgumentType::Text).runs(ban)),
        ),
        command("pardon").then(accounts(Some(Choices::Banned)).runs(pardon)),
        command("banlist").runs(list_bans),
        command("op").then(accounts(Some(Choices::Others)).runs(op)),
        command("deop").then(accounts(Some(Choices::Admins)).runs(deop)),
        command("role")
            .then(literal("add").then(accounts(None).then(role().runs(add_role))))
            .then(literal("remove").then(accounts(None).then(role().runs(remove_role))))
            .then(
                literal("list")
                    .runs(list_roles)
                    .then(accounts(None).runs(list_roles)),
            ),
        command("tick").then(literal("query").runs(show_ticks)),
        command("stop").runs(stop),
    ]
}

/// The text for a banned player
pub fn reason_of(ban: &Ban) -> Text {
    match &ban.reason {
        Some(reason) => Text::literal(reason),
        None => text("multiplayer.disconnect.banned.reason.default"),
    }
}

fn kick(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let (who, reason) = match values {
        [Value::Entities(who)] => (who, text("multiplayer.disconnect.kicked")),
        [Value::Entities(who), Value::Text(reason)] => (who, Text::literal(reason)),
        _ => return Err(unexpected(values)),
    };
    let players = game.find_players(source, who)?;
    let accounts = players.iter().filter_map(|id| game.players.get(id));
    game.check_ranks(source, accounts.map(|player| player.profile.id))?;
    for id in players {
        let name = game.entity_name(id);
        game.kick(id, reason.clone());
        let arguments = [name, reason.clone()];
        game.report(source, &Text::translate("commands.kick.success", arguments));
    }
    Ok(())
}

fn ban(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let (who, reason) = match values {
        [Value::Profiles(who)] => (who, None),
        [Value::Profiles(who), Value::Text(reason)] => (who, Some(reason.clone())),
        _ => return Err(unexpected(values)),
    };
    let ban = Ban {
        reason,
        by: game.name(source).plain(&english),
    };
    let mut is_changed = false;
    let accounts = game.find_accounts(source, who)?;
    game.check_ranks(source, accounts.iter().map(|account| account.id))?;
    for account in accounts {
        if game.permissions.ban(account.id, &account.name, ban.clone()) {
            is_changed = true;
            game.end_session(account.id, &text("multiplayer.disconnect.banned"));
            let arguments = [Text::from(&account), reason_of(&ban)];
            game.report(source, &Text::translate("commands.ban.success", arguments));
        }
    }
    changed_or(is_changed, "commands.ban.failed")
}

fn pardon(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let [Value::Profiles(who)] = values else {
        return Err(unexpected(values));
    };
    let mut is_changed = false;
    for account in game.find_accounts(source, who)? {
        if game.permissions.pardon(account.id) {
            is_changed = true;
            let message = Text::translate("commands.pardon.success", [Text::from(&account)]);
            game.report(source, &message);
        }
    }
    changed_or(is_changed, "commands.pardon.failed")
}

/// A command that changes nothing has failed.
fn changed_or(is_changed: bool, key: &'static str) -> Answer {
    if is_changed { Ok(()) } else { Err(text(key)) }
}

fn list_bans(game: &mut Game, source: Source, _: &[Value]) -> Answer {
    let bans = game.permissions.banned().map(|(name, ban)| {
        let arguments = [Text::literal(name), Text::literal(&ban.by), reason_of(ban)];
        Text::translate("commands.banlist.entry", arguments)
    });
    let bans: Vec<_> = bans.collect();
    if bans.is_empty() {
        game.answer(source, &text("commands.banlist.none"));
        return Ok(());
    }
    let count = number(bans.len());
    game.answer(source, &Text::translate("commands.banlist.list", [count]));
    for ban in bans {
        game.answer(source, &ban);
    }
    Ok(())
}

fn op(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let [Value::Profiles(who)] = values else {
        return Err(unexpected(values));
    };
    let mut is_changed = false;
    for account in game.find_accounts(source, who)? {
        if game.change_role(source, &account, Roles::ADMIN, true)? {
            is_changed = true;
            let message = Text::translate("commands.op.success", [Text::from(&account)]);
            game.report(source, &message);
        }
    }
    changed_or(is_changed, "commands.op.failed")
}

fn deop(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let [Value::Profiles(who)] = values else {
        return Err(unexpected(values));
    };
    let mut is_changed = false;
    for account in game.find_accounts(source, who)? {
        if game.change_role(source, &account, Roles::ADMIN, false)? {
            is_changed = true;
            let message = Text::translate("commands.deop.success", [Text::from(&account)]);
            game.report(source, &message);
        }
    }
    changed_or(is_changed, "commands.deop.failed")
}

fn add_role(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let [Value::Profiles(who), Value::Text(role)] = values else {
        return Err(unexpected(values));
    };
    if role == Roles::EVERYBODY {
        let error = format!("Every player has the role {role}");
        return Err(Text::literal(error));
    }
    if !game.permissions.roles().contains(role) {
        return Err(Text::literal(format!("There is no role {role}")));
    }
    let mut is_changed = false;
    for account in game.find_accounts(source, who)? {
        if game.change_role(source, &account, role, true)? {
            is_changed = true;
            let message = format!("{} has the role {role} now", account.name);
            game.report(source, &Text::literal(message));
        }
    }
    changed_or(is_changed, "commands.op.failed")
}

fn remove_role(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let [Value::Profiles(who), Value::Text(role)] = values else {
        return Err(unexpected(values));
    };
    let mut is_changed = false;
    for account in game.find_accounts(source, who)? {
        if game.change_role(source, &account, role, false)? {
            is_changed = true;
            let message = format!("{} no longer has the role {role}", account.name);
            game.report(source, &Text::literal(message));
        }
    }
    changed_or(is_changed, "commands.deop.failed")
}

fn list_roles(game: &mut Game, source: Source, values: &[Value]) -> Answer {
    let list = |roles: Vec<&str>| joined(roles.into_iter().map(Text::literal)).plain(&english);
    let lines = match values {
        [] => {
            let roles = list(game.permissions.roles().names().collect());
            vec![format!("These roles exist: {roles}")]
        }
        [Value::Profiles(who)] => {
            let accounts = game.find_accounts(source, who)?;
            let lines = accounts.iter().map(|Known { id, name }| {
                let roles: Vec<_> = game.permissions.roles_of(*id).collect();
                if roles.is_empty() {
                    format!("{name} has no role apart from {}", Roles::EVERYBODY)
                } else {
                    format!("{name} has these roles: {}", list(roles))
                }
            });
            lines.collect()
        }
        _ => return Err(unexpected(values)),
    };
    for line in lines {
        game.answer(source, &Text::literal(line));
    }
    Ok(())
}

fn show_ticks(game: &mut Game, source: Source, _: &[Value]) -> Answer {
    let Some(recent) = game.metrics.recent() else {
        return Err(Text::literal("There are no ticks to show yet"));
    };
    let ms = |time: Duration| Text::literal(format!("{:.1}", time.as_secs_f64() * 1000.0));
    let rate = Text::literal(format!("{:.1}", 1.0 / TICK.as_secs_f64()));
    let status = if recent.average > TICK {
        "commands.tick.status.lagging"
    } else {
        "commands.tick.status.running"
    };
    game.answer(source, &text(status));
    let rate = Text::translate(
        "commands.tick.query.rate.running",
        [rate, ms(recent.average), ms(TICK)],
    );
    game.answer(source, &rate);
    let [p50, p95, p99] = recent.percentiles.map(ms);
    let percentiles = Text::translate(
        "commands.tick.query.percentiles",
        [p50, p95, p99, number(recent.count)],
    );
    game.answer(source, &percentiles);
    Ok(())
}

fn stop(game: &mut Game, source: Source, _: &[Value]) -> Answer {
    game.report(source, &text("commands.stop.stopping"));
    // The server ends all sessions and stops the game when nobody can join any
    // more.
    game.joins.close();
    Ok(())
}

impl Game {
    /// Refuses to do something if one of the players has permissions that the
    /// source does not have. Otherwise a moderator could ban an administrator.
    fn check_ranks(&self, source: Source, players: impl Iterator<Item = Uuid>) -> Answer {
        let mut roles = players.flat_map(|player| self.permissions.roles_of(player));
        roles.try_for_each(|role| self.check_role(source, role))
    }

    /// Refuses to handle a role with permissions that the source does not have.
    fn check_role(&self, source: Source, role: &str) -> Answer {
        let is_enough = match source {
            Source::Console => true,
            Source::Player(id) => {
                let player = self.players.get(&id);
                player.is_some_and(|player| self.permissions.covers(player.profile.id, role))
            }
        };
        if is_enough {
            return Ok(());
        }
        let error = "You may not do this, because you do not have all permissions of the role";
        Err(Text::literal(format!("{error} {role}")))
    }

    /// Gives a role to a player or takes it away. Returns whether that is a
    /// change.
    fn change_role(
        &mut self,
        source: Source,
        Known { id, name }: &Known,
        role: &str,
        is_given: bool,
    ) -> Result<bool, Text> {
        self.check_role(source, role)?;
        let is_changed = if is_given {
            self.permissions.add_role(*id, name, role)
        } else {
            self.permissions.remove_role(*id, role)
        };
        let mut players = self.players.iter();
        let online = players.find(|(_, player)| player.profile.id == *id);
        if let Some(online) = online.map(|(online, _)| *online)
            && is_changed
        {
            self.show_commands(online);
        }
        Ok(is_changed)
    }
}
