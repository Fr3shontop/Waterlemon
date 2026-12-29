//! Packets sent by the server.

use uuid::Uuid;
use waterlemon_common::{BlockPos, ChunkPos, GameProfile, Rotation, Vec3};

use super::commands::{self, CommandNode};
use super::item::write_stack;
use super::{GameMode, ItemStack};
use crate::chunk::{Chunk, Section, write_light};
use crate::login::write_profile;
use crate::text::Text;
use crate::writer::{EncodeError, MAX_STRING_LENGTH, Writer};

const ADD_ENTITY: i32 = 1;
const ANIMATE: i32 = 2;
const BLOCK_CHANGED_ACK: i32 = 4;
const BLOCK_DESTRUCTION: i32 = 5;
const BLOCK_UPDATE: i32 = 8;
const CHUNK_BATCH_FINISHED: i32 = 11;
const CHUNK_BATCH_START: i32 = 12;
const CONTAINER_SET_CONTENT: i32 = 18;
const CONTAINER_SET_SLOT: i32 = 20;
const COMMAND_SUGGESTIONS: i32 = 15;
const COMMANDS: i32 = 16;
const DAMAGE_EVENT: i32 = 25;
const DISCONNECT: i32 = 32;
const ENTITY_EVENT: i32 = 34;
const ENTITY_POSITION_SYNC: i32 = 35;
const FORGET_LEVEL_CHUNK: i32 = 38;
const GAME_EVENT: i32 = 39;
const KEEP_ALIVE: i32 = 45;
const HURT_ANIMATION: i32 = 43;
const LEVEL_CHUNK_WITH_LIGHT: i32 = 46;
const LEVEL_EVENT: i32 = 47;
const LIGHT_UPDATE: i32 = 49;
const LOGIN: i32 = 50;
const MOVE_ENTITY_POS: i32 = 54;
const MOVE_ENTITY_POS_ROT: i32 = 55;
const MOVE_ENTITY_ROT: i32 = 57;
const PLAYER_ABILITIES: i32 = 65;
const PLAYER_COMBAT_KILL: i32 = 69;
const PLAYER_INFO_REMOVE: i32 = 70;
const PLAYER_INFO_UPDATE: i32 = 71;
const PLAYER_POSITION: i32 = 73;
const REMOVE_ENTITIES: i32 = 78;
const RESPAWN: i32 = 84;
const ROTATE_HEAD: i32 = 85;
const SECTION_BLOCKS_UPDATE: i32 = 86;
const SET_CHUNK_CACHE_CENTER: i32 = 96;
const SET_CURSOR_ITEM: i32 = 98;
const SET_DEFAULT_SPAWN_POSITION: i32 = 99;
const SET_ENTITY_DATA: i32 = 101;
const SET_ENTITY_MOTION: i32 = 103;
const SET_EQUIPMENT: i32 = 104;
const SET_HEALTH: i32 = 106;
const SET_HELD_SLOT: i32 = 107;
const SET_TIME: i32 = 115;
const SOUND: i32 = 119;
const SWING_ANIMATION: i32 = 123;
const SYSTEM_CHAT: i32 = 124;
const TAKE_ITEM_ENTITY: i32 = 127;

/// The game event that ends the wait on the loading screen once the chunk of
/// the player is there.
const LEVEL_CHUNKS_LOAD_START: u8 = 13;
const CHANGE_GAME_MODE: u8 = 3;
/// Actions of `minecraft:player_info_update`: add the player, set the game mode
/// and show the player in the list.
const ADD_PLAYER: u8 = 1 << 0;
const UPDATE_GAME_MODE: u8 = 1 << 2;
const UPDATE_LISTED: u8 = 1 << 3;

/// The level event of a broken block.
const BLOCK_BROKEN: i32 = 2001;
/// The entity event of a death.
const DEATH: u8 = 3;
/// The level is added to it.
const PERMISSION_LEVEL: u8 = 24;
const VANISH: u8 = 60;
/// The entity events of broken items, in the order of the slots of
/// `minecraft:set_equipment`.
const BROKEN: [u8; 6] = [47, 48, 52, 51, 50, 49];
/// The animation of a critical hit.
const CRITICAL_HIT: u8 = 1;
const PLAYER_INVENTORY: i32 = 0;
/// The end of the visible properties of an entity.
const END_OF_DATA: u8 = 0xFF;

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

#[derive(Debug)]
pub enum Clientbound<'a> {
    /// `minecraft:chunk_batch_finished`. The client answers how fast it is.
    ChunkBatchFinished { count: u16 },
    /// `minecraft:chunk_batch_start`
    ChunkBatchStart,
    /// `minecraft:disconnect`
    Disconnect(&'a Text),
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
    /// `minecraft:light_update` with the light of all sections of a chunk
    Light {
        position: ChunkPos,
        sections: &'a [Section<'a>],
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
    /// `minecraft:add_entity`
    AddEntity {
        entity: i32,
        uuid: Uuid,
        /// ID in the registry `minecraft:entity_type`.
        kind: u16,
        position: Vec3,
        motion: Vec3,
        rotation: Rotation,
        /// Depends on the kind, e.g. the block state of a falling block.
        data: i32,
    },
    /// `minecraft:remove_entities`
    RemoveEntities(&'a [i32]),
    /// `minecraft:move_entity_pos`, `_rot` or `_pos_rot`. The movement is in
    /// 1/4096 of a block.
    MoveEntity {
        entity: i32,
        movement: Option<[i16; 3]>,
        rotation: Option<Rotation>,
        on_ground: bool,
    },
    /// `minecraft:entity_position_sync`: a movement of any distance.
    SyncEntity {
        entity: i32,
        position: Vec3,
        rotation: Rotation,
        on_ground: bool,
    },
    /// `minecraft:rotate_head`
    RotateHead { entity: i32, yaw: f32 },
    /// `minecraft:set_entity_motion` in blocks per tick
    EntityMotion { entity: i32, motion: Vec3 },
    /// `minecraft:set_entity_data`
    EntityData { entity: i32, data: &'a [EntityData] },
    /// `minecraft:set_equipment`. 0 and 1 are the hands, 2 to 5 the armor from
    /// the feet to the head. Must not be empty.
    Equipment {
        entity: i32,
        slots: &'a [(u8, Option<ItemStack>)],
    },
    /// `minecraft:entity_event`: the entity dies.
    Death { entity: i32 },
    /// `minecraft:entity_event`: a dead body turns into a cloud.
    Vanish { entity: i32 },
    /// `minecraft:hurt_animation`: tilts the screen of a player who is hit. The
    /// direction is relative to the view.
    HurtAnimation { entity: i32, yaw: f32 },
    /// `minecraft:entity_event`: a tool or armor breaks. The slots are the same
    /// as in [`Self::Equipment`].
    ItemBroken { entity: i32, slot: u8 },
    /// `minecraft:animate`: somebody hits the entity in a fall.
    CriticalHit { entity: i32 },
    /// `minecraft:swing_animation`
    Swing { entity: i32, swing: Swing },
    /// `minecraft:take_item_entity`: an item flies to the one who picked it up.
    TakeItem {
        item: i32,
        collector: i32,
        count: u8,
    },
    /// `minecraft:damage_event`
    Damage {
        entity: i32,
        /// ID in the registry `minecraft:damage_type`.
        kind: u16,
        attacker: Option<i32>,
    },
    /// `minecraft:block_changed_ack`: all changes up to this one are handled.
    /// The client replaces what it showed in advance.
    AcknowledgeChanges { sequence: i32 },
    /// `minecraft:block_update`
    BlockUpdate { block: BlockPos, state: u16 },
    /// `minecraft:section_blocks_update`: several blocks of one section.
    SectionUpdate {
        /// X, Y and Z divided by 16.
        section: [i32; 3],
        blocks: &'a [(BlockPos, u16)],
    },
    /// `minecraft:block_destruction`: the cracks of a block, from 0 to 9.
    BlockDestruction {
        entity: i32,
        block: BlockPos,
        stage: Option<u8>,
    },
    /// `minecraft:level_event`: the sound and particles of a broken block.
    BlockBroken { block: BlockPos, state: u16 },
    /// `minecraft:sound`
    Sound {
        /// ID in the registry `minecraft:sound_event`.
        sound: u16,
        source: SoundSource,
        position: Vec3,
        volume: f32,
        pitch: f32,
    },
    /// `minecraft:container_set_content` of the player's inventory
    Inventory {
        state: i32,
        slots: &'a [Option<ItemStack>],
        cursor: Option<ItemStack>,
    },
    /// `minecraft:container_set_slot` of the player's inventory
    Slot {
        state: i32,
        slot: i16,
        stack: Option<ItemStack>,
    },
    /// `minecraft:set_cursor_item`
    Cursor(Option<ItemStack>),
    /// `minecraft:set_held_slot`
    HeldSlot(u8),
    /// `minecraft:player_abilities`
    Abilities {
        game_mode: GameMode,
        is_flying: bool,
    },
    /// `minecraft:game_event`
    ChangeGameMode(GameMode),
    /// `minecraft:player_info_update`: the game mode of a player in the list.
    PlayerGameMode { player: Uuid, game_mode: GameMode },
    /// `minecraft:player_info_remove`
    PlayerLeft(Uuid),
    /// `minecraft:set_health`
    Health { health: f32, food: u8 },
    /// `minecraft:player_combat_kill`: the death screen.
    Died { player: i32, message: &'a Text },
    /// `minecraft:respawn`
    Respawn(&'a Login<'a>),
    /// `minecraft:set_default_spawn_position`, to which a compass points.
    SpawnPosition { dimension: &'a str, block: BlockPos },
    /// `minecraft:system_chat`
    Message(&'a Text),
    /// `minecraft:commands` that the player may use. The first node is the root.
    Commands(&'a [CommandNode<'a>]),
    /// `minecraft:command_suggestions`: how a part of the input can go on. The
    /// position and the length count UTF-16 units.
    Suggestions {
        id: i32,
        start: i32,
        length: i32,
        texts: &'a [String],
    },
    /// `minecraft:entity_event`: what the client lets its player do, from 0 to 4.
    /// The key F3 with F4 needs 2.
    PermissionLevel { player: i32, level: u8 },
}

/// A visible property of an entity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EntityData {
    Flags {
        is_sneaking: bool,
        is_sprinting: bool,
        is_invisible: bool,
    },
    Pose {
        is_sneaking: bool,
    },
    /// Of an item on the ground
    Item(ItemStack),
    /// Of a living entity
    Health(f32),
    /// All parts of a player's skin
    WholeSkin,
    /// Where a falling block started
    Start(BlockPos),
}

/// What makes a sound. Clients have one volume for each of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundSource {
    Blocks = 4,
    Players = 7,
}

/// The hand that somebody moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Swing {
    MainHand,
    OffHand,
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
            Self::Light { position, sections } => {
                let mut writer = Writer::new(LIGHT_UPDATE);
                writer.var_int(position.x);
                writer.var_int(position.z);
                write_light(sections, &mut writer)?;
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
            Self::AddEntity {
                entity,
                uuid,
                kind,
                position,
                motion,
                rotation,
                data,
            } => {
                let mut writer = Writer::new(ADD_ENTITY);
                writer.var_int(*entity);
                writer.uuid(*uuid);
                writer.var_int((*kind).into());
                write_vec3(&mut writer, *position);
                write_motion(&mut writer, *motion);
                writer.u8(angle(rotation.pitch));
                writer.u8(angle(rotation.yaw));
                // The head
                writer.u8(angle(rotation.yaw));
                writer.var_int(*data);
                writer
            }
            Self::RemoveEntities(entities) => {
                let mut writer = Writer::new(REMOVE_ENTITIES);
                writer.count(entities.len(), i32::MAX as usize)?;
                for entity in *entities {
                    writer.var_int(*entity);
                }
                writer
            }
            Self::MoveEntity {
                entity,
                movement,
                rotation,
                on_ground,
            } => {
                let mut writer = Writer::new(match (movement, rotation) {
                    (Some(_), None) => MOVE_ENTITY_POS,
                    (Some(_), Some(_)) => MOVE_ENTITY_POS_ROT,
                    (None, _) => MOVE_ENTITY_ROT,
                });
                writer.var_int(*entity);
                writer.bool(*on_ground);
                if let Some(movement) = movement {
                    for part in movement {
                        writer.u16(part.cast_unsigned());
                    }
                }
                if let Some(rotation) = rotation {
                    writer.u8(angle(rotation.yaw));
                    writer.u8(angle(rotation.pitch));
                }
                writer
            }
            Self::SyncEntity {
                entity,
                position,
                rotation,
                on_ground,
            } => {
                let mut writer = Writer::new(ENTITY_POSITION_SYNC);
                writer.var_int(*entity);
                // One position and not a path.
                writer.var_int(0);
                write_vec3(&mut writer, *position);
                writer.f32(rotation.yaw);
                writer.f32(rotation.pitch);
                writer.bool(*on_ground);
                writer
            }
            Self::RotateHead { entity, yaw } => {
                let mut writer = Writer::new(ROTATE_HEAD);
                writer.var_int(*entity);
                writer.u8(angle(*yaw));
                writer
            }
            Self::EntityMotion { entity, motion } => {
                let mut writer = Writer::new(SET_ENTITY_MOTION);
                writer.var_int(*entity);
                write_motion(&mut writer, *motion);
                writer
            }
            Self::EntityData { entity, data } => {
                let mut writer = Writer::new(SET_ENTITY_DATA);
                writer.var_int(*entity);
                for data in *data {
                    data.write(&mut writer);
                }
                writer.u8(END_OF_DATA);
                writer
            }
            Self::Equipment { entity, slots } => {
                let mut writer = Writer::new(SET_EQUIPMENT);
                writer.var_int(*entity);
                for (index, (slot, stack)) in slots.iter().enumerate() {
                    let has_next = index + 1 < slots.len();
                    writer.u8(slot | u8::from(has_next) << 7);
                    write_stack(&mut writer, *stack);
                }
                writer
            }
            Self::Death { entity } => {
                let mut writer = Writer::new(ENTITY_EVENT);
                writer.i32(*entity);
                writer.u8(DEATH);
                writer
            }
            Self::PermissionLevel { player, level } => {
                let mut writer = Writer::new(ENTITY_EVENT);
                writer.i32(*player);
                writer.u8(PERMISSION_LEVEL + level);
                writer
            }
            Self::Commands(nodes) => {
                let mut writer = Writer::new(COMMANDS);
                commands::write(&mut writer, nodes)?;
                writer
            }
            Self::Suggestions {
                id,
                start,
                length,
                texts,
            } => {
                let mut writer = Writer::new(COMMAND_SUGGESTIONS);
                writer.var_int(*id);
                writer.var_int(*start);
                writer.var_int(*length);
                writer.count(texts.len(), usize::MAX)?;
                for text in *texts {
                    writer.string(text, MAX_STRING_LENGTH)?;
                    // No explanation.
                    writer.bool(false);
                }
                writer
            }
            Self::Vanish { entity } => {
                let mut writer = Writer::new(ENTITY_EVENT);
                writer.i32(*entity);
                writer.u8(VANISH);
                writer
            }
            Self::HurtAnimation { entity, yaw } => {
                let mut writer = Writer::new(HURT_ANIMATION);
                writer.var_int(*entity);
                writer.f32(*yaw);
                writer
            }
            Self::ItemBroken { entity, slot } => {
                let mut writer = Writer::new(ENTITY_EVENT);
                writer.i32(*entity);
                writer.u8(BROKEN[usize::from(*slot) % BROKEN.len()]);
                writer
            }
            Self::CriticalHit { entity } => {
                let mut writer = Writer::new(ANIMATE);
                writer.var_int(*entity);
                writer.u8(CRITICAL_HIT);
                writer
            }
            Self::Swing { entity, swing } => {
                let mut writer = Writer::new(SWING_ANIMATION);
                writer.var_int(*entity);
                writer.var_int(*swing as i32);
                // A whack that takes 6 ticks.
                writer.var_int(1);
                writer.var_int(6);
                writer
            }
            Self::TakeItem {
                item,
                collector,
                count,
            } => {
                let mut writer = Writer::new(TAKE_ITEM_ENTITY);
                writer.var_int(*item);
                writer.var_int(*collector);
                writer.var_int((*count).into());
                writer
            }
            Self::Damage {
                entity,
                kind,
                attacker,
            } => {
                let mut writer = Writer::new(DAMAGE_EVENT);
                writer.var_int(*entity);
                writer.var_int((*kind).into());
                // Who is responsible and what touched the entity, 0 for nobody.
                let attacker = attacker.map_or(0, |attacker| attacker + 1);
                writer.var_int(attacker);
                writer.var_int(attacker);
                // No position
                writer.bool(false);
                writer
            }
            Self::AcknowledgeChanges { sequence } => {
                let mut writer = Writer::new(BLOCK_CHANGED_ACK);
                writer.var_int(*sequence);
                writer
            }
            Self::BlockUpdate { block, state } => {
                let mut writer = Writer::new(BLOCK_UPDATE);
                writer.i64(pack(*block));
                writer.var_int((*state).into());
                writer
            }
            Self::SectionUpdate { section, blocks } => {
                let mut writer = Writer::new(SECTION_BLOCKS_UPDATE);
                let [x, y, z] = section.map(i64::from);
                writer.i64((x & 0x3F_FFFF) << 42 | (z & 0x3F_FFFF) << 20 | y & 0xF_FFFF);
                writer.count(blocks.len(), 4096)?;
                for (BlockPos { x, y, z }, state) in *blocks {
                    let place = (x & 15) << 8 | (z & 15) << 4 | y & 15;
                    writer.var_long(i64::from(*state) << 12 | i64::from(place));
                }
                writer
            }
            Self::BlockDestruction {
                entity,
                block,
                stage,
            } => {
                let mut writer = Writer::new(BLOCK_DESTRUCTION);
                writer.var_int(*entity);
                writer.i64(pack(*block));
                writer.u8(stage.unwrap_or(u8::MAX));
                writer
            }
            Self::BlockBroken { block, state } => {
                let mut writer = Writer::new(LEVEL_EVENT);
                writer.i32(BLOCK_BROKEN);
                writer.i64(pack(*block));
                writer.i32((*state).into());
                // Only near players
                writer.bool(false);
                writer
            }
            Self::Sound {
                sound,
                source,
                position,
                volume,
                pitch,
            } => {
                let mut writer = Writer::new(SOUND);
                writer.var_int(i32::from(*sound) + 1);
                writer.var_int(*source as i32);
                for value in [position.x, position.y, position.z] {
                    writer.i32((value * 8.0) as i32);
                }
                writer.f32(*volume);
                writer.f32(*pitch);
                // The seed for variants of the sound
                writer.i64(0);
                writer
            }
            Self::Inventory {
                state,
                slots,
                cursor,
            } => {
                let mut writer = Writer::new(CONTAINER_SET_CONTENT);
                writer.var_int(PLAYER_INVENTORY);
                writer.var_int(*state);
                writer.count(slots.len(), i16::MAX as usize)?;
                for stack in *slots {
                    write_stack(&mut writer, *stack);
                }
                write_stack(&mut writer, *cursor);
                writer
            }
            Self::Slot { state, slot, stack } => {
                let mut writer = Writer::new(CONTAINER_SET_SLOT);
                writer.var_int(PLAYER_INVENTORY);
                writer.var_int(*state);
                writer.u16(slot.cast_unsigned());
                write_stack(&mut writer, *stack);
                writer
            }
            Self::Cursor(stack) => {
                let mut writer = Writer::new(SET_CURSOR_ITEM);
                write_stack(&mut writer, *stack);
                writer
            }
            Self::HeldSlot(slot) => {
                let mut writer = Writer::new(SET_HELD_SLOT);
                writer.var_int((*slot).into());
                writer
            }
            Self::Abilities {
                game_mode,
                is_flying,
            } => {
                let mut writer = Writer::new(PLAYER_ABILITIES);
                let is_creative = *game_mode == GameMode::Creative;
                let can_fly = is_creative || *game_mode == GameMode::Spectator;
                // Bits for invulnerable, flying, able to fly and creative.
                writer.u8(u8::from(can_fly)
                    | u8::from(*is_flying) << 1
                    | u8::from(can_fly) << 2
                    | u8::from(is_creative) << 3);
                // The speed of flying and walking
                writer.f32(0.05);
                writer.f32(0.1);
                writer
            }
            Self::ChangeGameMode(game_mode) => {
                let mut writer = Writer::new(GAME_EVENT);
                writer.u8(CHANGE_GAME_MODE);
                writer.f32(f32::from(*game_mode as u8));
                writer
            }
            Self::PlayerGameMode { player, game_mode } => {
                let mut writer = Writer::new(PLAYER_INFO_UPDATE);
                writer.u8(UPDATE_GAME_MODE);
                writer.count(1, 1)?;
                writer.uuid(*player);
                writer.var_int(*game_mode as i32);
                writer
            }
            Self::PlayerLeft(player) => {
                let mut writer = Writer::new(PLAYER_INFO_REMOVE);
                writer.count(1, 1)?;
                writer.uuid(*player);
                writer
            }
            Self::Health { health, food } => {
                let mut writer = Writer::new(SET_HEALTH);
                writer.f32(*health);
                writer.var_int((*food).into());
                // The saturation, which the client does not show
                writer.f32(5.0);
                writer
            }
            Self::Died { player, message } => {
                let mut writer = Writer::new(PLAYER_COMBAT_KILL);
                writer.var_int(*player);
                writer.nbt(&message.to_nbt())?;
                writer
            }
            Self::Respawn(login) => {
                let mut writer = Writer::new(RESPAWN);
                login.write_world(&mut writer)?;
                // Keep nothing of the dead player.
                writer.u8(0);
                writer
            }
            Self::SpawnPosition { dimension, block } => {
                let mut writer = Writer::new(SET_DEFAULT_SPAWN_POSITION);
                writer.string(dimension, MAX_STRING_LENGTH)?;
                writer.i64(pack(*block));
                writer.f32(0.0);
                writer.f32(0.0);
                writer
            }
            Self::Message(text) => {
                let mut writer = Writer::new(SYSTEM_CHAT);
                writer.nbt(&text.to_nbt())?;
                // In the chat and not above the hotbar.
                writer.bool(false);
                writer
            }
        };
        Ok(writer.finish())
    }
}

impl EntityData {
    /// Every property has its number, the ID of its type and the value.
    fn write(self, writer: &mut Writer) {
        let mut start = |index, kind| {
            writer.u8(index);
            writer.var_int(kind);
        };
        match self {
            Self::Flags {
                is_sneaking,
                is_sprinting,
                is_invisible,
            } => {
                start(0, 0);
                let flags = [(is_sneaking, 1), (is_sprinting, 3), (is_invisible, 5)];
                let flags = flags.map(|(is_set, bit)| u8::from(is_set) << bit);
                writer.u8(flags.into_iter().sum());
            }
            Self::Pose { is_sneaking } => {
                start(6, 20);
                writer.var_int(if is_sneaking { 5 } else { 0 });
            }
            Self::Item(stack) => {
                start(8, 7);
                write_stack(writer, Some(stack));
            }
            Self::Health(health) => {
                start(9, 3);
                writer.f32(health);
            }
            Self::WholeSkin => {
                start(16, 0);
                writer.u8(0x7F);
            }
            Self::Start(block) => {
                start(8, 10);
                writer.i64(pack(block));
            }
        }
    }
}

/// An angle as clients get it. A full turn has 256 steps.
pub fn angle(degrees: f32) -> u8 {
    (degrees * 256.0 / 360.0).floor() as i32 as u8
}

fn pack(block: BlockPos) -> i64 {
    let [x, y, z] = [block.x, block.y, block.z].map(i64::from);
    (x & 0x3FF_FFFF) << 38 | (z & 0x3FF_FFFF) << 12 | y & 0xFFF
}

fn write_vec3(writer: &mut Writer, vector: Vec3) {
    for value in [vector.x, vector.y, vector.z] {
        writer.f64(value);
    }
}

/// Writes the compact form of a short vector: a common factor and 15 bits for
/// every part.
fn write_motion(writer: &mut Writer, motion: Vec3) {
    // Not a number becomes 0.
    let parts = [motion.x, motion.y, motion.z].map(|part| part.clamp(-1000.0, 1000.0));
    let parts = parts.map(|part| if part.is_nan() { 0.0 } else { part });
    let largest = parts.iter().fold(0.0_f64, |max, part| max.max(part.abs()));
    if largest < 1.0 / 32766.0 {
        writer.u8(0);
        return;
    }
    let factor = largest.ceil();
    let whole = factor as u64;
    let is_large = whole > 3;
    let [x, y, z] = parts.map(|part| ((part / factor * 0.5 + 0.5) * 32766.0).round() as u64);
    let packed = z << 33 | y << 18 | x << 3 | u64::from(is_large) << 2 | whole & 3;
    // The two lowest bytes come first, the other four in the usual order.
    writer.u8(packed as u8);
    writer.u8((packed >> 8) as u8);
    writer.i32((packed >> 16) as i32);
    if is_large {
        writer.var_int((whole >> 2) as i32);
    }
}

impl Login<'_> {
    fn write(&self, writer: &mut Writer) -> Result<(), EncodeError> {
        writer.i32(self.player_id);
        // Hardcore.
        writer.bool(false);
        writer.count(1, 1)?;
        writer.string(self.dimension, MAX_STRING_LENGTH)?;
        writer.var_int(self.max_players.into());
        writer.var_int(self.view_distance.into());
        writer.var_int(self.simulation_distance.into());
        // Less information on the debug screen.
        writer.bool(false);
        // The death screen instead of an immediate respawn.
        writer.bool(true);
        // Crafting only with unlocked recipes.
        writer.bool(false);
        self.write_world(writer)?;
        writer.bool(self.online_mode);
        // Signed chat messages are not required.
        writer.bool(false);
        Ok(())
    }

    /// The part that is also sent after a death.
    fn write_world(&self, writer: &mut Writer) -> Result<(), EncodeError> {
        writer.var_int(self.dimension_type.into());
        writer.string(self.dimension, MAX_STRING_LENGTH)?;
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
        Ok(())
    }
}
