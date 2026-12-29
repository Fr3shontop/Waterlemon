//! The commands that a client knows. It completes them and marks mistakes.

use crate::writer::{EncodeError, MAX_STRING_LENGTH, Writer};

/// IDs in the registry `minecraft:command_argument_type`.
const INTEGER: i32 = 3;
const STRING: i32 = 5;
const ENTITY: i32 = 6;
const GAME_PROFILE: i32 = 7;
const BLOCK_POS: i32 = 8;
const VEC3: i32 = 10;
const ITEM_STACK: i32 = 14;
const ROTATION: i32 = 29;
const GAMEMODE: i32 = 42;
const TIME: i32 = 43;

/// Bits of a node. The two lowest ones are the kind.
const LITERAL: u8 = 1;
const ARGUMENT: u8 = 2;
const EXECUTABLE: u8 = 0x04;
const HAS_SUGGESTIONS: u8 = 0x10;
const RESTRICTED: u8 = 0x20;

/// The kinds of strings.
const SINGLE_WORD: i32 = 0;
const GREEDY_PHRASE: i32 = 2;

/// A part of a command.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandNode<'a> {
    pub kind: NodeKind<'a>,
    /// Whether the command can end here.
    pub is_executable: bool,
    /// Whether not everybody may use it. Clients ask before they run such a
    /// command for a text that the player clicked.
    pub is_restricted: bool,
    /// Positions in the list of all nodes.
    pub children: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NodeKind<'a> {
    Root,
    /// A fixed word
    Literal(&'a str),
    Argument {
        name: &'a str,
        kind: ArgumentType,
        /// The client sends `minecraft:command_suggestion` to complete it.
        asks_server: bool,
    },
}

/// What a client accepts for an argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgumentType {
    Integer {
        min: i32,
        max: i32,
    },
    Word,
    /// Everything up to the end of the command
    Text,
    /// A name, a UUID or a selector like `@a`
    Entities {
        is_single: bool,
        only_players: bool,
    },
    /// Players who do not have to be online
    Profiles,
    BlockPosition,
    Position,
    Rotation,
    Item,
    GameMode,
    /// In ticks, seconds or days
    Time {
        min: i32,
    },
}

/// Writes all nodes of the commands. The first one is the root.
pub fn write(writer: &mut Writer, nodes: &[CommandNode<'_>]) -> Result<(), EncodeError> {
    writer.count(nodes.len(), usize::MAX)?;
    for node in nodes {
        let mut flags = match node.kind {
            NodeKind::Root => 0,
            NodeKind::Literal(_) => LITERAL,
            NodeKind::Argument { asks_server, .. } => {
                ARGUMENT | if asks_server { HAS_SUGGESTIONS } else { 0 }
            }
        };
        if node.is_executable {
            flags |= EXECUTABLE;
        }
        if node.is_restricted {
            flags |= RESTRICTED;
        }
        writer.u8(flags);
        writer.count(node.children.len(), nodes.len())?;
        for child in &node.children {
            // Fails if there is no such node.
            writer.count(*child, nodes.len() - 1)?;
        }
        match node.kind {
            NodeKind::Root => {}
            NodeKind::Literal(name) => writer.string(name, MAX_STRING_LENGTH)?,
            NodeKind::Argument {
                name,
                kind,
                asks_server,
            } => {
                writer.string(name, MAX_STRING_LENGTH)?;
                write_type(writer, kind);
                if asks_server {
                    writer.string("minecraft:ask_server", MAX_STRING_LENGTH)?;
                }
            }
        }
    }
    // The position of the root.
    writer.var_int(0);
    Ok(())
}

fn write_type(writer: &mut Writer, kind: ArgumentType) {
    match kind {
        ArgumentType::Integer { min, max } => {
            let (has_min, has_max) = (min != i32::MIN, max != i32::MAX);
            writer.var_int(INTEGER);
            writer.u8(u8::from(has_min) | u8::from(has_max) << 1);
            if has_min {
                writer.i32(min);
            }
            if has_max {
                writer.i32(max);
            }
        }
        ArgumentType::Word => {
            writer.var_int(STRING);
            writer.var_int(SINGLE_WORD);
        }
        ArgumentType::Text => {
            writer.var_int(STRING);
            writer.var_int(GREEDY_PHRASE);
        }
        ArgumentType::Entities {
            is_single,
            only_players,
        } => {
            writer.var_int(ENTITY);
            writer.u8(u8::from(is_single) | u8::from(only_players) << 1);
        }
        ArgumentType::Profiles => writer.var_int(GAME_PROFILE),
        ArgumentType::BlockPosition => writer.var_int(BLOCK_POS),
        ArgumentType::Position => writer.var_int(VEC3),
        ArgumentType::Rotation => writer.var_int(ROTATION),
        ArgumentType::Item => writer.var_int(ITEM_STACK),
        ArgumentType::GameMode => writer.var_int(GAMEMODE),
        ArgumentType::Time { min } => {
            writer.var_int(TIME);
            writer.i32(min);
        }
    }
}
