//! The Status state: what the client's server list shows about a server.

use serde::Serialize;

use crate::reader::{DecodeError, Reader};
use crate::writer::{EncodeError, Writer};

const STATUS_REQUEST: i32 = 0;
const PING_REQUEST: i32 = 1;

const STATUS_RESPONSE: i32 = 0;
const PONG_RESPONSE: i32 = 1;

/// The client rejects a longer JSON document.
const MAX_JSON_LENGTH: u16 = 32767;

/// Packets sent by the client.
#[derive(Debug, PartialEq, Eq)]
pub enum Serverbound {
    /// `minecraft:status_request`
    StatusRequest,
    /// `minecraft:ping_request`
    PingRequest { time: i64 },
}

impl Serverbound {
    pub fn decode(payload: &[u8]) -> Result<Self, DecodeError> {
        let mut reader = Reader::new(payload);
        let packet = match reader.var_int()? {
            STATUS_REQUEST => Self::StatusRequest,
            PING_REQUEST => Self::PingRequest {
                time: reader.i64()?,
            },
            unknown => return Err(DecodeError::UnknownPacket(unknown)),
        };
        reader.finish()?;
        Ok(packet)
    }
}

/// Packets sent by the server.
#[derive(Debug)]
pub enum Clientbound<'a> {
    /// `minecraft:status_response`
    StatusResponse(&'a ServerStatus),
    /// `minecraft:pong_response`, with the time copied from the ping request.
    PongResponse { time: i64 },
}

impl Clientbound<'_> {
    pub fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let writer = match self {
            Self::StatusResponse(status) => {
                let mut writer = Writer::new(STATUS_RESPONSE);
                writer.string(&serde_json::to_string(status)?, MAX_JSON_LENGTH)?;
                writer
            }
            Self::PongResponse { time } => {
                let mut writer = Writer::new(PONG_RESPONSE);
                writer.i64(*time);
                writer
            }
        };
        Ok(writer.finish())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerStatus {
    pub version: Version,
    pub players: Players,
    /// Text under the server name.
    pub description: String,
}

/// The game version of the server. A client with another protocol number shows
/// the server as incompatible.
#[derive(Debug, Clone, Serialize)]
pub struct Version {
    pub name: String,
    pub protocol: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Players {
    pub max: u16,
    pub online: u16,
}
