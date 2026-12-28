//! Modified UTF-8, the string encoding of Java's `DataInput`.
//!
//! Unlike UTF-8, it writes a null character as two bytes and the characters
//! above U+FFFF as two surrogates of three bytes each.

/// Returns `None` if the bytes are invalid or contain half of a surrogate pair,
/// which a Rust string cannot hold.
pub fn decode(bytes: &[u8]) -> Option<String> {
    if bytes.is_ascii() {
        return String::from_utf8(bytes.to_vec()).ok();
    }
    let mut units = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    loop {
        let unit;
        (unit, rest) = match *rest {
            [] => return String::from_utf16(&units).ok(),
            [a @ 0..=0x7F, ref rest @ ..] => (u16::from(a), rest),
            [a @ 0xC0..=0xDF, b @ 0x80..=0xBF, ref rest @ ..] => {
                (u16::from(a & 0x1F) << 6 | u16::from(b & 0x3F), rest)
            }
            [
                a @ 0xE0..=0xEF,
                b @ 0x80..=0xBF,
                c @ 0x80..=0xBF,
                ref rest @ ..,
            ] => (
                u16::from(a & 0x0F) << 12 | u16::from(b & 0x3F) << 6 | u16::from(c & 0x3F),
                rest,
            ),
            _ => return None,
        };
        units.push(unit);
    }
}

pub fn encode(text: &str) -> Vec<u8> {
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
    bytes
}
