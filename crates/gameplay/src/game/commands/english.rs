//! The messages for the console. Clients have their own texts for these keys.

use std::borrow::Cow;

/// The text for a translation key, with `{0}` in place of the first argument.
pub fn english(key: &str) -> Option<Cow<'static, str>> {
    let text = match key {
        "argument.entity.invalid" => "This is neither a name nor a UUID",
        "argument.entity.notfound.entity" => "Nobody was found",
        "argument.entity.notfound.player" => "There is no such player",
        "argument.entity.selector.missing" => "The kind of the selector is missing",
        "argument.entity.selector.not_allowed" => "You may not use selectors",
        "argument.entity.selector.unknown" => "There is no selector '{0}'",
        "argument.entity.toomany" => "Only one entity is possible, but this can be several",
        "argument.gamemode.invalid" => "There is no game mode '{0}'",
        "argument.id.invalid" => "This is not a valid ID",
        "argument.integer.big" => "The number must be at most {0}, but it is {1}",
        "argument.integer.low" => "The number must be at least {0}, but it is {1}",
        "argument.item.id.invalid" => "There is no item '{0}'",
        "argument.player.entities" => "Only players are possible, but this can be something else",
        "argument.player.toomany" => "Only one player is possible, but this can be several",
        "argument.player.unknown" => "The player is unknown",
        "argument.pos.missing.double" => "A coordinate is missing",
        "argument.pos.missing.int" => "The position of a block is missing",
        "argument.pos.mixed" => "Coordinates with and without '^' cannot be mixed",
        "argument.pos.outofworld" => "This place is not in the world",
        "argument.pos3d.incomplete" => "Three coordinates are needed",
        "argument.rotation.incomplete" => "Two angles are needed",
        "argument.time.invalid_unit" => "This is not a unit of time",
        "argument.time.tick_count_too_low" => "At least {0} ticks are needed, but it is {1}",
        "chat.type.admin" => "[{0}: {1}]",
        "chat.type.announcement" => "[{0}] {1}",
        "chat.type.text" => "<{0}> {1}",
        "command.context.here" => "<--[HERE]",
        "command.expected.separator" => "A space must follow after an argument",
        "command.failed" => "The command has failed because of a mistake in the server",
        "command.unknown.argument" => "This argument is wrong:",
        "command.unknown.command" => "There is no such command, or something is missing:",
        "commands.ban.failed" => "Nothing changed, the player was banned before",
        "commands.ban.success" => "{0} is banned: {1}",
        "commands.banlist.entry" => "{0} was banned by {1}: {2}",
        "commands.banlist.list" => "Number of bans: {0}",
        "commands.banlist.none" => "Nobody is banned",
        "commands.deop.failed" => "Nothing changed, the player does not have this role",
        "commands.deop.success" => "{0} no longer has the role admin",
        "commands.gamemode.success.other" => "The game mode of {0} is {1} now",
        "commands.gamemode.success.self" => "Your game mode is {0} now",
        "commands.give.failed.toomanyitems" => "At most {0} {1} can be given at once",
        "commands.give.success.multiple" => "{2} players got {0} {1}",
        "commands.give.success.single" => "{2} got {0} {1}",
        "commands.help.failed" => "There is no such command, or you may not use it",
        "commands.kick.success" => "{0} was kicked: {1}",
        "commands.kill.success.multiple" => "{0} entities died",
        "commands.kill.success.single" => "{0} died",
        "commands.list.nameAndId" => "{0} ({1})",
        "commands.list.players" => "{0} of {1} players are online: {2}",
        "commands.message.display.incoming" => "From {0}: {1}",
        "commands.message.display.outgoing" => "To {0}: {1}",
        "commands.op.failed" => "Nothing changed, the player has this role already",
        "commands.op.success" => "{0} has the role admin now",
        "commands.pardon.failed" => "Nothing changed, the player is not banned",
        "commands.pardon.success" => "{0} is no longer banned",
        "commands.save.failed" => "The world could not be saved, the reason is in the log",
        "commands.save.saving" => "Saving the world",
        "commands.save.success" => "The world is saved",
        "commands.seed.success" => "Seed: {0}",
        "commands.setworldspawn.success" => "New players start at {0}, {1}, {2} now",
        "commands.stop.stopping" => "The server stops",
        "commands.teleport.invalidPosition" => "This place is too far away",
        "commands.teleport.success.entity.multiple" => "{0} players are at {1} now",
        "commands.teleport.success.entity.single" => "{0} is at {1} now",
        "commands.teleport.success.location.multiple" => "{0} players are at {1}, {2}, {3} now",
        "commands.teleport.success.location.single" => "{0} is at {1}, {2}, {3} now",
        "commands.tick.query.percentiles" => {
            "Median: {0} ms, 95%: {1} ms, 99%: {2} ms, of the last {3} ticks"
        }
        "commands.tick.query.rate.running" => {
            "Target: {0} ticks per second. Average per tick: {1} ms of {2} ms"
        }
        "commands.tick.status.lagging" => "The game runs, but too slowly",
        "commands.tick.status.running" => "The game runs normally",
        "commands.time.query.absolute" => "{0} is at {1} ticks",
        "commands.time.query.gametime" => "The world is {0} ticks old",
        "commands.time.set.absolute" => "{0} is at {1} ticks now",
        "commands.time.set.already_at_time" => "Nothing changed, {0} is at {1} ticks already",
        "commands.time.set.already_at_time_marker" => "Nothing changed, {0} is at {1} already",
        "commands.time.set.time_marker" => "{0} is at {1} now",
        "death.attack.fall" | "death.fell.accident.generic" => "{0} fell too far",
        "death.attack.genericKill" => "{0} was killed by a command",
        "death.attack.outOfWorld" => "{0} fell into the void",
        "death.attack.player" => "{0} was killed by {1}",
        "entity.minecraft.falling_block_type" => "Falling {0}",
        "gameMode.changed" => "Your game mode changed to {0}",
        "gameMode.adventure" => "Adventure",
        "gameMode.creative" => "Creative",
        "gameMode.spectator" => "Spectator",
        "gameMode.survival" => "Survival",
        "multiplayer.disconnect.banned" => "You are banned",
        "multiplayer.disconnect.banned.reason" => "You are banned: {0}",
        "multiplayer.disconnect.banned.reason.default" => "no reason was given",
        "multiplayer.disconnect.illegal_characters" => "Some characters are not allowed",
        "multiplayer.disconnect.kicked" => "no reason was given",
        "multiplayer.disconnect.not_whitelisted" => "You have no role that may join",
        "multiplayer.player.joined" => "{0} joined",
        "multiplayer.player.left" => "{0} left",
        "parsing.double.expected" | "parsing.float.expected" | "parsing.int.expected" => {
            "A number is missing"
        }
        "parsing.double.invalid" | "parsing.float.invalid" | "parsing.int.invalid" => {
            "'{0}' is not a valid number"
        }
        "parsing.quote.escape" => "'\\{0}' has no meaning between quotes",
        "parsing.quote.expected.end" => "The quote at the end is missing",
        "permissions.requires.player" => "Only a player can do this",
        _ => return name(key).map(Cow::Owned),
    };
    Some(text.into())
}

/// The name of a block or an item, made of its ID.
fn name(key: &str) -> Option<String> {
    let id = ["block.minecraft.", "item.minecraft."]
        .iter()
        .find_map(|start| key.strip_prefix(start))?;
    let words = id.split('_').map(|word| {
        let (first, rest) = word.split_at_checked(1).unwrap_or((word, ""));
        first.to_uppercase() + rest
    });
    Some(words.collect::<Vec<_>>().join(" "))
}
