//! Commands of the players and of the console.
//!
//! Everything runs on the thread of the game. The permissions are checked while
//! a command is read: what somebody may not use does not exist for them.

mod admin;
mod english;
mod players;
mod world;

use tracing::{error, info, warn};
use uuid::Uuid;
use waterlemon_commands::{Commands, Node, SELECTORS, Selector, Value};
use waterlemon_common::{GameProfile, Rotation, Vec3};
use waterlemon_permissions::Roles;
use waterlemon_protocol::play::{ArgumentType, Clientbound};
use waterlemon_protocol::text::Text;

pub use english::english;
pub use world::Saving;

use super::Game;
use super::chat::{ILLEGAL_CHARACTERS, is_allowed};
use crate::MAX_WAITING_COMMANDS;
use crate::entities::Kind;

/// The longest command, in bytes. Clients let their players type 256 characters.
pub const MAX_COMMAND_LENGTH: usize = 2048;
/// How many players are known by their names after they left.
pub const MAX_KNOWN: usize = 1000;

/// The permission to be on the server
pub const JOIN: &str = "server.join";
/// The permission to see what others change with commands
const FEEDBACK: &str = "server.feedback";
/// The permission to send messages and commands without a limit
pub const MANY_MESSAGES: &str = "server.spam";
/// The client lets its player use the key for the game mode and complete
/// selectors from this level on.
const GAME_MASTER: u8 = 2;

/// All commands with what they do.
pub type CommandTree = Commands<Run, Choices>;
type CommandNode = Node<Run, Choices>;
/// Does what a command says. There is a value for every argument.
pub type Run = fn(&mut Game, Source, &[Value]) -> Answer;
/// The source gets to see an error.
pub type Answer = Result<(), Text>;

/// Who runs a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Console,
    /// The ID of the entity
    Player(i32),
}

/// Words for an argument that clients do not know.
#[derive(Debug, Clone, Copy)]
pub enum Choices {
    Commands,
    Roles,
    /// Known players with the role that `/op` gives
    Admins,
    /// Players on the server without it
    Others,
    Banned,
}

/// A player who does not have to be on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    id: Uuid,
    name: String,
}

pub fn all_commands() -> CommandTree {
    let mut commands = Commands::default();
    let lists = [players::commands(), world::commands(), admin::commands()];
    lists
        .into_iter()
        .flatten()
        .for_each(|command| commands.add(command));
    commands
}

/// Warns about permissions in the configuration that do not exist.
pub fn check_roles(roles: &Roles, commands: &CommandTree) {
    let known = [JOIN, FEEDBACK, MANY_MESSAGES, SELECTORS];
    let known: Vec<_> = known.into_iter().chain(commands.permissions()).collect();
    for (role, rule) in roles.rules() {
        let is_known = match rule.strip_suffix('*') {
            Some(group) => known.iter().any(|name| name.starts_with(group)),
            None => known.contains(&rule),
        };
        if !is_known {
            warn!(role, permission = rule, "there is no such permission");
        }
    }
}

/// A command that needs the permission with the same name.
fn command(name: &str) -> CommandNode {
    alias(name, name)
}

/// Another name for the command `of`
fn alias(name: &str, of: &str) -> CommandNode {
    Node::literal(name).needs(format!("command.{of}"))
}

fn literal(name: &str) -> CommandNode {
    Node::literal(name)
}

fn argument(name: &str, kind: ArgumentType) -> CommandNode {
    Node::argument(name, kind)
}

fn entities() -> ArgumentType {
    ArgumentType::Entities {
        is_single: false,
        only_players: false,
    }
}

fn several_players() -> ArgumentType {
    ArgumentType::Entities {
        is_single: false,
        only_players: true,
    }
}

fn one_player() -> ArgumentType {
    ArgumentType::Entities {
        is_single: true,
        only_players: true,
    }
}

/// A message without arguments
fn text(key: &'static str) -> Text {
    Text::translate(key, [])
}

fn number(number: impl ToString) -> Text {
    Text::literal(number.to_string())
}

/// All texts with commas between them.
fn joined(texts: impl IntoIterator<Item = Text>) -> Text {
    let mut all = Text::literal("");
    for (index, text) in texts.into_iter().enumerate() {
        if index > 0 {
            all = all.append(Text::literal(", "));
        }
        all = all.append(text);
    }
    all
}

/// The name of an item in the language of the client. Brackets separate it from
/// the rest of the message.
fn item_name(item: u16) -> Text {
    let name = waterlemon_data::registries::ITEM
        .entries
        .get(usize::from(item));
    let name = name.copied().unwrap_or_default().replace(':', ".");
    let facts = waterlemon_data::item_facts(item);
    let is_block = facts.is_some_and(|facts| facts.is_named_like_block);
    let kind = if is_block { "block" } else { "item" };
    Text::translate(format!("{kind}.{name}"), [])
}

/// The structure of a command does not fit to what it does.
fn unexpected(values: &[Value]) -> Text {
    error!(?values, "a command has the wrong arguments");
    text("command.failed")
}

impl Game {
    /// Runs the commands that were typed into the console since the last tick.
    pub(super) fn run_console(&mut self) {
        // The queue may be filled again in the meantime.
        for _ in 0..MAX_WAITING_COMMANDS {
            let Ok(line) = self.console.try_recv() else {
                return;
            };
            let command = line.trim();
            let command = command.strip_prefix('/').unwrap_or(command);
            if command.is_empty() {
                continue;
            }
            if is_allowed(command) {
                self.run_command(Source::Console, command);
            } else {
                self.answer(Source::Console, &text(ILLEGAL_CHARACTERS));
            }
        }
    }

    /// Runs a command without its slash.
    pub(super) fn run_command(&mut self, source: Source, command: &str) {
        if command.len() > MAX_COMMAND_LENGTH {
            let error = Text::literal("The command is too long");
            return self.answer(source, &error.color("red"));
        }
        let may = |permission: &str| self.may(source, permission);
        match self.commands.parse(command, &may) {
            Ok((run, values)) => {
                if let Err(error) = run(self, source, &values) {
                    self.answer(source, &error.color("red"));
                }
            }
            Err(error) => {
                self.answer(source, &error.message.clone().color("red"));
                self.answer(source, &error.place(command));
            }
        }
        if !self.save_permissions() {
            let error = "The change was not saved and counts until the server stops. \
                The reason is in the log.";
            self.answer(source, &Text::literal(error).color("red"));
        }
    }

    /// Writes the roles and bans if they have changed. Returns `false` if that
    /// is not possible.
    pub(super) fn save_permissions(&mut self) -> bool {
        let result = self.permissions.save();
        if let Err(error) = &result {
            error!("{error}");
        }
        result.is_ok()
    }

    pub(super) fn may(&self, source: Source, permission: &str) -> bool {
        match source {
            Source::Console => true,
            Source::Player(id) => {
                let player = self.players.get(&id);
                player.is_some_and(|player| self.permissions.allows(player.profile.id, permission))
            }
        }
    }

    /// Tells the source what a command has done.
    fn answer(&mut self, source: Source, message: &Text) {
        match source {
            Source::Console => info!("{}", message.plain(&english)),
            Source::Player(id) => {
                if let Some(player) = self.players.get_mut(&id) {
                    player.send(&Clientbound::Message(message));
                }
            }
        }
    }

    /// Tells the source what a command has changed, and everybody who may know
    /// it.
    fn report(&mut self, source: Source, message: &Text) {
        self.answer(source, message);
        let arguments = [self.name(source), message.clone()];
        let report = Text::translate("chat.type.admin", arguments);
        if source != Source::Console {
            info!("{}", report.plain(&english));
        }
        let report = report.color("gray").italic();
        for (id, player) in &mut self.players {
            if source != Source::Player(*id) && self.permissions.allows(player.profile.id, FEEDBACK)
            {
                player.send(&Clientbound::Message(&report));
            }
        }
    }

    fn name(&self, source: Source) -> Text {
        match source {
            Source::Console => Text::literal("Server"),
            Source::Player(id) => self.entity_name(id),
        }
    }

    /// The name of a player or of another entity
    fn entity_name(&self, id: i32) -> Text {
        if let Some(player) = self.players.get(&id) {
            return Text::literal(&player.profile.name);
        }
        match self.world.entities.get(&id).map(|entity| &entity.kind) {
            Some(Kind::Item { stack, .. }) => item_name(stack.item),
            Some(Kind::FallingBlock { state, .. }) => {
                let block = format!("block.{}", state.block().name.replace(':', "."));
                let block = Text::translate(block, []);
                Text::translate("entity.minecraft.falling_block_type", [block])
            }
            None => Text::literal(""),
        }
    }

    /// The player who runs the command
    fn own_id(&self, source: Source) -> Result<i32, Text> {
        match source {
            Source::Player(id) => Ok(id),
            Source::Console => Err(text("permissions.requires.player")),
        }
    }

    /// Where relative coordinates start.
    fn place_of(&self, source: Source) -> (Vec3, Rotation) {
        let player = match source {
            Source::Player(id) => self.players.get(&id),
            Source::Console => None,
        };
        match player {
            Some(player) => (player.position.position(), player.position.rotation()),
            None => (self.world.level.spawn.corner(), Rotation::default()),
        }
    }

    /// The players that are meant, at least one.
    fn find_players(&mut self, source: Source, selector: &Selector) -> Result<Vec<i32>, Text> {
        let mut found = self.find(source, selector);
        found.retain(|id| self.players.contains_key(id));
        if found.is_empty() {
            return Err(text("argument.entity.notfound.player"));
        }
        Ok(found)
    }

    /// The players and other entities that are meant, at least one.
    fn find_entities(&mut self, source: Source, selector: &Selector) -> Result<Vec<i32>, Text> {
        let found = self.find(source, selector);
        if found.is_empty() {
            return Err(text("argument.entity.notfound.entity"));
        }
        Ok(found)
    }

    fn find(&mut self, source: Source, selector: &Selector) -> Vec<i32> {
        let players = self.players.iter();
        let alive = players
            .clone()
            .filter(|(_, player)| !player.health.is_dead())
            .map(|(id, player)| (*id, player.position.position()));
        let others = self.world.entities.iter();
        let others = others.map(|(id, entity)| (*id, entity.position));
        let from = self.place_of(source).0;
        let nearest = |found: &mut dyn Iterator<Item = (i32, Vec3)>| {
            let distance = |position: Vec3| (position - from).length_squared();
            let nearest = found.min_by(|(_, a), (_, b)| distance(*a).total_cmp(&distance(*b)));
            nearest.map(|(id, _)| id)
        };
        let one = match selector {
            Selector::AllPlayers => return players.map(|(id, _)| *id).collect(),
            Selector::AllEntities => return alive.chain(others).map(|(id, _)| id).collect(),
            Selector::NearestPlayer => nearest(&mut { alive }),
            Selector::NearestEntity => nearest(&mut alive.chain(others)),
            Selector::RandomPlayer => {
                let alive: Vec<_> = alive.map(|(id, _)| id).collect();
                let count = alive.len() as u64;
                let index = (count > 0).then(|| self.world.random.below(count));
                index.and_then(|index| alive.get(index as usize).copied())
            }
            Selector::Own => self.own_id(source).ok(),
            Selector::Name(name) => {
                let mut players = players;
                let found =
                    players.find(|(_, player)| player.profile.name.eq_ignore_ascii_case(name));
                found.map(|(id, _)| *id)
            }
            Selector::Id(uuid) => {
                let players = players.map(|(id, player)| (*id, player.profile.id));
                let entities = self.world.entities.iter();
                let entities = entities.map(|(id, entity)| (*id, entity.uuid));
                let found = players.chain(entities).find(|(_, other)| other == uuid);
                found.map(|(id, _)| id)
            }
        };
        one.into_iter().collect()
    }

    /// The accounts that are meant, at least one. They do not have to be on the
    /// server.
    fn find_accounts(&mut self, source: Source, selector: &Selector) -> Result<Vec<Known>, Text> {
        let found = match selector {
            Selector::Name(name) => self.find_by_name(name),
            Selector::Id(id) => Some(Known {
                id: *id,
                name: self.known_name(*id).unwrap_or_else(|| id.to_string()),
            }),
            _ => {
                let players = self.find_players(source, selector)?;
                let players = players.iter().filter_map(|id| self.players.get(id));
                return Ok(players.map(|player| Known::from(&player.profile)).collect());
            }
        };
        found
            .map(|account| vec![account])
            .ok_or_else(|| text("argument.player.unknown"))
    }

    /// Finds players who are on the server, have a role or a ban, or were here
    /// since the server started. Without verified accounts the name is enough.
    fn find_by_name(&self, name: &str) -> Option<Known> {
        let mut profiles = self.players.values().map(|player| &player.profile);
        if let Some(online) = profiles.find(|online| online.name.eq_ignore_ascii_case(name)) {
            return Some(online.into());
        }
        // The file can contain a name that belongs to somebody else by now.
        let mut known = self.known.iter().rev();
        if let Some(known) = known.find(|known| known.name.eq_ignore_ascii_case(name)) {
            return Some(known.clone());
        }
        if let Some((id, name)) = self.permissions.find(name) {
            let name = name.into();
            return Some(Known { id, name });
        }
        let is_enough = !self.settings.online_mode && GameProfile::is_valid_name(name);
        is_enough.then(|| (&GameProfile::offline(name)).into())
    }

    fn known_name(&self, id: Uuid) -> Option<String> {
        let known = self.known.iter().find(|known| known.id == id);
        let name = known.map(|known| known.name.as_str());
        name.or_else(|| self.permissions.name(id)).map(Into::into)
    }

    /// Remembers the name of a player, also of one who may not join.
    pub(super) fn remember(&mut self, profile: &GameProfile) {
        self.permissions.rename(profile.id, &profile.name);
        self.known.retain(|known| known.id != profile.id);
        if self.known.len() >= MAX_KNOWN {
            self.known.pop_front();
        }
        self.known.push_back(profile.into());
    }

    /// Tells the client of a player which commands there are and what it may do
    /// by itself.
    pub(super) fn show_commands(&mut self, id: i32) {
        let may = |permission: &str| self.may(Source::Player(id), permission);
        let is_game_master = may(SELECTORS) || may("command.gamemode");
        let level = if is_game_master { GAME_MASTER } else { 0 };
        let everybody_may = |permission: &str| self.permissions.roles().everybody_may(permission);
        let nodes = self.commands.nodes(&may, &everybody_may);
        if let Some(player) = self.players.get_mut(&id) {
            player.send(&Clientbound::PermissionLevel { player: id, level });
            player.send(&Clientbound::Commands(&nodes));
        }
    }

    /// Completes the last command that every player has started to type.
    pub(super) fn complete_commands(&mut self) {
        let ids: Vec<_> = self.players.keys().copied().collect();
        for id in ids {
            let player = self.players.get_mut(&id);
            let Some((question, input)) = player.and_then(|player| player.question.take()) else {
                continue;
            };
            if input.len() > MAX_COMMAND_LENGTH {
                continue;
            }
            let may = |permission: &str| self.may(Source::Player(id), permission);
            let choices = |choices: &Choices| self.choices(*choices, &may);
            let suggestions = self.commands.suggest(&input, &may, choices);
            if let Some(player) = self.players.get_mut(&id) {
                player.send(&Clientbound::Suggestions {
                    id: question,
                    start: suggestions.start as i32,
                    length: suggestions.length as i32,
                    texts: &suggestions.texts,
                });
            }
        }
    }

    fn choices(&self, choices: Choices, may: &dyn Fn(&str) -> bool) -> Vec<String> {
        let players = self.players.values().map(|player| &player.profile);
        match choices {
            Choices::Commands => self.commands.names(may).map(Into::into).collect(),
            Choices::Roles => {
                let roles = self.permissions.roles().names();
                let roles = roles.filter(|role| *role != Roles::EVERYBODY);
                roles.map(Into::into).collect()
            }
            Choices::Admins => {
                let admins = self.permissions.with_role(Roles::ADMIN);
                admins.map(Into::into).collect()
            }
            Choices::Others => {
                let is_admin = |profile: &&GameProfile| {
                    let mut roles = self.permissions.roles_of(profile.id);
                    roles.any(|role| role == Roles::ADMIN)
                };
                let others = players.filter(|profile| !is_admin(profile));
                others.map(|profile| profile.name.clone()).collect()
            }
            Choices::Banned => {
                let banned = self.permissions.banned();
                banned.map(|(name, _)| name.into()).collect()
            }
        }
    }

    /// Why a player may not join.
    pub(super) fn refusal(&self, player: Uuid) -> Option<Text> {
        if let Some(ban) = self.permissions.ban_of(player) {
            let reason = admin::reason_of(ban);
            let key = "multiplayer.disconnect.banned.reason";
            return Some(Text::translate(key, [reason]));
        }
        let may_join = self.permissions.allows(player, JOIN);
        (!may_join).then(|| text("multiplayer.disconnect.not_whitelisted"))
    }

    /// Ends the session of a player, even if it has not begun completely.
    fn end_session(&mut self, player: Uuid, reason: &Text) {
        let mut players = self.players.iter();
        let online = players.find(|(_, online)| online.profile.id == player);
        if let Some(id) = online.map(|(id, _)| *id) {
            self.kick(id, reason.clone());
        }
        let arriving = &mut self.arriving;
        for arrival in arriving.extract_if(.., |arrival| arrival.player.profile.id == player) {
            arrival.refuse(reason.clone());
        }
    }
}

impl From<&GameProfile> for Known {
    fn from(profile: &GameProfile) -> Self {
        Self {
            id: profile.id,
            name: profile.name.clone(),
        }
    }
}

impl From<&Known> for Text {
    fn from(known: &Known) -> Self {
        Self::literal(&known.name)
    }
}
