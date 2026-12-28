//! Players who completed the login.

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::{Instant, MissedTickBehavior, interval, interval_at, timeout};
use tracing::info;
use waterlemon_common::{GameProfile, Rotation};
use waterlemon_protocol::play::{Clientbound, GameMode, Login, Serverbound};
use waterlemon_protocol::text::Translation;
use waterlemon_protocol::{EncodeError, configuration};

use crate::connection::{Connection, ConnectionError};
use crate::movement::{InvalidMovement, PlayerPosition};
use crate::players::{Place, SERVER_SHUTDOWN};
use crate::view::ChunkView;
use crate::{Authentication, Settings, Shared};

/// Vanilla also asks every 15 seconds and disconnects clients that did not
/// answer until the next time.
const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(15);
/// The client counts the time by itself, this only corrects it.
const TIME_INTERVAL: Duration = Duration::from_secs(1);
/// The pause between groups of chunks, a game tick.
const CHUNK_INTERVAL: Duration = Duration::from_millis(50);
/// Chunks in the first group, before the client tells how many it can handle.
/// The same as in vanilla.
const FIRST_BATCH: usize = 9;
const MAX_BATCH: usize = 64;
/// The limit once the client has told how fast it is.
const MAX_OPEN_BATCHES: u8 = 10;
/// Time for showing the player why the connection ends.
const FAREWELL_LIMIT: Duration = Duration::from_secs(3);
/// Nothing can hurt players yet and blocks cannot change. The client does not
/// even offer to break them in this mode.
const GAME_MODE: GameMode = GameMode::Adventure;
const SEA_LEVEL: i32 = -63;

/// A logged in player with an open connection.
///
/// Dropping it disconnects the player without an explanation.
pub struct PlayerSession<S> {
    profile: GameProfile,
    place: Place,
    connection: Connection<S>,
}

/// What the player has and what the client still has to answer.
struct State {
    position: PlayerPosition,
    view: ChunkView,
    /// Chunks that the client can handle in one tick.
    batch_size: usize,
    /// Groups of chunks that the client has not processed yet.
    open_batches: u8,
    max_open_batches: u8,
    /// The ID of the unanswered keep alive.
    keep_alive: Option<i64>,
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

    /// Lets the player into the world until one of the sides ends the
    /// connection. The client must be configured.
    pub async fn play(mut self, shared: &Shared) -> Result<(), ConnectionError> {
        let name = &self.profile.name;
        info!(player = %name, id = %self.profile.id, "joined");
        let result = run(&mut self.connection, &self.profile, &mut self.place, shared).await;
        info!(player = %name, "left");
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
        ConnectionError::InvalidMovement => Some("multiplayer.disconnect.invalid_player_movement"),
        _ => None,
    }
}

async fn run(
    connection: &mut Connection<impl AsyncRead + AsyncWrite + Unpin>,
    profile: &GameProfile,
    place: &mut Place,
    shared: &Shared,
) -> Result<(), ConnectionError> {
    let facing_south = Rotation {
        yaw: 0.0,
        pitch: 0.0,
    };
    let Settings {
        world,
        view_distance,
        ..
    } = &shared.settings;
    let position = PlayerPosition::new(world.spawn(), facing_south);
    let mut state = State {
        // The client only shows a chunk when it has all chunks around it.
        view: ChunkView::new(position.chunk(), view_distance.saturating_add(1)),
        position,
        batch_size: FIRST_BATCH,
        open_batches: 0,
        max_open_batches: 1,
        keep_alive: None,
    };
    enter_world(connection, profile, place.id, &mut state, shared).await?;

    let start = Instant::now();
    let mut keep_alive = interval_at(start + KEEP_ALIVE_INTERVAL, KEEP_ALIVE_INTERVAL);
    let mut time = interval(TIME_INTERVAL);
    let mut chunks = interval(CHUNK_INTERVAL);
    for timer in [&mut keep_alive, &mut time, &mut chunks] {
        timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
    }
    loop {
        // Every branch only waits. Nothing is lost when another one is chosen.
        tokio::select! {
            reason = &mut place.kicked => {
                return Err(ConnectionError::Kicked(reason.unwrap_or(SERVER_SHUTDOWN)));
            }
            packet = connection.receive() => match packet? {
                Some(packet) => handle(connection, &mut state, &packet).await?,
                None => return Ok(()),
            },
            _ = keep_alive.tick() => {
                if state.keep_alive.is_some() {
                    return Err(ConnectionError::NoKeepAlive);
                }
                let id = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
                state.keep_alive = Some(id);
                connection.send(&Clientbound::KeepAlive { id }.encode()?).await?;
            }
            _ = time.tick() => connection.send(&time_packet(shared)?).await?,
            _ = chunks.tick(), if state.open_batches < state.max_open_batches && !state.view.is_complete() => {
                send_chunks(connection, &mut state, shared).await?;
            }
        }
    }
}

/// Sends everything that the client needs to leave the loading screen, except
/// for the chunks.
async fn enter_world(
    connection: &mut Connection<impl AsyncRead + AsyncWrite + Unpin>,
    profile: &GameProfile,
    player_id: i32,
    state: &mut State,
    shared: &Shared,
) -> Result<(), ConnectionError> {
    let Settings {
        authentication,
        world,
        view_distance,
        ..
    } = &shared.settings;
    let dimension = world.dimension();
    let login = Login {
        player_id,
        dimension: dimension.name,
        dimension_type: dimension.type_id,
        max_players: shared.players.max(),
        view_distance: *view_distance,
        simulation_distance: *view_distance,
        hashed_seed: 0,
        game_mode: GAME_MODE,
        is_flat: true,
        portal_cooldown: 0,
        sea_level: SEA_LEVEL,
        online_mode: matches!(authentication, Authentication::Online { .. }),
    };
    for packet in [
        Clientbound::Login(&login),
        state.position.teleport(),
        Clientbound::PlayerInfo {
            profile,
            game_mode: GAME_MODE,
        },
        Clientbound::ChunksLoadStart,
        Clientbound::ChunkCenter(state.view.center()),
    ] {
        connection.send(&packet.encode()?).await?;
    }
    Ok(())
}

fn time_packet(shared: &Shared) -> Result<Vec<u8>, EncodeError> {
    let world = &shared.settings.world;
    let time = world.time();
    Clientbound::SetTime {
        game_time: time,
        clock: world.dimension().clock_id,
        clock_time: time,
    }
    .encode()
}

async fn send_chunks(
    connection: &mut Connection<impl AsyncRead + AsyncWrite + Unpin>,
    state: &mut State,
    shared: &Shared,
) -> Result<(), ConnectionError> {
    let chunks = state.view.take_missing(state.batch_size);
    connection
        .send(&Clientbound::ChunkBatchStart.encode()?)
        .await?;
    for position in &chunks {
        let packet = Clientbound::Chunk {
            position: *position,
            data: &shared.chunk,
        };
        connection.send(&packet.encode()?).await?;
    }
    let count = u16::try_from(chunks.len()).unwrap_or(u16::MAX);
    let finished = Clientbound::ChunkBatchFinished { count };
    connection.send(&finished.encode()?).await?;
    state.open_batches += 1;
    Ok(())
}

async fn handle(
    connection: &mut Connection<impl AsyncRead + AsyncWrite + Unpin>,
    state: &mut State,
    packet: &[u8],
) -> Result<(), ConnectionError> {
    let moved = match Serverbound::decode(packet)? {
        Serverbound::AcceptTeleport { id, movement } => {
            state.position.confirm_teleport(id, movement)
        }
        Serverbound::Move(movement) => state.position.apply(movement),
        Serverbound::ChunkBatchReceived { chunks_per_tick } => {
            // Negative values and those that are not numbers become 0.
            state.batch_size = (chunks_per_tick as usize).clamp(1, MAX_BATCH);
            state.open_batches = state.open_batches.saturating_sub(1);
            state.max_open_batches = MAX_OPEN_BATCHES;
            return Ok(());
        }
        Serverbound::KeepAlive { id } if state.keep_alive == Some(id) => {
            state.keep_alive = None;
            return Ok(());
        }
        Serverbound::KeepAlive { .. } => return Err(ConnectionError::NoKeepAlive),
        Serverbound::Ignored => return Ok(()),
    };
    if !moved.map_err(|InvalidMovement| ConnectionError::InvalidMovement)? {
        connection
            .send(&state.position.teleport().encode()?)
            .await?;
    }
    let chunk = state.position.chunk();
    if chunk != state.view.center() {
        connection
            .send(&Clientbound::ChunkCenter(chunk).encode()?)
            .await?;
        for outside in state.view.move_to(chunk) {
            connection
                .send(&Clientbound::ForgetChunk(outside).encode()?)
                .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::sync::LazyLock;

    use proptest::prelude::*;
    use tokio::io::duplex;
    use tokio::runtime::Builder;
    use uuid::Uuid;
    use waterlemon_protocol::frame;

    use super::*;

    const CLIENT_KEEP_ALIVE: u8 = 28;
    const KEEP_ALIVE: u8 = 45;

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

    #[tokio::test(start_paused = true)]
    async fn player_must_answer_every_keep_alive() {
        let (client, server) = duplex(64 * 1024);
        let start = Instant::now();
        let server = tokio::spawn(async move {
            let shared = Shared::for_tests();
            session(&shared, server).play(&shared).await
        });
        let mut client = Connection::new(client);
        client.allow_player_packets();

        let mut questions = 0;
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
        assert_eq!(start.elapsed().as_secs(), 75);
        let result = server.await.expect("no panic");
        assert!(matches!(result, Err(ConnectionError::NoKeepAlive)));
    }

    #[tokio::test(start_paused = true)]
    async fn client_that_stops_reading_is_disconnected() {
        // Too small for a chunk.
        let (client, server) = duplex(1024);
        let shared = Shared::for_tests();
        let start = Instant::now();

        let result = session(&shared, server).play(&shared).await;

        assert!(matches!(result, Err(ConnectionError::TimedOut)));
        assert_eq!(start.elapsed(), Duration::from_secs(30));
        drop(client);
    }

    #[tokio::test(start_paused = true)]
    async fn client_that_stays_after_the_farewell_is_disconnected() {
        // Enough for the chunks that may come before the farewell.
        let (client, server) = duplex(1024 * 1024);
        let shared = Shared::for_tests();
        let mut client = Connection::new(client);
        client
            .send(&[CLIENT_KEEP_ALIVE, 0, 0, 0, 0, 0, 0, 0, 0])
            .await
            .expect("room for a packet");
        let start = Instant::now();

        let result = session(&shared, server).play(&shared).await;

        assert!(matches!(result, Err(ConnectionError::NoKeepAlive)));
        assert_eq!(start.elapsed(), FAREWELL_LIMIT);
        drop(client);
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
            static SHARED: LazyLock<Shared> = LazyLock::new(Shared::for_tests);
            let input: Vec<_> = packets
                .iter()
                .flat_map(|packet| frame::encode(packet).expect("a short packet"))
                .collect();
            let runtime = Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("a runtime");

            // In the calling thread, so that a panic fails the test.
            let stream = tokio::io::join(&input[..], Vec::new());
            let _ = runtime.block_on(session(&SHARED, stream).play(&SHARED));

            prop_assert_eq!(SHARED.players.online(), 0);
        }
    }
}
