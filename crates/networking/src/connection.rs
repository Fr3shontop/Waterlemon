//! The conversation with a single client.

use std::io;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use waterlemon_protocol::frame::{self, Frame, FrameError};
use waterlemon_protocol::handshake::{Intent, Intention};
use waterlemon_protocol::status::{Clientbound, Serverbound};
use waterlemon_protocol::{DecodeError, EncodeError};

/// The longest packet accepted from a client that has not logged in. This also
/// bounds the memory used by a connection.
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
    #[error("invalid frame: {0}")]
    Frame(#[from] FrameError),
    #[error("invalid packet: {0}")]
    Decode(#[from] DecodeError),
    #[error("cannot encode a packet: {0}")]
    Encode(#[from] EncodeError),
    #[error("the client requested the status twice")]
    RepeatedStatusRequest,
    #[error("login is not supported yet")]
    LoginNotSupported,
}

/// Talks to a client until either side ends the connection.
///
/// `status_response` is an encoded packet.
pub async fn serve_client(
    stream: impl AsyncRead + AsyncWrite + Unpin,
    status_response: &[u8],
) -> Result<(), ConnectionError> {
    let mut connection = Connection {
        stream,
        received: Vec::with_capacity(MAX_PACKET_LENGTH),
    };
    let Some(packet) = connection.receive().await? else {
        return Ok(());
    };
    match Intention::decode(&packet)?.intent {
        Intent::Status => serve_status(connection, status_response).await,
        Intent::Login | Intent::Transfer => Err(ConnectionError::LoginNotSupported),
    }
}

/// Like vanilla, answers one status request and disconnects after a ping.
async fn serve_status(
    mut connection: Connection<impl AsyncRead + AsyncWrite + Unpin>,
    status_response: &[u8],
) -> Result<(), ConnectionError> {
    let mut answered = false;
    while let Some(packet) = connection.receive().await? {
        match Serverbound::decode(&packet)? {
            Serverbound::StatusRequest if answered => {
                return Err(ConnectionError::RepeatedStatusRequest);
            }
            Serverbound::StatusRequest => {
                connection.send(status_response).await?;
                answered = true;
            }
            Serverbound::PingRequest { time } => {
                let pong = Clientbound::PongResponse { time }.encode()?;
                connection.send(&pong).await?;
                connection.stream.shutdown().await?;
                return Ok(());
            }
        }
    }
    Ok(())
}

/// Turns a byte stream into packets.
struct Connection<S> {
    stream: S,
    /// Bytes that do not form a processed packet yet.
    received: Vec<u8>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Connection<S> {
    /// Waits for the next packet. Returns `None` if the client disconnected
    /// between packets.
    async fn receive(&mut self) -> Result<Option<Vec<u8>>, ConnectionError> {
        loop {
            if let Some(Frame { payload, rest }) = frame::split(&self.received, MAX_PACKET_LENGTH)?
            {
                let packet = payload.to_vec();
                let processed = self.received.len() - rest.len();
                self.received.drain(..processed);
                return Ok(Some(packet));
            }
            // Only reached with less than one frame stored, so the buffer
            // cannot grow without a limit.
            if self.stream.read_buf(&mut self.received).await? == 0 {
                return if self.received.is_empty() {
                    Ok(None)
                } else {
                    Err(ConnectionError::Truncated)
                };
            }
        }
    }

    async fn send(&mut self, packet: &[u8]) -> Result<(), ConnectionError> {
        self.stream.write_all(&frame::encode(packet)?).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const HANDSHAKE: &[u8] = b"\x10\x00\x89\x06\x09localhost\x63\xDD\x01";
    const STATUS_RESPONSE: &[u8] = b"\x00\x02{}";

    /// Serves a client that sends `input` and disconnects. Runs in the calling
    /// thread, so a panic fails the test.
    fn serve(input: &[u8]) -> (Result<(), ConnectionError>, Vec<u8>) {
        let mut stream = tokio::io::join(input, Vec::new());
        let result = tokio::runtime::Builder::new_current_thread()
            .build()
            .map_err(ConnectionError::Io)
            .and_then(|runtime| runtime.block_on(serve_client(&mut stream, STATUS_RESPONSE)));
        (result, stream.into_inner().1)
    }

    #[test]
    fn disconnecting_is_an_error_only_in_the_middle_of_a_packet() {
        assert!(serve(&[]).0.is_ok());
        assert!(serve(HANDSHAKE).0.is_ok());
        for length in 1..HANDSHAKE.len() {
            let (result, sent) = serve(&HANDSHAKE[..length]);
            assert!(
                matches!(result, Err(ConnectionError::Truncated)),
                "{length}: {result:?}"
            );
            assert_eq!(sent, b"");
        }
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_cause_a_panic(
            handshake in any::<bool>(),
            bytes in prop::collection::vec(prop_oneof![0..4_u8, any::<u8>()], 0..64),
        ) {
            let input = if handshake { [HANDSHAKE, &bytes].concat() } else { bytes };

            let (_, sent) = serve(&input);

            // At most one status response and one pong.
            prop_assert!(sent.len() <= 1 + STATUS_RESPONSE.len() + 10);
        }
    }
}
