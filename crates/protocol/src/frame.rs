//! Packet framing: every packet is preceded by its length.

use crate::var_int;

const MAX_PREFIX_BYTES: usize = 3;

/// The longest payload the length prefix can describe.
pub const MAX_LENGTH: usize = (1 << 21) - 1;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    #[error("the frame length takes more than 3 bytes")]
    PrefixTooLong,
    #[error("the frame is empty")]
    Empty,
    #[error("the frame has {length} bytes, the limit is {max}")]
    TooLong { length: usize, max: usize },
}

/// A complete frame found in received bytes.
#[derive(Debug, PartialEq, Eq)]
pub struct Frame<'a> {
    pub payload: &'a [u8],
    /// The bytes received after this frame.
    pub rest: &'a [u8],
}

/// Finds the first frame in `received`, or `None` if it is not complete yet.
///
/// A length over `max_length` is rejected as soon as the prefix
/// arrives, so the caller never has to store a longer frame.
pub fn split(received: &[u8], max_length: usize) -> Result<Option<Frame<'_>>, FrameError> {
    let prefix = var_int::decode(received, MAX_PREFIX_BYTES)
        .map_err(|var_int::TooLong| FrameError::PrefixTooLong)?;
    let Some((length, prefix_length)) = prefix else {
        return Ok(None);
    };
    // Three bytes hold 21 bits, so the length is never negative.
    let length = length.unsigned_abs() as usize;
    if length == 0 {
        return Err(FrameError::Empty);
    }
    if length > max_length {
        return Err(FrameError::TooLong {
            length,
            max: max_length,
        });
    }
    Ok(received[prefix_length..]
        .split_at_checked(length)
        .map(|(payload, rest)| Frame { payload, rest }))
}

/// Puts the length before a payload.
pub fn encode(payload: &[u8]) -> Result<Vec<u8>, FrameError> {
    let length = i32::try_from(payload.len())
        .ok()
        .filter(|_| payload.len() <= MAX_LENGTH)
        .ok_or(FrameError::TooLong {
            length: payload.len(),
            max: MAX_LENGTH,
        })?;
    let mut frame = Vec::with_capacity(MAX_PREFIX_BYTES + payload.len());
    var_int::encode(length, &mut frame);
    frame.extend(payload);
    Ok(frame)
}
