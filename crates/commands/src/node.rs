//! The structure of commands.

use waterlemon_protocol::play::{ArgumentType, NodeKind};

use crate::arguments::{self, Value};
use crate::reader::{CommandError, Reader};

/// A word or an argument of a command, with everything that can follow. `R` is
/// what to do when the command ends here. `C` is where the words come from
/// that the server knows for an argument.
#[derive(Debug, Clone)]
pub struct Node<R, C> {
    name: String,
    kind: Kind<C>,
    permission: Option<String>,
    pub(crate) run: Option<R>,
    pub(crate) children: Vec<Self>,
}

#[derive(Debug, Clone)]
enum Kind<C> {
    Literal,
    Argument {
        kind: ArgumentType,
        choices: Option<C>,
    },
}

impl<R, C> Node<R, C> {
    /// A fixed word.
    pub fn literal(name: impl Into<String>) -> Self {
        Self::new(name, Kind::Literal)
    }

    pub fn argument(name: impl Into<String>, kind: ArgumentType) -> Self {
        let choices = None;
        Self::new(name, Kind::Argument { kind, choices })
    }

    fn new(name: impl Into<String>, kind: Kind<C>) -> Self {
        Self {
            name: name.into(),
            kind,
            permission: None,
            run: None,
            children: Vec::new(),
        }
    }

    /// Hides it from everybody who does not have the permission.
    pub fn needs(mut self, permission: impl Into<String>) -> Self {
        self.permission = Some(permission.into());
        self
    }

    /// Lets the command end here.
    pub fn runs(mut self, run: R) -> Self {
        self.run = Some(run);
        self
    }

    /// Adds something that can follow.
    pub fn then(mut self, next: Self) -> Self {
        self.children.push(next);
        self
    }

    /// Lets the server complete an argument. The client completes players, items
    /// and the like itself.
    pub fn choices(mut self, new: C) -> Self {
        if let Kind::Argument { choices, .. } = &mut self.kind {
            *choices = Some(new);
        }
        self
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn permission(&self) -> Option<&str> {
        self.permission.as_deref()
    }

    pub(crate) fn is_literal(&self) -> bool {
        matches!(self.kind, Kind::Literal)
    }

    pub(crate) fn may_use(&self, may: &dyn Fn(&str) -> bool) -> bool {
        self.permission.as_deref().is_none_or(may)
    }

    /// Reads the word or the argument. Only arguments have a value.
    pub(crate) fn read(
        &self,
        reader: &mut Reader<'_>,
        may: &dyn Fn(&str) -> bool,
    ) -> Result<Option<Value>, CommandError> {
        match self.kind {
            Kind::Literal => {
                reader.take_until_space();
                Ok(None)
            }
            Kind::Argument { kind, .. } => arguments::read(kind, reader, may).map(Some),
        }
    }

    /// The words that can stand here.
    pub(crate) fn words(&self, choices: &impl Fn(&C) -> Vec<String>) -> Vec<String> {
        match &self.kind {
            Kind::Literal => vec![self.name.clone()],
            Kind::Argument { choices: from, .. } => from.as_ref().map(choices).unwrap_or_default(),
        }
    }

    pub(crate) fn packet_kind(&self) -> NodeKind<'_> {
        match &self.kind {
            Kind::Literal => NodeKind::Literal(&self.name),
            Kind::Argument { kind, choices } => NodeKind::Argument {
                name: &self.name,
                kind: *kind,
                asks_server: choices.is_some(),
            },
        }
    }

    /// Shows what can follow like vanilla: `<argument>`, `[optional]` and
    /// `(one|or|another)`.
    pub(crate) fn usage(
        &self,
        is_optional: bool,
        is_short: bool,
        may: &dyn Fn(&str) -> bool,
    ) -> String {
        let mut usage = self.usage_name();
        if is_optional {
            usage = format!("[{usage}]");
        }
        if is_short {
            return usage;
        }
        let can_end = self.run.is_some();
        let next: Vec<_> = self
            .children
            .iter()
            .filter(|node| node.may_use(may))
            .collect();
        let next = match next.as_slice() {
            [] => return usage,
            [node] => node.usage(can_end, can_end, may),
            nodes => {
                let names: Vec<_> = nodes.iter().map(|node| node.usage_name()).collect();
                let names = names.join("|");
                if can_end {
                    format!("[{names}]")
                } else {
                    format!("({names})")
                }
            }
        };
        format!("{usage} {next}")
    }

    fn usage_name(&self) -> String {
        if self.is_literal() {
            self.name.clone()
        } else {
            format!("<{}>", self.name)
        }
    }
}
