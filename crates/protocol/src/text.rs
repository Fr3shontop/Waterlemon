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

/// A message in the chat.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    content: Content,
    color: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq)]
enum Content {
    Literal(String),
    Translation(&'static str, Vec<Text>),
}

impl Text {
    pub fn literal(text: impl Into<String>) -> Self {
        Self {
            content: Content::Literal(text.into()),
            color: None,
        }
    }

    /// A text of the client's language files.
    pub fn translate(key: &'static str, arguments: impl Into<Vec<Self>>) -> Self {
        Self {
            content: Content::Translation(key, arguments.into()),
            color: None,
        }
    }

    /// Sets a color by its name, e.g. `red`.
    pub fn color(mut self, color: &'static str) -> Self {
        self.color = Some(color);
        self
    }

    pub(crate) fn to_nbt(&self) -> Tag {
        let mut text = match &self.content {
            Content::Literal(text) if self.color.is_none() => return Tag::String(text.clone()),
            Content::Literal(text) => Compound::from([("text".into(), Tag::String(text.clone()))]),
            Content::Translation(key, arguments) => {
                let mut text = Compound::from([("translate".into(), Tag::String((*key).into()))]);
                if !arguments.is_empty() {
                    let arguments = arguments.iter().map(Self::to_nbt);
                    text.insert("with".into(), Tag::List(arguments.collect()));
                }
                text
            }
        };
        if let Some(color) = self.color {
            text.insert("color".into(), Tag::String(color.into()));
        }
        Tag::Compound(text)
    }
}
