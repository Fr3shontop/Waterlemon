//! Writing packet fields.

use crate::var_int;

/// Why a packet cannot be sent.
#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    #[error("a string has {length} characters, the limit is {max}")]
    StringTooLong { length: usize, max: usize },
    #[error("the status cannot be written as JSON")]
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
