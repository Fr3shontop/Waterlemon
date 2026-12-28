//! The Minecraft: Java Edition network protocol, without any I/O.
//!
//! `docs/protocol` lists the sources of packet IDs, field layouts and limits.

pub mod compression;
pub mod configuration;
pub mod encryption;
pub mod frame;
pub mod handshake;
pub mod login;
mod reader;
pub mod status;
mod var_int;
mod writer;

pub use reader::DecodeError;
pub use writer::EncodeError;
