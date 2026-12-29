//! The Play state: a player inside of a world.

mod clientbound;
mod item;
mod serverbound;

pub use clientbound::{Clientbound, EntityData, Login, SoundSource, Swing, angle};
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
    /// Returns `None` for a number that is not a game mode.
    pub fn from_id(id: i32) -> Option<Self> {
        let all = [
            Self::Survival,
            Self::Creative,
            Self::Adventure,
            Self::Spectator,
        ];
        all.into_iter().find(|mode| *mode as i32 == id)
    }
}
