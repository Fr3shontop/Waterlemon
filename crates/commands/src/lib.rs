//! Commands: which ones exist, what a line of text means and how it can go on.
//!
//! The rules are those of vanilla, because the client uses them as well: it
//! completes the commands that the server sent and marks mistakes.

mod arguments;
mod node;
mod reader;

use std::ops::Range;
use std::ptr;

use waterlemon_protocol::play::{CommandNode, NodeKind};

pub use arguments::{Coordinate, Coordinates, SELECTORS, Selector, Turn, Value};
pub use node::Node;
pub use reader::CommandError;

use reader::Reader;

/// The limit of vanilla for the words in one answer
const MAX_SUGGESTIONS: usize = 1000;

/// All commands of the server. `R` and `C` are explained at [`Node`].
///
/// `may` always tells whether a permission is given. For everybody else, a
/// command does not exist.
#[derive(Debug)]
pub struct Commands<R, C> {
    nodes: Vec<Node<R, C>>,
}

/// How the end of a command can go on. It counts UTF-16 units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestions {
    /// The part of the input that every text replaces
    pub start: usize,
    pub length: usize,
    /// In alphabetical order
    pub texts: Vec<String>,
}

/// One way to understand a command, up to the first mistake.
struct Attempt<'t, R, C> {
    path: Vec<(&'t Node<R, C>, Range<usize>)>,
    values: Vec<Value>,
    /// Where it stopped.
    end: usize,
    /// Why nothing fits after that.
    errors: Vec<CommandError>,
}

impl<R, C> Default for Commands<R, C> {
    fn default() -> Self {
        Self { nodes: Vec::new() }
    }
}

impl<R: Clone, C> Commands<R, C> {
    /// Adds a command. It replaces an older one with the same name.
    pub fn add(&mut self, command: Node<R, C>) {
        self.nodes.retain(|node| node.name() != command.name());
        self.nodes.push(command);
    }

    /// The names of the commands that somebody may use.
    pub fn names(&self, may: &dyn Fn(&str) -> bool) -> impl Iterator<Item = &str> {
        let nodes = self.nodes.iter().filter(|node| node.may_use(may));
        nodes.map(Node::name)
    }

    /// The permissions that commands need.
    pub fn permissions(&self) -> impl Iterator<Item = &str> {
        self.nodes.iter().filter_map(Node::permission)
    }

    /// Finds out what a command without a slash means.
    pub fn parse(
        &self,
        input: &str,
        may: &dyn Fn(&str) -> bool,
    ) -> Result<(R, Vec<Value>), CommandError> {
        let attempt = attempt(&self.nodes, Reader::new(input, 0), may);
        let error = |key: &'static str| CommandError::new(key, &[], attempt.end);
        if attempt.end < input.len() {
            return Err(match attempt.errors.as_slice() {
                [reason] => reason.clone(),
                _ if attempt.path.is_empty() => error("command.unknown.command"),
                _ => error("command.unknown.argument"),
            });
        }
        let run = attempt.path.last().and_then(|(node, _)| node.run.clone());
        // Something is missing at the end.
        let run = run.ok_or_else(|| error("command.unknown.command"))?;
        Ok((run, attempt.values))
    }

    /// Shows how to use a command, or all commands. There is nothing to show if
    /// the command does not exist.
    pub fn usage(&self, command: Option<&str>, may: &dyn Fn(&str) -> bool) -> Vec<String> {
        let mut nodes = self.nodes.iter().filter(|node| node.may_use(may));
        let Some(name) = command else {
            return nodes
                .map(|node| format!("/{}", node.usage(false, false, may)))
                .collect();
        };
        let Some(node) = nodes.find(|node| node.name() == name) else {
            return Vec::new();
        };
        let can_end = node.run.is_some();
        let next = node.children.iter().filter(|node| node.may_use(may));
        let lines: Vec<_> = next
            .map(|next| format!("/{name} {}", next.usage(can_end, false, may)))
            .collect();
        if lines.is_empty() {
            vec![format!("/{name}")]
        } else {
            lines
        }
    }

    /// Completes the end of a command, which can start with a slash. `choices`
    /// lists the words for an argument.
    pub fn suggest(
        &self,
        input: &str,
        may: &dyn Fn(&str) -> bool,
        choices: impl Fn(&C) -> Vec<String>,
    ) -> Suggestions {
        let start = usize::from(input.starts_with('/'));
        let attempt = attempt(&self.nodes, Reader::new(input, start), may);
        let (nodes, start) = match attempt.path.as_slice() {
            [] => (&self.nodes, start),
            // After a complete part and a space.
            [.., (last, range)] if range.end < input.len() => (&last.children, range.end + 1),
            // The last part can be the start of a longer one.
            [(_, range)] => (&self.nodes, range.start),
            [.., (parent, _), (_, range)] => (&parent.children, range.start),
        };
        let (before, typed) = input.split_at_checked(start).unwrap_or((input, ""));
        let lower_case = typed.to_lowercase();
        let nodes = nodes.iter().filter(|node| node.may_use(may));
        let mut texts: Vec<_> = nodes
            .flat_map(|node| node.words(&choices))
            .filter(|text| text != typed && text.to_lowercase().starts_with(&lower_case))
            .collect();
        texts.sort_by_cached_key(|text| (text.to_lowercase(), text.clone()));
        texts.dedup();
        texts.truncate(MAX_SUGGESTIONS);
        Suggestions {
            start: before.encode_utf16().count(),
            length: typed.encode_utf16().count(),
            texts,
        }
    }

    /// The commands for the packet that tells a client what its player may use.
    pub fn nodes(
        &self,
        may: &dyn Fn(&str) -> bool,
        everybody_may: &dyn Fn(&str) -> bool,
    ) -> Vec<CommandNode<'_>> {
        let mut nodes = vec![CommandNode {
            kind: NodeKind::Root,
            is_executable: false,
            is_restricted: false,
            children: Vec::new(),
        }];
        let commands = add_nodes(&self.nodes, may, everybody_may, &mut nodes);
        if let Some(root) = nodes.first_mut() {
            root.children = commands;
        }
        nodes
    }
}

/// Appends the nodes with everything that can follow. Returns where they are.
fn add_nodes<'t, R, C>(
    nodes: &'t [Node<R, C>],
    may: &dyn Fn(&str) -> bool,
    everybody_may: &dyn Fn(&str) -> bool,
    all: &mut Vec<CommandNode<'t>>,
) -> Vec<usize> {
    let mut added = Vec::new();
    for node in nodes.iter().filter(|node| node.may_use(may)) {
        let children = add_nodes(&node.children, may, everybody_may, all);
        added.push(all.len());
        all.push(CommandNode {
            kind: node.packet_kind(),
            is_executable: node.run.is_some(),
            is_restricted: !node.may_use(everybody_may),
            children,
        });
    }
    added
}

/// Reads as much as possible. Vanilla also tries every argument, prefers those
/// that reach the end and then those without an error.
fn attempt<'t, R, C>(
    nodes: &'t [Node<R, C>],
    reader: Reader<'_>,
    may: &dyn Fn(&str) -> bool,
) -> Attempt<'t, R, C> {
    let word = { reader }.take_until_space();
    let literal = nodes
        .iter()
        .find(|node| node.is_literal() && node.name() == word);
    // A fixed word is never an argument.
    let candidates = nodes.iter().filter(|node| match literal {
        Some(literal) => ptr::eq(*node, literal),
        None => !node.is_literal(),
    });

    let mut attempts = Vec::new();
    let mut errors = Vec::new();
    for node in candidates.filter(|node| node.may_use(may)) {
        let start = reader.position();
        let mut reader = reader;
        let value = match node.read(&mut reader, may) {
            Ok(value) if reader.is_at_space_or_end() => value,
            Ok(_) => {
                errors.push(reader.error("command.expected.separator", &[]));
                continue;
            }
            Err(error) => {
                errors.push(error);
                continue;
            }
        };
        let range = start..reader.position();
        // A single space at the end does not start another argument.
        let mut result = if reader.rest().len() > 1 {
            reader.skip();
            attempt(&node.children, reader, may)
        } else {
            Attempt {
                path: Vec::new(),
                values: Vec::new(),
                end: reader.position(),
                errors: Vec::new(),
            }
        };
        result.path.insert(0, (node, range));
        result.values.splice(..0, value);
        attempts.push(result);
    }

    let end = reader.position() + reader.rest().len();
    let best = attempts
        .into_iter()
        .min_by_key(|attempt| (attempt.end < end, !attempt.errors.is_empty()));
    best.unwrap_or(Attempt {
        path: Vec::new(),
        values: Vec::new(),
        end: reader.position(),
        errors,
    })
}
