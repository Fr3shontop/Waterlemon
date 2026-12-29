//! Messages between players.

use tracing::info;
use waterlemon_protocol::play::Clientbound;
use waterlemon_protocol::text::Text;

use super::Game;
use super::commands::{MANY_MESSAGES, Source, english};

pub const ILLEGAL_CHARACTERS: &str = "multiplayer.disconnect.illegal_characters";
pub const SPAM: &str = "disconnect.spam";
/// How many messages a player can send at once. Afterwards it is one per
/// second.
const MAX_MESSAGES: u32 = 9;

/// Whether the client could have sent this: no control characters and no codes
/// for colors.
pub fn is_allowed(message: &str) -> bool {
    !message
        .chars()
        .any(|character| matches!(character, '\0'..' ' | '\u{7F}' | '§'))
}

impl Game {
    pub(super) fn chat(&mut self, id: i32, message: String) {
        if let Some(name) = self.accept_message(id, &message) {
            let arguments = [name, message].map(Text::literal);
            self.announce(&Text::translate("chat.type.text", arguments));
        }
    }

    /// Runs a command that a player has typed.
    pub(super) fn chat_command(&mut self, id: i32, command: &str) {
        if self.accept_message(id, command).is_some() {
            self.run_command(Source::Player(id), command);
        }
    }

    /// Returns the name of the player, or `None` after ending the session if
    /// the message is not acceptable.
    fn accept_message(&mut self, id: i32, message: &str) -> Option<String> {
        if !is_allowed(message) {
            self.disconnect(id, ILLEGAL_CHARACTERS);
            return None;
        }
        let has_limit = !self.may(Source::Player(id), MANY_MESSAGES);
        let player = self.players.get_mut(&id)?;
        if has_limit && !player.messages.allows(MAX_MESSAGES) {
            self.disconnect(id, SPAM);
            return None;
        }
        Some(player.profile.name.clone())
    }

    /// Shows a message to all players and in the log.
    pub(super) fn announce(&mut self, message: &Text) {
        info!("{}", message.plain(&english));
        self.broadcast(&Clientbound::Message(message));
    }

    /// Tells everybody that a player joins or leaves. The log says more about it
    /// in other places.
    pub(super) fn announce_player(&mut self, key: &'static str, name: &str) {
        let message = Text::translate(key, [Text::literal(name)]).color("yellow");
        self.broadcast(&Clientbound::Message(&message));
    }
}
