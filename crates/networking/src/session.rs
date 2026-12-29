//! Players who completed the login.

use std::future::pending;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc::channel;
use tokio::task::spawn_blocking;
use tokio::time::{Instant, MissedTickBehavior, interval_at, timeout};
use tracing::info;
use waterlemon_common::GameProfile;
use waterlemon_gameplay::{
    ChunkBatch, MAX_WAITING_PACKETS, MAX_WAITING_TICKS, NewPlayer, Outgoing,
};
use waterlemon_protocol::configuration;
use waterlemon_protocol::play::{Clientbound, Serverbound};
use waterlemon_protocol::text::Translation;

use crate::Shared;
use crate::connection::{Connection, ConnectionError, Framing};
use crate::players::{Place, SERVER_SHUTDOWN};

/// Vanilla also asks every 15 seconds and disconnects clients that did not
/// answer until the next time.
const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(15);
/// Time for showing the player why the connection ends.
const FAREWELL_LIMIT: Duration = Duration::from_secs(3);

/// A logged in player with an open connection.
///
/// Dropping it disconnects the player without an explanation.
pub struct PlayerSession<S> {
    profile: GameProfile,
    place: Place,
    connection: Connection<S>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> PlayerSession<S> {
    /// `connection` must have just switched to the Configuration state.
    pub fn new(profile: GameProfile, place: Place, connection: Connection<S>) -> Self {
        Self {
            profile,
            place,
            connection,
        }
    }

    /// Prepares the client for the world.
    pub async fn configure(&mut self, shared: &Shared) -> Result<(), ConnectionError> {
        let result = shared.configuration.send(&mut self.connection).await;
        if let Err(ConnectionError::NoVanillaPack) = result {
            let reason = Translation {
                key: "multiplayer.disconnect.incompatible",
                arguments: &[waterlemon_common::TARGET_VERSION.name],
            };
            let packet = configuration::Clientbound::Disconnect(reason).encode()?;
            self.connection.send(&packet).await?;
            self.connection.close().await?;
        }
        result
    }

    /// Lets the player into the game until one of the sides ends the connection.
    /// The client must be configured.
    pub async fn play(mut self, shared: &Shared) -> Result<(), ConnectionError> {
        let name = self.profile.name.clone();
        let result = run(&mut self.connection, self.profile, &mut self.place, shared).await;
        match &result {
            Ok(()) => info!(player = name, "left"),
            Err(error) => info!(player = name, reason = %error, "left"),
        }
        if let Err(error) = &result
            && let Some(key) = farewell(error)
        {
            let reason = Translation {
                key,
                arguments: &[],
            };
            let packet = Clientbound::Disconnect(reason).encode()?;
            // The client may no longer read or never close its side.
            let _ = timeout(FAREWELL_LIMIT, async {
                self.connection.send(&packet).await?;
                self.connection.close().await
            })
            .await;
        }
        result
    }
}

/// The explanation for the player. Clients that break the protocol get none.
fn farewell(error: &ConnectionError) -> Option<&'static str> {
    match error {
        ConnectionError::Kicked(reason) => Some(reason),
        ConnectionError::NoKeepAlive => Some("disconnect.timeout"),
        _ => None,
    }
}

/// Connects the client with the game.
async fn run(
    connection: &mut Connection<impl AsyncRead + AsyncWrite + Unpin>,
    profile: GameProfile,
    place: &mut Place,
    shared: &Shared,
) -> Result<(), ConnectionError> {
    // The game removes the player when these are dropped.
    let (packets, received) = channel(MAX_WAITING_PACKETS);
    let (sender, mut outgoing) = channel(MAX_WAITING_TICKS);
    let player = NewPlayer {
        profile,
        packets: received,
        outgoing: sender,
    };
    let joined = shared.settings.game.send(player).await;
    joined.map_err(|_| ConnectionError::GameEnded)?;

    let start = Instant::now();
    let mut keep_alive = interval_at(start + KEEP_ALIVE_INTERVAL, KEEP_ALIVE_INTERVAL);
    keep_alive.set_missed_tick_behavior(MissedTickBehavior::Delay);
    // The ID of the unanswered keep alive.
    let mut unanswered = None;
    loop {
        // Reads only as fast as the game handles the packets.
        let next_packet = async {
            let Ok(room) = packets.reserve().await else {
                // The game removed the player. `outgoing` may still tell why.
                return pending().await;
            };
            let packet = connection.receive().await?;
            Ok::<_, ConnectionError>((room, packet))
        };
        // Every branch only waits. Nothing is lost when another one is chosen.
        tokio::select! {
            reason = &mut place.kicked => {
                return Err(ConnectionError::Kicked(reason.unwrap_or(SERVER_SHUTDOWN)));
            }
            messages = outgoing.recv() => match messages {
                Some(messages) => deliver(connection, messages).await?,
                None => return Err(ConnectionError::GameEnded),
            },
            _ = keep_alive.tick() => {
                if unanswered.is_some() {
                    return Err(ConnectionError::NoKeepAlive);
                }
                let id = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
                unanswered = Some(id);
                connection.send(&Clientbound::KeepAlive { id }.encode()?).await?;
            }
            next = next_packet => {
                let (room, Some(packet)) = next? else {
                    return Ok(());
                };
                match Serverbound::decode(&packet)? {
                    Serverbound::KeepAlive { id } if unanswered == Some(id) => unanswered = None,
                    Serverbound::KeepAlive { .. } => return Err(ConnectionError::NoKeepAlive),
                    Serverbound::Ignored => {}
                    packet => room.send(packet),
                }
            }
        }
    }
}

/// Sends everything that the game has for the player after a tick.
async fn deliver(
    connection: &mut Connection<impl AsyncRead + AsyncWrite + Unpin>,
    messages: Vec<Outgoing>,
) -> Result<(), ConnectionError> {
    let framing = connection.framing();
    let mut frames = Vec::new();
    for message in messages {
        match message {
            Outgoing::Packet(packet) => frames.extend(framing.frame(&packet)?),
            Outgoing::Chunks(chunks) => {
                let encoded = spawn_blocking(move || frame_chunks(&chunks, framing)).await?;
                frames.extend(encoded?);
            }
            Outgoing::Disconnect(reason) => {
                connection.send_frames(frames).await?;
                return Err(ConnectionError::Kicked(reason));
            }
        }
    }
    connection.send_frames(frames).await
}

fn frame_chunks(chunks: &ChunkBatch, framing: Framing) -> Result<Vec<u8>, ConnectionError> {
    let mut frames = Vec::new();
    for packet in chunks.encode()? {
        frames.extend(framing.frame(&packet)?);
    }
    Ok(frames)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use proptest::prelude::*;
    use tokio::io::{DuplexStream, duplex};
    use tokio::runtime::Builder;
    use tokio::task::JoinHandle;
    use uuid::Uuid;
    use waterlemon_protocol::frame;

    use super::*;

    const CLIENT_KEEP_ALIVE: u8 = 28;
    const KEEP_ALIVE: u8 = 45;
    const DISCONNECT: u8 = 32;
    /// The client has finished to process chunks.
    const BATCH_RECEIVED: [u8; 5] = [11, 0, 0, 0, 0];

    /// Starts to play over `stream`, without a login and compression.
    fn session<S: AsyncRead + AsyncWrite + Unpin>(shared: &Shared, stream: S) -> PlayerSession<S> {
        let profile = GameProfile {
            id: Uuid::nil(),
            name: "Player_1".into(),
            properties: Vec::new(),
        };
        let place = shared.players.join(profile.id).expect("a free place");
        let mut connection = Connection::new(stream);
        connection.allow_player_packets();
        PlayerSession::new(profile, place, connection)
    }

    /// A running session, with the test in the role of the client and the game.
    struct Session {
        client: Connection<DuplexStream>,
        game: NewPlayer,
        result: JoinHandle<Result<(), ConnectionError>>,
    }

    async fn start(buffer: usize) -> Session {
        let (client, server) = duplex(buffer);
        let (shared, mut joins) = Shared::for_tests();
        let result = tokio::spawn(async move { session(&shared, server).play(&shared).await });
        let mut client = Connection::new(client);
        client.allow_player_packets();
        Session {
            client,
            game: joins.recv().await.expect("a new player"),
            result,
        }
    }

    async fn expect_disconnect(client: &mut Connection<DuplexStream>, reason: &str) {
        let packet = client.receive().await.expect("whole packets");
        let packet = packet.expect("a farewell");
        assert_eq!(packet[0], DISCONNECT);
        let text = String::from_utf8_lossy(&packet);
        assert!(text.contains(reason), "{text}");
    }

    #[tokio::test]
    async fn packets_pass_between_the_client_and_the_game() {
        let mut session = start(1024).await;
        assert_eq!(session.game.profile.name, "Player_1");

        session.client.send(&BATCH_RECEIVED).await.expect("room");
        let packet = session.game.packets.recv().await;
        let expected = Serverbound::ChunkBatchReceived {
            chunks_per_tick: 0.0,
        };
        assert_eq!(packet, Some(expected));

        let packets = [&[1, 2][..], &[3]].map(|packet| Outgoing::Packet(packet.into()));
        session
            .game
            .outgoing
            .try_send(packets.into())
            .expect("room");
        for expected in [&[1, 2][..], &[3]] {
            let packet = session.client.receive().await.expect("whole packets");
            assert_eq!(packet.as_deref(), Some(expected));
        }

        // The game notices that the client is gone.
        drop(session.client);
        assert_eq!(session.game.packets.recv().await, None);
        let result = session.result.await.expect("no panic");
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn game_can_end_the_session_with_a_reason() {
        let mut session = start(1024).await;
        let messages = vec![
            Outgoing::Packet([7].into()),
            Outgoing::Disconnect("disconnect.test"),
        ];
        session.game.outgoing.try_send(messages).expect("room");
        drop(session.game.packets);
        drop(session.game.outgoing);
        // The client still sends something that nobody reads.
        session.client.send(&BATCH_RECEIVED).await.expect("room");

        let packet = session.client.receive().await.expect("whole packets");
        assert_eq!(packet, Some(vec![7]));
        expect_disconnect(&mut session.client, "disconnect.test").await;
        drop(session.client);
        let result = session.result.await.expect("no panic");
        assert!(matches!(result, Err(ConnectionError::Kicked(_))));
    }

    #[tokio::test(start_paused = true)]
    async fn player_must_answer_every_keep_alive() {
        let start_time = Instant::now();
        let mut session = start(1024).await;

        let mut questions = 0;
        let client = &mut session.client;
        while let Some(mut packet) = client.receive().await.expect("whole packets") {
            if packet[0] == KEEP_ALIVE {
                questions += 1;
                if questions <= 3 {
                    packet[0] = CLIENT_KEEP_ALIVE;
                    client.send(&packet).await.expect("the server reads");
                }
            }
        }

        // After 15, 30, 45 and 60 seconds. The last one had to be answered
        // until the next would come.
        assert_eq!(questions, 4);
        assert_eq!(start_time.elapsed().as_secs(), 75);
        let result = session.result.await.expect("no panic");
        assert!(matches!(result, Err(ConnectionError::NoKeepAlive)));
    }

    #[tokio::test(start_paused = true)]
    async fn client_that_stops_reading_is_disconnected() {
        let session = start(1024).await;
        let start_time = Instant::now();
        let packet = Outgoing::Packet([0; 2000].into());
        session.game.outgoing.try_send(vec![packet]).expect("room");

        let result = session.result.await.expect("no panic");
        assert!(matches!(result, Err(ConnectionError::TimedOut)));
        assert_eq!(start_time.elapsed(), Duration::from_secs(30));
    }

    #[tokio::test(start_paused = true)]
    async fn client_that_stays_after_the_farewell_is_disconnected() {
        let mut session = start(1024).await;
        let start_time = Instant::now();
        let answer = [CLIENT_KEEP_ALIVE, 0, 0, 0, 0, 0, 0, 0, 0];
        session.client.send(&answer).await.expect("room");

        expect_disconnect(&mut session.client, "disconnect.timeout").await;
        let result = session.result.await.expect("no panic");
        assert!(matches!(result, Err(ConnectionError::NoKeepAlive)));
        assert_eq!(start_time.elapsed(), FAREWELL_LIMIT);
    }

    #[tokio::test(start_paused = true)]
    async fn server_reads_only_as_fast_as_the_game() {
        let mut session = start(64).await;
        // The queue is full after this many packets, the rest waits in the
        // small buffer until there is no room for another one.
        let mut sent = 0;
        while timeout(Duration::from_secs(1), session.client.send(&BATCH_RECEIVED))
            .await
            .is_ok()
        {
            sent += 1;
            assert!(sent < 1000, "the server reads without a limit");
        }
        assert!(sent >= MAX_WAITING_PACKETS, "{sent}");
        assert_eq!(session.game.packets.len(), MAX_WAITING_PACKETS);
    }

    #[tokio::test]
    async fn nobody_can_play_when_the_game_has_ended() {
        let (_client, server) = duplex(1024);
        let (shared, joins) = Shared::for_tests();
        drop(joins);
        let result = session(&shared, server).play(&shared).await;
        assert!(matches!(result, Err(ConnectionError::GameEnded)));
    }

    /// The ID and the length of the packets that are decoded, and of some
    /// others.
    const PACKETS: [(u8, usize); 9] = [
        (0, 33),
        (11, 4),
        (CLIENT_KEEP_ALIVE, 8),
        (30, 25),
        (31, 33),
        (32, 9),
        (22, 40),
        (68, 0),
        (69, 0),
    ];

    fn packet() -> impl Strategy<Value = Vec<u8>> {
        let byte = prop_oneof![Just(0), Just(1), Just(0x7F), Just(0xFF), any::<u8>()];
        (
            prop::sample::select(&PACKETS[..]),
            prop::collection::vec(byte, 40),
        )
            .prop_map(|((id, length), bytes)| [&[id], &bytes[..length]].concat())
    }

    proptest! {
        #[test]
        fn arbitrary_packets_never_cause_a_panic(
            packets in prop::collection::vec(packet(), 0..20),
        ) {
            let input: Vec<_> = packets
                .iter()
                .flat_map(|packet| frame::encode(packet).expect("a short packet"))
                .collect();
            let runtime = Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("a runtime");
            let (shared, _joins) = Shared::for_tests();

            // In the calling thread, so that a panic fails the test.
            let stream = tokio::io::join(&input[..], Vec::new());
            let _ = runtime.block_on(session(&shared, stream).play(&shared));

            prop_assert_eq!(shared.players.online(), 0);
        }
    }
}
