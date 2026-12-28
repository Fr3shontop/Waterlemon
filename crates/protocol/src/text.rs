//! Messages shown to players.

use serde::Serialize;
use waterlemon_nbt::{Compound, Tag};

/// A message that the client shows in the player's language.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Translation<'a> {
    #[serde(rename = "translate")]
    pub key: &'a str,
    #[serde(rename = "with", skip_serializing_if = "<[_]>::is_empty")]
    pub arguments: &'a [&'a str],
}

impl Translation<'_> {
    /// The form used after the login, which itself uses JSON.
    pub(crate) fn to_nbt(self) -> Tag {
        let mut text = Compound::from([("translate".into(), Tag::String(self.key.into()))]);
        if !self.arguments.is_empty() {
            let arguments = self
                .arguments
                .iter()
                .map(|argument| Tag::String((*argument).into()));
            text.insert("with".into(), Tag::List(arguments.collect()));
        }
        Tag::Compound(text)
    }
}
