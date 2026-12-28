//! The Configuration state. For now it can only be left by disconnecting.

use waterlemon_nbt::Tag;

use crate::writer::{EncodeError, Writer};

const DISCONNECT: i32 = 2;

/// Packets sent by the server.
#[derive(Debug)]
pub enum Clientbound<'a> {
    /// `minecraft:disconnect`
    Disconnect { reason: &'a str },
}

impl Clientbound<'_> {
    pub fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let writer = match self {
            Self::Disconnect { reason } => {
                let mut writer = Writer::new(DISCONNECT);
                writer.nbt(&Tag::String((*reason).to_owned()))?;
                writer
            }
        };
        Ok(writer.finish())
    }
}
