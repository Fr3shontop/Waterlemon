//! Messages between players.

use tracing::info;
use waterlemon_protocol::play::Clientbound;
use waterlemon_protocol::text::Text;

use super::Game;

pub const ILLEGAL_CHARACTERS: &str = "multiplayer.disconnect.illegal_characters";
pub const SPAM: &str = "disconnect.spam";
/// How many messages a player can send at once. Afterwards it is one per
/// second.
const MAX_MESSAGES: u32 = 9;

/// Whether the client could have sent this: no control characters and no codes
/// for colors.
fn is_allowed(message: &str) -> bool {
    !message
        .chars()
        .any(|character| matches!(character, '\0'..' ' | '\u{7F}' | '§'))
}

impl Game {
    pub(super) fn chat(&mut self, id: i32, message: String) {
        if let Some(name) = self.accept_message(id, &message) {
            info!(player = name, message, "chat");
            let arguments = [name, message].map(Text::literal);
            self.announce(&Text::translate("chat.type.text", arguments));
        }
    }

    pub(super) fn run_command(&mut self, id: i32, command: &str) {
        if self.accept_message(id, command).is_some()
            && let Some(player) = self.players.get_mut(&id)
        {
            let answer = Text::translate("command.unknown.command", []).color("red");
            player.send(&Clientbound::Message(&answer));
        }
    }

    /// Returns the name of the player, or `None` after ending the session if
    /// the message is not acceptable.
    fn accept_message(&mut self, id: i32, message: &str) -> Option<String> {
        let player = self.players.get_mut(&id)?;
        if !is_allowed(message) {
            self.disconnect(id, ILLEGAL_CHARACTERS);
            return None;
        }
        if !player.messages.allows(MAX_MESSAGES) {
            self.disconnect(id, SPAM);
            return None;
        }
        Some(player.profile.name.clone())
    }

    /// Shows a message to all players.
    pub(super) fn announce(&mut self, message: &Text) {
        self.broadcast(&Clientbound::Message(message));
    }

    /// Tells everybody that a player joins or leaves.
    pub(super) fn announce_player(&mut self, key: &'static str, name: &str) {
        let message = Text::translate(key, [Text::literal(name)]).color("yellow");
        self.announce(&message);
    }
}
