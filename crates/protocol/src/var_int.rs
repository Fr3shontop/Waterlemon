//! Variable-length integers: 7 bits per byte, least significant bits first. The
//! highest bit is set on every byte except the last.

/// The longest encoding of an `i32`.
pub const MAX_BYTES: usize = 5;

#[derive(Debug, PartialEq, Eq)]
pub struct TooLong;

/// Decodes a VarInt of at most `max_bytes` from the start of `input`.
///
/// Returns the value and its encoded length, or `None` if `input` ends before
/// the VarInt does.
pub fn decode(input: &[u8], max_bytes: usize) -> Result<Option<(i32, usize)>, TooLong> {
    let mut value = 0;
    for (index, &byte) in input.iter().take(max_bytes).enumerate() {
        // Like in vanilla, bits of the fifth byte that do not fit are dropped.
        value |= i32::from(byte & 0x7F) << (7 * index);
        if byte & 0x80 == 0 {
            return Ok(Some((value, index + 1)));
        }
    }
    if input.len() < max_bytes {
        Ok(None)
    } else {
        Err(TooLong)
    }
}

pub fn encode(value: i32, output: &mut Vec<u8>) {
    let mut rest = value.cast_unsigned();
    while rest > 0x7F {
        output.push(rest.to_le_bytes()[0] | 0x80);
        rest >>= 7;
    }
    output.push(rest.to_le_bytes()[0]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encodings written by the official 26.3 `VarInt` class.
    const KNOWN: [(i32, &[u8]); 11] = [
        (0, &[0x00]),
        (1, &[0x01]),
        (127, &[0x7F]),
        (128, &[0x80, 0x01]),
        (255, &[0xFF, 0x01]),
        (777, &[0x89, 0x06]),
        (25565, &[0xDD, 0xC7, 0x01]),
        (2_097_151, &[0xFF, 0xFF, 0x7F]),
        (i32::MAX, &[0xFF, 0xFF, 0xFF, 0xFF, 0x07]),
        (-1, &[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]),
        (i32::MIN, &[0x80, 0x80, 0x80, 0x80, 0x08]),
    ];

    #[test]
    fn encodes_like_vanilla() {
        for (value, bytes) in KNOWN {
            let mut output = Vec::new();
            encode(value, &mut output);
            assert_eq!(output, bytes, "{value}");
        }
    }

    #[test]
    fn decodes_value_and_ignores_following_bytes() {
        for (value, bytes) in KNOWN {
            let input = [bytes, &[0xFF]].concat();
            assert_eq!(decode(&input, MAX_BYTES), Ok(Some((value, bytes.len()))));
        }
    }

    #[test]
    fn incomplete_input_is_not_an_error() {
        for (_, bytes) in KNOWN {
            let truncated = &bytes[..bytes.len() - 1];
            assert_eq!(decode(truncated, MAX_BYTES), Ok(None), "{truncated:x?}");
        }
    }

    #[test]
    fn input_longer_than_the_limit_is_rejected() {
        assert_eq!(decode(&[0x80; 5], 5), Err(TooLong));
        assert_eq!(decode(&[0x80; 3], 3), Err(TooLong));
    }
}
