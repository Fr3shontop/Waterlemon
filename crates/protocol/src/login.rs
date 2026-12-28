//! The Login state: identifying the player and securing the connection.

use serde::Serialize;
use uuid::Uuid;
use waterlemon_common::GameProfile;

use crate::reader::{DecodeError, Reader};
use crate::writer::{EncodeError, Writer};

const HELLO: i32 = 0;
const KEY: i32 = 1;
const CUSTOM_QUERY_ANSWER: i32 = 2;
const LOGIN_ACKNOWLEDGED: i32 = 3;
const COOKIE_RESPONSE: i32 = 4;

const LOGIN_DISCONNECT: i32 = 0;
const SERVER_HELLO: i32 = 1;
const LOGIN_FINISHED: i32 = 2;
const LOGIN_COMPRESSION: i32 = 3;

// Limits of the client, counted in UTF-16 units.
const MAX_NAME_LENGTH: u16 = 16;
const MAX_PROPERTIES: usize = 16;
const MAX_PROPERTY_NAME_LENGTH: u16 = 64;
const MAX_PROPERTY_VALUE_LENGTH: u16 = 32767;
const MAX_SIGNATURE_LENGTH: u16 = 1024;
/// Vanilla allows 262144, but a reason is a short sentence.
const MAX_REASON_LENGTH: u16 = 32767;

/// Packets sent by the client.
#[derive(Debug, PartialEq, Eq)]
pub enum Serverbound<'a> {
    /// `minecraft:hello`. The ID is only a claim of the client.
    Hello { name: &'a str, profile_id: Uuid },
    /// `minecraft:key`, both fields encrypted with the server's public key.
    Key {
        secret: &'a [u8],
        challenge: &'a [u8],
    },
    /// `minecraft:custom_query_answer`. The content is not decoded, because the
    /// server never sends a query.
    CustomQueryAnswer,
    /// `minecraft:login_acknowledged`, the switch to the Configuration state.
    LoginAcknowledged,
    /// `minecraft:cookie_response`. The content is not decoded, because the
    /// server never requests a cookie.
    CookieResponse,
}

impl<'a> Serverbound<'a> {
    pub fn decode(payload: &'a [u8]) -> Result<Self, DecodeError> {
        let mut reader = Reader::new(payload);
        let packet = match reader.var_int()? {
            HELLO => Self::Hello {
                name: reader.string(MAX_NAME_LENGTH.into())?,
                profile_id: reader.uuid()?,
            },
            KEY => Self::Key {
                secret: reader.byte_array()?,
                challenge: reader.byte_array()?,
            },
            CUSTOM_QUERY_ANSWER => return Ok(Self::CustomQueryAnswer),
            LOGIN_ACKNOWLEDGED => Self::LoginAcknowledged,
            COOKIE_RESPONSE => return Ok(Self::CookieResponse),
            unknown => return Err(DecodeError::UnknownPacket(unknown)),
        };
        reader.finish()?;
        Ok(packet)
    }
}

/// Packets sent by the server.
#[derive(Debug)]
pub enum Clientbound<'a> {
    /// `minecraft:login_disconnect`
    Disconnect(Translation<'a>),
    /// `minecraft:hello`, a request to encrypt the connection and to prove the
    /// ownership of the account.
    Hello {
        /// RSA key in the X.509 DER format.
        public_key: &'a [u8],
        challenge: &'a [u8],
    },
    /// `minecraft:login_finished`
    LoginFinished {
        profile: &'a GameProfile,
        /// The same for every player until the server restarts.
        session_id: Uuid,
    },
    /// `minecraft:login_compression`. Applies to every packet after this one.
    Compression { threshold: i32 },
}

impl Clientbound<'_> {
    pub fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let writer = match self {
            Self::Disconnect(reason) => {
                let mut writer = Writer::new(LOGIN_DISCONNECT);
                writer.string(&serde_json::to_string(reason)?, MAX_REASON_LENGTH)?;
                writer
            }
            Self::Hello {
                public_key,
                challenge,
            } => {
                let mut writer = Writer::new(SERVER_HELLO);
                // The server ID, always empty in vanilla.
                writer.string("", 0)?;
                writer.byte_array(public_key)?;
                writer.byte_array(challenge)?;
                // The client must confirm its session with Mojang.
                writer.bool(true);
                writer
            }
            Self::LoginFinished {
                profile,
                session_id,
            } => {
                let mut writer = Writer::new(LOGIN_FINISHED);
                write_profile(&mut writer, profile)?;
                writer.uuid(*session_id);
                writer
            }
            Self::Compression { threshold } => {
                let mut writer = Writer::new(LOGIN_COMPRESSION);
                writer.var_int(*threshold);
                writer
            }
        };
        Ok(writer.finish())
    }
}

fn write_profile(writer: &mut Writer, profile: &GameProfile) -> Result<(), EncodeError> {
    writer.uuid(profile.id);
    writer.string(&profile.name, MAX_NAME_LENGTH)?;
    writer.count(profile.properties.len(), MAX_PROPERTIES)?;
    for property in &profile.properties {
        writer.string(&property.name, MAX_PROPERTY_NAME_LENGTH)?;
        writer.string(&property.value, MAX_PROPERTY_VALUE_LENGTH)?;
        writer.bool(property.signature.is_some());
        if let Some(signature) = &property.signature {
            writer.string(signature, MAX_SIGNATURE_LENGTH)?;
        }
    }
    Ok(())
}

/// A message that the client shows in the player's language.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Translation<'a> {
    #[serde(rename = "translate")]
    pub key: &'a str,
    #[serde(rename = "with", skip_serializing_if = "<[_]>::is_empty")]
    pub arguments: &'a [&'a str],
}
