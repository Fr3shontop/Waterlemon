//! Exchanging whole packets with a client.

use std::io;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use waterlemon_auth::{InvalidAnswer, SessionError, SharedSecret};
use waterlemon_protocol::compression::{self, CompressionError};
use waterlemon_protocol::encryption::{Decryptor, Encryptor};
use waterlemon_protocol::frame::{self, Frame, FrameError};
use waterlemon_protocol::{DecodeError, EncodeError};

/// The longest packet accepted from a client that has not started playing. This
/// also bounds the memory used by a connection.
///
/// The largest valid one is a handshake with 787 bytes: three VarInts of 5
/// bytes, a host name of 5 + 3 * 255 bytes and a port of 2 bytes.
const MAX_PACKET_LENGTH: usize = 1024;

/// Why a connection ended early.
#[derive(Debug, thiserror::Error)]
pub enum ConnectionError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("the client took too long")]
    TimedOut,
    #[error("the client disconnected in the middle of a packet")]
    Truncated,
    #[error("the client disconnected during login")]
    LoginAborted,
    #[error("invalid frame: {0}")]
    Frame(#[from] FrameError),
    #[error("invalid compressed packet: {0}")]
    Compression(#[from] CompressionError),
    #[error("invalid packet: {0}")]
    Decode(#[from] DecodeError),
    #[error("cannot encode a packet: {0}")]
    Encode(#[from] EncodeError),
    #[error("the client requested the status twice")]
    RepeatedStatusRequest,
    #[error("the client sent a packet that does not belong here")]
    UnexpectedPacket,
    #[error("the client uses the incompatible protocol {0}")]
    IncompatibleVersion(i32),
    #[error("the client was transferred from another server")]
    Transferred,
    #[error("the player name is invalid")]
    InvalidName,
    #[error(transparent)]
    InvalidAnswer(#[from] InvalidAnswer),
    #[error("Mojang does not confirm the player {name}")]
    NotVerified { name: String },
    #[error("cannot verify the player: {0}")]
    Session(#[from] SessionError),
    #[error("the system does not provide random numbers: {0}")]
    Random(#[from] getrandom::Error),
    #[error("a background task failed: {0}")]
    Task(#[from] tokio::task::JoinError),
}

/// Turns a byte stream into packets.
pub struct Connection<S> {
    stream: S,
    /// Decrypted bytes that do not form a processed packet yet.
    received: Vec<u8>,
    ciphers: Option<(Encryptor, Decryptor)>,
    compression_threshold: Option<usize>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Connection<S> {
    pub fn new(stream: S) -> Self {
        Self {
            stream,
            received: Vec::with_capacity(MAX_PACKET_LENGTH),
            ciphers: None,
            compression_threshold: None,
        }
    }

    /// Encrypts everything sent from now on and decrypts everything received
    /// after the last returned packet.
    pub fn enable_encryption(&mut self, secret: &SharedSecret) {
        let mut decryptor = Decryptor::new(secret.as_bytes());
        decryptor.decrypt(&mut self.received);
        self.ciphers = Some((Encryptor::new(secret.as_bytes()), decryptor));
    }

    /// Compresses packets of at least `threshold` bytes from now on.
    pub fn enable_compression(&mut self, threshold: usize) {
        self.compression_threshold = Some(threshold);
    }

    /// Waits for the next packet. Returns `None` if the client disconnected
    /// between packets.
    pub async fn receive(&mut self) -> Result<Option<Vec<u8>>, ConnectionError> {
        loop {
            if let Some(Frame { payload, rest }) = frame::split(&self.received, MAX_PACKET_LENGTH)?
            {
                let packet = match self.compression_threshold {
                    Some(threshold) => compression::decode(payload, threshold, MAX_PACKET_LENGTH)?,
                    None => payload.to_vec(),
                };
                let processed = self.received.len() - rest.len();
                self.received.drain(..processed);
                return Ok(Some(packet));
            }
            // Only reached with less than one frame stored, so the buffer
            // cannot grow without a limit.
            let stored = self.received.len();
            if self.stream.read_buf(&mut self.received).await? == 0 {
                return if self.received.is_empty() {
                    Ok(None)
                } else {
                    Err(ConnectionError::Truncated)
                };
            }
            if let Some((_, decryptor)) = &mut self.ciphers {
                decryptor.decrypt(&mut self.received[stored..]);
            }
        }
    }

    pub async fn send(&mut self, packet: &[u8]) -> Result<(), ConnectionError> {
        let mut bytes = match self.compression_threshold {
            Some(threshold) => frame::encode(&compression::encode(packet, threshold)?)?,
            None => frame::encode(packet)?,
        };
        if let Some((encryptor, _)) = &mut self.ciphers {
            encryptor.encrypt(&mut bytes);
        }
        self.stream.write_all(&bytes).await?;
        Ok(())
    }

    /// Ends the connection after the client received everything.
    ///
    /// Ignores what the client still sends. Closing with unread data would
    /// reset the connection and could discard the last sent packet.
    pub async fn close(mut self) -> Result<(), ConnectionError> {
        self.stream.shutdown().await?;
        loop {
            self.received.clear();
            if self.stream.read_buf(&mut self.received).await? == 0 {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn closing_reads_everything_the_client_still_sends() {
        let sent = [1; 5000];
        let mut stream = tokio::io::join(&sent[..], Vec::new());

        let result = Connection::new(&mut stream).close().await;

        assert!(result.is_ok());
        assert_eq!(
            stream.reader(),
            b"",
            "unread data would reset the connection"
        );
    }
}
