//! Writing packet fields.

use uuid::Uuid;
use waterlemon_nbt::Tag;

use crate::{frame, var_int};

/// Why a packet cannot be sent.
#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    #[error("a string has {length} characters, the limit is {max}")]
    StringTooLong { length: usize, max: usize },
    #[error("a list has {count} elements, the limit is {max}")]
    TooManyElements { count: usize, max: usize },
    #[error("invalid NBT: {0}")]
    Nbt(#[from] waterlemon_nbt::WriteError),
    #[error("a text cannot be written as JSON")]
    Json(#[from] serde_json::Error),
}

/// Appends fields to a packet that starts with its ID.
pub struct Writer(Vec<u8>);

impl Writer {
    pub fn new(packet_id: i32) -> Self {
        let mut bytes = Vec::new();
        var_int::encode(packet_id, &mut bytes);
        Self(bytes)
    }

    pub fn var_int(&mut self, value: i32) {
        var_int::encode(value, &mut self.0);
    }

    pub fn bool(&mut self, value: bool) {
        self.0.push(value.into());
    }

    pub fn uuid(&mut self, value: Uuid) {
        self.0.extend(value.as_bytes());
    }

    /// Writes the number of elements that follow.
    pub fn count(&mut self, count: usize, max: usize) -> Result<(), EncodeError> {
        let value = i32::try_from(count)
            .ok()
            .filter(|_| count <= max)
            .ok_or(EncodeError::TooManyElements { count, max })?;
        self.var_int(value);
        Ok(())
    }

    /// Writes a byte array preceded by its length.
    pub fn byte_array(&mut self, bytes: &[u8]) -> Result<(), EncodeError> {
        self.count(bytes.len(), frame::MAX_LENGTH)?;
        self.0.extend(bytes);
        Ok(())
    }

    /// Writes a tag without a name.
    pub fn nbt(&mut self, tag: &Tag) -> Result<(), EncodeError> {
        Ok(tag.write(&mut self.0)?)
    }

    pub fn i64(&mut self, value: i64) {
        self.0.extend(value.to_be_bytes());
    }

    /// Writes a string of at most `max_length` UTF-16 units.
    pub fn string(&mut self, text: &str, max_length: u16) -> Result<(), EncodeError> {
        let too_long = |length| EncodeError::StringTooLong {
            length,
            max: max_length.into(),
        };
        let length = text.encode_utf16().count();
        if length > max_length.into() {
            return Err(too_long(length));
        }
        let bytes = i32::try_from(text.len()).map_err(|_| too_long(length))?;
        var_int::encode(bytes, &mut self.0);
        self.0.extend(text.as_bytes());
        Ok(())
    }

    pub fn finish(self) -> Vec<u8> {
        self.0
    }
}
