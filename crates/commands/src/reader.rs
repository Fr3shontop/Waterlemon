//! Reading the words and numbers of a command.

use std::borrow::Cow;
use std::str::FromStr;

use waterlemon_protocol::text::Text;

/// How much of the correct part a mistake is shown with, in characters.
const SHOWN_LENGTH: usize = 10;

/// A mistake in a command.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandError {
    pub message: Text,
    /// Where the mistake starts, in bytes
    pub position: usize,
}

impl CommandError {
    pub(crate) fn new(
        key: impl Into<Cow<'static, str>>,
        arguments: &[&str],
        position: usize,
    ) -> Self {
        let arguments: Vec<_> = arguments.iter().map(|text| Text::literal(*text)).collect();
        Self {
            message: Text::translate(key, arguments),
            position,
        }
    }

    /// The end of the correct part, the rest and an arrow, like in vanilla.
    pub fn place(&self, input: &str) -> Text {
        let (before, rest) = input.split_at_checked(self.position).unwrap_or((input, ""));
        let start = before.char_indices().rev().nth(SHOWN_LENGTH - 1);
        let start = start.map_or(0, |(index, _)| index);
        let dots = if start > 0 { "..." } else { "" };
        let before = before.get(start..).unwrap_or_default();

        let mut text = Text::literal("").color("gray");
        text = text.append(Text::literal(format!("{dots}{before}")));
        if !rest.is_empty() {
            text = text.append(Text::literal(rest).color("red").underlined());
        }
        let here = Text::translate("command.context.here", []);
        text.append(here.color("red").italic())
    }
}

/// A command that is read from left to right.
#[derive(Clone, Copy)]
pub(crate) struct Reader<'a> {
    input: &'a str,
    /// Always between two characters.
    position: usize,
}

impl<'a> Reader<'a> {
    pub fn new(input: &'a str, position: usize) -> Self {
        Self { input, position }
    }

    pub fn position(self) -> usize {
        self.position
    }

    /// What was not read yet.
    pub fn rest(self) -> &'a str {
        self.input.get(self.position..).unwrap_or_default()
    }

    pub fn peek(self) -> Option<char> {
        self.rest().chars().next()
    }

    pub fn is_at_end(self) -> bool {
        self.rest().is_empty()
    }

    /// Whether an argument can end here.
    pub fn is_at_space_or_end(self) -> bool {
        matches!(self.peek(), None | Some(' '))
    }

    pub fn skip(&mut self) {
        self.position += self.peek().map_or(0, char::len_utf8);
    }

    /// Reads the character if it is the next one.
    pub fn skip_if(&mut self, expected: char) -> bool {
        let is_next = self.peek() == Some(expected);
        if is_next {
            self.skip();
        }
        is_next
    }

    pub fn take_rest(&mut self) -> &'a str {
        self.take_while(|_| true)
    }

    pub fn take_while(&mut self, is_part: impl Fn(char) -> bool) -> &'a str {
        let rest = self.rest();
        let length = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
        self.position += length;
        rest.get(..length).unwrap_or_default()
    }

    /// Everything up to the next space.
    pub fn take_until_space(&mut self) -> &'a str {
        self.take_while(|c| c != ' ')
    }

    /// The characters that need no quotes, which can be none at all.
    pub fn take_word(&mut self) -> &'a str {
        self.take_while(|c| c.is_ascii_alphanumeric() || "_-.+".contains(c))
    }

    /// A word, or any text in quotes.
    pub fn take_string(&mut self) -> Result<String, CommandError> {
        let Some(quote @ ('"' | '\'')) = self.peek() else {
            return Ok(self.take_word().into());
        };
        self.skip();
        let mut text = String::new();
        while let Some(c) = self.peek() {
            self.skip();
            if c == quote {
                return Ok(text);
            }
            if c != '\\' {
                text.push(c);
                continue;
            }
            match self.peek() {
                Some(escaped) if escaped == quote || escaped == '\\' => text.push(escaped),
                Some(other) => {
                    return Err(self.error("parsing.quote.escape", &[&other.to_string()]));
                }
                None => break,
            }
            self.skip();
        }
        Err(self.error("parsing.quote.expected.end", &[]))
    }

    /// Reads a number. `kind` is its name in the keys of the messages.
    pub fn take_number<T: FromStr>(&mut self, kind: &str) -> Result<T, CommandError> {
        let start = *self;
        let text = self.take_while(|c| c.is_ascii_digit() || c == '.' || c == '-');
        if text.is_empty() {
            return Err(start.error(format!("parsing.{kind}.expected"), &[]));
        }
        text.parse()
            .map_err(|_| start.error(format!("parsing.{kind}.invalid"), &[text]))
    }

    /// What is between this reader and one that is farther.
    pub fn text_to(self, end: Self) -> &'a str {
        self.input
            .get(self.position..end.position)
            .unwrap_or_default()
    }

    /// A mistake at this position.
    pub fn error(self, key: impl Into<Cow<'static, str>>, arguments: &[&str]) -> CommandError {
        CommandError::new(key, arguments, self.position)
    }
}
