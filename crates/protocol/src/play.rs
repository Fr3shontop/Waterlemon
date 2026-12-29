//! The Play state: a player inside of a world.

mod clientbound;
mod commands;
mod item;
mod serverbound;

pub use clientbound::{Clientbound, EntityData, Login, SoundSource, Swing, angle};
pub use commands::{ArgumentType, CommandNode, NodeKind};
pub use item::{ExpectedStack, ItemStack};
pub use serverbound::{Click, ClickKind, DigAction, Movement, Serverbound, UseOn};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameMode {
    Survival = 0,
    Creative = 1,
    Adventure = 2,
    Spectator = 3,
}

impl GameMode {
    const ALL: [Self; 4] = [
        Self::Survival,
        Self::Creative,
        Self::Adventure,
        Self::Spectator,
    ];

    /// Returns `None` for a number that is not a game mode.
    pub fn from_id(id: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| *mode as i32 == id)
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Survival => "survival",
            Self::Creative => "creative",
            Self::Adventure => "adventure",
            Self::Spectator => "spectator",
        }
    }
}
