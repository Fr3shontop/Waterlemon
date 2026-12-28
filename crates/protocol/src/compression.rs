//! Packet compression, used after the server announces a threshold.

use std::io::{self, Read, Write};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

use crate::var_int;

/// The client rejects packets that are longer after decompression.
pub const MAX_LENGTH: usize = 8 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum CompressionError {
    #[error("the packet ends before its uncompressed length")]
    MissingLength,
    #[error("a packet of {length} bytes should not be compressed below {threshold}")]
    BelowThreshold { length: usize, threshold: usize },
    #[error("the uncompressed packet has {length} bytes, the limit is {max}")]
    TooLong { length: usize, max: usize },
    #[error("the uncompressed packet does not have the declared {declared} bytes")]
    WrongLength { declared: usize },
    #[error("invalid zlib data")]
    Zlib(#[from] io::Error),
}

/// Prepares a packet for framing. Packets shorter than `threshold` stay
/// uncompressed, which is marked with the length 0.
pub fn encode(packet: &[u8], threshold: usize) -> Result<Vec<u8>, CompressionError> {
    let mut payload = Vec::new();
    if packet.len() < threshold {
        payload.push(0);
        payload.extend(packet);
        return Ok(payload);
    }
    let length = i32::try_from(packet.len())
        .ok()
        .filter(|_| packet.len() <= MAX_LENGTH)
        .ok_or(CompressionError::TooLong {
            length: packet.len(),
            max: MAX_LENGTH,
        })?;
    var_int::encode(length, &mut payload);
    let mut encoder = ZlibEncoder::new(payload, Compression::default());
    encoder.write_all(packet)?;
    Ok(encoder.finish()?)
}

/// Restores a packet from the payload of a frame.
///
/// The declared length is checked against `max_length` before decompression,
/// and no more than that is ever decompressed.
pub fn decode(
    payload: &[u8],
    threshold: usize,
    max_length: usize,
) -> Result<Vec<u8>, CompressionError> {
    let Ok(Some((length, prefix_length))) = var_int::decode(payload, var_int::MAX_BYTES) else {
        return Err(CompressionError::MissingLength);
    };
    let data = &payload[prefix_length..];
    if length == 0 {
        return Ok(data.to_vec());
    }
    // A negative length becomes a huge one, over every limit.
    let length = length.cast_unsigned() as usize;
    if length > max_length {
        return Err(CompressionError::TooLong {
            length,
            max: max_length,
        });
    }
    if length < threshold {
        return Err(CompressionError::BelowThreshold { length, threshold });
    }
    let mut packet = Vec::with_capacity(length);
    // One more byte is enough to notice that the packet is longer than declared.
    ZlibDecoder::new(data)
        .take(length as u64 + 1)
        .read_to_end(&mut packet)?;
    if packet.len() != length {
        return Err(CompressionError::WrongLength { declared: length });
    }
    Ok(packet)
}
