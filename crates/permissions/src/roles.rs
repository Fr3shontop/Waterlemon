//! The roles from the configuration.

use std::collections::BTreeMap;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer};

/// They exist without a configuration, which can change them.
const DEFAULTS: [(&str, &[&str]); 3] = [
    (
        Roles::EVERYBODY,
        &["server.join", "command.help", "command.list", "command.msg"],
    ),
    (
        "moderator",
        &[
            "server.feedback",
            "command.kick",
            "command.ban",
            "command.pardon",
            "command.banlist",
        ],
    ),
    (Roles::ADMIN, &["*"]),
];

/// The permissions that every role gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roles(BTreeMap<String, Vec<Rule>>);

impl Roles {
    /// The role that every player has.
    pub const EVERYBODY: &str = "default";
    /// The role that `/op` gives.
    pub const ADMIN: &str = "admin";

    /// In alphabetical order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub fn contains(&self, role: &str) -> bool {
        self.0.contains_key(role)
    }

    /// All roles with everything that they give: single permissions and groups
    /// like `command.*`.
    pub fn rules(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().flat_map(|(role, rules)| {
            let rules = rules.iter().map(|rule| rule.0.as_str());
            rules.map(move |rule| (role.as_str(), rule))
        })
    }

    /// Whether everybody has the permission.
    pub fn everybody_may(&self, permission: &str) -> bool {
        self.allows(Self::EVERYBODY, permission)
    }

    /// Roles that do not exist give nothing.
    pub(crate) fn allows(&self, role: &str, permission: &str) -> bool {
        let rules = self.0.get(role);
        rules.is_some_and(|rules| rules.iter().any(|rule| rule.allows(permission)))
    }
}

impl Default for Roles {
    fn default() -> Self {
        let rules = |rules: &[&str]| rules.iter().map(|rule| Rule((*rule).into())).collect();
        let roles = DEFAULTS.map(|(role, permissions)| (role.into(), rules(permissions)));
        Self(roles.into())
    }
}

impl<'de> Deserialize<'de> for Roles {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut roles = Self::default();
        let changed: BTreeMap<RoleName, Vec<Rule>> = BTreeMap::deserialize(deserializer)?;
        let changed = changed.into_iter().map(|(name, rules)| (name.0, rules));
        roles.0.extend(changed);
        Ok(roles)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct RoleName(String);

impl<'de> Deserialize<'de> for RoleName {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        if !is_word(&name) {
            return Err(D::Error::custom(format!(
                "invalid role name `{name}`: expected lower-case letters, digits, `_` and `-`"
            )));
        }
        Ok(Self(name))
    }
}

/// A permission like `command.kick`, all permissions of a group like
/// `command.*`, or `*` for everything.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule(String);

impl Rule {
    fn allows(&self, permission: &str) -> bool {
        match self.0.strip_suffix('*') {
            Some(group) => permission.starts_with(group),
            None => self.0 == permission,
        }
    }
}

impl<'de> Deserialize<'de> for Rule {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let rule = String::deserialize(deserializer)?;
        let words = rule.strip_suffix(".*").unwrap_or(&rule);
        if rule != "*" && !words.split('.').all(is_word) {
            return Err(D::Error::custom(format!(
                "invalid permission `{rule}`: expected e.g. `command.kick`, `command.*` or `*`"
            )));
        }
        Ok(Self(rule))
    }
}

/// A minus at the start would look like a permission that is taken away, which
/// is not possible.
fn is_word(text: &str) -> bool {
    let is_allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-".contains(c);
    !text.is_empty() && !text.starts_with('-') && text.chars().all(is_allowed)
}
