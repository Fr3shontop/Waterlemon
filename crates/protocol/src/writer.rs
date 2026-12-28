//! Writing packet fields.

use uuid::Uuid;

use crate::{frame, var_int};

/// The ID of a string tag in NBT.
const NBT_STRING: u8 = 8;

/// Why a packet cannot be sent.
#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    #[error("a string has {length} characters, the limit is {max}")]
    StringTooLong { length: usize, max: usize },
    #[error("a list has {count} elements, the limit is {max}")]
    TooManyElements { count: usize, max: usize },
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

    /// Writes a text as an NBT string tag without a name.
    ///
    /// NBT uses the modified UTF-8 of Java: every UTF-16 unit is encoded
    /// separately, and NUL takes two bytes.
    pub fn nbt_string(&mut self, text: &str) -> Result<(), EncodeError> {
        let mut bytes = Vec::with_capacity(text.len());
        for unit in text.encode_utf16() {
            let [high, low] = unit.to_be_bytes();
            let last = 0x80 | (low & 0x3F);
            match unit {
                0x01..=0x7F => bytes.push(low),
                0 | 0x80..=0x7FF => bytes.extend([0xC0 | (high << 2) | (low >> 6), last]),
                _ => bytes.extend([
                    0xE0 | (high >> 4),
                    0x80 | ((high & 0x0F) << 2) | (low >> 6),
                    last,
                ]),
            }
        }
        let length = u16::try_from(bytes.len()).map_err(|_| EncodeError::StringTooLong {
            length: bytes.len(),
            max: u16::MAX.into(),
        })?;
        self.0.push(NBT_STRING);
        self.0.extend(length.to_be_bytes());
        self.0.extend(bytes);
        Ok(())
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
