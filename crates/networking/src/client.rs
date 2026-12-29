//! The conversation with a single client.

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::timeout;
use waterlemon_protocol::handshake::{Intent, Intention};
use waterlemon_protocol::status::{Clientbound, Serverbound};

use crate::Shared;
use crate::connection::{Connection, ConnectionError};
use crate::login::log_in;
use crate::session::PlayerSession;

/// Time until the client must have entered the world, so that a client sending
/// single bytes cannot hold a connection forever. Vanilla allows 30 seconds of
/// silence between reads.
const TIME_LIMIT: Duration = Duration::from_secs(30);

/// Talks to a client until either side ends the connection.
pub async fn serve_client(
    stream: impl AsyncRead + AsyncWrite + Unpin,
    shared: &Shared,
) -> Result<(), ConnectionError> {
    let session = timeout(TIME_LIMIT, prepare(stream, shared))
        .await
        .map_err(|_| ConnectionError::TimedOut)??;
    match session {
        Some(session) => session.play(shared).await,
        None => Ok(()),
    }
}

/// Handles everything before the world. Returns `None` if the client does not
/// want to play.
async fn prepare<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    shared: &Shared,
) -> Result<Option<PlayerSession<S>>, ConnectionError> {
    let mut connection = Connection::new(stream);
    let Some(packet) = connection.receive().await? else {
        return Ok(None);
    };
    let intention = Intention::decode(&packet)?;
    if intention.intent == Intent::Status {
        serve_status(connection, shared).await?;
        return Ok(None);
    }
    let mut session = log_in(connection, &intention, shared).await?;
    session.configure(shared).await?;
    Ok(Some(session))
}

/// Like vanilla, answers one status request and disconnects after a ping.
async fn serve_status(
    mut connection: Connection<impl AsyncRead + AsyncWrite + Unpin>,
    shared: &Shared,
) -> Result<(), ConnectionError> {
    let mut answered = false;
    while let Some(packet) = connection.receive().await? {
        match Serverbound::decode(&packet)? {
            Serverbound::StatusRequest if answered => {
                return Err(ConnectionError::RepeatedStatusRequest);
            }
            Serverbound::StatusRequest => {
                connection.send(&shared.status_response()?).await?;
                answered = true;
            }
            Serverbound::PingRequest { time } => {
                let pong = Clientbound::PongResponse { time }.encode()?;
                connection.send(&pong).await?;
                return connection.close().await;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use proptest::prelude::*;

    use super::*;

    const HANDSHAKE: &[u8] = b"\x10\x00\x89\x06\x09localhost\x63\xDD\x01";
    /// A handshake and a login packet of a player named `a`.
    const LOGIN: &[u8] = b"\x10\x00\x89\x06\x09localhost\x63\xDD\x02\x13\x00\x01a0123456789ABCDEF";

    static SHARED: LazyLock<Shared> = LazyLock::new(|| Shared::for_tests().0);

    /// Serves a client that sends `input` and disconnects. Runs in the calling
    /// thread, so a panic fails the test.
    fn serve(input: &[u8]) -> (Result<(), ConnectionError>, Vec<u8>) {
        let mut stream = tokio::io::join(input, Vec::new());
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(ConnectionError::Io)
            .and_then(|runtime| runtime.block_on(serve_client(&mut stream, &SHARED)));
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
            handshake in prop::sample::select(vec![&b""[..], HANDSHAKE, LOGIN]),
            bytes in prop::collection::vec(prop_oneof![0..4_u8, any::<u8>()], 0..64),
        ) {
            let input = [handshake, &bytes].concat();

            let (_, sent) = serve(&input);

            // At most the packets of a login that ends in Configuration.
            prop_assert!(sent.len() <= 200, "{} bytes", sent.len());
        }
    }
}
