//! The Play state: a player inside of a world.

use waterlemon_common::{ChunkPos, GameProfile, Rotation, Vec3};

use crate::chunk::Chunk;
use crate::login::write_profile;
use crate::reader::{DecodeError, Reader};
use crate::text::Translation;
use crate::writer::{EncodeError, Writer};

const ACCEPT_TELEPORTATION: i32 = 0;
const CHUNK_BATCH_RECEIVED: i32 = 11;
const CLIENT_KEEP_ALIVE: i32 = 28;
const MOVE_PLAYER_POS: i32 = 30;
const MOVE_PLAYER_POS_ROT: i32 = 31;
const MOVE_PLAYER_ROT: i32 = 32;
const LAST_SERVERBOUND: i32 = 68;

const CHUNK_BATCH_FINISHED: i32 = 11;
const CHUNK_BATCH_START: i32 = 12;
const DISCONNECT: i32 = 32;
const FORGET_LEVEL_CHUNK: i32 = 38;
const GAME_EVENT: i32 = 39;
const KEEP_ALIVE: i32 = 45;
const LEVEL_CHUNK_WITH_LIGHT: i32 = 46;
const LOGIN: i32 = 50;
const PLAYER_INFO_UPDATE: i32 = 71;
const PLAYER_POSITION: i32 = 73;
const SET_CHUNK_CACHE_CENTER: i32 = 96;
const SET_TIME: i32 = 115;

const MAX_IDENTIFIER_LENGTH: u16 = 32767;
/// The game event that ends the wait on the loading screen once the chunk of
/// the player is there.
const LEVEL_CHUNKS_LOAD_START: u8 = 13;
/// Actions of `minecraft:player_info_update`: add the player, set the game mode
/// and show the player in the list.
const ADD_PLAYER: u8 = 1 << 0;
const UPDATE_GAME_MODE: u8 = 1 << 2;
const UPDATE_LISTED: u8 = 1 << 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameMode {
    Survival = 0,
    Creative = 1,
    Adventure = 2,
    Spectator = 3,
}

/// A movement that the client reports. Fields that did not change are missing.
/// The values can be anything, also infinite or not a number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Movement {
    pub position: Option<Vec3>,
    pub rotation: Option<Rotation>,
}

/// Packets sent by the client.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Serverbound {
    /// `minecraft:accept_teleportation` with the position after the teleport.
    AcceptTeleport { id: i32, movement: Movement },
    /// `minecraft:chunk_batch_received` with the speed the client can handle.
    ChunkBatchReceived { chunks_per_tick: f32 },
    /// `minecraft:keep_alive`
    KeepAlive { id: i64 },
    /// `minecraft:move_player_pos`, `_pos_rot` or `_rot`
    Move(Movement),
    /// A valid packet that this server does not support yet. The content is not
    /// decoded.
    Ignored,
}

impl Serverbound {
    pub fn decode(payload: &[u8]) -> Result<Self, DecodeError> {
        let mut reader = Reader::new(payload);
        let packet = match reader.var_int()? {
            ACCEPT_TELEPORTATION => Self::AcceptTeleport {
                id: reader.var_int()?,
                movement: Movement {
                    position: Some(read_position(&mut reader)?),
                    rotation: Some(read_rotation(&mut reader)?),
                },
            },
            CHUNK_BATCH_RECEIVED => Self::ChunkBatchReceived {
                chunks_per_tick: reader.f32()?,
            },
            CLIENT_KEEP_ALIVE => Self::KeepAlive { id: reader.i64()? },
            id @ (MOVE_PLAYER_POS | MOVE_PLAYER_POS_ROT | MOVE_PLAYER_ROT) => {
                let position = (id != MOVE_PLAYER_ROT)
                    .then(|| read_position(&mut reader))
                    .transpose()?;
                let rotation = (id != MOVE_PLAYER_POS)
                    .then(|| read_rotation(&mut reader))
                    .transpose()?;
                // Whether the player stands on the ground or touches a wall.
                reader.u8()?;
                Self::Move(Movement { position, rotation })
            }
            id if (0..=LAST_SERVERBOUND).contains(&id) => return Ok(Self::Ignored),
            unknown => return Err(DecodeError::UnknownPacket(unknown)),
        };
        reader.finish()?;
        Ok(packet)
    }
}

fn read_position(reader: &mut Reader<'_>) -> Result<Vec3, DecodeError> {
    Ok(Vec3 {
        x: reader.f64()?,
        y: reader.f64()?,
        z: reader.f64()?,
    })
}

fn read_rotation(reader: &mut Reader<'_>) -> Result<Rotation, DecodeError> {
    Ok(Rotation {
        yaw: reader.f32()?,
        pitch: reader.f32()?,
    })
}

/// `minecraft:login`: the world that the player enters.
#[derive(Debug)]
pub struct Login<'a> {
    /// ID of the player's entity.
    pub player_id: i32,
    /// The only dimension of the server.
    pub dimension: &'a str,
    /// ID in the registry `minecraft:dimension_type`.
    pub dimension_type: u16,
    pub max_players: u16,
    /// In chunks.
    pub view_distance: u8,
    pub simulation_distance: u8,
    /// Influences only details, e.g. the noise between biomes.
    pub hashed_seed: i64,
    pub game_mode: GameMode,
    /// Lowers the horizon.
    pub is_flat: bool,
    pub portal_cooldown: i32,
    pub sea_level: i32,
    /// Whether Mojang confirmed the player.
    pub online_mode: bool,
}

/// Packets sent by the server.
#[derive(Debug)]
pub enum Clientbound<'a> {
    /// `minecraft:chunk_batch_finished`. The client answers how fast it is.
    ChunkBatchFinished { count: u16 },
    /// `minecraft:chunk_batch_start`
    ChunkBatchStart,
    /// `minecraft:disconnect`
    Disconnect(Translation<'a>),
    /// `minecraft:forget_level_chunk`
    ForgetChunk(ChunkPos),
    /// `minecraft:game_event`: the server starts to send chunks.
    ChunksLoadStart,
    /// `minecraft:keep_alive`. The client answers with the same ID.
    KeepAlive { id: i64 },
    /// `minecraft:level_chunk_with_light`
    Chunk {
        position: ChunkPos,
        chunk: &'a Chunk<'a>,
    },
    /// `minecraft:login`
    Login(&'a Login<'a>),
    /// `minecraft:player_info_update` that adds a player to the list. The
    /// client needs it to show the skin.
    PlayerInfo {
        profile: &'a GameProfile,
        game_mode: GameMode,
    },
    /// `minecraft:player_position`: a teleport that the client must confirm.
    PlayerPosition {
        teleport_id: i32,
        position: Vec3,
        rotation: Rotation,
    },
    /// `minecraft:set_chunk_cache_center`. The client only keeps chunks around
    /// this one.
    ChunkCenter(ChunkPos),
    /// `minecraft:set_time`. The client counts on by itself.
    SetTime {
        /// Ticks since the world exists.
        game_time: i64,
        /// ID in the registry `minecraft:world_clock`.
        clock: u16,
        /// Ticks of this clock. The dimension type decides which clock moves
        /// the sun.
        clock_time: i64,
    },
}

impl Clientbound<'_> {
    pub fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let writer = match self {
            Self::ChunkBatchFinished { count } => {
                let mut writer = Writer::new(CHUNK_BATCH_FINISHED);
                writer.var_int((*count).into());
                writer
            }
            Self::ChunkBatchStart => Writer::new(CHUNK_BATCH_START),
            Self::Disconnect(reason) => {
                let mut writer = Writer::new(DISCONNECT);
                writer.nbt(&reason.to_nbt())?;
                writer
            }
            Self::ForgetChunk(position) => {
                let mut writer = Writer::new(FORGET_LEVEL_CHUNK);
                writer.i32(position.z);
                writer.i32(position.x);
                writer
            }
            Self::ChunksLoadStart => {
                let mut writer = Writer::new(GAME_EVENT);
                writer.u8(LEVEL_CHUNKS_LOAD_START);
                // A parameter that only other events use.
                writer.f32(0.0);
                writer
            }
            Self::KeepAlive { id } => {
                let mut writer = Writer::new(KEEP_ALIVE);
                writer.i64(*id);
                writer
            }
            Self::Chunk { position, chunk } => {
                let mut writer = Writer::new(LEVEL_CHUNK_WITH_LIGHT);
                writer.i32(position.x);
                writer.i32(position.z);
                chunk.write(&mut writer)?;
                writer
            }
            Self::Login(login) => {
                let mut writer = Writer::new(LOGIN);
                login.write(&mut writer)?;
                writer
            }
            Self::PlayerInfo { profile, game_mode } => {
                let mut writer = Writer::new(PLAYER_INFO_UPDATE);
                writer.u8(ADD_PLAYER | UPDATE_GAME_MODE | UPDATE_LISTED);
                writer.count(1, 1)?;
                write_profile(&mut writer, profile)?;
                writer.var_int(*game_mode as i32);
                writer.bool(true);
                writer
            }
            Self::PlayerPosition {
                teleport_id,
                position,
                rotation,
            } => {
                let mut writer = Writer::new(PLAYER_POSITION);
                writer.var_int(*teleport_id);
                // The position and the speed.
                for value in [position.x, position.y, position.z, 0.0, 0.0, 0.0] {
                    writer.f64(value);
                }
                writer.f32(rotation.yaw);
                writer.f32(rotation.pitch);
                // A set of values that are relative to the current ones.
                writer.i32(0);
                writer
            }
            Self::ChunkCenter(position) => {
                let mut writer = Writer::new(SET_CHUNK_CACHE_CENTER);
                writer.var_int(position.x);
                writer.var_int(position.z);
                writer
            }
            Self::SetTime {
                game_time,
                clock,
                clock_time,
            } => {
                let mut writer = Writer::new(SET_TIME);
                writer.i64(*game_time);
                writer.count(1, 1)?;
                writer.var_int((*clock).into());
                writer.var_long(*clock_time);
                // The part of the current tick and the speed.
                writer.f32(0.0);
                writer.f32(1.0);
                writer
            }
        };
        Ok(writer.finish())
    }
}

impl Login<'_> {
    fn write(&self, writer: &mut Writer) -> Result<(), EncodeError> {
        writer.i32(self.player_id);
        // Hardcore.
        writer.bool(false);
        writer.count(1, 1)?;
        writer.string(self.dimension, MAX_IDENTIFIER_LENGTH)?;
        writer.var_int(self.max_players.into());
        writer.var_int(self.view_distance.into());
        writer.var_int(self.simulation_distance.into());
        // Less information on the debug screen.
        writer.bool(false);
        // The death screen instead of an immediate respawn.
        writer.bool(true);
        // Crafting only with unlocked recipes.
        writer.bool(false);
        writer.var_int(self.dimension_type.into());
        writer.string(self.dimension, MAX_IDENTIFIER_LENGTH)?;
        writer.i64(self.hashed_seed);
        writer.u8(self.game_mode as u8);
        // No previous game mode.
        writer.bool(false);
        // The debug world with all block states.
        writer.bool(false);
        writer.bool(self.is_flat);
        // No place of the last death.
        writer.bool(false);
        writer.var_int(self.portal_cooldown);
        writer.var_int(self.sea_level);
        writer.bool(self.online_mode);
        // Signed chat messages are not required.
        writer.bool(false);
        Ok(())
    }
}
