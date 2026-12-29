//! Packets sent by the client.

use waterlemon_common::{BlockPos, Rotation, Vec3};

use super::item::read_stack;
use super::{ExpectedStack, GameMode, ItemStack};
use crate::reader::{DecodeError, Reader};

const ACCEPT_TELEPORTATION: i32 = 0;
const ATTACK: i32 = 1;
const CHANGE_GAME_MODE: i32 = 5;
const CHAT_COMMAND: i32 = 7;
const CHAT: i32 = 9;
const CHUNK_BATCH_RECEIVED: i32 = 11;
const CLIENT_COMMAND: i32 = 12;
const COMMAND_SUGGESTION: i32 = 15;
const CONTAINER_CLICK: i32 = 18;
const CONTAINER_CLOSE: i32 = 19;
const KEEP_ALIVE: i32 = 28;
const MOVE_PLAYER_POS: i32 = 30;
const MOVE_PLAYER_POS_ROT: i32 = 31;
const MOVE_PLAYER_ROT: i32 = 32;
const PLAYER_ABILITIES: i32 = 40;
const PLAYER_ACTION: i32 = 41;
const PLAYER_COMMAND: i32 = 42;
const PLAYER_INPUT: i32 = 43;
const PLAYER_LOADED: i32 = 44;
const PUNCH: i32 = 46;
const SET_CARRIED_ITEM: i32 = 54;
const SET_CREATIVE_MODE_SLOT: i32 = 57;
const USE_ITEM_ON: i32 = 66;
const USE_ITEM: i32 = 67;
const LAST: i32 = 68;

/// The most characters of a chat message.
const MAX_CHAT_LENGTH: usize = 256;
const MAX_COMMAND_LENGTH: usize = 32767;
const MAX_SUGGESTION_LENGTH: usize = 32500;
const SIGNATURE_LENGTH: usize = 256;
/// The most slots that a client can change with one click.
const MAX_CHANGED_SLOTS: usize = 128;

/// A movement that the client reports. Fields that did not change are missing.
/// The values can be anything, also infinite or not a number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Movement {
    pub position: Option<Vec3>,
    pub rotation: Option<Rotation>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Serverbound {
    /// `minecraft:accept_teleportation` with the position after the teleport.
    AcceptTeleport { id: i32, movement: Movement },
    /// `minecraft:attack` with the ID of an entity
    Attack { entity: i32 },
    /// `minecraft:change_game_mode`, a key instead of a command
    ChangeGameMode(GameMode),
    /// `minecraft:chat_command` without the slash
    ChatCommand(String),
    /// `minecraft:chat`. The server does not check signatures.
    Chat(String),
    /// `minecraft:chunk_batch_received` with the speed the client can handle.
    ChunkBatchReceived { chunks_per_tick: f32 },
    /// `minecraft:command_suggestion`: how can this command go on? The input
    /// starts with the slash.
    Suggest { id: i32, input: String },
    /// `minecraft:client_command`: leave the death screen.
    Respawn,
    /// `minecraft:container_click`
    Click(Click),
    /// `minecraft:container_close`
    CloseContainer,
    /// `minecraft:keep_alive`
    KeepAlive { id: i64 },
    /// `minecraft:move_player_pos`, `_pos_rot` or `_rot`
    Move(Movement),
    /// `minecraft:player_abilities`
    Fly(bool),
    /// `minecraft:player_action` for blocks
    Dig {
        action: DigAction,
        block: BlockPos,
        sequence: i32,
    },
    /// `minecraft:player_action`: drop the held item or the whole stack.
    Drop { whole_stack: bool },
    /// `minecraft:player_action`: exchange the items of both hands.
    SwapHands,
    /// `minecraft:player_command`
    Sprint(bool),
    /// `minecraft:player_input`: of the pressed keys only the one for sneaking.
    Sneak(bool),
    /// `minecraft:player_loaded`: the player sees the world after joining or
    /// coming back to life.
    Loaded,
    /// `minecraft:punch`: swing the arm.
    Swing,
    /// `minecraft:set_carried_item`: a slot of the hotbar. Can be too large.
    HoldSlot(u16),
    /// `minecraft:set_creative_mode_slot`. A negative slot drops the stack.
    CreativeSlot { slot: i16, stack: Option<ItemStack> },
    /// `minecraft:use_item_on`
    UseOn(UseOn),
    /// `minecraft:use_item`
    Use { sequence: i32 },
    /// Packets that this server does not use.
    Ignored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigAction {
    Start,
    Abort,
    Stop,
}

/// The right mouse button on a block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UseOn {
    pub is_off_hand: bool,
    pub block: BlockPos,
    /// 0 to 5: down, up, north, south, west and east.
    pub side: usize,
    /// Relative to the block. Can be anything.
    pub cursor: Vec3,
    pub sequence: i32,
}

/// A click in an inventory.
#[derive(Debug, Clone, PartialEq)]
pub struct Click {
    pub container: i32,
    /// The last state of the inventory that the client knows.
    pub state: i32,
    /// Can be anything. -999 is outside of the window.
    pub slot: i16,
    pub button: i8,
    pub kind: ClickKind,
    /// The changes that the client already shows.
    pub changed: Vec<(i16, Option<ExpectedStack>)>,
    /// The stack at the mouse cursor after the click.
    pub cursor: Option<ExpectedStack>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickKind {
    Pickup,
    /// With the shift key
    QuickMove,
    /// With the key of a slot in the hotbar
    Swap,
    /// With the middle mouse button
    Clone,
    Throw,
    /// Moving the mouse over several slots
    Drag,
    /// A double click
    PickupAll,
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
            ATTACK => Self::Attack {
                entity: reader.var_int()?,
            },
            CHANGE_GAME_MODE => {
                let mode = GameMode::from_id(reader.var_int()?);
                Self::ChangeGameMode(mode.ok_or(DecodeError::InvalidValue("game mode"))?)
            }
            CHAT_COMMAND => Self::ChatCommand(reader.string(MAX_COMMAND_LENGTH)?.into()),
            COMMAND_SUGGESTION => Self::Suggest {
                id: reader.var_int()?,
                input: reader.string(MAX_SUGGESTION_LENGTH)?.into(),
            },
            CHAT => {
                let message = reader.string(MAX_CHAT_LENGTH)?.into();
                // The time, the salt and the signature.
                reader.i64()?;
                reader.i64()?;
                if reader.bool()? {
                    reader.bytes(SIGNATURE_LENGTH)?;
                }
                // Which messages the client has seen: an offset, 20 bits and a
                // checksum.
                reader.var_int()?;
                reader.bytes(3 + 1)?;
                Self::Chat(message)
            }
            CHUNK_BATCH_RECEIVED => Self::ChunkBatchReceived {
                chunks_per_tick: reader.f32()?,
            },
            CLIENT_COMMAND => match reader.var_int()? {
                0 => Self::Respawn,
                _ => return Ok(Self::Ignored),
            },
            CONTAINER_CLICK => Self::Click(read_click(&mut reader)?),
            CONTAINER_CLOSE => {
                reader.var_int()?;
                Self::CloseContainer
            }
            KEEP_ALIVE => Self::KeepAlive { id: reader.i64()? },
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
            PLAYER_ABILITIES => Self::Fly(reader.u8()? & 2 != 0),
            PLAYER_ACTION => {
                let action = reader.var_int()?;
                let block = read_block_pos(&mut reader)?;
                reader.u8()?;
                let sequence = read_sequence(&mut reader)?;
                let dig = |action| Self::Dig {
                    action,
                    block,
                    sequence,
                };
                match action {
                    0 => dig(DigAction::Start),
                    2 => dig(DigAction::Abort),
                    3 => dig(DigAction::Stop),
                    4 => Self::Drop { whole_stack: true },
                    5 => Self::Drop { whole_stack: false },
                    7 => Self::SwapHands,
                    // Another side of the block, the end of eating, a stab.
                    1 | 6 | 8 => Self::Ignored,
                    _ => return Err(DecodeError::InvalidValue("action")),
                }
            }
            PLAYER_COMMAND => {
                reader.var_int()?;
                let command = reader.var_int()?;
                reader.var_int()?;
                match command {
                    1 => Self::Sprint(true),
                    2 => Self::Sprint(false),
                    _ => Self::Ignored,
                }
            }
            PLAYER_INPUT => Self::Sneak(reader.u8()? & 0x20 != 0),
            PLAYER_LOADED => Self::Loaded,
            PUNCH => Self::Swing,
            SET_CARRIED_ITEM => Self::HoldSlot(reader.u16()?),
            SET_CREATIVE_MODE_SLOT => Self::CreativeSlot {
                slot: reader.u16()?.cast_signed(),
                stack: read_stack(&mut reader)?,
            },
            USE_ITEM_ON => {
                let hand = reader.var_int()?;
                let block = read_block_pos(&mut reader)?;
                let side = usize::try_from(reader.var_int()?).ok();
                let side = side.filter(|side| *side < 6);
                let [x, y, z] = [reader.f32()?, reader.f32()?, reader.f32()?].map(f64::from);
                // Whether the player is inside of the block or at the border of
                // the world.
                reader.bool()?;
                reader.bool()?;
                Self::UseOn(UseOn {
                    is_off_hand: hand == 1,
                    block,
                    side: side.ok_or(DecodeError::InvalidValue("side"))?,
                    cursor: Vec3 { x, y, z },
                    sequence: read_sequence(&mut reader)?,
                })
            }
            USE_ITEM => {
                reader.var_int()?;
                let sequence = read_sequence(&mut reader)?;
                read_rotation(&mut reader)?;
                Self::Use { sequence }
            }
            id if (0..=LAST).contains(&id) => return Ok(Self::Ignored),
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

/// From the highest bits: 26 for X, 26 for Z and 12 for Y.
fn read_block_pos(reader: &mut Reader<'_>) -> Result<BlockPos, DecodeError> {
    let packed = reader.i64()?;
    Ok(BlockPos {
        x: (packed >> 38) as i32,
        y: (packed << 52 >> 52) as i32,
        z: (packed << 26 >> 38) as i32,
    })
}

/// The number of a change that the client already shows.
fn read_sequence(reader: &mut Reader<'_>) -> Result<i32, DecodeError> {
    let sequence = reader.var_int()?;
    if sequence < 0 {
        return Err(DecodeError::InvalidValue("sequence"));
    }
    Ok(sequence)
}

fn read_click(reader: &mut Reader<'_>) -> Result<Click, DecodeError> {
    let container = reader.var_int()?;
    let state = reader.var_int()?;
    let slot = reader.u16()?.cast_signed();
    let button = reader.u8()?.cast_signed();
    let kind = match reader.var_int()? {
        0 => ClickKind::Pickup,
        1 => ClickKind::QuickMove,
        2 => ClickKind::Swap,
        3 => ClickKind::Clone,
        4 => ClickKind::Throw,
        5 => ClickKind::Drag,
        6 => ClickKind::PickupAll,
        _ => return Err(DecodeError::InvalidValue("click")),
    };
    let count = reader.count(MAX_CHANGED_SLOTS)?;
    let mut changed = Vec::new();
    for _ in 0..count {
        let slot = reader.u16()?.cast_signed();
        changed.push((slot, ExpectedStack::read(reader)?));
    }
    Ok(Click {
        container,
        state,
        slot,
        button,
        kind,
        changed,
        cursor: ExpectedStack::read(reader)?,
    })
}
