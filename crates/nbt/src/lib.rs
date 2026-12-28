//! NBT, the binary format of world files and of some packet fields.

mod read;
mod string;
mod write;

use std::collections::BTreeMap;

pub use read::{ReadError, read_file};
pub use write::{WriteError, write_file};

/// The deepest allowed nesting of lists and compounds, the same as in vanilla.
pub const MAX_DEPTH: usize = 512;

/// Named values. The format does not define their order.
pub type Compound = BTreeMap<String, Tag>;

/// A value of any NBT type.
#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    /// The elements may have different types.
    List(Vec<Tag>),
    Compound(Compound),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

/// The numbers that stand for the types in the binary form.
mod id {
    /// Ends a compound and is the type of the elements of an empty list.
    pub const END: u8 = 0;
    pub const BYTE: u8 = 1;
    pub const SHORT: u8 = 2;
    pub const INT: u8 = 3;
    pub const LONG: u8 = 4;
    pub const FLOAT: u8 = 5;
    pub const DOUBLE: u8 = 6;
    pub const BYTE_ARRAY: u8 = 7;
    pub const STRING: u8 = 8;
    pub const LIST: u8 = 9;
    pub const COMPOUND: u8 = 10;
    pub const INT_ARRAY: u8 = 11;
    pub const LONG_ARRAY: u8 = 12;
}
