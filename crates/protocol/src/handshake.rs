//! The Handshake state: a single packet that selects the next state.

use crate::reader::{DecodeError, Reader};

const INTENTION: i32 = 0;

const MAX_HOST_NAME_LENGTH: usize = 255;

/// `minecraft:intention`, the first packet of every connection.
#[derive(Debug, PartialEq, Eq)]
pub struct Intention<'a> {
    /// Protocol number of the client, not necessarily the one of this server.
    pub protocol_version: i32,
    /// The address the client connected to, as entered by the player.
    pub host_name: &'a str,
    pub port: u16,
    pub intent: Intent,
}

/// What the client wants to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Status,
    Login,
    /// Login after another server sent the client here.
    Transfer,
}

impl<'a> Intention<'a> {
    pub fn decode(payload: &'a [u8]) -> Result<Self, DecodeError> {
        let mut reader = Reader::new(payload);
        let id = reader.var_int()?;
        if id != INTENTION {
            return Err(DecodeError::UnknownPacket(id));
        }
        let packet = Self {
            protocol_version: reader.var_int()?,
            host_name: reader.string(MAX_HOST_NAME_LENGTH)?,
            port: reader.u16()?,
            intent: match reader.var_int()? {
                1 => Intent::Status,
                2 => Intent::Login,
                3 => Intent::Transfer,
                unknown => return Err(DecodeError::UnknownIntent(unknown)),
            },
        };
        reader.finish()?;
        Ok(packet)
    }
}
