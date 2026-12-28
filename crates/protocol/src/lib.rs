//! The Minecraft: Java Edition network protocol, without any I/O.
//!
//! `docs/protocol/handshake-and-status.md` lists the sources of packet IDs,
//! field layouts and limits.

pub mod frame;
pub mod handshake;
mod reader;
pub mod status;
mod var_int;
mod writer;

pub use reader::DecodeError;
pub use writer::EncodeError;
