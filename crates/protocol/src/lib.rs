//! The Minecraft: Java Edition network protocol, without any I/O.
//!
//! `docs/protocol` lists the sources of packet IDs, field layouts and limits.

pub mod chunk;
pub mod compression;
pub mod configuration;
pub mod encryption;
pub mod frame;
pub mod handshake;
pub mod login;
pub mod play;
mod reader;
pub mod status;
pub mod text;
mod var_int;
mod writer;

pub use reader::DecodeError;
pub use writer::EncodeError;
