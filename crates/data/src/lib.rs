//! Registries and blocks of Minecraft: Java Edition 26.3.
//!
//! The tables in `src/generated` contain only names and numeric IDs from the
//! official server. `docs/protocol/data-sources.md` describes how to regenerate
//! them.

#[rustfmt::skip]
mod generated {
    pub mod blocks;
    pub mod registries;
    pub mod synchronized;
    pub mod tags;
}

pub use generated::blocks::BLOCKS;
/// Registries that are built into the game. Their IDs only change with the
/// version.
pub use generated::registries;
/// Registries that the server sends to every client that joins, in the vanilla
/// order.
pub use generated::synchronized;
/// The tags of all registries that have any.
pub use generated::tags::ALL as TAGS;

/// A list of game elements of one kind, e.g. of all items.
#[derive(Debug)]
pub struct Registry {
    /// For example `minecraft:item`.
    pub name: &'static str,
    /// The position of an entry is its numeric ID.
    pub entries: &'static [&'static str],
}

impl Registry {
    /// Returns the numeric ID of an entry.
    ///
    /// Compares the names one by one, so remember the result if you need it
    /// often.
    pub fn id(&self, entry: &str) -> Option<u16> {
        let position = self.entries.iter().position(|name| *name == entry)?;
        u16::try_from(position).ok()
    }
}

/// The tags of one registry.
#[derive(Debug)]
pub struct RegistryTags {
    pub registry: &'static str,
    /// Sorted by name.
    pub tags: &'static [Tag],
}

/// A named group of registry entries, e.g. all blocks that an axe mines.
#[derive(Debug)]
pub struct Tag {
    pub name: &'static str,
    /// Numeric IDs in the registry.
    pub entries: &'static [u16],
}

/// A block and the numeric IDs of its states.
///
/// Every combination of property values is a state. `first_state` has the first
/// value of every property. The next states count up like a number whose digits
/// are the positions of the values, with the last property as the last digit.
#[derive(Debug)]
pub struct Block {
    pub name: &'static str,
    /// Sorted by name.
    pub properties: &'static [Property],
    pub first_state: u16,
    pub default_state: u16,
}

/// A property of a block and the values that it can have.
#[derive(Debug)]
pub struct Property {
    pub name: &'static str,
    pub values: &'static [&'static str],
}
