//! Reading packet fields from untrusted bytes.

use uuid::Uuid;

use crate::var_int;

/// Why received bytes are not a valid packet.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("the packet ends in the middle of a field")]
    UnexpectedEnd,
    #[error("a VarInt takes more than 5 bytes")]
    VarIntTooLong,
    #[error("a string or array has a negative length")]
    NegativeLength,
    #[error("a list has more than {max} elements")]
    TooManyElements { max: usize },
    #[error("a string is longer than {max} characters")]
    StringTooLong { max: usize },
    #[error("a string is not valid UTF-8")]
    InvalidUtf8,
    #[error("a packet has an invalid {0}")]
    InvalidValue(&'static str),
    #[error("unknown packet ID {0}")]
    UnknownPacket(i32),
    #[error("unknown intent {0}")]
    UnknownIntent(i32),
    #[error("{0} unexpected bytes after the last field")]
    TrailingBytes(usize),
}

/// Reads fields in order. Every method fails instead of reading past the end.
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    pub fn var_int(&mut self) -> Result<i32, DecodeError> {
        let (value, length) = var_int::decode(self.0, var_int::MAX_BYTES)
            .map_err(|var_int::TooLong| DecodeError::VarIntTooLong)?
            .ok_or(DecodeError::UnexpectedEnd)?;
        self.bytes(length)?;
        Ok(value)
    }

    pub fn u8(&mut self) -> Result<u8, DecodeError> {
        self.array().map(u8::from_be_bytes)
    }

    pub fn u16(&mut self) -> Result<u16, DecodeError> {
        self.array().map(u16::from_be_bytes)
    }

    pub fn bool(&mut self) -> Result<bool, DecodeError> {
        Ok(self.u8()? != 0)
    }

    pub fn i32(&mut self) -> Result<i32, DecodeError> {
        self.array().map(i32::from_be_bytes)
    }

    pub fn i64(&mut self) -> Result<i64, DecodeError> {
        self.array().map(i64::from_be_bytes)
    }

    pub fn f32(&mut self) -> Result<f32, DecodeError> {
        self.array().map(f32::from_be_bytes)
    }

    pub fn f64(&mut self) -> Result<f64, DecodeError> {
        self.array().map(f64::from_be_bytes)
    }

    pub fn uuid(&mut self) -> Result<Uuid, DecodeError> {
        self.array().map(Uuid::from_bytes)
    }

    /// Reads the number of elements that follow.
    pub fn count(&mut self, max: usize) -> Result<usize, DecodeError> {
        let count = self.length()?;
        if count > max {
            return Err(DecodeError::TooManyElements { max });
        }
        Ok(count)
    }

    /// Reads a byte array preceded by its length.
    pub fn byte_array(&mut self) -> Result<&'a [u8], DecodeError> {
        let length = self.length()?;
        self.bytes(length)
    }

    /// Reads a string of at most `max_length` UTF-16 units, which is how
    /// vanilla counts characters.
    pub fn string(&mut self, max_length: usize) -> Result<&'a str, DecodeError> {
        let too_long = DecodeError::StringTooLong { max: max_length };
        let length = self.length()?;
        // One UTF-16 unit takes at most 3 bytes in UTF-8.
        if length > 3 * max_length {
            return Err(too_long);
        }
        let text = str::from_utf8(self.bytes(length)?).map_err(|_| DecodeError::InvalidUtf8)?;
        if text.encode_utf16().count() > max_length {
            return Err(too_long);
        }
        Ok(text)
    }

    /// Ends reading. A packet with bytes left over is malformed.
    pub fn finish(self) -> Result<(), DecodeError> {
        match self.0.len() {
            0 => Ok(()),
            left => Err(DecodeError::TrailingBytes(left)),
        }
    }

    fn length(&mut self) -> Result<usize, DecodeError> {
        usize::try_from(self.var_int()?).map_err(|_| DecodeError::NegativeLength)
    }

    pub fn bytes(&mut self, count: usize) -> Result<&'a [u8], DecodeError> {
        let (bytes, rest) = self
            .0
            .split_at_checked(count)
            .ok_or(DecodeError::UnexpectedEnd)?;
        self.0 = rest;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let (bytes, rest) = self
            .0
            .split_first_chunk()
            .ok_or(DecodeError::UnexpectedEnd)?;
        self.0 = rest;
        Ok(*bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn string(bytes: &[u8], max_length: usize) -> Result<&str, DecodeError> {
        Reader::new(bytes).string(max_length)
    }

    #[test]
    fn string_length_is_counted_in_bytes() {
        assert_eq!(string(b"\x06\xC5\xBC\xC3\xB3\xC5\x82rest", 3), Ok("żół"));
        assert_eq!(string(b"\x00", 0), Ok(""));
    }

    #[test]
    fn string_limit_is_counted_in_utf16_units_like_in_vanilla() {
        // An emoji takes 4 bytes in UTF-8 and 2 units in UTF-16.
        let emoji = b"\x04\xF0\x9F\x8D\x89";
        assert_eq!(string(emoji, 2), Ok("\u{1F349}"));

        assert_eq!(
            string(b"\x02ab", 1),
            Err(DecodeError::StringTooLong { max: 1 })
        );
        assert_eq!(
            string(b"\x08\xF0\x9F\x8D\x89\xF0\x9F\x8D\x89", 3),
            Err(DecodeError::StringTooLong { max: 3 })
        );
    }

    #[test]
    fn declared_string_length_is_checked_before_the_content() {
        // 2 GiB, -1 and one byte more than there is.
        assert_eq!(
            string(b"\xFF\xFF\xFF\xFF\x07a", 255),
            Err(DecodeError::StringTooLong { max: 255 })
        );
        assert_eq!(
            string(b"\xFF\xFF\xFF\xFF\x0Fa", 255),
            Err(DecodeError::NegativeLength)
        );
        assert_eq!(string(b"\x03ab", 255), Err(DecodeError::UnexpectedEnd));
    }

    #[test]
    fn string_that_is_not_utf8_is_rejected() {
        assert_eq!(string(b"\x02\xC5\x00", 255), Err(DecodeError::InvalidUtf8));
    }
}
