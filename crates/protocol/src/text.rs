//! Messages shown to players.

use std::borrow::Cow;
use std::fmt;

use serde::Serialize;
use waterlemon_nbt::{Compound, Tag};

/// The reason why a login fails, which is written as JSON. The client shows it
/// in the player's language.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Translation<'a> {
    #[serde(rename = "translate")]
    pub key: &'a str,
    #[serde(rename = "with", skip_serializing_if = "<[_]>::is_empty")]
    pub arguments: &'a [&'a str],
}

/// A message in the chat or on another screen of the game.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    content: Content,
    color: Option<&'static str>,
    is_italic: bool,
    is_underlined: bool,
    /// More texts right after this one. They have the same style, unless they
    /// change it.
    next: Vec<Self>,
}

#[derive(Debug, Clone, PartialEq)]
enum Content {
    Literal(String),
    Translation(Cow<'static, str>, Vec<Text>),
}

impl Text {
    pub fn literal(text: impl Into<String>) -> Self {
        Self::new(Content::Literal(text.into()))
    }

    /// A text of the client's language files.
    pub fn translate(key: impl Into<Cow<'static, str>>, arguments: impl Into<Vec<Self>>) -> Self {
        Self::new(Content::Translation(key.into(), arguments.into()))
    }

    fn new(content: Content) -> Self {
        Self {
            content,
            color: None,
            is_italic: false,
            is_underlined: false,
            next: Vec::new(),
        }
    }

    /// Sets a color by its name, e.g. `red`.
    pub fn color(mut self, color: &'static str) -> Self {
        self.color = Some(color);
        self
    }

    pub fn italic(mut self) -> Self {
        self.is_italic = true;
        self
    }

    pub fn underlined(mut self) -> Self {
        self.is_underlined = true;
        self
    }

    /// Adds a text right after this one.
    pub fn append(mut self, next: Self) -> Self {
        self.next.push(next);
        self
    }

    /// The text without its style, for everything that has no language files.
    /// `translate` returns the text for a key with `{0}` in place of the first
    /// argument.
    pub fn plain(&self, translate: &dyn Fn(&str) -> Option<Cow<'static, str>>) -> String {
        let plain =
            |texts: &[Self]| -> Vec<_> { texts.iter().map(|text| text.plain(translate)).collect() };
        let own = match &self.content {
            Content::Literal(text) => text.clone(),
            Content::Translation(key, arguments) => {
                let arguments = plain(arguments);
                match translate(key) {
                    Some(template) => fill_in(&template, &arguments),
                    None if arguments.is_empty() => key.to_string(),
                    None => format!("{key}({})", arguments.join(", ")),
                }
            }
        };
        own + &plain(&self.next).concat()
    }

    pub(crate) fn to_nbt(&self) -> Tag {
        let mut text = match &self.content {
            Content::Literal(text) => Compound::from([("text".into(), Tag::String(text.clone()))]),
            Content::Translation(key, arguments) => {
                let mut text = Compound::from([("translate".into(), Tag::String(key.to_string()))]);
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
        for (name, is_set) in [
            ("italic", self.is_italic),
            ("underlined", self.is_underlined),
        ] {
            if is_set {
                text.insert(name.into(), Tag::Byte(1));
            }
        }
        if !self.next.is_empty() {
            let next = self.next.iter().map(Self::to_nbt);
            text.insert("extra".into(), Tag::List(next.collect()));
        }
        match &self.content {
            Content::Literal(content) if text.len() == 1 => Tag::String(content.clone()),
            _ => Tag::Compound(text),
        }
    }
}

/// For logs: without the style and with the keys of translations.
impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.plain(&|_| None))
    }
}

/// Fills in the arguments for `{0}`, `{1}` and so on.
fn fill_in(template: &str, arguments: &[String]) -> String {
    let mut parts = template.split('{');
    let mut text: String = parts.next().unwrap_or_default().into();
    for part in parts {
        let (index, rest) = part.split_once('}').unwrap_or_default();
        let argument = index
            .parse()
            .ok()
            .and_then(|index: usize| arguments.get(index));
        text += argument.map_or("", String::as_str);
        text += rest;
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_can_be_shown_without_a_client() {
        let translate = |key: &str| {
            let template = match key {
                "hit" => "{1} was hit by {0}, {2}!",
                "bow" => "a bow",
                _ => return None,
            };
            Some(template.into())
        };
        let name = |name: &str| Text::literal(name);
        let hit = Text::translate("hit", [name("{1}"), name("Player_1").color("red")]);
        let plain = |text: &Text| text.plain(&translate);
        assert_eq!(plain(&hit), "Player_1 was hit by {1}, !");
        let text = name("(")
            .append(Text::translate("bow", []))
            .append(name(")"));
        assert_eq!(plain(&text), "(a bow)");
        let nested = Text::translate("hit", [text, Text::translate("key", [hit, name("b")])]);
        assert_eq!(
            plain(&nested),
            "key(Player_1 was hit by {1}, !, b) was hit by (a bow), !"
        );
        assert_eq!(Text::translate("key", []).to_string(), "key");
        assert_eq!(nested.to_string(), "hit((bow), key(hit({1}, Player_1), b))");
    }
}
