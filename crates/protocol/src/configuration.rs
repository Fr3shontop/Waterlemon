//! The Configuration state: what the client must know before it enters a world.

use waterlemon_common::TARGET_VERSION;
use waterlemon_data::{Registry, RegistryTags};

use crate::reader::{DecodeError, Reader};
use crate::text::Translation;
use crate::writer::{EncodeError, Writer};

const CUSTOM_PAYLOAD: i32 = 1;
const DISCONNECT: i32 = 2;
const FINISH_CONFIGURATION: i32 = 3;
const REGISTRY_DATA: i32 = 7;
const UPDATE_ENABLED_FEATURES: i32 = 13;
const UPDATE_TAGS: i32 = 14;
const SELECT_KNOWN_PACKS: i32 = 15;

const CLIENT_FINISH_CONFIGURATION: i32 = 3;
const CLIENT_SELECT_KNOWN_PACKS: i32 = 7;
const LAST_SERVERBOUND: i32 = 9;

/// The default limit of strings in vanilla, in UTF-16 units.
const MAX_STRING_LENGTH: u16 = 32767;
/// How many known packs vanilla accepts from a client.
const MAX_KNOWN_PACKS: usize = 64;
/// Bounds lists that this server fills itself.
const MAX_ELEMENTS: usize = u16::MAX as usize;

/// Data that both sides may have installed, so that the server does not have to
/// send it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownPack<'a> {
    pub namespace: &'a str,
    pub id: &'a str,
    pub version: &'a str,
}

impl KnownPack<'static> {
    /// The data of the unmodified game.
    pub const VANILLA: Self = Self {
        namespace: "minecraft",
        id: "core",
        version: TARGET_VERSION.name,
    };
}

/// Packets sent by the client.
#[derive(Debug, PartialEq, Eq)]
pub enum Serverbound<'a> {
    /// `minecraft:finish_configuration`, the switch to the Play state.
    Finish,
    /// `minecraft:select_known_packs`, those of the offered packs that the
    /// client has.
    SelectKnownPacks(Vec<KnownPack<'a>>),
    /// A valid packet that this server does not use, e.g. the client's
    /// settings. The content is not decoded.
    Ignored,
}

impl<'a> Serverbound<'a> {
    pub fn decode(payload: &'a [u8]) -> Result<Self, DecodeError> {
        let mut reader = Reader::new(payload);
        let packet = match reader.var_int()? {
            CLIENT_FINISH_CONFIGURATION => Self::Finish,
            CLIENT_SELECT_KNOWN_PACKS => {
                let count = reader.count(MAX_KNOWN_PACKS)?;
                let mut packs = Vec::with_capacity(count);
                for _ in 0..count {
                    packs.push(KnownPack {
                        namespace: reader.string(MAX_STRING_LENGTH.into())?,
                        id: reader.string(MAX_STRING_LENGTH.into())?,
                        version: reader.string(MAX_STRING_LENGTH.into())?,
                    });
                }
                Self::SelectKnownPacks(packs)
            }
            id if (0..=LAST_SERVERBOUND).contains(&id) => return Ok(Self::Ignored),
            unknown => return Err(DecodeError::UnknownPacket(unknown)),
        };
        reader.finish()?;
        Ok(packet)
    }
}

/// Packets sent by the server.
#[derive(Debug)]
pub enum Clientbound<'a> {
    /// `minecraft:custom_payload` with the name of the server software, shown
    /// on the debug screen.
    Brand(&'a str),
    /// `minecraft:disconnect`
    Disconnect(Translation<'a>),
    /// `minecraft:finish_configuration`. The client answers with the same.
    Finish,
    /// `minecraft:registry_data` without the content of the entries, for a
    /// client that has the vanilla pack.
    RegistryData(&'a Registry),
    /// `minecraft:update_enabled_features`
    EnabledFeatures(&'a [&'a str]),
    /// `minecraft:update_tags`
    UpdateTags(&'a [RegistryTags]),
    /// `minecraft:select_known_packs`
    SelectKnownPacks(&'a [KnownPack<'a>]),
}

impl Clientbound<'_> {
    pub fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let writer = match self {
            Self::Brand(brand) => {
                let mut writer = Writer::new(CUSTOM_PAYLOAD);
                writer.string("minecraft:brand", MAX_STRING_LENGTH)?;
                writer.string(brand, MAX_STRING_LENGTH)?;
                writer
            }
            Self::Disconnect(reason) => {
                let mut writer = Writer::new(DISCONNECT);
                writer.nbt(&reason.to_nbt())?;
                writer
            }
            Self::Finish => Writer::new(FINISH_CONFIGURATION),
            Self::RegistryData(registry) => {
                let mut writer = Writer::new(REGISTRY_DATA);
                writer.string(registry.name, MAX_STRING_LENGTH)?;
                writer.count(registry.entries.len(), MAX_ELEMENTS)?;
                for entry in registry.entries {
                    writer.string(entry, MAX_STRING_LENGTH)?;
                    // No content: the client takes it from its own pack.
                    writer.bool(false);
                }
                writer
            }
            Self::EnabledFeatures(features) => {
                let mut writer = Writer::new(UPDATE_ENABLED_FEATURES);
                writer.count(features.len(), MAX_ELEMENTS)?;
                for feature in *features {
                    writer.string(feature, MAX_STRING_LENGTH)?;
                }
                writer
            }
            Self::UpdateTags(registries) => {
                let mut writer = Writer::new(UPDATE_TAGS);
                writer.count(registries.len(), MAX_ELEMENTS)?;
                for RegistryTags { registry, tags } in *registries {
                    writer.string(registry, MAX_STRING_LENGTH)?;
                    writer.count(tags.len(), MAX_ELEMENTS)?;
                    for tag in *tags {
                        writer.string(tag.name, MAX_STRING_LENGTH)?;
                        writer.count(tag.entries.len(), MAX_ELEMENTS)?;
                        for entry in tag.entries {
                            writer.var_int((*entry).into());
                        }
                    }
                }
                writer
            }
            Self::SelectKnownPacks(packs) => {
                let mut writer = Writer::new(SELECT_KNOWN_PACKS);
                writer.count(packs.len(), MAX_KNOWN_PACKS)?;
                for pack in *packs {
                    writer.string(pack.namespace, MAX_STRING_LENGTH)?;
                    writer.string(pack.id, MAX_STRING_LENGTH)?;
                    writer.string(pack.version, MAX_STRING_LENGTH)?;
                }
                writer
            }
        };
        Ok(writer.finish())
    }
}
